
#![cfg(test)]

use super::*;

use soroban_sdk::testutils::Address as _;
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::{
    vec, Address, BytesN, Env, Symbol, TryFromVal, Val, Vec,
};

struct Fixture<'a> {
    contract_id: Address,
    client: DividendReinvestmentClient<'a>,
    wallet: Address,
    token: Address,
}

fn setup_with_env<'a>(env: &'a Env) -> Fixture<'a> {
    env.mock_all_auths();

    let admin = Address::generate(env);
    let wallet = Address::generate(env);

    let contract_id = env.register(DividendReinvestment, ());
    let client = DividendReinvestmentClient::new(env, &contract_id);
    client.initialize(&admin);

    let token_admin = Address::generate(env);
    let token_contract = env.register_stellar_asset_contract_v2(token_admin);
    let token = token_contract.address();

    let token_client = StellarAssetClient::new(env, &token);
    token_client.mint(&wallet, &100_000);

    Fixture {
        contract_id,
        client,
        wallet,
        token,
    }
}

fn get_invoices(env: &Env, contract_id: &Address) -> Vec<BytesN<32>> {
    env.as_contract(contract_id, || {
        env.storage()
            .instance()
            .get(&DataKey::Invoices)
            .unwrap_or_else(|| Vec::new(env))
    })
}

fn get_invoice(
    env: &Env,
    contract_id: &Address,
    invoice_id: &BytesN<32>,
) -> Option<TargetInvoice> {
    env.as_contract(contract_id, || {
        env.storage()
            .persistent()
            .get(&DataKey::Invoice(invoice_id.clone()))
    })
}

// ============================================================================
// Existing test-suite helpers
// ============================================================================

struct Ctx<'a> {
    env: Env,
    admin: Address,
    wallet: Address,
    token: Address,
    client: DividendReinvestmentClient<'a>,
}

fn inv(env: &Env, seed: u8) -> BytesN<32> {
    BytesN::from_array(env, &[seed; 32])
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();

    let id = env.register(DividendReinvestment, ());
    let client = DividendReinvestmentClient::new(&env, &id);

    let admin = Address::generate(&env);
    client.initialize(&admin);

    let wallet = Address::generate(&env);

    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();

    StellarAssetClient::new(&env, &token).mint(&wallet, &10_000);

    Ctx {
        env,
        admin,
        wallet,
        token,
        client,
    }
}

