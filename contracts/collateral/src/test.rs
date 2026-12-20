#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{Collateral, CollateralClient, CollateralState, Error};

struct Ctx<'a> {
    env: Env,
    admin: Address,
    issuer: Address,
    pool: Address,
    token: Address,
    client: CollateralClient<'a>,
}

fn inv(env: &Env, seed: u8) -> BytesN<32> {
    BytesN::from_array(env, &[seed; 32])
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(500);
    let admin = Address::generate(&env);
    let issuer = Address::generate(&env);
    let pool = Address::generate(&env);
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    StellarAssetClient::new(&env, &token).mint(&issuer, &1_000);
    let id = env.register(Collateral, ());
    let client = CollateralClient::new(&env, &id);
    client.initialize(&admin, &token, &pool);
    Ctx {
        env,
        admin,
        issuer,
        pool,
        token,
        client,
    }
}

impl Ctx<'_> {
    fn balance(&self, who: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(who)
    }

    fn contract(&self) -> Address {
        self.client.address.clone()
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

// ── initialize ─────────────────────────────────────────────────────────────

#[test]
fn initialize_requires_admin_auth_and_only_runs_once() {
    let env = Env::default();
    let id = env.register(Collateral, ());
    let client = CollateralClient::new(&env, &id);
    let admin = Address::generate(&env);
    let token = Address::generate(&env);
    let pool = Address::generate(&env);
    assert!(client.try_initialize(&admin, &token, &pool).is_err());

    env.mock_all_auths();
    client.initialize(&admin, &token, &pool);
    assert_eq!(env.auths()[0].0, admin);
    assert_eq!(
        client.try_initialize(&admin, &token, &pool),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn admin_calls_before_initialize_fail() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(Collateral, ());
    let client = CollateralClient::new(&env, &id);
    let i = inv(&env, 1);
    assert_eq!(
        client.try_release_collateral(&i),
        Err(Ok(Error::NotInitialized))
    );
    assert_eq!(
        client.try_forfeit_collateral(&i),
        Err(Ok(Error::NotInitialized))
    );
}

// ── deposit_collateral ─────────────────────────────────────────────────────

#[test]
fn deposit_locks_funds_stores_record_and_emits_event() {
    let c = setup();
    let i = inv(&c.env, 1);
    c.client.deposit_collateral(&c.issuer, &i, &400);
    assert_eq!(c.env.auths()[0].0, c.issuer);

    assert_eq!(c.balance(&c.issuer), 600);
    assert_eq!(c.balance(&c.contract()), 400);
    let status = c.client.get_collateral_status(&i);
    assert_eq!(status.issuer, c.issuer);
    assert_eq!(status.amount, 400);
    assert_eq!(status.state, CollateralState::Locked);

    let (topics, data) = find_event(&c.env, "CollateralDeposited").expect("deposit event");
    assert_eq!(
        BytesN::<32>::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        i
    );
    assert_eq!(
        <(Address, i128, u64)>::try_from_val(&c.env, &data).unwrap(),
        (c.issuer.clone(), 400, 500)
    );
}

#[test]
fn deposit_requires_the_issuer_signature() {
    let c = setup();
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_deposit_collateral(&c.issuer, &inv(&c.env, 1), &100)
        .is_err());
    assert_eq!(c.balance(&c.issuer), 1_000);
}

#[test]
fn deposit_rejects_zero_negative_duplicate_and_short_balance() {
    let c = setup();
    let i = inv(&c.env, 1);
    assert_eq!(
        c.client.try_deposit_collateral(&c.issuer, &i, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        c.client.try_deposit_collateral(&c.issuer, &i, &-5),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        c.client.try_deposit_collateral(&c.issuer, &i, &1_001),
        Err(Ok(Error::InsufficientBalance))
    );
    c.client.deposit_collateral(&c.issuer, &i, &100);
    assert_eq!(
        c.client.try_deposit_collateral(&c.issuer, &i, &100),
        Err(Ok(Error::AlreadyLocked))
    );
    assert_eq!(c.balance(&c.contract()), 100);
}

// ── release_collateral ─────────────────────────────────────────────────────

#[test]
fn release_returns_funds_to_the_issuer_and_emits_event() {
    let c = setup();
    let i = inv(&c.env, 1);
    c.client.deposit_collateral(&c.issuer, &i, &400);
    c.client.release_collateral(&i);
    assert_eq!(c.env.auths()[0].0, c.admin);

    assert_eq!(c.balance(&c.issuer), 1_000);
    assert_eq!(c.balance(&c.contract()), 0);
    assert_eq!(
        c.client.get_collateral_status(&i).state,
        CollateralState::Released
    );
    let (_t, data) = find_event(&c.env, "CollateralReleased").expect("release event");
    assert_eq!(
        <(Address, i128, u64)>::try_from_val(&c.env, &data).unwrap(),
        (c.issuer.clone(), 400, 500)
    );
}

#[test]
fn release_requires_the_admin_signature() {
    let c = setup();
    let i = inv(&c.env, 1);
    c.client.deposit_collateral(&c.issuer, &i, &400);
    c.env.mock_auths(&[]);
    assert!(c.client.try_release_collateral(&i).is_err());
    assert_eq!(
        c.client.get_collateral_status(&i).state,
        CollateralState::Locked
    );
    assert_eq!(c.balance(&c.contract()), 400);
}

// ── forfeit_collateral ─────────────────────────────────────────────────────

#[test]
fn forfeit_pays_the_compensation_pool_and_emits_event() {
    let c = setup();
    let i = inv(&c.env, 1);
    c.client.deposit_collateral(&c.issuer, &i, &400);
    c.client.forfeit_collateral(&i);
    assert_eq!(c.env.auths()[0].0, c.admin);

    assert_eq!(c.balance(&c.pool), 400);
    assert_eq!(c.balance(&c.contract()), 0);
    assert_eq!(c.balance(&c.issuer), 600);
    assert_eq!(
        c.client.get_collateral_status(&i).state,
        CollateralState::Forfeited
    );
    let (_t, data) = find_event(&c.env, "CollateralForfeited").expect("forfeit event");
    assert_eq!(
        <(Address, i128, u64)>::try_from_val(&c.env, &data).unwrap(),
        (c.issuer.clone(), 400, 500)
    );
}

#[test]
fn forfeit_requires_the_admin_signature() {
    let c = setup();
    let i = inv(&c.env, 1);
    c.client.deposit_collateral(&c.issuer, &i, &400);
    c.env.mock_auths(&[]);
    assert!(c.client.try_forfeit_collateral(&i).is_err());
    assert_eq!(c.balance(&c.pool), 0);
}

// ── ordering and lookups ───────────────────────────────────────────────────

#[test]
fn release_after_forfeit_and_forfeit_after_release_are_rejected() {
    let c = setup();
    let a = inv(&c.env, 1);
    let b = inv(&c.env, 2);
    c.client.deposit_collateral(&c.issuer, &a, &100);
    c.client.deposit_collateral(&c.issuer, &b, &100);

    c.client.forfeit_collateral(&a);
    assert_eq!(
        c.client.try_release_collateral(&a),
        Err(Ok(Error::NotLocked))
    );
    assert_eq!(
        c.client.try_forfeit_collateral(&a),
        Err(Ok(Error::NotLocked))
    );

    c.client.release_collateral(&b);
    assert_eq!(
        c.client.try_forfeit_collateral(&b),
        Err(Ok(Error::NotLocked))
    );
    assert_eq!(
        c.client.try_release_collateral(&b),
        Err(Ok(Error::NotLocked))
    );
    // Funds moved exactly once.
    assert_eq!(c.balance(&c.pool), 100);
    assert_eq!(c.balance(&c.issuer), 900);
}

#[test]
fn unknown_invoice_is_not_found() {
    let c = setup();
    let i = inv(&c.env, 9);
    assert_eq!(
        c.client.try_get_collateral_status(&i),
        Err(Ok(Error::InvoiceNotFound))
    );
    assert_eq!(
        c.client.try_release_collateral(&i),
        Err(Ok(Error::InvoiceNotFound))
    );
    assert_eq!(
        c.client.try_forfeit_collateral(&i),
        Err(Ok(Error::InvoiceNotFound))
    );
}
