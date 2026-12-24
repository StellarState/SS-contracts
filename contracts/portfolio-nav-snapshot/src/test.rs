#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Events, Ledger as _};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{Error, PortfolioNavSnapshotContract, PortfolioNavSnapshotContractClient};

const DAY: u64 = 86_400;
const T0: u64 = 10 * DAY + 3_600;

struct Ctx<'a> {
    env: Env,
    admin: Address,
    operator: Address,
    wallet: Address,
    client: PortfolioNavSnapshotContractClient<'a>,
}

fn inv(env: &Env, seed: u8) -> BytesN<32> {
    BytesN::from_array(env, &[seed; 32])
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(T0);
    let id = env.register(PortfolioNavSnapshotContract, ());
    let client = PortfolioNavSnapshotContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    let operator = Address::generate(&env);
    client.initialize(&admin, &operator);
    let wallet = Address::generate(&env);
    Ctx {
        env,
        admin,
        operator,
        wallet,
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

// ── initialize ─────────────────────────────────────────────────────────────

#[test]
fn initialize_runs_once() {
    let c = setup();
    assert_eq!(
        c.client.try_initialize(&c.admin, &c.operator),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn calls_before_initialize_fail() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(PortfolioNavSnapshotContract, ());
    let client = PortfolioNavSnapshotContractClient::new(&env, &id);
    let who = Address::generate(&env);
    assert_eq!(
        client.try_set_invoice_price(&who, &inv(&env, 1), &5),
        Err(Ok(Error::NotInitialized))
    );
    assert_eq!(
        client.try_set_investor_balance(&who, &who, &inv(&env, 1), &5),
        Err(Ok(Error::NotInitialized))
    );
    assert_eq!(
        client.try_take_nav_snapshot(&who),
        Err(Ok(Error::NotInitialized))
    );
}

// ── set_invoice_price / set_investor_balance ───────────────────────────────

#[test]
fn prices_can_be_set_by_admin_or_operator_only() {
    let c = setup();
    let i = inv(&c.env, 1);
    c.client.set_invoice_price(&c.admin, &i, &5);
    assert_eq!(c.env.auths()[0].0, c.admin);
    c.client.set_invoice_price(&c.operator, &i, &6);
    assert_eq!(c.env.auths()[0].0, c.operator);

    let stranger = Address::generate(&c.env);
    assert_eq!(
        c.client.try_set_invoice_price(&stranger, &i, &7),
        Err(Ok(Error::Unauthorized))
    );
    // Without the caller's signature the call fails even for the admin.
    c.env.mock_auths(&[]);
    assert!(c.client.try_set_invoice_price(&c.admin, &i, &8).is_err());
}

#[test]
fn negative_price_or_balance_is_rejected_and_zero_is_allowed() {
    let c = setup();
    let i = inv(&c.env, 1);
    assert_eq!(
        c.client.try_set_invoice_price(&c.admin, &i, &-1),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        c.client
            .try_set_investor_balance(&c.admin, &c.wallet, &i, &-1),
        Err(Ok(Error::InvalidAmount))
    );
    c.client.set_invoice_price(&c.admin, &i, &0);
    c.client.set_investor_balance(&c.admin, &c.wallet, &i, &0);
}

#[test]
fn balances_can_be_set_by_admin_or_operator_only() {
    let c = setup();
    let i = inv(&c.env, 1);
    c.client
        .set_investor_balance(&c.operator, &c.wallet, &i, &10);
    assert_eq!(c.env.auths()[0].0, c.operator);
    let stranger = Address::generate(&c.env);
    assert_eq!(
        c.client
            .try_set_investor_balance(&stranger, &c.wallet, &i, &1),
        Err(Ok(Error::Unauthorized))
    );
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_set_investor_balance(&c.operator, &c.wallet, &i, &1)
        .is_err());
}

// ── take_nav_snapshot / get_portfolio_nav ────────────────────────────

#[test]
fn snapshot_sums_balance_times_price_and_emits_event() {
    let c = setup();
    let (a, b) = (inv(&c.env, 1), inv(&c.env, 2));
    c.client.set_invoice_price(&c.admin, &a, &5);
    c.client.set_invoice_price(&c.admin, &b, &7);
    c.client.set_investor_balance(&c.admin, &c.wallet, &a, &10);
    c.client.set_investor_balance(&c.admin, &c.wallet, &b, &3);
    // Updating a balance must not duplicate the holding.
    c.client.set_investor_balance(&c.admin, &c.wallet, &a, &10);

    assert_eq!(c.client.take_nav_snapshot(&c.wallet), 71);
    assert_eq!(c.env.auths()[0].0, c.operator);
    let date = 10 * DAY;
    let (topics, data) = find_event(&c.env, "nav_snap").expect("nav_snap event");
    assert_eq!(c.client.get_portfolio_nav(&c.wallet, &date), 71);
    assert_eq!(
        Address::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        c.wallet
    );
    assert_eq!(
        <(u64, i128)>::try_from_val(&c.env, &data).unwrap(),
        (date, 71)
    );
}

#[test]
fn snapshot_requires_the_operator_signature() {
    let c = setup();
    c.env.mock_auths(&[]);
    assert!(c.client.try_take_nav_snapshot(&c.wallet).is_err());
}

#[test]
fn empty_portfolio_and_missing_prices_are_worth_zero() {
    let c = setup();
    assert_eq!(c.client.take_nav_snapshot(&c.wallet), 0);

    // A holding without a price adds nothing.
    let other = Address::generate(&c.env);
    let unpriced = inv(&c.env, 3);
    c.client
        .set_investor_balance(&c.admin, &other, &unpriced, &1_000);
    assert_eq!(c.client.take_nav_snapshot(&other), 0);
}

#[test]
fn one_snapshot_per_wallet_per_day() {
    let c = setup();
    c.client.take_nav_snapshot(&c.wallet);
    assert_eq!(
        c.client.try_take_nav_snapshot(&c.wallet),
        Err(Ok(Error::DuplicateSnapshot))
    );
    // Later the same day is still a duplicate.
    c.env.ledger().set_timestamp(11 * DAY - 1);
    assert_eq!(
        c.client.try_take_nav_snapshot(&c.wallet),
        Err(Ok(Error::DuplicateSnapshot))
    );
    // The next day is a new snapshot, and other wallets are independent.
    c.env.ledger().set_timestamp(11 * DAY);
    c.client.take_nav_snapshot(&c.wallet);
    c.client.take_nav_snapshot(&Address::generate(&c.env));
}

#[test]
fn missing_snapshot_is_not_found() {
    let c = setup();
    assert_eq!(
        c.client.try_get_portfolio_nav(&c.wallet, &(10 * DAY)),
        Err(Ok(Error::SnapshotNotFound))
    );
}

// ── get_portfolio_nav_range ────────────────────────────────────────────────

#[test]
fn range_query_is_inclusive_at_both_boundaries() {
    let c = setup();
    let i = inv(&c.env, 1);
    c.client.set_invoice_price(&c.admin, &i, &2);
    c.client.set_investor_balance(&c.admin, &c.wallet, &i, &1);
    for day in [10u64, 11, 12, 13] {
        c.env.ledger().set_timestamp(day * DAY + 5);
        c.client
            .set_investor_balance(&c.admin, &c.wallet, &i, &(day as i128));
        c.client.take_nav_snapshot(&c.wallet);
    }

    let range = c
        .client
        .get_portfolio_nav_range(&c.wallet, &(11 * DAY), &(12 * DAY));
    assert_eq!(range.len(), 2);
    assert_eq!(range.get(0).unwrap().date, 11 * DAY);
    assert_eq!(range.get(0).unwrap().nav_amount, 22);
    assert_eq!(range.get(1).unwrap().date, 12 * DAY);
    assert_eq!(range.get(1).unwrap().nav_amount, 24);

    // A single-day range and an empty range.
    let one = c
        .client
        .get_portfolio_nav_range(&c.wallet, &(13 * DAY), &(13 * DAY));
    assert_eq!(one.len(), 1);
    let none = c
        .client
        .get_portfolio_nav_range(&c.wallet, &(20 * DAY), &(30 * DAY));
    assert_eq!(none.len(), 0);
    // A wallet without snapshots has an empty history.
    let nobody = Address::generate(&c.env);
    assert_eq!(
        c.client
            .get_portfolio_nav_range(&nobody, &0, &(100 * DAY))
            .len(),
        0
    );
}

#[test]
fn range_with_inverted_bounds_is_rejected() {
    let c = setup();
    assert_eq!(
        c.client
            .try_get_portfolio_nav_range(&c.wallet, &(2 * DAY), &DAY),
        Err(Ok(Error::InvalidDateRange))
    );
}

#[test]
fn take_portfolio_snapshot_alias_matches_nav_snapshot() {
    let c = setup();
    let invoice = inv(&c.env, 1);
    c.client.set_invoice_price(&c.admin, &invoice, &5);
    c.client.set_investor_balance(&c.admin, &c.wallet, &invoice, &2);
    assert_eq!(c.client.take_portfolio_snapshot(&c.wallet), 10);
    let date = 10 * DAY;
    assert_eq!(c.client.get_portfolio_nav(&c.wallet, &date), 10);
}
