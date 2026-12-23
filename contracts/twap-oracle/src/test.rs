#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{Error, TwapOracle, TwapOracleClient, DAY, FOUR_HOURS, HOUR};

const T: u64 = 100_000;

fn inv(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[7u8; 32])
}

fn setup(env: &Env) -> TwapOracleClient<'_> {
    env.mock_all_auths();
    let id = env.register(TwapOracle, ());
    let client = TwapOracleClient::new(env, &id);
    client.initialize(&Address::generate(env));
    env.ledger().set_timestamp(T);
    client
}

fn record_at(env: &Env, client: &TwapOracleClient<'_>, at: u64, price: i128) {
    env.ledger().set_timestamp(at);
    client.record_price(&inv(env), &price);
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
    let id = env.register(TwapOracle, ());
    let client = TwapOracleClient::new(&env, &id);
    let admin = Address::generate(&env);
    assert!(client.try_initialize(&admin).is_err());

    env.mock_all_auths();
    client.initialize(&admin);
    assert_eq!(env.auths()[0].0, admin);
}

#[test]
fn initialize_twice_is_rejected() {
    let env = Env::default();
    let client = setup(&env);
    assert_eq!(
        client.try_initialize(&Address::generate(&env)),
        Err(Ok(Error::AlreadyInitialized))
    );
}

// ── record_price ───────────────────────────────────────────────────────────

#[test]
fn record_price_needs_no_signer_and_stores_observation() {
    // The entrypoint performs no authorization check; assert that no
    // authorization is recorded rather than assuming one.
    let env = Env::default();
    let id = env.register(TwapOracle, ());
    let client = TwapOracleClient::new(&env, &id);
    env.ledger().set_timestamp(T);
    client.record_price(&inv(&env), &250);
    assert!(env.auths().is_empty());

    let obs = client.get_observations(&inv(&env));
    assert_eq!(obs.len(), 1);
    let first = obs.get(0).unwrap();
    assert_eq!(first.price, 250);
    assert_eq!(first.recorded_at, T);
}

#[test]
fn record_price_emits_event() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T + 5, 321);
    let (topics, data) = find_event(&env, "TWAPUpdated").expect("TWAPUpdated event");
    assert_eq!(
        BytesN::<32>::try_from_val(&env, &topics.get(1).unwrap()).unwrap(),
        inv(&env)
    );
    assert_eq!(
        <(i128, u64)>::try_from_val(&env, &data).unwrap(),
        (321, T + 5)
    );
}

#[test]
fn record_price_rejects_zero_and_negative() {
    let env = Env::default();
    let client = setup(&env);
    assert_eq!(
        client.try_record_price(&inv(&env), &0),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(
        client.try_record_price(&inv(&env), &-1),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(client.get_observations(&inv(&env)).len(), 0);
}

#[test]
fn record_price_keeps_the_predecessor_of_the_day_window() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T, 100);
    // Exactly one day later the first sample is the window start itself.
    record_at(&env, &client, T + DAY, 200);
    assert_eq!(client.get_observations(&inv(&env)).len(), 2);
    // One second further it is the predecessor of the window and is kept.
    record_at(&env, &client, T + DAY + 1, 300);
    let obs = client.get_observations(&inv(&env));
    assert_eq!(obs.len(), 3);
    assert_eq!(obs.get(0).unwrap().price, 100);
    // Once a newer sample reaches the window start it replaces the predecessor.
    record_at(&env, &client, T + 2 * DAY, 400);
    let obs = client.get_observations(&inv(&env));
    assert_eq!(obs.len(), 3);
    assert_eq!(obs.get(0).unwrap().price, 200);
    assert_eq!(obs.get(1).unwrap().price, 300);
    assert_eq!(obs.get(2).unwrap().price, 400);
}

// ── get_twap ───────────────────────────────────────────────────────────────

#[test]
fn get_twap_rejects_unsupported_windows() {
    let env = Env::default();
    let client = setup(&env);
    for w in [0u64, 1, HOUR - 1, HOUR + 1, 1_800, DAY + 1] {
        assert_eq!(
            client.try_get_twap(&inv(&env), &w),
            Err(Ok(Error::InvalidWindow))
        );
    }
}

#[test]
fn get_twap_needs_two_observations() {
    let env = Env::default();
    let client = setup(&env);
    assert_eq!(
        client.try_get_twap(&inv(&env), &HOUR),
        Err(Ok(Error::InsufficientObservations))
    );
    client.record_price(&inv(&env), &100);
    assert_eq!(
        client.try_get_twap(&inv(&env), &HOUR),
        Err(Ok(Error::InsufficientObservations))
    );
}

#[test]
fn get_twap_with_zero_elapsed_time_is_insufficient() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T, 100);
    record_at(&env, &client, T, 200);
    assert_eq!(
        client.try_get_twap(&inv(&env), &HOUR),
        Err(Ok(Error::InsufficientObservations))
    );
}

