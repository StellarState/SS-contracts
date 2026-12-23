#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{Error, PriceStabilisationContract, PriceStabilisationContractClient};

fn inv(env: &Env, seed: u8) -> BytesN<32> {
    BytesN::from_array(env, &[seed; 32])
}

/// Registers and initializes the contract without mocking any authorization.
fn setup(env: &Env) -> (Address, Address, PriceStabilisationContractClient<'_>) {
    let id = env.register(PriceStabilisationContract, ());
    let client = PriceStabilisationContractClient::new(env, &id);
    let admin = Address::generate(env);
    let operator = Address::generate(env);
    client.initialize(&admin, &operator);
    (admin, operator, client)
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

/// Records a high price then a lower one so the drop from the baseline is
/// `high -> low`, leaving the ledger clock at 1_100.
fn record_drop(
    env: &Env,
    client: &PriceStabilisationContractClient<'_>,
    id: &BytesN<32>,
    high: i128,
    low: i128,
) {
    env.ledger().set_timestamp(1_000);
    client.record_price(id, &high);
    env.ledger().set_timestamp(1_100);
    client.record_price(id, &low);
}

// ── initialize ─────────────────────────────────────────────────────────────

#[test]
fn initialize_succeeds_once() {
    let env = Env::default();
    let (admin, operator, client) = setup(&env);
    assert_eq!(
        client.try_initialize(&admin, &operator),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn calls_before_initialize_fail_with_not_initialized() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(PriceStabilisationContract, ());
    let client = PriceStabilisationContractClient::new(&env, &id);
    let i = inv(&env, 1);
    assert_eq!(
        client.try_set_floor_price(&i, &100),
        Err(Ok(Error::NotInitialized))
    );
    assert_eq!(
        client.try_fund_stabilisation_reserve(&i, &100),
        Err(Ok(Error::NotInitialized))
    );
    assert_eq!(
        client.try_record_price(&i, &100),
        Err(Ok(Error::NotInitialized))
    );
    assert_eq!(
        client.try_trigger_stabilisation(&i),
        Err(Ok(Error::NotInitialized))
    );
}

// ── set_floor_price ────────────────────────────────────────────────────────

#[test]
fn set_floor_price_requires_admin_and_stores_price() {
    let env = Env::default();
    let (admin, _operator, client) = setup(&env);
    let i = inv(&env, 1);

    // Nothing is authorized yet, so the admin check must reject the call.
    assert!(client.try_set_floor_price(&i, &500).is_err());
    assert_eq!(client.get_stabilisation_status(&i).floor_price, 0);

    env.mock_all_auths();
    client.set_floor_price(&i, &500);
    assert_eq!(env.auths()[0].0, admin);
    assert_eq!(client.get_stabilisation_status(&i).floor_price, 500);

    // A second call overwrites the floor.
    client.set_floor_price(&i, &600);
    assert_eq!(client.get_stabilisation_status(&i).floor_price, 600);
}

#[test]
fn set_floor_price_rejects_non_positive() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    assert_eq!(
        client.try_set_floor_price(&i, &0),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(
        client.try_set_floor_price(&i, &-1),
        Err(Ok(Error::InvalidPrice))
    );
}

// ── fund_stabilisation_reserve ─────────────────────────────────────────────

#[test]
fn fund_reserve_requires_admin_and_accumulates() {
    let env = Env::default();
    let (admin, _operator, client) = setup(&env);
    let i = inv(&env, 1);

    assert!(client.try_fund_stabilisation_reserve(&i, &100).is_err());
    assert_eq!(client.get_stabilisation_status(&i).reserve_balance, 0);

    env.mock_all_auths();
    client.fund_stabilisation_reserve(&i, &100);
    assert_eq!(env.auths()[0].0, admin);
    client.fund_stabilisation_reserve(&i, &250);
    assert_eq!(client.get_stabilisation_status(&i).reserve_balance, 350);
    // Reserves are tracked per invoice.
    assert_eq!(
        client
            .get_stabilisation_status(&inv(&env, 2))
            .reserve_balance,
        0
    );
}

#[test]
fn fund_reserve_rejects_bad_amounts() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    assert_eq!(
        client.try_fund_stabilisation_reserve(&i, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        client.try_fund_stabilisation_reserve(&i, &-5),
        Err(Ok(Error::InvalidAmount))
    );

    client.fund_stabilisation_reserve(&i, &i128::MAX);
    assert_eq!(
        client.try_fund_stabilisation_reserve(&i, &1),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        client.get_stabilisation_status(&i).reserve_balance,
        i128::MAX
    );
}

// ── record_price ───────────────────────────────────────────────────────────

#[test]
fn record_price_requires_operator_and_updates_last_price() {
    let env = Env::default();
    let (_admin, operator, client) = setup(&env);
    let i = inv(&env, 1);

    assert!(client.try_record_price(&i, &900).is_err());
    assert_eq!(client.get_stabilisation_status(&i).last_price, 0);

    env.mock_all_auths();
    client.record_price(&i, &900);
    assert_eq!(env.auths()[0].0, operator);
    assert_eq!(client.get_stabilisation_status(&i).last_price, 900);
    client.record_price(&i, &800);
    assert_eq!(client.get_stabilisation_status(&i).last_price, 800);
}

#[test]
fn record_price_rejects_non_positive_and_keeps_history_bounded() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    assert_eq!(
        client.try_record_price(&i, &0),
        Err(Ok(Error::InvalidPrice))
    );
    assert_eq!(
        client.try_record_price(&i, &-3),
        Err(Ok(Error::InvalidPrice))
    );

    for p in 1..=25 {
        client.record_price(&i, &(p as i128 * 10));
    }
    assert_eq!(client.get_stabilisation_status(&i).last_price, 250);
}

// ── trigger_stabilisation ──────────────────────────────────────────────────

#[test]
fn trigger_requires_operator() {
    // Without mocked auths the operator check rejects the call.
    let env = Env::default();
    let (_a, _o, client) = setup(&env);
    assert!(client.try_trigger_stabilisation(&inv(&env, 1)).is_err());

    let env = Env::default();
    env.mock_all_auths();
    let (_a, operator, client) = setup(&env);
    let i = inv(&env, 1);
    client.set_floor_price(&i, &100);
    client.fund_stabilisation_reserve(&i, &1_000);
    record_drop(&env, &client, &i, 1_000, 700);
    client.trigger_stabilisation(&i);
    assert_eq!(env.auths()[0].0, operator);
}

#[test]
fn trigger_without_history_is_invoice_not_found() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    assert_eq!(
        client.try_trigger_stabilisation(&inv(&env, 9)),
        Err(Ok(Error::InvoiceNotFound))
    );
}

