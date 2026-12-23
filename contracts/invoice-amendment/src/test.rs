#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{AmendmentField, AmendmentStatus, Error, InvoiceAmendment, InvoiceAmendmentClient};

const NOW: u64 = 10_000;
const DAY: u64 = 86_400;

struct Ctx<'a> {
    env: Env,
    admin: Address,
    issuer: Address,
    invoice: BytesN<32>,
    client: InvoiceAmendmentClient<'a>,
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(InvoiceAmendment, ());
    let client = InvoiceAmendmentClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    let issuer = Address::generate(&env);
    let invoice = BytesN::from_array(&env, &[1u8; 32]);
    client.register_invoice(&invoice, &issuer, &1_000, &50_000, &800);
    Ctx {
        env,
        admin,
        issuer,
        invoice,
        client,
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

// ── initialize / register_invoice ──────────────────────────────────────────

#[test]
fn initialize_requires_admin_auth_and_only_runs_once() {
    let env = Env::default();
    let id = env.register(InvoiceAmendment, ());
    let client = InvoiceAmendmentClient::new(&env, &id);
    let admin = Address::generate(&env);
    assert!(client.try_initialize(&admin).is_err());

    env.mock_all_auths();
    client.initialize(&admin);
    assert_eq!(env.auths()[0].0, admin);
    assert_eq!(
        client.try_initialize(&admin),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn register_invoice_stores_metadata_and_needs_the_issuer() {
    let c = setup();
    assert_eq!(c.env.auths()[0].0, c.issuer);
    let meta = c.client.get_invoice_metadata(&c.invoice);
    assert_eq!(meta.amount, 1_000);
    assert_eq!(meta.maturity_date, 50_000);
    assert_eq!(meta.yield_rate, 800);

    let other = BytesN::from_array(&c.env, &[2u8; 32]);
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_register_invoice(&other, &c.issuer, &1, &1, &0)
        .is_err());
}

#[test]
fn register_invoice_rejects_bad_terms_and_duplicates() {
    let c = setup();
    let other = BytesN::from_array(&c.env, &[2u8; 32]);
    for (amount, maturity, rate) in [(0, 1, 0), (-1, 1, 0), (1, 0, 0), (1, 1, -1)] {
        assert_eq!(
            c.client
                .try_register_invoice(&other, &c.issuer, &amount, &maturity, &rate),
            Err(Ok(Error::InvalidAmount))
        );
    }
    // A zero yield rate is allowed.
    c.client.register_invoice(&other, &c.issuer, &1, &1, &0);
    // Registering the same invoice again is rejected.
    assert_eq!(
        c.client
            .try_register_invoice(&c.invoice, &c.issuer, &1, &1, &0),
        Err(Ok(Error::InvoiceNotFound))
    );
    assert_eq!(c.client.get_invoice_metadata(&c.invoice).amount, 1_000);
}

#[test]
fn unknown_invoice_has_no_metadata() {
    let c = setup();
    let unknown = BytesN::from_array(&c.env, &[9u8; 32]);
    assert_eq!(
        c.client.try_get_invoice_metadata(&unknown),
        Err(Ok(Error::InvoiceNotFound))
    );
    assert_eq!(
        c.client
            .try_propose_amendment(&unknown, &AmendmentField::Amount, &5),
        Err(Ok(Error::InvoiceNotFound))
    );
}

// ── propose_amendment ──────────────────────────────────────────────────────

#[test]
fn propose_records_a_pending_amendment_and_emits_event() {
    let c = setup();
    let id = c
        .client
        .propose_amendment(&c.invoice, &AmendmentField::Amount, &2_000);
    assert_eq!(id, 1);
    assert_eq!(c.env.auths()[0].0, c.issuer);

    let a = c.client.get_amendment(&id);
    assert_eq!(a.invoice_id, c.invoice);
    assert_eq!(a.issuer, c.issuer);
    assert_eq!(a.field, AmendmentField::Amount);
    assert_eq!(a.new_value, 2_000);
    assert_eq!(a.proposed_at, NOW);
    assert_eq!(a.execute_after, NOW + DAY);
    assert_eq!(a.status, AmendmentStatus::Pending);
    // Nothing is applied until execution.
    assert_eq!(c.client.get_invoice_metadata(&c.invoice).amount, 1_000);

    let (topics, data) = find_event(&c.env, "AmendmentProposed").expect("proposed event");
    assert_eq!(
        BytesN::<32>::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        c.invoice
    );
    let (eid, issuer, field, value, ts) =
        <(u32, Address, Symbol, i128, u64)>::try_from_val(&c.env, &data).unwrap();
    assert_eq!((eid, value, ts), (1, 2_000, NOW));
    assert_eq!(issuer, c.issuer);
    assert_eq!(field, Symbol::new(&c.env, "amount"));
}

#[test]
fn propose_requires_the_issuer_and_a_positive_value() {
    let c = setup();
    assert_eq!(
        c.client
            .try_propose_amendment(&c.invoice, &AmendmentField::Amount, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        c.client
            .try_propose_amendment(&c.invoice, &AmendmentField::Amount, &-1),
        Err(Ok(Error::InvalidAmount))
    );
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_propose_amendment(&c.invoice, &AmendmentField::Amount, &5)
        .is_err());
}

#[test]
fn conflicting_proposals_for_one_invoice_apply_in_execution_order() {
    let c = setup();
    let first = c
        .client
        .propose_amendment(&c.invoice, &AmendmentField::Amount, &2_000);
    let second = c
        .client
        .propose_amendment(&c.invoice, &AmendmentField::Amount, &3_000);
    assert_eq!((first, second), (1, 2));

    c.env.ledger().set_timestamp(NOW + DAY);
    c.client.execute_amendment(&second);
    c.client.execute_amendment(&first);
    // The last executed amendment wins.
    assert_eq!(c.client.get_invoice_metadata(&c.invoice).amount, 2_000);
}

// ── execute_amendment ──────────────────────────────────────────────────────

#[test]
fn execute_waits_for_the_time_lock() {
    let c = setup();
    let id = c
        .client
        .propose_amendment(&c.invoice, &AmendmentField::Amount, &2_000);
    assert_eq!(
        c.client.try_execute_amendment(&id),
        Err(Ok(Error::TimeLockNotExpired))
    );
    c.env.ledger().set_timestamp(NOW + DAY - 1);
    assert_eq!(
        c.client.try_execute_amendment(&id),
        Err(Ok(Error::TimeLockNotExpired))
    );
    assert_eq!(c.client.get_invoice_metadata(&c.invoice).amount, 1_000);

    // Exactly at the lock it executes, with no signer needed.
    c.env.ledger().set_timestamp(NOW + DAY);
    let meta = c.client.execute_amendment(&id);
    assert!(c.env.auths().is_empty());
    assert_eq!(meta.amount, 2_000);
    assert_eq!(
        c.client.get_amendment(&id).status,
        AmendmentStatus::Executed
    );
}

#[test]
fn execute_applies_every_field_and_emits_event() {
    let c = setup();
    let a = c
        .client
        .propose_amendment(&c.invoice, &AmendmentField::MaturityDate, &90_000);
    let b = c
        .client
        .propose_amendment(&c.invoice, &AmendmentField::YieldRate, &950);
    c.env.ledger().set_timestamp(NOW + DAY);
    c.client.execute_amendment(&a);
    c.client.execute_amendment(&b);

    let meta = c.client.get_invoice_metadata(&c.invoice);
    assert_eq!(meta.maturity_date, 90_000);
    assert_eq!(meta.yield_rate, 950);
    assert_eq!(meta.amount, 1_000);

    let (_t, data) = find_event(&c.env, "AmendmentExecuted").expect("executed event");
    let (eid, field, value, ts) = <(u32, Symbol, i128, u64)>::try_from_val(&c.env, &data).unwrap();
    assert_eq!((eid, value, ts), (b, 950, NOW + DAY));
    assert_eq!(field, Symbol::new(&c.env, "yield_rate"));
}

#[test]
fn execute_rejects_a_maturity_that_does_not_fit_a_timestamp() {
    let c = setup();
    let id = c.client.propose_amendment(
        &c.invoice,
        &AmendmentField::MaturityDate,
        &(u64::MAX as i128 + 1),
    );
    c.env.ledger().set_timestamp(NOW + DAY);
    assert_eq!(
        c.client.try_execute_amendment(&id),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        c.client.get_invoice_metadata(&c.invoice).maturity_date,
        50_000
    );
    assert_eq!(c.client.get_amendment(&id).status, AmendmentStatus::Pending);
}

#[test]
fn execute_twice_or_unknown_is_rejected() {
    let c = setup();
    let id = c
        .client
        .propose_amendment(&c.invoice, &AmendmentField::Amount, &2_000);
    c.env.ledger().set_timestamp(NOW + DAY);
    c.client.execute_amendment(&id);
    assert_eq!(
        c.client.try_execute_amendment(&id),
        Err(Ok(Error::NotPending))
    );
    assert_eq!(
        c.client.try_execute_amendment(&99),
        Err(Ok(Error::AmendmentNotFound))
    );
}

// ── revoke_amendment ───────────────────────────────────────────────────────

#[test]
fn revoke_needs_the_issuer_and_blocks_execution() {
    let c = setup();
    let id = c
        .client
        .propose_amendment(&c.invoice, &AmendmentField::Amount, &2_000);

    c.env.mock_auths(&[]);
    assert!(c.client.try_revoke_amendment(&id).is_err());
    assert_eq!(c.client.get_amendment(&id).status, AmendmentStatus::Pending);

    c.env.mock_all_auths();
    c.client.revoke_amendment(&id);
    assert_eq!(c.env.auths()[0].0, c.issuer);
    assert_eq!(c.client.get_amendment(&id).status, AmendmentStatus::Revoked);

    let (_t, data) = find_event(&c.env, "AmendmentRevoked").expect("revoked event");
    assert_eq!(
        <(u32, Address, u64)>::try_from_val(&c.env, &data).unwrap(),
        (id, c.issuer.clone(), NOW)
    );

    // A revoked amendment can neither execute nor be revoked again.
    c.env.ledger().set_timestamp(NOW + DAY);
    assert_eq!(
        c.client.try_execute_amendment(&id),
        Err(Ok(Error::NotPending))
    );
    assert_eq!(
        c.client.try_revoke_amendment(&id),
        Err(Ok(Error::NotPending))
    );
    assert_eq!(c.client.get_invoice_metadata(&c.invoice).amount, 1_000);
}

#[test]
fn revoke_after_execution_or_unknown_is_rejected() {
    let c = setup();
    let id = c
        .client
        .propose_amendment(&c.invoice, &AmendmentField::Amount, &2_000);
    c.env.ledger().set_timestamp(NOW + DAY);
    c.client.execute_amendment(&id);
    assert_eq!(
        c.client.try_revoke_amendment(&id),
        Err(Ok(Error::NotPending))
    );
    assert_eq!(
        c.client.try_revoke_amendment(&42),
        Err(Ok(Error::AmendmentNotFound))
    );
    assert_ne!(c.admin, c.issuer);
}
