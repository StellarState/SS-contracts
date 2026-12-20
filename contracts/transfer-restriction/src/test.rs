#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _, MockAuth, MockAuthInvoke};
use soroban_sdk::{symbol_short, Address, Env, IntoVal, Symbol, TryFromVal, Val, Vec};

use crate::{DataKey, Error, Lockup, TransferRestriction, TransferRestrictionClient};

const START: u64 = 1_000;

fn register(env: &Env) -> (Address, TransferRestrictionClient<'_>) {
    let id = env.register(TransferRestriction, ());
    let client = TransferRestrictionClient::new(env, &id);
    (id, client)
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

fn stored_lock(
    env: &Env,
    contract: &Address,
    invoice: &Symbol,
    wallet: &Address,
) -> Option<Lockup> {
    env.as_contract(contract, || {
        env.storage()
            .persistent()
            .get(&DataKey::Lock(invoice.clone(), wallet.clone()))
    })
}

// ── initialize ─────────────────────────────────────────────────────────────

#[test]
fn initialize_requires_admin_auth_and_stores_admin() {
    let env = Env::default();
    let (id, client) = register(&env);
    let admin = Address::generate(&env);

    assert!(client.try_initialize(&admin).is_err());

    env.mock_all_auths();
    client.initialize(&admin);
    assert_eq!(env.auths()[0].0, admin);
    let stored: Address = env.as_contract(&id, || {
        env.storage().instance().get(&DataKey::Admin).unwrap()
    });
    assert_eq!(stored, admin);
}

#[test]
fn initialize_twice_is_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    let (_id, client) = register(&env);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    assert_eq!(
        client.try_initialize(&Address::generate(&env)),
        Err(Ok(Error::NotInitialized))
    );
}

// ── set_lockup ─────────────────────────────────────────────────────────────

