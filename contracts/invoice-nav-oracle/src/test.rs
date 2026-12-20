#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{Error, InvoiceNavOracle, InvoiceNavOracleClient, InvoiceTerms, STALE_AFTER_SECONDS};

const NOW: u64 = 1_000_000;
const DAY: u64 = 86_400;

struct Ctx<'a> {
    env: Env,
    admin: Address,
    operator: Address,
    invoice: BytesN<32>,
    client: InvoiceNavOracleClient<'a>,
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(InvoiceNavOracle, ());
    let client = InvoiceNavOracleClient::new(&env, &id);
    let admin = Address::generate(&env);
    let operator = Address::generate(&env);
    client.initialize(&admin, &operator);
    Ctx {
        admin,
        operator,
        invoice: BytesN::from_array(&env, &[1u8; 32]),
        client,
        env,
    }
}

/// 1_000 principal and 100 yield per fraction, 500 bps credit discount, 30 days.
fn terms() -> InvoiceTerms {
    InvoiceTerms {
        principal_per_fraction: 1_000,
        outstanding_yield: 100,
        maturity: NOW + 30 * DAY,
        credit_tier_discount_bps: 500,
    }
}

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

#[test]
fn initialize_runs_once() {
    let c = setup();
    assert_eq!(
        c.client.try_initialize(&c.admin, &c.operator),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn terms_are_admin_only_and_validated() {
    let c = setup();
    c.client.set_invoice_terms(&c.invoice, &terms());
    assert_eq!(c.env.auths()[0].0, c.admin);

    let mut bad = terms();
    bad.principal_per_fraction = 0;
    assert_eq!(
        c.client.try_set_invoice_terms(&c.invoice, &bad),
        Err(Ok(Error::InvalidTerms))
    );
    let mut bad = terms();
    bad.outstanding_yield = -1;
    assert_eq!(
        c.client.try_set_invoice_terms(&c.invoice, &bad),
        Err(Ok(Error::InvalidTerms))
    );
    let mut bad = terms();
    bad.credit_tier_discount_bps = 5_001;
    assert_eq!(
        c.client.try_set_invoice_terms(&c.invoice, &bad),
        Err(Ok(Error::InvalidTerms))
    );
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_set_invoice_terms(&c.invoice, &terms())
        .is_err());
}

#[test]
fn nav_combines_yield_maturity_and_credit_discount() {
    let c = setup();
    c.client.set_invoice_terms(&c.invoice, &terms());
    let nav = c.client.compute_nav(&c.invoice);
    // gross 1_100; discount 500 + 30 * 2 = 560 bps; 1_100 * 9_440 / 10_000 = 1_038.
    assert_eq!(nav.nav_per_fraction, 1_038);
    assert_eq!(nav.outstanding_yield, 100);
    assert_eq!(nav.days_to_maturity, 30);
    assert_eq!(nav.credit_tier_discount_bps, 500);

    // Closer to maturity the time discount shrinks: 10 days is 520 bps.
    c.env.ledger().set_timestamp(NOW + 20 * DAY);
    let nav = c.client.compute_nav(&c.invoice);
    assert_eq!(nav.days_to_maturity, 10);
    assert_eq!(nav.nav_per_fraction, 1_042);

    // At and after maturity only the credit discount applies.
    c.env.ledger().set_timestamp(NOW + 31 * DAY);
    assert_eq!(c.client.compute_nav(&c.invoice).days_to_maturity, 0);
    assert_eq!(c.client.compute_nav(&c.invoice).nav_per_fraction, 1_045);
}

#[test]
fn the_time_discount_is_capped() {
    let c = setup();
    let mut long = terms();
    long.maturity = NOW + 10_000 * DAY;
    long.credit_tier_discount_bps = 0;
    c.client.set_invoice_terms(&c.invoice, &long);
    // 5_000 bps cap: half of gross 1_100.
    assert_eq!(c.client.compute_nav(&c.invoice).nav_per_fraction, 550);
}

#[test]
fn unknown_invoice_and_overflow_are_reported() {
    let c = setup();
    assert_eq!(
        c.client.try_compute_nav(&c.invoice),
        Err(Ok(Error::InvoiceNotFound))
    );
    assert_eq!(
        c.client.try_update_nav(&c.invoice),
        Err(Ok(Error::InvoiceNotFound))
    );
    let mut huge = terms();
    huge.principal_per_fraction = i128::MAX;
    c.client.set_invoice_terms(&c.invoice, &huge);
    assert_eq!(
        c.client.try_compute_nav(&c.invoice),
        Err(Ok(Error::Overflow))
    );
}

#[test]
fn update_nav_is_operator_only_stores_the_value_and_emits_event() {
    let c = setup();
    c.client.set_invoice_terms(&c.invoice, &terms());
    assert_eq!(
        c.client.try_get_nav(&c.invoice),
        Err(Ok(Error::NavNotRecorded))
    );

    c.env.mock_auths(&[]);
    assert!(c.client.try_update_nav(&c.invoice).is_err());
    c.env.mock_all_auths();

    assert_eq!(c.client.update_nav(&c.invoice), 1_038);
    assert_eq!(c.env.auths()[0].0, c.operator);
    let info = c.client.get_nav(&c.invoice);
    assert_eq!(info.nav_per_fraction, 1_038);
    assert_eq!(info.age_seconds, 0);
    assert!(!info.stale);

    let (topics, data) = find_event(&c.env, "NAVUpdated").expect("NAVUpdated event");
    assert_eq!(
        BytesN::<32>::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        c.invoice
    );
    assert_eq!(
        <(i128, u64)>::try_from_val(&c.env, &data).unwrap(),
        (1_038, NOW)
    );
}

#[test]
fn the_nav_goes_stale_after_one_hour() {
    let c = setup();
    c.client.set_invoice_terms(&c.invoice, &terms());
    c.client.update_nav(&c.invoice);

    c.env.ledger().set_timestamp(NOW + STALE_AFTER_SECONDS);
    let info = c.client.get_nav(&c.invoice);
    assert_eq!(info.age_seconds, STALE_AFTER_SECONDS);
    assert!(!info.stale);

    c.env.ledger().set_timestamp(NOW + STALE_AFTER_SECONDS + 1);
    let info = c.client.get_nav(&c.invoice);
    assert_eq!(info.age_seconds, STALE_AFTER_SECONDS + 1);
    assert!(info.stale);
    // The stored value is not recomputed by reading it.
    assert_eq!(info.nav_per_fraction, 1_038);

    c.client.update_nav(&c.invoice);
    assert!(!c.client.get_nav(&c.invoice).stale);
}
