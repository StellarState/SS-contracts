#![cfg(test)]

use soroban_sdk::testutils::Address as _;
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{
    DividendReinvestment, DividendReinvestmentClient, Error, ReinvestmentConfig, TargetInvoice,
};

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

// ── initialize / register_invoice ──────────────────────────────────────────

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

// ── config ─────────────────────────────────────────────────────────────────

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

// ── execute_reinvestment ───────────────────────────────────────────────────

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
    assert!(c.client.try_execute_reinvestment(&c.wallet, &10).is_err());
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
    c.client.register_invoice(&good, &c.target(500, 1_000));
    assert_eq!(c.client.execute_reinvestment(&c.wallet, &100), Some(good));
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
    c.client.register_invoice(&first, &c.target(500, 1_000));
    c.client.register_invoice(&second, &c.target(500, 1_000));
    c.client
        .set_reinvestment_config(&c.wallet, &c.config(0, 400));

    // 1_000 / 400 leaves 200 in the first invoice after two executions.
    assert_eq!(
        c.client.execute_reinvestment(&c.wallet, &400),
        Some(first.clone())
    );
    assert_eq!(
        c.client.execute_reinvestment(&c.wallet, &400),
        Some(first.clone())
    );
    // The 200 left in the first invoice is too small for 400, so the second is used.
    assert_eq!(
        c.client.execute_reinvestment(&c.wallet, &400),
        Some(second.clone())
    );
    // A smaller amount fits the leftover of the first invoice.
    assert_eq!(c.client.execute_reinvestment(&c.wallet, &200), Some(first));
    assert_eq!(c.balance(&c.wallet), 10_000 - 1_400);
    assert_eq!(c.balance(&c.client.address), 1_400);
}

#[test]
fn ttl_extended_on_config_and_reinvestment_execution() {
    let c = setup();
    // Set config and advance far into the future.
    c.client
        .set_reinvestment_config(&c.wallet, &c.config(300, 2_000));
    c.env.ledger().set_sequence(c.env.ledger().sequence() + 1_000_000);

    // Config must still be readable.
    let stored = c.client.get_reinvestment_config(&c.wallet);
    assert!(stored.is_some());

    // Register an invoice and advance again.
    let target = inv(&c.env, 1);
    c.client.register_invoice(&target, &c.target(500, 1_000));
    c.env.ledger().set_sequence(c.env.ledger().sequence() + 1_000_000);

    // Invoice must still be readable.
    let result = c.client.execute_reinvestment(&c.wallet, &400);
    assert_eq!(result, Some(target.clone()));

    // Advance again and verify config and invoice still survive.
    c.env.ledger().set_sequence(c.env.ledger().sequence() + 1_000_000);
    let stored = c.client.get_reinvestment_config(&c.wallet);
    assert!(stored.is_some());
    // The invoice capacity should have been reduced by 400.
    let result2 = c.client.execute_reinvestment(&c.wallet, &500);
    assert_eq!(result2, Some(target));
}
