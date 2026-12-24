#![allow(deprecated, unused_variables, dead_code, unused_mut, clippy::all)]

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events as _},
    Address, BytesN, Env, Symbol, TryFromVal, Val, Vec,
};

fn setup(env: &Env) -> (Address, PriceCapClient<'_>) {
    let contract_id = env.register(PriceCap, ());
    let client = PriceCapClient::new(env, &contract_id);
    let admin = Address::generate(env);
    client.initialize(&admin, &15_000);
    (admin, client)
}

fn invoice(env: &Env, byte: u8) -> BytesN<32> {
    BytesN::from_array(env, &[byte; 32])
}

fn find_event(env: &Env, name: &str) -> Option<(Vec<Val>, Val)> {
    for event in env.events().all().events().iter().rev() {
        let soroban_sdk::xdr::ContractEventBody::V0(v0) = &event.body;
        let topics = Vec::<Val>::try_from_val(
            env,
            &soroban_sdk::xdr::ScVal::Vec(Some(v0.topics.clone().into())),
        )
        .unwrap();
        let data = Val::try_from_val(env, &v0.data).unwrap();

        if let Some(first) = topics.get(0) {
            if let Ok(symbol) = Symbol::try_from_val(env, &first) {
                if symbol == Symbol::new(env, name) {
                    return Some((topics, data));
                }
            }
        }
    }
    None
}

