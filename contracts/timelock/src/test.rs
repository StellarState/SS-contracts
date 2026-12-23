#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Events, Ledger as _};
use soroban_sdk::{vec, Address, Env, String, Symbol, TryFromVal, Val, Vec};

use crate::{TimelockContract, TimelockContractClient, TimelockError, MIN_DELAY_SECONDS};

const NOW: u64 = 1_000;

struct Ctx<'a> {
    env: Env,
    admin: Address,
    target: Address,
    client: TimelockContractClient<'a>,
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(TimelockContract, ());
    let client = TimelockContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    let target = Address::generate(&env);
    Ctx {
        env,
        admin,
        target,
        client,
    }
}

impl Ctx<'_> {
    fn propose(&self) -> u64 {
        self.client.propose_change(
            &self.admin,
            &self.target,
            &String::from_str(&self.env, "set_fee"),
            &vec![&self.env, String::from_str(&self.env, "250")],
        )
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

// ── initialize / propose_change ────────────────────────────────────────────

#[test]
fn propose_change_records_a_pending_change_with_the_minimum_delay() {
    let c = setup();
    assert_eq!(c.client.get_pending_changes().len(), 0);

    let id = c.propose();
    assert_eq!(id, 1);
    assert_eq!(c.env.auths()[0].0, c.admin);

    let pending = c.client.get_pending_changes();
    assert_eq!(pending.len(), 1);
    let change = pending.get(0).unwrap();
    assert_eq!(change.proposal_id, 1);
    assert_eq!(change.target, c.target);
    assert_eq!(change.proposer, c.admin);
    assert_eq!(change.eta, NOW + MIN_DELAY_SECONDS);
    assert!(!change.executed && !change.cancelled);

    // Ids increase monotonically.
    assert_eq!(c.propose(), 2);
}

#[test]
fn propose_change_emits_event() {
    let c = setup();
    c.propose();
    let (topics, data) = find_event(&c.env, "ChangeProposed").expect("ChangeProposed event");
    assert_eq!(
        u64::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        1
    );
    let (target, function, eta) = <(Address, String, u64)>::try_from_val(&c.env, &data).unwrap();
    assert_eq!(target, c.target);
    assert_eq!(function, String::from_str(&c.env, "set_fee"));
    assert_eq!(eta, NOW + MIN_DELAY_SECONDS);
}

#[test]
fn propose_change_rejects_non_admin_and_missing_auth() {
    let c = setup();
    let stranger = Address::generate(&c.env);
    let function = String::from_str(&c.env, "set_fee");
    let params = vec![&c.env, String::from_str(&c.env, "1")];
    assert!(c
        .client
        .try_propose_change(&stranger, &c.target, &function, &params)
        .is_err());
    assert_eq!(c.client.get_pending_changes().len(), 0);

    // Without any mocked authorization even the admin is rejected.
    let env = Env::default();
    let id = env.register(TimelockContract, ());
    let client = TimelockContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    let target = Address::generate(&env);
    assert!(client
        .try_propose_change(
            &admin,
            &target,
            &String::from_str(&env, "set_fee"),
            &vec![&env, String::from_str(&env, "1")],
        )
        .is_err());
}

// ── execute_change ─────────────────────────────────────────────────────────

#[test]
fn execute_change_is_rejected_before_the_delay_and_allowed_at_it() {
    let c = setup();
    let id = c.propose();

    assert_eq!(
        c.client.try_execute_change(&id),
        Err(Ok(TimelockError::TimeNotReached))
    );
    // One second before the delay elapses.
    c.env.ledger().set_timestamp(NOW + MIN_DELAY_SECONDS - 1);
    assert_eq!(
        c.client.try_execute_change(&id),
        Err(Ok(TimelockError::TimeNotReached))
    );
    assert_eq!(c.client.get_pending_changes().len(), 1);

    // Exactly at the delay it executes and needs no signer.
    c.env.ledger().set_timestamp(NOW + MIN_DELAY_SECONDS);
    c.client.execute_change(&id);
    assert!(c.env.auths().is_empty());
    let (topics, data) = find_event(&c.env, "ChangeExecuted").expect("ChangeExecuted event");
    assert_eq!(c.client.get_pending_changes().len(), 0);
    assert_eq!(
        u64::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        id
    );
    let (target, function) = <(Address, String)>::try_from_val(&c.env, &data).unwrap();
    assert_eq!(target, c.target);
    assert_eq!(function, String::from_str(&c.env, "set_fee"));
}

#[test]
fn execute_change_twice_or_unknown_is_rejected() {
    let c = setup();
    let id = c.propose();
    c.env.ledger().set_timestamp(NOW + MIN_DELAY_SECONDS + 5);
    c.client.execute_change(&id);
    assert_eq!(
        c.client.try_execute_change(&id),
        Err(Ok(TimelockError::ProposalAlreadyExecuted))
    );
    assert_eq!(
        c.client.try_execute_change(&99),
        Err(Ok(TimelockError::ProposalNotFound))
    );
}

#[test]
fn cancelled_change_cannot_be_executed() {
    let c = setup();
    let id = c.propose();
    c.client.cancel_change(&c.admin, &id);
    c.env.ledger().set_timestamp(NOW + MIN_DELAY_SECONDS + 5);
    assert_eq!(
        c.client.try_execute_change(&id),
        Err(Ok(TimelockError::ProposalCancelled))
    );
}

// ── cancel_change ──────────────────────────────────────────────────────────

#[test]
fn cancel_change_removes_it_from_pending_and_emits_event() {
    let c = setup();
    let first = c.propose();
    let second = c.propose();
    c.client.cancel_change(&c.admin, &first);
    assert_eq!(c.env.auths()[0].0, c.admin);
    let (topics, data) = find_event(&c.env, "ChangeCancelled").expect("ChangeCancelled event");

    let pending = c.client.get_pending_changes();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending.get(0).unwrap().proposal_id, second);
    assert_eq!(
        u64::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        first
    );
    assert_eq!(Address::try_from_val(&c.env, &data).unwrap(), c.admin);
}

#[test]
fn cancel_change_error_cases() {
    let c = setup();
    let id = c.propose();
    assert_eq!(
        c.client.try_cancel_change(&c.admin, &99),
        Err(Ok(TimelockError::ProposalNotFound))
    );

    // Only the admin may cancel.
    let stranger = Address::generate(&c.env);
    assert!(c.client.try_cancel_change(&stranger, &id).is_err());

    c.client.cancel_change(&c.admin, &id);
    assert_eq!(
        c.client.try_cancel_change(&c.admin, &id),
        Err(Ok(TimelockError::ProposalCancelled))
    );

    // An executed change cannot be cancelled.
    let id2 = c.propose();
    c.env.ledger().set_timestamp(NOW + MIN_DELAY_SECONDS + 5);
    c.client.execute_change(&id2);
    assert_eq!(
        c.client.try_cancel_change(&c.admin, &id2),
        Err(Ok(TimelockError::ProposalAlreadyExecuted))
    );
}

// ── get_pending_changes ────────────────────────────────────────────────────

#[test]
fn pending_changes_exclude_executed_and_cancelled() {
    let c = setup();
    let a = c.propose();
    let b = c.propose();
    let d = c.propose();
    c.client.cancel_change(&c.admin, &b);
    c.env.ledger().set_timestamp(NOW + MIN_DELAY_SECONDS);
    c.client.execute_change(&a);

    let pending = c.client.get_pending_changes();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending.get(0).unwrap().proposal_id, d);
}