#[test]
fn set_lockup_before_initialize_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let (_id, client) = register(&env);
    let wallet = Address::generate(&env);
    assert_eq!(
        client.try_set_lockup(&symbol_short!("INV1"), &wallet, &100),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn set_lockup_requires_admin_and_stores_unlock_time() {
    let env = Env::default();
    let (id, client) = register(&env);
    let admin = Address::generate(&env);
    let wallet = Address::generate(&env);
    let inv = symbol_short!("INV1");
    env.ledger().set_timestamp(START);

    // Authorize only `initialize`, so the later admin check has nothing to use.
    env.mock_auths(&[MockAuth {
        address: &admin,
        invoke: &MockAuthInvoke {
            contract: &id,
            fn_name: "initialize",
            args: (admin.clone(),).into_val(&env),
            sub_invokes: &[],
        },
    }]);
    client.initialize(&admin);
    assert!(client.try_set_lockup(&inv, &wallet, &500).is_err());
    assert!(stored_lock(&env, &id, &inv, &wallet).is_none());

    env.mock_all_auths();
    assert_eq!(client.set_lockup(&inv, &wallet, &500), START + 500);
    assert_eq!(env.auths()[0].0, admin);
    let lock = stored_lock(&env, &id, &inv, &wallet).unwrap();
    assert_eq!(lock.unlock_at, START + 500);
    assert!(!lock.expired_emitted);
}

#[test]
fn set_lockup_zero_duration_clears_the_lock() {
    let env = Env::default();
    env.mock_all_auths();
    let (id, client) = register(&env);
    client.initialize(&Address::generate(&env));
    env.ledger().set_timestamp(START);
    let wallet = Address::generate(&env);
    let inv = symbol_short!("INV1");

    client.set_lockup(&inv, &wallet, &500);
    assert_eq!(client.set_lockup(&inv, &wallet, &0), START);
    assert!(stored_lock(&env, &id, &inv, &wallet).is_none());
    assert_eq!(client.is_transferable(&inv, &wallet), (true, 0));
}

#[test]
fn set_lockup_overflowing_duration_is_invalid() {
    let env = Env::default();
    env.mock_all_auths();
    let (_id, client) = register(&env);
    client.initialize(&Address::generate(&env));
    env.ledger().set_timestamp(START);
    let wallet = Address::generate(&env);
    assert_eq!(
        client.try_set_lockup(&symbol_short!("INV1"), &wallet, &u64::MAX),
        Err(Ok(Error::InvalidDuration))
    );
}

// ── is_transferable ────────────────────────────────────────────────────────

#[test]
fn address_without_lockup_is_transferable() {
    let env = Env::default();
    env.mock_all_auths();
    let (_id, client) = register(&env);
    client.initialize(&Address::generate(&env));
    let wallet = Address::generate(&env);
    assert_eq!(
        client.is_transferable(&symbol_short!("INV1"), &wallet),
        (true, 0)
    );
}

#[test]
fn is_transferable_flips_exactly_at_unlock_time() {
    let env = Env::default();
    env.mock_all_auths();
    let (_id, client) = register(&env);
    client.initialize(&Address::generate(&env));
    env.ledger().set_timestamp(START);
    let wallet = Address::generate(&env);
    let inv = symbol_short!("INV1");
    client.set_lockup(&inv, &wallet, &100);

    env.ledger().set_timestamp(START + 99);
    assert_eq!(client.is_transferable(&inv, &wallet), (false, START + 100));
    env.ledger().set_timestamp(START + 100);
    assert_eq!(client.is_transferable(&inv, &wallet), (true, START + 100));
    env.ledger().set_timestamp(START + 101);
    assert_eq!(client.is_transferable(&inv, &wallet), (true, START + 100));
}

#[test]
fn lockups_are_scoped_to_invoice_and_wallet() {
    let env = Env::default();
    env.mock_all_auths();
    let (_id, client) = register(&env);
    client.initialize(&Address::generate(&env));
    env.ledger().set_timestamp(START);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    client.set_lockup(&symbol_short!("INV1"), &a, &100);
    assert_eq!(
        client.is_transferable(&symbol_short!("INV1"), &b),
        (true, 0)
    );
    assert_eq!(
        client.is_transferable(&symbol_short!("INV2"), &a),
        (true, 0)
    );
}

// ── validate_transfer ──────────────────────────────────────────────────────

#[test]
fn validate_transfer_without_lockup_passes_and_emits_nothing() {
    let env = Env::default();
    env.mock_all_auths();
    let (id, client) = register(&env);
    client.initialize(&Address::generate(&env));
    let wallet = Address::generate(&env);
    let inv = symbol_short!("INV1");
    client.validate_transfer(&inv, &wallet);
    assert!(find_event(&env, "LockupExpired").is_none());
    assert!(stored_lock(&env, &id, &inv, &wallet).is_none());
}

#[test]
fn validate_transfer_rejects_one_second_before_unlock() {
    let env = Env::default();
    env.mock_all_auths();
    let (id, client) = register(&env);
    client.initialize(&Address::generate(&env));
    env.ledger().set_timestamp(START);
    let wallet = Address::generate(&env);
    let inv = symbol_short!("INV1");
    client.set_lockup(&inv, &wallet, &100);

    env.ledger().set_timestamp(START + 99);
    assert_eq!(
        client.try_validate_transfer(&inv, &wallet),
        Err(Ok(Error::TransferLocked))
    );
    assert!(
        !stored_lock(&env, &id, &inv, &wallet)
            .unwrap()
            .expired_emitted
    );
}

#[test]
fn validate_transfer_at_unlock_emits_expiry_once() {
    let env = Env::default();
    env.mock_all_auths();
    let (id, client) = register(&env);
    client.initialize(&Address::generate(&env));
    env.ledger().set_timestamp(START);
    let wallet = Address::generate(&env);
    let inv = symbol_short!("INV1");
    client.set_lockup(&inv, &wallet, &100);

    env.ledger().set_timestamp(START + 100);
    client.validate_transfer(&inv, &wallet);
    assert!(
        stored_lock(&env, &id, &inv, &wallet)
            .unwrap()
            .expired_emitted
    );
    let (topics, data) = find_event(&env, "LockupExpired").expect("LockupExpired event");
    assert_eq!(
        Symbol::try_from_val(&env, &topics.get(1).unwrap()).unwrap(),
        inv
    );
    assert_eq!(
        Address::try_from_val(&env, &topics.get(2).unwrap()).unwrap(),
        wallet
    );
    assert_eq!(u64::try_from_val(&env, &data).unwrap(), START + 100);

    // A second validation still passes and leaves the flag set.
    client.validate_transfer(&inv, &wallet);
    assert!(
        stored_lock(&env, &id, &inv, &wallet)
            .unwrap()
            .expired_emitted
    );
}

#[test]
fn relocking_resets_the_expiry_flag() {
    let env = Env::default();
    env.mock_all_auths();
    let (id, client) = register(&env);
    client.initialize(&Address::generate(&env));
    env.ledger().set_timestamp(START);
    let wallet = Address::generate(&env);
    let inv = symbol_short!("INV1");
    client.set_lockup(&inv, &wallet, &10);
    env.ledger().set_timestamp(START + 10);
    client.validate_transfer(&inv, &wallet);

    client.set_lockup(&inv, &wallet, &50);
    let lock = stored_lock(&env, &id, &inv, &wallet).unwrap();
    assert_eq!(lock.unlock_at, START + 60);
    assert!(!lock.expired_emitted);
    assert_eq!(
        client.try_validate_transfer(&inv, &wallet),
        Err(Ok(Error::TransferLocked))
    );
}