#[test]
fn trigger_needs_two_observations_and_a_drop() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    env.ledger().set_timestamp(1_000);
    client.record_price(&i, &1_000);
    // A single observation is not enough.
    assert_eq!(
        client.try_trigger_stabilisation(&i),
        Err(Ok(Error::ThresholdNotMet))
    );
    // A rising price has no baseline above it.
    env.ledger().set_timestamp(1_050);
    client.record_price(&i, &1_200);
    assert_eq!(
        client.try_trigger_stabilisation(&i),
        Err(Ok(Error::ThresholdNotMet))
    );
}

#[test]
fn trigger_drop_exactly_at_threshold_is_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    client.set_floor_price(&i, &100);
    client.fund_stabilisation_reserve(&i, &1_000);
    // 1_000 -> 800 is exactly 20.00 percent, which must not trigger.
    record_drop(&env, &client, &i, 1_000, 800);
    assert_eq!(
        client.try_trigger_stabilisation(&i),
        Err(Ok(Error::ThresholdNotMet))
    );
    // One more unit of drop crosses the threshold.
    env.ledger().set_timestamp(1_200);
    client.record_price(&i, &799);
    assert!(client.try_trigger_stabilisation(&i).is_ok());
}

#[test]
fn trigger_ignores_baselines_older_than_one_hour() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    client.set_floor_price(&i, &100);
    client.fund_stabilisation_reserve(&i, &1_000);
    env.ledger().set_timestamp(1_000);
    client.record_price(&i, &1_000);
    // Exactly one hour later the old observation still counts.
    env.ledger().set_timestamp(1_000 + 3_600);
    client.record_price(&i, &500);
    assert!(client.try_trigger_stabilisation(&i).is_ok());

    // One second past the hour it no longer counts.
    let j = inv(&env, 2);
    client.set_floor_price(&j, &100);
    client.fund_stabilisation_reserve(&j, &1_000);
    env.ledger().set_timestamp(10_000);
    client.record_price(&j, &1_000);
    env.ledger().set_timestamp(10_000 + 3_601);
    client.record_price(&j, &500);
    assert_eq!(
        client.try_trigger_stabilisation(&j),
        Err(Ok(Error::ThresholdNotMet))
    );
}