#[test]
fn initialize_requires_admin_auth_and_runs_once() {
    let env = Env::default();
    let contract_id = env.register(PriceCap, ());
    let client = PriceCapClient::new(&env, &contract_id);
    let admin = Address::generate(&env);

    assert!(client.try_initialize(&admin, &15_000).is_err());

    env.mock_all_auths();
    client.initialize(&admin, &15_000);

    assert_eq!(env.auths()[0].0, admin);
    assert_eq!(client.get_price_cap_multiplier(), 15_000);

    let other_admin = Address::generate(&env);
    assert_eq!(
        client.try_initialize(&other_admin, &20_000),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn initialize_rejects_zero_and_accepts_multipliers_at_boundaries() {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(PriceCap, ());
    let client = PriceCapClient::new(&env, &contract_id);
    let admin = Address::generate(&env);

    assert_eq!(
        client.try_initialize(&admin, &0),
        Err(Ok(Error::InvalidMultiplier))
    );

    client.initialize(&admin, &1);
    assert_eq!(client.get_price_cap_multiplier(), 1);

    let contract_id = env.register(PriceCap, ());
    let client = PriceCapClient::new(&env, &contract_id);
    client.initialize(&admin, &u32::MAX);
    assert_eq!(client.get_price_cap_multiplier(), u32::MAX);
}

#[test]
fn set_multiplier_requires_admin_auth_updates_state_and_emits_event() {
    let env = Env::default();
    env.mock_all_auths();

    let (admin, client) = setup(&env);

    let before = client.get_price_cap_multiplier();
    let _ = env.events().all();

    client.set_price_cap_multiplier(&20_000);

    assert_eq!(env.auths().last().unwrap().0, admin);
    assert_eq!(before, 15_000);
    assert_eq!(client.get_price_cap_multiplier(), 20_000);

    let (topics, data) = find_event(&env, "PriceCapUpdated").unwrap();
    assert_eq!(topics.len(), 1);

    let (old, new) =
        <(u32, u32)>::try_from_val(&env, &data).unwrap();
    assert_eq!(old, 15_000);
    assert_eq!(new, 20_000);
}

#[test]
fn set_multiplier_rejects_unauthorized_and_zero() {
    let env = Env::default();
    let contract_id = env.register(PriceCap, ());
    let client = PriceCapClient::new(&env, &contract_id);
    let admin = Address::generate(&env);

    env.mock_all_auths();
    client.initialize(&admin, &15_000);

    env.set_auths(&[]);
    assert!(client.try_set_price_cap_multiplier(&20_000).is_err());

    env.mock_all_auths();
    assert_eq!(
        client.try_set_price_cap_multiplier(&0),
        Err(Ok(Error::InvalidMultiplier))
    );
    assert_eq!(client.get_price_cap_multiplier(), 15_000);
}

#[test]
fn set_multiplier_rejected_before_initialization() {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(PriceCap, ());
    let client = PriceCapClient::new(&env, &contract_id);

    assert_eq!(
        client.try_set_price_cap_multiplier(&15_000),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn record_settlement_requires_admin_auth_and_persists_exact_values() {
    let env = Env::default();
    env.mock_all_auths();

    let (admin, client) = setup(&env);
    let invoice = invoice(&env, 1);

    client.record_settlement(&invoice, &1_000, &1_000);

    assert_eq!(env.auths().last().unwrap().0, admin);
    assert_eq!(client.get_price_cap(&invoice), 1_150);

    client.record_settlement(&invoice, &i128::MAX, &0);
    assert_eq!(client.get_price_cap(&invoice), i128::MAX);
}

#[test]
fn record_settlement_rejects_unauthorized_zero_and_negative_amounts() {
    let env = Env::default();
    let (admin, client) = {
        let contract_id = env.register(PriceCap, ());
        let client = PriceCapClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        env.mock_all_auths();
        client.initialize(&admin, &15_000);
        (admin, client)
    };
    let invoice = invoice(&env, 2);

    env.set_auths(&[]);
    assert!(client
        .try_record_settlement(&invoice, &1_000, &1_000)
        .is_err());

    env.mock_all_auths();
    assert_eq!(
        client.try_record_settlement(&invoice, &0, &1_000),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        client.try_record_settlement(&invoice, &-1, &1_000),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        client.try_get_price_cap(&invoice),
        Err(Ok(Error::InvoiceNotRecorded))
    );
}

#[test]
fn record_settlement_rejected_before_initialization() {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(PriceCap, ());
    let client = PriceCapClient::new(&env, &contract_id);

    assert_eq!(
        client.try_record_settlement(&invoice(&env, 1), &1_000, &1_000),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn get_price_cap_computes_exactly_and_handles_zero_yield() {
    let env = Env::default();
    env.mock_all_auths();
    let (_, client) = setup(&env);

    let invoice = invoice(&env, 3);
    client.record_settlement(&invoice, &1_000, &1_000);
    assert_eq!(client.get_price_cap(&invoice), 1_150);

    let zero_yield = invoice(&env, 4);
    client.record_settlement(&zero_yield, &1_000, &0);
    assert_eq!(client.get_price_cap(&zero_yield), 1_000);

    let one_multiplier = invoice(&env, 5);
    client.set_price_cap_multiplier(&10_000);
    client.record_settlement(&one_multiplier, &1_000, &1_000);
    assert_eq!(client.get_price_cap(&one_multiplier), 1_100);
}

#[test]
fn get_price_cap_rejects_unknown_invoice_and_uninitialized_contract() {
    let env = Env::default();
    env.mock_all_auths();

    let (_, client) = setup(&env);
    assert_eq!(
        client.try_get_price_cap(&invoice(&env, 9)),
        Err(Ok(Error::InvoiceNotRecorded))
    );

    let contract_id = env.register(PriceCap, ());
    let uninitialized = PriceCapClient::new(&env, &contract_id);
    assert_eq!(
        uninitialized.try_get_price_cap(&invoice(&env, 9)),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn get_price_cap_returns_overflow_for_extreme_values() {
    let env = Env::default();
    env.mock_all_auths();

    let (_, client) = setup(&env);
    client.set_price_cap_multiplier(&u32::MAX);

    let invoice = invoice(&env, 10);
    client.record_settlement(&invoice, &i128::MAX, &u32::MAX);

    assert_eq!(
        client.try_get_price_cap(&invoice),
        Err(Ok(Error::Overflow))
    );
}

#[test]
fn validate_listing_price_accepts_exact_cap_and_rejects_above() {
    let env = Env::default();
    env.mock_all_auths();
    let (_, client) = setup(&env);
    let invoice = invoice(&env, 11);

    client.record_settlement(&invoice, &1_000, &1_000);

    client.validate_listing_price(&invoice, &1_150);
    assert_eq!(
        client.try_validate_listing_price(&invoice, &1_151),
        Err(Ok(Error::PriceCapExceeded))
    );
}

#[test]
fn validate_listing_price_rejects_invalid_amount_unknown_invoice_and_uninitialized_contract() {
    let env = Env::default();
    env.mock_all_auths();
    let (_, client) = setup(&env);

    let invoice = invoice(&env, 12);

    assert_eq!(
        client.try_validate_listing_price(&invoice, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        client.try_validate_listing_price(&invoice, &-1),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        client.try_validate_listing_price(&invoice, &1),
        Err(Ok(Error::InvoiceNotRecorded))
    );

    let contract_id = env.register(PriceCap, ());
    let uninitialized = PriceCapClient::new(&env, &contract_id);
    assert_eq!(
        uninitialized.try_validate_listing_price(&invoice, &1),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn get_multiplier_success_and_uninitialized_failure() {
    let env = Env::default();
    env.mock_all_auths();
    let (_, client) = setup(&env);

    assert_eq!(client.get_price_cap_multiplier(), 15_000);

    let contract_id = env.register(PriceCap, ());
    let uninitialized = PriceCapClient::new(&env, &contract_id);
    assert_eq!(
        uninitialized.try_get_price_cap_multiplier(),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn contract_error_discriminants_remain_stable() {
    assert_eq!(Error::AlreadyInitialized as u32, 1);
    assert_eq!(Error::NotInitialized as u32, 2);
    assert_eq!(Error::InvalidMultiplier as u32, 3);
    assert_eq!(Error::InvalidAmount as u32, 4);
    assert_eq!(Error::InvoiceNotRecorded as u32, 5);
    assert_eq!(Error::PriceCapExceeded as u32, 6);
    assert_eq!(Error::Overflow as u32, 7);
}