#[test]
fn get_twap_weights_evenly_spaced_samples() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T, 100);
    record_at(&env, &client, T + 1_800, 300);
    env.ledger().set_timestamp(T + HOUR);
    // 100 for 1800s then 300 for 1800s.
    assert_eq!(client.get_twap(&inv(&env), &HOUR), 200);
}

#[test]
fn get_twap_weights_irregular_spacing() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T, 100);
    record_at(&env, &client, T + 600, 200);
    record_at(&env, &client, T + 3_000, 400);
    env.ledger().set_timestamp(T + HOUR);
    // (100*600 + 200*2400 + 400*600) / 3600 = 216.67, rounded down.
    assert_eq!(client.get_twap(&inv(&env), &HOUR), 216);
}

#[test]
fn get_twap_clips_samples_to_the_window() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T, 100);
    record_at(&env, &client, T + 7_200, 500);
    env.ledger().set_timestamp(T + 9_000);
    // The hour window starts at T + 5400: 100 for 1800s, 500 for 1800s.
    assert_eq!(client.get_twap(&inv(&env), &HOUR), 300);
}

#[test]
fn get_twap_supports_four_hour_and_day_windows() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T, 100);
    record_at(&env, &client, T + 7_200, 200);
    env.ledger().set_timestamp(T + FOUR_HOURS);
    assert_eq!(client.get_twap(&inv(&env), &FOUR_HOURS), 150);
    assert_eq!(client.get_twap(&inv(&env), &DAY), 150);
}

#[test]
fn get_twap_handles_large_prices_without_overflow() {
    let env = Env::default();
    let client = setup(&env);
    let big: i128 = 1_000_000_000_000_000_000_000_000_000_000; // 1e30
    record_at(&env, &client, T, big);
    record_at(&env, &client, T + 1_800, big);
    env.ledger().set_timestamp(T + HOUR);
    assert_eq!(client.get_twap(&inv(&env), &HOUR), big);
}

#[test]
fn get_twap_reports_overflow() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T, i128::MAX);
    record_at(&env, &client, T + 10, 1);
    assert_eq!(
        client.try_get_twap(&inv(&env), &HOUR),
        Err(Ok(Error::Overflow))
    );
}

// ── get_observations ───────────────────────────────────────────────────────

#[test]
fn get_observations_is_empty_for_unknown_invoice_and_keeps_order() {
    let env = Env::default();
    let client = setup(&env);
    assert_eq!(
        client
            .get_observations(&BytesN::from_array(&env, &[9u8; 32]))
            .len(),
        0
    );

    record_at(&env, &client, T, 10);
    record_at(&env, &client, T + 1, 20);
    record_at(&env, &client, T + 2, 30);
    let obs = client.get_observations(&inv(&env));
    assert_eq!(obs.len(), 3);
    assert_eq!(obs.get(0).unwrap().price, 10);
    assert_eq!(obs.get(2).unwrap().price, 30);
    assert_eq!(obs.get(2).unwrap().recorded_at, T + 2);
}

// ── predecessor coverage and freshness ─────────────────────────────────────

#[test]
fn day_quote_includes_the_predecessor_price() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T, 100);
    record_at(&env, &client, T + DAY + 1_800, 300);
    env.ledger().set_timestamp(T + DAY + 3_600);
    // Window start T + 3600: the predecessor (100) covers 84_600s, then 300 for
    // 1_800s: (100 * 84_600 + 300 * 1_800) / 86_400 = 104.
    assert_eq!(client.get_twap(&inv(&env), &DAY), 104);
    // The one-hour window starts at T + DAY: 100 for 1_800s, then 300 for 1_800s.
    assert_eq!(client.get_twap(&inv(&env), &HOUR), 200);
}

#[test]
fn stale_observations_are_rejected_at_the_window_boundary() {
    let env = Env::default();
    let client = setup(&env);
    record_at(&env, &client, T, 100);
    record_at(&env, &client, T + 10, 200);
    assert_eq!(client.get_last_recorded(&inv(&env)), Some(T + 10));

    // The window itself is the inclusive freshness limit.
    env.ledger().set_timestamp(T + 10 + HOUR);
    assert!(client.try_get_twap(&inv(&env), &HOUR).is_ok());
    env.ledger().set_timestamp(T + 10 + HOUR + 1);
    assert_eq!(
        client.try_get_twap(&inv(&env), &HOUR),
        Err(Ok(Error::StaleData))
    );
    // Longer windows tolerate the same age.
    assert!(client.try_get_twap(&inv(&env), &FOUR_HOURS).is_ok());

    // A new observation restores availability without rewriting history.
    let before = client.get_observations(&inv(&env)).len();
    client.record_price(&inv(&env), &300);
    assert_eq!(client.get_observations(&inv(&env)).len(), before + 1);
    assert!(client.try_get_twap(&inv(&env), &HOUR).is_ok());
    assert_eq!(
        client.get_last_recorded(&inv(&env)),
        Some(T + 10 + HOUR + 1)
    );
    assert_eq!(
        client.get_last_recorded(&BytesN::from_array(&env, &[9u8; 32])),
        None
    );
}