#[test]
fn trigger_without_floor_price_is_invalid_price() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    client.fund_stabilisation_reserve(&i, &1_000);
    record_drop(&env, &client, &i, 1_000, 700);
    assert_eq!(
        client.try_trigger_stabilisation(&i),
        Err(Ok(Error::InvalidPrice))
    );
}

#[test]
fn trigger_with_empty_or_short_reserve_is_insufficient() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    client.set_floor_price(&i, &100);
    record_drop(&env, &client, &i, 1_000, 700);
    // Empty reserve.
    assert_eq!(
        client.try_trigger_stabilisation(&i),
        Err(Ok(Error::InsufficientReserve))
    );
    // One unit below the floor price is still insufficient.
    client.fund_stabilisation_reserve(&i, &99);
    assert_eq!(
        client.try_trigger_stabilisation(&i),
        Err(Ok(Error::InsufficientReserve))
    );
    let status = client.get_stabilisation_status(&i);
    assert_eq!(status.reserve_balance, 99);
    assert!(!status.is_active);
}

#[test]
fn trigger_places_order_updates_state_and_emits_events() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    client.set_floor_price(&i, &100);
    client.fund_stabilisation_reserve(&i, &1_050);
    record_drop(&env, &client, &i, 1_000, 700);

    assert_eq!(client.trigger_stabilisation(&i), 1);

    let status = client.get_stabilisation_status(&i);
    assert_eq!(status.reserve_balance, 50); // 1_050 - 10 * 100
    assert!(status.is_active);
    assert_eq!(status.floor_price, 100);
    assert_eq!(status.last_price, 700);
    assert_eq!(status.last_triggered_at, 1_100);

    let (topics, data) = find_event(&env, "stab_trg").expect("stab_trg event");
    assert_eq!(
        BytesN::<32>::try_from_val(&env, &topics.get(1).unwrap()).unwrap(),
        i
    );
    assert_eq!(
        <(u32, u64)>::try_from_val(&env, &data).unwrap(),
        (3_000, 1_100)
    );

    let (topics, data) = find_event(&env, "ord_plac").expect("ord_plac event");
    assert_eq!(
        BytesN::<32>::try_from_val(&env, &topics.get(1).unwrap()).unwrap(),
        i
    );
    assert_eq!(
        <(u32, i128, i128)>::try_from_val(&env, &data).unwrap(),
        (1, 100, 10)
    );
}

#[test]
fn trigger_with_reserve_exactly_at_floor_buys_one_unit_and_ids_increment() {
    let env = Env::default();
    env.mock_all_auths();
    let (_a, _o, client) = setup(&env);
    let i = inv(&env, 1);
    // The new price equals the floor price exactly.
    client.set_floor_price(&i, &700);
    client.fund_stabilisation_reserve(&i, &700);
    record_drop(&env, &client, &i, 1_000, 700);

    assert_eq!(client.trigger_stabilisation(&i), 1);
    assert_eq!(client.get_stabilisation_status(&i).reserve_balance, 0);

    // The reserve is now empty, so a repeat fails until it is topped up.
    assert_eq!(
        client.try_trigger_stabilisation(&i),
        Err(Ok(Error::InsufficientReserve))
    );
    client.fund_stabilisation_reserve(&i, &1_400);
    assert_eq!(client.trigger_stabilisation(&i), 2);
    let (_t, data) = find_event(&env, "ord_plac").expect("ord_plac event");
    assert_eq!(
        <(u32, i128, i128)>::try_from_val(&env, &data).unwrap(),
        (2, 700, 2)
    );
}

// ── get_stabilisation_status ───────────────────────────────────────────────

#[test]
fn status_for_unknown_invoice_is_all_zero() {
    let env = Env::default();
    let (_a, _o, client) = setup(&env);
    let status = client.get_stabilisation_status(&inv(&env, 42));
    assert_eq!(status.reserve_balance, 0);
    assert!(!status.is_active);
    assert_eq!(status.floor_price, 0);
    assert_eq!(status.last_price, 0);
    assert_eq!(status.last_triggered_at, 0);
}
