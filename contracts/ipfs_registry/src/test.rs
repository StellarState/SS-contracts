#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Events, Ledger as _};
use soroban_sdk::{Address, Env, String, Symbol, TryFromVal, Val, Vec};

use crate::{DocumentType, Error, IpfsRegistryContract, IpfsRegistryContractClient};

const INVOICE: u64 = 7;

struct Ctx<'a> {
    env: Env,
    issuer: Address,
    client: IpfsRegistryContractClient<'a>,
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000);
    let id = env.register(IpfsRegistryContract, ());
    let client = IpfsRegistryContractClient::new(&env, &id);
    let issuer = Address::generate(&env);
    Ctx {
        env,
        issuer,
        client,
    }
}

impl Ctx<'_> {
    fn hash(&self, text: &str) -> String {
        String::from_str(&self.env, text)
    }

    fn register(&self, doc_type: DocumentType, text: &str) -> u64 {
        self.client
            .register_document(&self.issuer, &INVOICE, &doc_type, &self.hash(text))
    }
}

/// Finds the most recent event whose first topic is `name`.
fn find_event(env: &Env, name: &str) -> Option<(Vec<Val>, Val)> {
    let all = env.events().all();
    for e in all.events().iter().rev() {
        let soroban_sdk::xdr::ContractEventBody::V0(v0) = &e.body;
        let topics = Vec::<Val>::try_from_val(
            env,
            &soroban_sdk::xdr::ScVal::Vec(Some(v0.topics.clone().into())),
        )
        .unwrap();
        let data = Val::try_from_val(env, &v0.data).unwrap();
        if let Some(first) = topics.get(0) {
            if let Ok(sym) = Symbol::try_from_val(env, &first) {
                if sym == Symbol::new(env, name) {
                    return Some((topics, data));
                }
            }
        }
    }
    None
}

// ── register_document / get_documents ──────────────────────────────────────

#[test]
fn register_document_stores_it_and_emits_event() {
    let c = setup();
    assert_eq!(c.client.get_documents(&INVOICE).len(), 0);

    let id = c.register(DocumentType::InvoicePdf, "QmInvoice");
    assert_eq!(id, 1);
    assert_eq!(c.env.auths()[0].0, c.issuer);
    let (topics, data) = find_event(&c.env, "DocumentRegistered").expect("registered event");

    let docs = c.client.get_documents(&INVOICE);
    assert_eq!(docs.len(), 1);
    let doc = docs.get(0).unwrap();
    assert_eq!(doc.doc_id, 1);
    assert!(doc.doc_type == DocumentType::InvoicePdf);
    assert_eq!(doc.ipfs_hash, c.hash("QmInvoice"));
    assert_eq!(doc.version, 1);
    assert_eq!(doc.registered_at, 1_000);

    assert_eq!(
        u64::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        INVOICE
    );
    assert_eq!(
        <(u64, String)>::try_from_val(&c.env, &data).unwrap(),
        (1, c.hash("QmInvoice"))
    );
}

#[test]
fn document_ids_increase_per_invoice() {
    let c = setup();
    assert_eq!(c.register(DocumentType::InvoicePdf, "QmA"), 1);
    assert_eq!(c.register(DocumentType::KycCert, "QmB"), 2);
    assert_eq!(c.register(DocumentType::AuditReport, "QmC"), 3);
    assert_eq!(c.client.get_documents(&INVOICE).len(), 3);

    // Another invoice has its own counter and issuer.
    let other_issuer = Address::generate(&c.env);
    let id = c.client.register_document(
        &other_issuer,
        &(INVOICE + 1),
        &DocumentType::Contract,
        &c.hash("QmD"),
    );
    assert_eq!(id, 1);
    assert_eq!(c.client.get_documents(&(INVOICE + 1)).len(), 1);
}

#[test]
fn register_document_requires_the_issuer_signature() {
    let c = setup();
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_register_document(
            &c.issuer,
            &INVOICE,
            &DocumentType::InvoicePdf,
            &c.hash("QmA")
        )
        .is_err());
    assert_eq!(c.client.get_documents(&INVOICE).len(), 0);
}

