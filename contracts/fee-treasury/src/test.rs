#![allow(deprecated, unused_variables, dead_code, unused_mut, clippy::all)]

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events as _},
    token::{StellarAssetClient, TokenClient},
    Address, Env, Symbol, TryFromVal, Val, Vec,
};

struct TreasuryContext<'a> {
    env: Env,
    admin: Address,
    source: Address,
    recipient_a: Address,
    recipient_b: Address,
    token: Address,
    client: FeeTreasuryClient<'a>,
}

fn setup() -> TreasuryContext<'static> {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(FeeTreasury, ());
    let client = FeeTreasuryClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let source = Address::generate(&env);
    let recipient_a = Address::generate(&env);
    let recipient_b = Address::generate(&env);

    let token_admin = Address::generate(&env);
    let token = env
        .register_stellar_asset_contract_v2(token_admin)
        .address();

    client.initialize(&admin, &token);

    StellarAssetClient::new(&env, &token).mint(&source, &10_000);

    TreasuryContext {
        env,
        admin,
        source,
        recipient_a,
        recipient_b,
        token,
        client,
    }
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

fn balance(ctx: &TreasuryContext<'_>, address: &Address) -> i128 {
    TokenClient::new(&ctx.env, &ctx.token).balance(address)
}

#[test]
fn initialize_requires_admin_auth_sets_zero_state_and_runs_once() {
    let env = Env::default();
    let contract_id = env.register(FeeTreasury, ());
    let client = FeeTreasuryClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();

    assert!(client.try_initialize(&admin, &token).is_err());

    env.mock_all_auths();
    client.initialize(&admin, &token);

    assert_eq!(env.auths()[0].0, admin);
    assert_eq!(client.get_balance(), 0);

    let other_admin = Address::generate(&env);
    assert_eq!(
        client.try_initialize(&other_admin, &token),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn collect_fee_requires_source_auth_updates_exact_balance_and_emits_event() {
    let ctx = setup();
    let env = &ctx.env;

    StellarAssetClient::new(env, &ctx.token).mint(&ctx.source, &10_000);
    let _ = env.events().all();

    ctx.client.collect_fee(&ctx.source, &1_000);

    assert_eq!(ctx.env.auths().last().unwrap().0, ctx.admin);
    assert_eq!(ctx.client.get_balance(), 1_000);
    assert_eq!(balance(&ctx, &ctx.source), 19_000);
    assert_eq!(balance(&ctx, &env.current_contract_address()), 1_000);

    let (topics, data) =
        find_event(env, "FeeCollected").unwrap();
    assert_eq!(topics.len(), 2);

    let source_topic =
        Address::try_from_val(env, &topics.get(1).unwrap()).unwrap();
    assert_eq!(source_topic, ctx.source);

    let amount = i128::try_from_val(env, &data).unwrap();
    assert_eq!(amount, 1_000);
}

#[test]
fn collect_fee_rejects_unauthorized_source_and_invalid_amounts() {
    let ctx = setup();
    let env = &ctx.env;

    env.set_auths(&[]);
    assert!(ctx
        .client
        .try_collect_fee(&ctx.source, &1_000)
        .is_err());

    env.mock_all_auths();
    assert_eq!(
        ctx.client.try_collect_fee(&ctx.source, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        ctx.client.try_collect_fee(&ctx.source, &-1),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        ctx.client.try_collect_fee(&ctx.source, &i128::MIN),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(ctx.client.get_balance(), 0);
}

#[test]
fn collect_fee_rejected_before_initialization() {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(FeeTreasury, ());
    let client = FeeTreasuryClient::new(&env, &contract_id);
    let source = Address::generate(&env);

    assert_eq!(
        client.try_collect_fee(&source, &1),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn collect_fee_rejects_balance_overflow_after_reaching_i128_max() {
    let ctx = setup();
    let env = &ctx.env;

    StellarAssetClient::new(env, &ctx.token).mint(&ctx.source, &i128::MAX);
    ctx.client.collect_fee(&ctx.source, &i128::MAX);

    assert_eq!(ctx.client.get_balance(), i128::MAX);

    assert_eq!(
        ctx.client.try_collect_fee(&ctx.source, &1),
        Err(Ok(Error::Overflow))
    );
    assert_eq!(ctx.client.get_balance(), i128::MAX);
}

#[test]
fn get_balance_success_zero_and_uninitialized_failure() {
    let ctx = setup();
    assert_eq!(ctx.client.get_balance(), 0);

    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(FeeTreasury, ());
    let client = FeeTreasuryClient::new(&env, &contract_id);

    assert_eq!(
        client.try_get_balance(),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn distribute_requires_admin_auth_updates_exact_balances_and_emits_event() {
    let ctx = setup();
    let env = &ctx.env;

    ctx.client.collect_fee(&ctx.source, &1_000);

    let recipients = soroban_sdk::vec![env, ctx.recipient_a.clone(), ctx.recipient_b.clone()];
    let amounts = soroban_sdk::vec![env, 400i128, 300i128];

    let epoch = ctx.client.distribute(&recipients, &amounts);

    assert_eq!(epoch, 1);
    assert_eq!(ctx.env.auths().last().unwrap().0, ctx.admin);
    assert_eq!(ctx.client.get_balance(), 300);
    assert_eq!(balance(&ctx, &ctx.recipient_a), 400);
    assert_eq!(balance(&ctx, &ctx.recipient_b), 300);

    let record = ctx.client.get_distribution(&1);
    assert_eq!(record.epoch, 1);
    assert_eq!(record.recipients, recipients);
    assert_eq!(record.amounts, amounts);
    assert_eq!(record.total, 700);

    let (topics, data) =
        find_event(env, "FeeDistributed").unwrap();
    assert_eq!(topics.len(), 2);

    let event_epoch = u64::try_from_val(env, &topics.get(1).unwrap()).unwrap();
    assert_eq!(event_epoch, 1);

    let (event_recipients, event_amounts, event_total) =
        <(Vec<Address>, Vec<i128>, i128)>::try_from_val(env, &data).unwrap();
    assert_eq!(event_recipients, recipients);
    assert_eq!(event_amounts, amounts);
    assert_eq!(event_total, 700);
}

#[test]
fn distribute_rejects_unauthorized_admin() {
    let ctx = setup();
    let env = &ctx.env;

    ctx.client.collect_fee(&ctx.source, &1_000);

    env.set_auths(&[]);
    let recipients = soroban_sdk::vec![env, ctx.recipient_a.clone()];
    let amounts = soroban_sdk::vec![env, 100i128];

    assert!(ctx
        .client
        .try_distribute(&recipients, &amounts)
        .is_err());
}

#[test]
fn distribute_rejected_before_initialization() {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(FeeTreasury, ());
    let client = FeeTreasuryClient::new(&env, &contract_id);
    let recipient = Address::generate(&env);

    assert_eq!(
        client.try_distribute(
            &soroban_sdk::vec![&env, recipient],
            &soroban_sdk::vec![&env, 1i128],
        ),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn distribute_rejects_empty_mismatched_too_many_and_invalid_amounts() {
    let ctx = setup();
    let env = &ctx.env;
    ctx.client.collect_fee(&ctx.source, &1_000);

    assert_eq!(
        ctx.client.try_distribute(
            &soroban_sdk::vec![env],
            &soroban_sdk::vec![env],
        ),
        Err(Ok(Error::InvalidRecipients))
    );

    assert_eq!(
        ctx.client.try_distribute(
            &soroban_sdk::vec![env, ctx.recipient_a.clone()],
            &soroban_sdk::vec![env, 100i128, 200i128],
        ),
        Err(Ok(Error::InvalidRecipients))
    );

    let mut recipients = Vec::new(env);
    let mut amounts = Vec::new(env);
    for _ in 0..33 {
        recipients.push_back(Address::generate(env));
        amounts.push_back(1i128);
    }
    assert_eq!(
        ctx.client.try_distribute(&recipients, &amounts),
        Err(Ok(Error::InvalidRecipients))
    );

    assert_eq!(
        ctx.client.try_distribute(
            &soroban_sdk::vec![env, ctx.recipient_a.clone()],
            &soroban_sdk::vec![env, 0i128],
        ),
        Err(Ok(Error::InvalidAmount))
    );

    assert_eq!(
        ctx.client.try_distribute(
            &soroban_sdk::vec![env, ctx.recipient_a.clone()],
            &soroban_sdk::vec![env, -1i128],
        ),
        Err(Ok(Error::InvalidAmount))
    );
}

#[test]
fn distribute_accepts_maximum_recipient_count_and_exact_zero_remaining() {
    let ctx = setup();
    let env = &ctx.env;

    ctx.client.collect_fee(&ctx.source, &32);

    let mut recipients = Vec::new(env);
    let mut amounts = Vec::new(env);
    for _ in 0..32 {
        recipients.push_back(Address::generate(env));
        amounts.push_back(1i128);
    }

    assert_eq!(ctx.client.distribute(&recipients, &amounts), 1);
    assert_eq!(ctx.client.get_balance(), 0);
}

#[test]
fn distribute_rejects_insufficient_balance_and_preserves_state() {
    let ctx = setup();
    let env = &ctx.env;
    ctx.client.collect_fee(&ctx.source, &100);

    let recipients = soroban_sdk::vec![env, ctx.recipient_a.clone()];
    let amounts = soroban_sdk::vec![env, 101i128];

    assert_eq!(
        ctx.client.try_distribute(&recipients, &amounts),
        Err(Ok(Error::InsufficientBalance))
    );
    assert_eq!(ctx.client.get_balance(), 100);
    assert_eq!(
        ctx.client.try_get_distribution(&1),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn distribute_rejects_total_overflow_and_preserves_state() {
    let ctx = setup();
    let env = &ctx.env;
    ctx.client.collect_fee(&ctx.source, &100);

    let recipients = soroban_sdk::vec![
        env,
        ctx.recipient_a.clone(),
        ctx.recipient_b.clone()
    ];
    let amounts = soroban_sdk::vec![env, i128::MAX, i128::MAX];

    assert_eq!(
        ctx.client.try_distribute(&recipients, &amounts),
        Err(Ok(Error::Overflow))
    );
    assert_eq!(ctx.client.get_balance(), 100);
}

#[test]
fn distribute_rejects_epoch_overflow_and_preserves_state() {
    let ctx = setup();
    let env = &ctx.env;
    ctx.client.collect_fee(&ctx.source, &100);

    env.storage()
        .instance()
        .set(&DataKey::Epoch, &u64::MAX);

    let recipients = soroban_sdk::vec![env, ctx.recipient_a.clone()];
    let amounts = soroban_sdk::vec![env, 100i128];

    assert_eq!(
        ctx.client.try_distribute(&recipients, &amounts),
        Err(Ok(Error::Overflow))
    );
    assert_eq!(ctx.client.get_balance(), 100);
}

#[test]
fn get_distribution_success_and_uninitialized_and_unknown_epoch_failures() {
    let ctx = setup();
    let env = &ctx.env;

    ctx.client.collect_fee(&ctx.source, &500);
    let recipients = soroban_sdk::vec![env, ctx.recipient_a.clone()];
    let amounts = soroban_sdk::vec![env, 200i128];

    assert_eq!(ctx.client.distribute(&recipients, &amounts), 1);

    let record = ctx.client.get_distribution(&1);
    assert_eq!(record.epoch, 1);
    assert_eq!(record.recipients, recipients);
    assert_eq!(record.amounts, amounts);
    assert_eq!(record.total, 200);

    assert_eq!(
        ctx.client.try_get_distribution(&2),
        Err(Ok(Error::NotInitialized))
    );

    let new_env = Env::default();
    new_env.mock_all_auths();
    let contract_id = new_env.register(FeeTreasury, ());
    let uninitialized = FeeTreasuryClient::new(&new_env, &contract_id);

    assert_eq!(
        uninitialized.try_get_distribution(&1),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn contract_error_discriminants_remain_stable() {
    assert_eq!(Error::AlreadyInitialized as u32, 1);
    assert_eq!(Error::NotInitialized as u32, 2);
    assert_eq!(Error::Unauthorized as u32, 3);
    assert_eq!(Error::InvalidAmount as u32, 4);
    assert_eq!(Error::InvalidRecipients as u32, 5);
    assert_eq!(Error::InsufficientBalance as u32, 6);
    assert_eq!(Error::Overflow as u32, 7);
}