impl Ctx<'_> {
    fn config(&self, min_yield_bps: u32, max_amount: i128) -> ReinvestmentConfig {
        ReinvestmentConfig {
            token: self.token.clone(),
            min_yield_bps,
            max_amount,
            enabled: true,
        }
    }

    fn target(&self, yield_bps: u32, capacity: i128) -> TargetInvoice {
        TargetInvoice {
            token: self.token.clone(),
            yield_bps,
            capacity,
        }
    }

    fn balance(&self, who: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(who)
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

// ============================================================================
// ISSUE 721: Invoice idempotency tests
// ============================================================================

#[test]
fn test_identical_retry_preserves_single_index_entry() {
    let env = Env::default();
    let f = setup_with_env(&env);

    let inv_id = BytesN::from_array(&env, &[1u8; 32]);

    let target = TargetInvoice {
        token: f.token.clone(),
        yield_bps: 500,
        capacity: 10_000,
    };

    // First registration
    f.client.register_invoice(&inv_id, &target);

    assert_eq!(get_invoices(&env, &f.contract_id).len(), 1);

    assert_eq!(
        get_invoice(&env, &f.contract_id, &inv_id),
        Some(target.clone())
    );

    // Identical retry
    let res = f.client.try_register_invoice(&inv_id, &target);

    assert_eq!(res, Ok(Ok(())));

    // Still exactly one searchable index entry
    let invoices = get_invoices(&env, &f.contract_id);

    assert_eq!(invoices.len(), 1);
    assert_eq!(invoices.get(0), Some(inv_id.clone()));

    assert_eq!(get_invoice(&env, &f.contract_id, &inv_id), Some(target));
}

#[test]
fn test_replaying_registration_after_partial_reinvestment_preserves_capacity() {
    let env = Env::default();
    let f = setup_with_env(&env);

    f.client.set_reinvestment_config(
        &f.wallet,
        &ReinvestmentConfig {
            token: f.token.clone(),
            min_yield_bps: 500,
            max_amount: 10_000,
            enabled: true,
        },
    );

    let inv_id = BytesN::from_array(&env, &[1u8; 32]);

    let initial_target = TargetInvoice {
        token: f.token.clone(),
        yield_bps: 500,
        capacity: 10_000,
    };

    f.client.register_invoice(&inv_id, &initial_target);

    // Consume partial capacity
    let matched = f.client.execute_reinvestment(&f.wallet, &4_000);

    assert_eq!(matched, Some(inv_id.clone()));

    let current = get_invoice(&env, &f.contract_id, &inv_id).unwrap();

    assert_eq!(current.capacity, 6_000);

    // Replay initial registration
    let retry_res = f.client.try_register_invoice(&inv_id, &initial_target);

    assert_eq!(retry_res, Ok(Ok(())));

    // Capacity must remain 6,000, NOT restored to 10,000
    let after_replay = get_invoice(&env, &f.contract_id, &inv_id).unwrap();

    assert_eq!(after_replay.capacity, 6_000);
    assert_eq!(get_invoices(&env, &f.contract_id).len(), 1);
}

#[test]
fn test_replaying_registration_after_exhausted_target_preserves_zero_capacity() {
    let env = Env::default();
    let f = setup_with_env(&env);

    f.client.set_reinvestment_config(
        &f.wallet,
        &ReinvestmentConfig {
            token: f.token.clone(),
            min_yield_bps: 500,
            max_amount: 10_000,
            enabled: true,
        },
    );

    let inv_id = BytesN::from_array(&env, &[1u8; 32]);

    let initial_target = TargetInvoice {
        token: f.token.clone(),
        yield_bps: 500,
        capacity: 10_000,
    };

    f.client.register_invoice(&inv_id, &initial_target);

    // Consume entire capacity
    let matched = f.client.execute_reinvestment(&f.wallet, &10_000);

    assert_eq!(matched, Some(inv_id.clone()));

    let current = get_invoice(&env, &f.contract_id, &inv_id).unwrap();

    assert_eq!(current.capacity, 0);

    // Replay registration on exhausted target
    let retry_res = f.client.try_register_invoice(&inv_id, &initial_target);

    assert_eq!(retry_res, Ok(Ok(())));

    // Capacity must remain 0
    let after_replay = get_invoice(&env, &f.contract_id, &inv_id).unwrap();

    assert_eq!(after_replay.capacity, 0);

    // Subsequent reinvestment cannot match exhausted invoice
    let no_match = f.client.execute_reinvestment(&f.wallet, &1_000);

    assert_eq!(no_match, None);
}

#[test]
fn test_conflicting_duplicate_registrations_produce_typed_error() {
    let env = Env::default();
    let f = setup_with_env(&env);

    let inv_id = BytesN::from_array(&env, &[1u8; 32]);

    let target = TargetInvoice {
        token: f.token.clone(),
        yield_bps: 500,
        capacity: 10_000,
    };

    f.client.register_invoice(&inv_id, &target);

    // Conflicting token
    let other_token = Address::generate(&env);

    let conflict_token = TargetInvoice {
        token: other_token,
        yield_bps: 500,
        capacity: 10_000,
    };

    let res_token = f.client.try_register_invoice(&inv_id, &conflict_token);

    assert_eq!(res_token, Err(Ok(Error::InvoiceConflict)));

    // Conflicting yield
    let conflict_yield = TargetInvoice {
        token: f.token.clone(),
        yield_bps: 600,
        capacity: 10_000,
    };

    let res_yield = f.client.try_register_invoice(&inv_id, &conflict_yield);

    assert_eq!(res_yield, Err(Ok(Error::InvoiceConflict)));

    // Conflicting capacity
    let conflict_capacity = TargetInvoice {
        token: f.token.clone(),
        yield_bps: 500,
        capacity: 15_000,
    };

    let res_cap = f.client.try_register_invoice(&inv_id, &conflict_capacity);

    assert_eq!(res_cap, Err(Ok(Error::InvoiceConflict)));

    // Ensure original record and index are completely untouched
    assert_eq!(get_invoice(&env, &f.contract_id, &inv_id), Some(target));

    assert_eq!(get_invoices(&env, &f.contract_id).len(), 1);
}

#[test]
fn test_retries_preserve_matching_order_for_unrelated_invoices() {
    let env = Env::default();
    let f = setup_with_env(&env);

    f.client.set_reinvestment_config(
        &f.wallet,
        &ReinvestmentConfig {
            token: f.token.clone(),
            min_yield_bps: 500,
            max_amount: 10_000,
            enabled: true,
        },
    );

    let inv_a = BytesN::from_array(&env, &[1u8; 32]);

    let target_a = TargetInvoice {
        token: f.token.clone(),
        yield_bps: 500,
        capacity: 10_000,
    };

    let inv_b = BytesN::from_array(&env, &[2u8; 32]);

    let target_b = TargetInvoice {
        token: f.token.clone(),
        yield_bps: 500,
        capacity: 10_000,
    };

    f.client.register_invoice(&inv_a, &target_a);
    f.client.register_invoice(&inv_b, &target_b);

    assert_eq!(
        get_invoices(&env, &f.contract_id),
        vec![&env, inv_a.clone(), inv_b.clone()]
    );

    // Retry invoice A
    let retry_res = f.client.try_register_invoice(&inv_a, &target_a);

    assert_eq!(retry_res, Ok(Ok(())));

    // Order must remain [inv_a, inv_b]
    assert_eq!(
        get_invoices(&env, &f.contract_id),
        vec![&env, inv_a.clone(), inv_b.clone()]
    );

    // Reinvestment matches invoice A first
    let matched = f.client.execute_reinvestment(&f.wallet, &3_000);

    assert_eq!(matched, Some(inv_a));
}

#[test]
fn test_failed_registration_changes_neither_target_records_nor_index() {
    let env = Env::default();

    env.mock_all_auths();

    // Not initialized
    let contract_id = env.register(DividendReinvestment, ());
    let client = DividendReinvestmentClient::new(&env, &contract_id);

    let inv_id = BytesN::from_array(&env, &[1u8; 32]);
    let token = Address::generate(&env);

    let target = TargetInvoice {
        token: token.clone(),
        yield_bps: 500,
        capacity: 10_000,
    };

    let res = client.try_register_invoice(&inv_id, &target);

    assert_eq!(res, Err(Ok(Error::NotInitialized)));
    assert_eq!(get_invoices(&env, &contract_id).len(), 0);
    assert_eq!(get_invoice(&env, &contract_id, &inv_id), None);

    // Initialize and test invalid amount
    let admin = Address::generate(&env);

    client.initialize(&admin);

    let invalid_target = TargetInvoice {
        token,
        yield_bps: 500,
        capacity: 0,
    };

    let res_inv = client.try_register_invoice(&inv_id, &invalid_target);

    assert_eq!(res_inv, Err(Ok(Error::InvalidAmount)));
    assert_eq!(get_invoices(&env, &contract_id).len(), 0);
    assert_eq!(get_invoice(&env, &contract_id, &inv_id), None);
}

// ============================================================================
// Existing tests from dev
// ============================================================================

// initialize / register_invoice

#[test]
fn initialize_requires_admin_auth_and_runs_once() {
    let env = Env::default();

    let id = env.register(DividendReinvestment, ());
    let client = DividendReinvestmentClient::new(&env, &id);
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
fn register_invoice_before_initialize_fails() {
    let env = Env::default();

    env.mock_all_auths();

    let id = env.register(DividendReinvestment, ());
    let client = DividendReinvestmentClient::new(&env, &id);

    let target = TargetInvoice {
        token: Address::generate(&env),
        yield_bps: 100,
        capacity: 10,
    };

    assert_eq!(
        client.try_register_invoice(&inv(&env, 1), &target),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn register_invoice_needs_admin_and_positive_capacity() {
    let c = setup();

    c.client
        .register_invoice(&inv(&c.env, 1), &c.target(500, 1_000));

    assert_eq!(c.env.auths()[0].0, c.admin);

    assert_eq!(
        c.client
            .try_register_invoice(&inv(&c.env, 2), &c.target(500, 0)),
        Err(Ok(Error::InvalidAmount))
    );

    assert_eq!(
        c.client
            .try_register_invoice(&inv(&c.env, 2), &c.target(500, -1)),
        Err(Ok(Error::InvalidAmount))
    );

    c.env.mock_auths(&[]);

    assert!(c
        .client
        .try_register_invoice(&inv(&c.env, 3), &c.target(500, 10))
        .is_err());
}

// config

#[test]
fn config_round_trip_needs_the_wallet_signature() {
    let c = setup();

    assert!(c.client.get_reinvestment_config(&c.wallet).is_none());

    c.client
        .set_reinvestment_config(&c.wallet, &c.config(300, 2_000));

    assert_eq!(c.env.auths()[0].0, c.wallet);

    let stored = c.client.get_reinvestment_config(&c.wallet).unwrap();

    assert_eq!(stored.token, c.token);
    assert_eq!(stored.min_yield_bps, 300);
    assert_eq!(stored.max_amount, 2_000);
    assert!(stored.enabled);

    c.env.mock_auths(&[]);

    assert!(c
        .client
        .try_set_reinvestment_config(&c.wallet, &c.config(1, 1))
        .is_err());
}

#[test]
fn config_rejects_non_positive_max_amount() {
    let c = setup();

    assert_eq!(
        c.client
            .try_set_reinvestment_config(&c.wallet, &c.config(0, 0)),
        Err(Ok(Error::InvalidAmount))
    );

    assert_eq!(
        c.client
            .try_set_reinvestment_config(&c.wallet, &c.config(0, -5)),
        Err(Ok(Error::InvalidAmount))
    );

    assert!(c.client.get_reinvestment_config(&c.wallet).is_none());
}

#[test]
fn disable_turns_the_config_off_and_ignores_unknown_wallets() {
    let c = setup();

    c.client
        .set_reinvestment_config(&c.wallet, &c.config(0, 2_000));

    c.client.disable_reinvestment(&c.wallet);

    assert_eq!(c.env.auths()[0].0, c.wallet);

    let stored = c.client.get_reinvestment_config(&c.wallet).unwrap();

    assert!(!stored.enabled);
    assert_eq!(stored.max_amount, 2_000);

    let nobody = Address::generate(&c.env);

    c.client.disable_reinvestment(&nobody);

    assert!(c.client.get_reinvestment_config(&nobody).is_none());

    c.env.mock_auths(&[]);

    assert!(c.client.try_disable_reinvestment(&c.wallet).is_err());
}

// execute_reinvestment

#[test]
fn execute_moves_funds_reduces_capacity_and_emits_event() {
    let c = setup();

    let target = inv(&c.env, 1);

    c.client.register_invoice(&target, &c.target(500, 1_000));

    c.client
        .set_reinvestment_config(&c.wallet, &c.config(300, 2_000));

    let result = c.client.execute_reinvestment(&c.wallet, &400);

    assert_eq!(result, Some(target.clone()));
    assert_eq!(c.env.auths()[0].0, c.wallet);
    assert_eq!(c.balance(&c.wallet), 9_600);
    assert_eq!(c.balance(&c.client.address), 400);

    let (topics, data) = find_event(&c.env, "ReinvestmentExecuted").expect("event");

    assert_eq!(
        Address::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        c.wallet
    );

    assert_eq!(
        BytesN::<32>::try_from_val(&c.env, &topics.get(2).unwrap()).unwrap(),
        target
    );

    assert_eq!(i128::try_from_val(&c.env, &data).unwrap(), 400);
}

#[test]
fn execute_rejects_non_positive_amounts_and_needs_the_wallet() {
    let c = setup();

    assert_eq!(
        c.client.try_execute_reinvestment(&c.wallet, &0),
        Err(Ok(Error::InvalidAmount))
    );

    assert_eq!(
        c.client.try_execute_reinvestment(&c.wallet, &-1),
        Err(Ok(Error::InvalidAmount))
    );

    c.env.mock_auths(&[]);

    assert!(c
        .client
        .try_execute_reinvestment(&c.wallet, &10)
        .is_err());
}

#[test]
fn execute_does_nothing_without_an_enabled_config_or_within_the_cap() {
    let c = setup();

    c.client
        .register_invoice(&inv(&c.env, 1), &c.target(500, 1_000));

    // No config yet.
    assert_eq!(c.client.execute_reinvestment(&c.wallet, &100), None);

    c.client
        .set_reinvestment_config(&c.wallet, &c.config(0, 500));

    // Above the wallet's max amount.
    assert_eq!(c.client.execute_reinvestment(&c.wallet, &501), None);

    // Exactly the max amount is allowed.
    assert!(c.client.execute_reinvestment(&c.wallet, &500).is_some());

    // After disabling, execution is a no-op.
    c.client.disable_reinvestment(&c.wallet);

    assert_eq!(c.client.execute_reinvestment(&c.wallet, &100), None);
    assert_eq!(c.balance(&c.wallet), 9_500);
}

#[test]
fn execute_skips_invoices_that_do_not_match() {
    let c = setup();

    let other_token = env_token(&c);

    // Wrong token, too low a yield, too little capacity: none match.
    c.client.register_invoice(
        &inv(&c.env, 1),
        &TargetInvoice {
            token: other_token,
            yield_bps: 900,
            capacity: 1_000,
        },
    );

    c.client
        .register_invoice(&inv(&c.env, 2), &c.target(100, 1_000));

    c.client
        .register_invoice(&inv(&c.env, 3), &c.target(900, 50));

    c.client
        .set_reinvestment_config(&c.wallet, &c.config(500, 2_000));

    assert_eq!(c.client.execute_reinvestment(&c.wallet, &100), None);
    assert_eq!(c.balance(&c.wallet), 10_000);

    // A matching invoice registered later is chosen.
    let good = inv(&c.env, 4);

    c.client
        .register_invoice(&good, &c.target(500, 1_000));

    assert_eq!(
        c.client.execute_reinvestment(&c.wallet, &100),
        Some(good)
    );
}

fn env_token(c: &Ctx<'_>) -> Address {
    c.env
        .register_stellar_asset_contract_v2(Address::generate(&c.env))
        .address()
}

#[test]
fn execute_leaves_the_remainder_in_capacity_and_picks_the_first_match() {
    let c = setup();

    let first = inv(&c.env, 1);
    let second = inv(&c.env, 2);

    c.client
        .register_invoice(&first, &c.target(500, 1_000));

    c.client
        .register_invoice(&second, &c.target(500, 1_000));

    c.client
        .set_reinvestment_config(&c.wallet, &c.config(0, 400));

    assert_eq!(
        c.client.execute_reinvestment(&c.wallet, &400),
        Some(first.clone())
    );

    assert_eq!(
        c.client.execute_reinvestment(&c.wallet, &400),
        Some(first.clone())
    );

    assert_eq!(
        c.client.execute_reinvestment(&c.wallet, &400),
        Some(second.clone())
    );

    assert_eq!(
        c.client.execute_reinvestment(&c.wallet, &200),
        Some(first)
    );

    assert_eq!(c.balance(&c.wallet), 10_000 - 1_400);
    assert_eq!(c.balance(&c.client.address), 1_400);
}

#[test]
fn ttl_extended_on_config_and_reinvestment_execution() {
    let c = setup();

    c.client
        .set_reinvestment_config(&c.wallet, &c.config(300, 2_000));

    c.env
        .ledger()
        .set_sequence(c.env.ledger().sequence() + 1_000_000);

    // Config must still be readable.
    let stored = c.client.get_reinvestment_config(&c.wallet);

    assert!(stored.is_some());

    // Register an invoice and advance again.
    let target = inv(&c.env, 1);

    c.client
        .register_invoice(&target, &c.target(500, 1_000));

    c.env
        .ledger()
        .set_sequence(c.env.ledger().sequence() + 1_000_000);

    // Invoice must still be readable.
    let result = c.client.execute_reinvestment(&c.wallet, &400);

    assert_eq!(result, Some(target.clone()));

    // Advance again and verify config and invoice still survive.
    c.env
        .ledger()
        .set_sequence(c.env.ledger().sequence() + 1_000_000);

    let stored = c.client.get_reinvestment_config(&c.wallet);

    assert!(stored.is_some());

    let result2 = c.client.execute_reinvestment(&c.wallet, &500);

    assert_eq!(result2, Some(target));
}