#[test]
fn only_the_first_issuer_can_add_documents_to_an_invoice() {
    let c = setup();
    c.register(DocumentType::InvoicePdf, "QmA");
    let stranger = Address::generate(&c.env);
    assert_eq!(
        c.client
            .try_register_document(&stranger, &INVOICE, &DocumentType::KycCert, &c.hash("QmB")),
        Err(Ok(Error::NotIssuer))
    );
    assert_eq!(c.client.get_documents(&INVOICE).len(), 1);
}

// ── update_document / get_version_history ──────────────────────────────────

#[test]
fn update_document_bumps_the_version_and_emits_event() {
    let c = setup();
    let id = c.register(DocumentType::InvoicePdf, "QmV1");
    c.env.ledger().set_timestamp(2_000);
    c.client
        .update_document(&c.issuer, &INVOICE, &id, &c.hash("QmV2"));
    assert_eq!(c.env.auths()[0].0, c.issuer);
    let (topics, data) = find_event(&c.env, "DocumentUpdated").expect("updated event");

    let doc = c.client.get_documents(&INVOICE).get(0).unwrap();
    assert_eq!(doc.version, 2);
    assert_eq!(doc.ipfs_hash, c.hash("QmV2"));
    assert_eq!(doc.registered_at, 2_000);
    assert!(doc.doc_type == DocumentType::InvoicePdf);

    assert_eq!(
        u64::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        INVOICE
    );
    assert_eq!(
        <(u64, String)>::try_from_val(&c.env, &data).unwrap(),
        (id, c.hash("QmV2"))
    );
}

#[test]
fn version_history_keeps_every_version_in_order() {
    let c = setup();
    let id = c.register(DocumentType::InvoicePdf, "QmV1");
    let other = c.register(DocumentType::KycCert, "QmK1");
    c.env.ledger().set_timestamp(2_000);
    c.client
        .update_document(&c.issuer, &INVOICE, &id, &c.hash("QmV2"));
    c.env.ledger().set_timestamp(3_000);
    c.client
        .update_document(&c.issuer, &INVOICE, &id, &c.hash("QmV3"));

    let history = c.client.get_version_history(&INVOICE, &id);
    assert_eq!(history.len(), 3);
    for (i, (hash, at)) in [("QmV1", 1_000u64), ("QmV2", 2_000), ("QmV3", 3_000)]
        .iter()
        .enumerate()
    {
        let v = history.get(i as u32).unwrap();
        assert_eq!(v.version, i as u32 + 1);
        assert_eq!(v.ipfs_hash, c.hash(hash));
        assert_eq!(v.updated_at, *at);
    }
    // Other documents and unknown ones keep their own history.
    assert_eq!(c.client.get_version_history(&INVOICE, &other).len(), 1);
    assert_eq!(c.client.get_version_history(&INVOICE, &99).len(), 0);
}

#[test]
fn update_document_rejects_non_issuer_unknown_invoice_and_unknown_document() {
    let c = setup();
    let id = c.register(DocumentType::InvoicePdf, "QmV1");
    let stranger = Address::generate(&c.env);
    // An address that did not register the document.
    assert_eq!(
        c.client
            .try_update_document(&stranger, &INVOICE, &id, &c.hash("QmX")),
        Err(Ok(Error::NotIssuer))
    );
    // Unknown invoice and unknown document.
    assert_eq!(
        c.client
            .try_update_document(&c.issuer, &(INVOICE + 1), &id, &c.hash("QmX")),
        Err(Ok(Error::InvoiceNotFound))
    );
    assert_eq!(
        c.client
            .try_update_document(&c.issuer, &INVOICE, &99, &c.hash("QmX")),
        Err(Ok(Error::DocumentNotFound))
    );
    // Nothing changed.
    assert_eq!(c.client.get_documents(&INVOICE).get(0).unwrap().version, 1);
    assert_eq!(c.client.get_version_history(&INVOICE, &id).len(), 1);
}

#[test]
fn update_document_requires_the_issuer_signature() {
    let c = setup();
    let id = c.register(DocumentType::InvoicePdf, "QmV1");
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_update_document(&c.issuer, &INVOICE, &id, &c.hash("QmV2"))
        .is_err());
    assert_eq!(c.client.get_documents(&INVOICE).get(0).unwrap().version, 1);
}
