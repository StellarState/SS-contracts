#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _, MockAuth, MockAuthInvoke};
use soroban_sdk::{Address, BytesN, Env, IntoVal, Symbol, TryFromVal, Val, Vec};

use crate::{Error, SecondaryMarketOracle, SecondaryMarketOracleClient, NINETY_DAYS, YEAR};

const NOW: u64 = 1_000_000;

fn inv(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[3u8; 32])
}

/// Registers the contract and initializes it with an admin; afterwards no
/// authorization is mocked, so admin-only calls fail until a test mocks it.
fn setup(env: &Env) -> (Address, Address, SecondaryMarketOracleClient<'_>) {
    let id = env.register(SecondaryMarketOracle, ());
    let client = SecondaryMarketOracleClient::new(env, &id);
    let admin = Address::generate(env);
    env.ledger().set_timestamp(NOW);
    env.mock_auths(&[MockAuth {
        address: &admin,
        invoke: &MockAuthInvoke {
            contract: &id,
            fn_name: "initialize",
            args: (admin.clone(),).into_val(env),
            sub_invokes: &[],
        },
    }]);
    client.initialize(&admin);
    (id, admin, client)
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

// ── initialize ─────────────────────────────────────────────────────────────

#[test]
fn initialize_requires_admin_auth() {
    let env = Env::default();
    let id = env.register(SecondaryMarketOracle, ());
    let client = SecondaryMarketOracleClient::new(&env, &id);
    let admin = Address::generate(&env);
    assert!(client.try_initialize(&admin).is_err());

    env.mock_all_auths();
    client.initialize(&admin);
    assert_eq!(env.auths()[0].0, admin);
}

#[test]
fn initialize_twice_is_rejected() {
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    env.mock_all_auths();
    assert_eq!(
        client.try_initialize(&Address::generate(&env)),
        Err(Ok(Error::NotInitialized))
    );
}

// ── set_invoice_terms ──────────────────────────────────────────────────────

#[test]
fn set_invoice_terms_before_initialize_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(SecondaryMarketOracle, ());
    let client = SecondaryMarketOracleClient::new(&env, &id);
    assert_eq!(
        client.try_set_invoice_terms(&inv(&env), &1_000, &(NOW + 10)),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn set_invoice_terms_requires_admin_and_enables_yield() {
    let env = Env::default();
    let (_id, admin, client) = setup(&env);
    // Only `initialize` was authorized, so this must be rejected.
    assert!(client
        .try_set_invoice_terms(&inv(&env), &1_100, &(NOW + YEAR))
        .is_err());
    assert_eq!(
        client.try_get_implied_yield(&inv(&env), &1_000),
        Err(Ok(Error::NoTerms))
    );

    env.mock_all_auths();
    client.set_invoice_terms(&inv(&env), &1_100, &(NOW + YEAR));
    assert_eq!(env.auths()[0].0, admin);
    // 100 gain on 1_000 over exactly one year is 10.00 percent.
    assert_eq!(client.get_implied_yield(&inv(&env), &1_000), 1_000);
}

#[test]
fn set_invoice_terms_rejects_bad_terms() {
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    env.mock_all_auths();
    let i = inv(&env);
    assert_eq!(
        client.try_set_invoice_terms(&i, &0, &(NOW + 10)),
        Err(Ok(Error::InvalidTerms))
    );
    assert_eq!(
        client.try_set_invoice_terms(&i, &-5, &(NOW + 10)),
        Err(Ok(Error::InvalidTerms))
    );
    // Maturity must be strictly in the future.
    assert_eq!(
        client.try_set_invoice_terms(&i, &1_000, &NOW),
        Err(Ok(Error::InvalidTerms))
    );
    assert_eq!(
        client.try_set_invoice_terms(&i, &1_000, &(NOW - 1)),
        Err(Ok(Error::InvalidTerms))
    );
    assert!(client.try_set_invoice_terms(&i, &1_000, &(NOW + 1)).is_ok());
}

// ── record_listing_price / get_price_history ───────────────────────────────

#[test]
fn record_listing_price_stores_point_and_emits_event() {
    // The entrypoint performs no authorization check; assert none is recorded.
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    assert_eq!(client.get_price_history(&inv(&env)).len(), 0);

    client.record_listing_price(&inv(&env), &950, &4);
    assert!(env.auths().is_empty());
    let history = client.get_price_history(&inv(&env));
    assert_eq!(history.len(), 1);
    let p = history.get(0).unwrap();
    assert_eq!((p.ask_price, p.quantity, p.recorded_at), (950, 4, NOW));

    let (topics, data) = find_event(&env, "PriceRecorded").expect("PriceRecorded event");
    assert_eq!(
        BytesN::<32>::try_from_val(&env, &topics.get(1).unwrap()).unwrap(),
        inv(&env)
    );
    assert_eq!(
        <(i128, i128, u64)>::try_from_val(&env, &data).unwrap(),
        (950, 4, NOW)
    );
}

#[test]
fn record_listing_price_rejects_zero_and_negative_values() {
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    let i = inv(&env);
    assert_eq!(
        client.try_record_listing_price(&i, &0, &1),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(
        client.try_record_listing_price(&i, &-1, &1),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(
        client.try_record_listing_price(&i, &1, &0),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(
        client.try_record_listing_price(&i, &1, &-1),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(client.get_price_history(&i).len(), 0);
}

#[test]
fn history_drops_points_older_than_ninety_days() {
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    let i = inv(&env);
    client.record_listing_price(&i, &100, &1);
    // Exactly 90 days later the first point is kept.
    env.ledger().set_timestamp(NOW + NINETY_DAYS);
    client.record_listing_price(&i, &200, &1);
    assert_eq!(client.get_price_history(&i).len(), 2);
    // One second later the oldest point is pruned.
    env.ledger().set_timestamp(NOW + NINETY_DAYS + 1);
    client.record_listing_price(&i, &300, &1);
    let history = client.get_price_history(&i);
    assert_eq!(history.len(), 2);
    assert_eq!(history.get(0).unwrap().ask_price, 200);
    assert_eq!(history.get(1).unwrap().ask_price, 300);
}

#[test]
fn history_is_capped_at_thirty_two_points() {
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    let i = inv(&env);
    for p in 1..=35i128 {
        client.record_listing_price(&i, &p, &1);
    }
    let history = client.get_price_history(&i);
    assert_eq!(history.len(), 32);
    assert_eq!(history.get(0).unwrap().ask_price, 4);
    assert_eq!(history.get(31).unwrap().ask_price, 35);
}

// ── get_implied_yield ──────────────────────────────────────────────────────

#[test]
fn implied_yield_rejects_non_positive_ask_and_unknown_terms() {
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    let i = inv(&env);
    assert_eq!(
        client.try_get_implied_yield(&i, &0),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(
        client.try_get_implied_yield(&i, &-1),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(
        client.try_get_implied_yield(&i, &100),
        Err(Ok(Error::NoTerms))
    );
}

#[test]
fn implied_yield_near_and_past_maturity() {
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    env.mock_all_auths();
    let i = inv(&env);
    client.set_invoice_terms(&i, &1_001, &(NOW + 1_000));

    // One second before maturity the annualized yield is very large but finite:
    // 1 * YEAR * 10_000 / (1_000 * 1).
    env.ledger().set_timestamp(NOW + 999);
    assert_eq!(client.get_implied_yield(&i, &1_000), (YEAR as u32) * 10);

    // At maturity and after, no time remains and the yield is zero.
    env.ledger().set_timestamp(NOW + 1_000);
    assert_eq!(client.get_implied_yield(&i, &1_000), 0);
    env.ledger().set_timestamp(NOW + 5_000);
    assert_eq!(client.get_implied_yield(&i, &1_000), 0);
}

#[test]
fn implied_yield_is_zero_when_ask_is_at_or_above_face_value() {
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    env.mock_all_auths();
    let i = inv(&env);
    client.set_invoice_terms(&i, &1_000, &(NOW + YEAR));
    assert_eq!(client.get_implied_yield(&i, &1_000), 0);
    assert_eq!(client.get_implied_yield(&i, &5_000), 0);
}

#[test]
fn implied_yield_clamps_extreme_ratios_and_reports_overflow() {
    let env = Env::default();
    let (_id, _admin, client) = setup(&env);
    env.mock_all_auths();
    let i = inv(&env);
    let face: i128 = 1_000_000_000_000_000_000_000_000; // 1e24
    client.set_invoice_terms(&i, &face, &(NOW + YEAR));
    // A price of 1 against a 1e24 face value exceeds u32 and is clamped.
    assert_eq!(client.get_implied_yield(&i, &1), u32::MAX);

    let j = BytesN::from_array(&env, &[4u8; 32]);
    client.set_invoice_terms(&j, &i128::MAX, &(NOW + YEAR));
    assert_eq!(
        client.try_get_implied_yield(&j, &1),
        Err(Ok(Error::ArithmeticOverflow))
    );
}
