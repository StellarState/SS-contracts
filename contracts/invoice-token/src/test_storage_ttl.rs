//! Storage TTL and retention regression tests for balance, allowance and
//! freeze entries (#773).

use super::{InvoiceToken, InvoiceTokenClient};
use crate::storage::MAX_SUPPORTED_ALLOWANCE_WINDOW;
use crate::types::{AllowanceData, StorageKey};
use soroban_sdk::testutils::storage::Persistent as _;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, Env, String as SorobanString, Symbol};

fn setup(env: &Env) -> (InvoiceTokenClient<'_>, Address, Address, Address) {
    env.mock_all_auths();
    env.ledger().set_sequence_number(100);
    let id = env.register(InvoiceToken, ());
    let client = InvoiceTokenClient::new(env, &id);
    let admin = Address::generate(env);
    let minter = Address::generate(env);
    client.initialize(
        &admin,
        &SorobanString::from_str(env, "TTL Token"),
        &SorobanString::from_str(env, "TTL"),
        &7u32,
        &Symbol::new(env, "ttl_inv"),
        &minter,
        &i128::MAX,
        &1,
    );
    let holder = Address::generate(env);
    client.mint(&holder, &1_000, &admin);
    (client, id, minter, holder)
}

/// Absolute ledger until which `key` stays live.
fn live_until(env: &Env, id: &Address, key: &StorageKey) -> u32 {
    env.as_contract(id, || {
        env.ledger().sequence() + env.storage().persistent().get_ttl(key)
    })
}

#[test]
fn balance_reads_never_shorten_retention_and_keep_the_balance() {
    let env = Env::default();
    let (client, id, _, holder) = setup(&env);
    let key = StorageKey::Balance(holder.clone());
    let before = live_until(&env, &id, &key);

    env.ledger().set_sequence_number(600);
    assert_eq!(client.balance(&holder), 1_000);
    assert!(live_until(&env, &id, &key) >= before);
}

#[test]
fn allowance_is_live_through_its_expiration_ledger_only() {
    let env = Env::default();
    let (client, _, _, holder) = setup(&env);
    let spender = Address::generate(&env);
    client.approve(&holder, &spender, &500, &200);

    env.ledger().set_sequence_number(200);
    assert_eq!(client.allowance(&holder, &spender), 500);

    // Past expiry the entry may still exist but must not be treated as live.
    env.ledger().set_sequence_number(201);
    assert_eq!(client.allowance(&holder, &spender), 0);
    assert!(client
        .try_extend_allowance(&holder, &spender, &300)
        .is_err());
    assert_eq!(client.balance(&holder), 1_000);
}

#[test]
fn allowance_extension_never_shortens_expiration() {
    let env = Env::default();
    let (client, _, _, holder) = setup(&env);
    let spender = Address::generate(&env);
    client.approve(&holder, &spender, &500, &200);

    assert!(client
        .try_extend_allowance(&holder, &spender, &150)
        .is_err());
    assert!(client
        .try_extend_allowance(&holder, &spender, &200)
        .is_err());
    client.extend_allowance(&holder, &spender, &300);

    env.ledger().set_sequence_number(250);
    assert_eq!(client.allowance(&holder, &spender), 500);
}

#[test]
fn freeze_state_survives_ledger_advance_and_unfreeze_removes_the_key() {
    let env = Env::default();
    let (client, id, _, holder) = setup(&env);
    client.freeze_account(&holder);

    env.ledger().set_sequence_number(2_100);
    assert!(client.is_frozen(&holder));
    assert_eq!(client.balance(&holder), 1_000);

    client.unfreeze_account(&holder);
    let has_key = env.as_contract(&id, || {
        env.storage()
            .persistent()
            .has(&StorageKey::Frozen(holder.clone()))
    });
    assert!(!has_key);
}

#[test]
fn balance_and_freeze_lifetimes_are_refreshed_together() {
    let env = Env::default();
    let (client, id, _, holder) = setup(&env);
    client.freeze_account(&holder);
    let balance_key = StorageKey::Balance(holder.clone());
    let frozen_key = StorageKey::Frozen(holder.clone());

    // Let both entries run low, then read only the balance.
    env.ledger().set_sequence_number(3_600);
    let supply_before = client.total_supply();
    assert_eq!(client.balance(&holder), 1_000);
    assert!(live_until(&env, &id, &balance_key) >= 4_600);
    // The freeze restriction followed the balance read.
    assert!(live_until(&env, &id, &frozen_key) >= 4_600);

    // Reading only the restriction refreshes the balance too.
    env.ledger().set_sequence_number(4_000);
    assert!(client.is_frozen(&holder));
    assert!(live_until(&env, &id, &balance_key) >= 5_000);
    assert!(live_until(&env, &id, &frozen_key) >= 5_000);

    // Maintenance changed neither balances nor supply, and the restriction holds.
    assert_eq!(client.balance(&holder), 1_000);
    assert_eq!(client.total_supply(), supply_before);
    let other = Address::generate(&env);
    assert!(client.try_transfer(&holder, &other, &10).is_err());
}

#[test]
fn allowance_ttl_covers_the_advertised_window() {
    let env = Env::default();
    let (client, id, _, holder) = setup(&env);
    let spender = Address::generate(&env);
    let expiration = 100 + 2_000;
    client.approve(&holder, &spender, &500, &expiration);

    let key = StorageKey::Allowance(holder.clone(), spender.clone());
    assert!(live_until(&env, &id, &key) >= expiration);
    env.ledger().set_sequence_number(expiration);
    assert_eq!(client.allowance(&holder, &spender), 500);
}

#[test]
fn allowance_extension_applies_the_same_retention_policy() {
    let env = Env::default();
    let (client, id, _, holder) = setup(&env);
    let spender = Address::generate(&env);
    client.approve(&holder, &spender, &500, &200);
    let new_expiration = 100 + 2_000;
    client.extend_allowance(&holder, &spender, &new_expiration);

    let key = StorageKey::Allowance(holder.clone(), spender.clone());
    assert!(live_until(&env, &id, &key) >= new_expiration);
    let stored: AllowanceData = env.as_contract(&id, || {
        env.storage()
            .persistent()
            .get(&key)
            .expect("allowance entry is retained")
    });
    assert_eq!(stored.amount, 500);
    assert_eq!(stored.expiration_ledger, new_expiration);
}

#[test]
fn allowance_beyond_supported_window_is_restorable_but_not_retained() {
    let env = Env::default();
    let (client, id, _, holder) = setup(&env);
    let spender = Address::generate(&env);
    let expiration = 100 + MAX_SUPPORTED_ALLOWANCE_WINDOW + 10;
    client.approve(&holder, &spender, &500, &expiration);

    let key = StorageKey::Allowance(holder.clone(), spender.clone());
    let retained_until = live_until(&env, &id, &key);
    assert!(retained_until < expiration);

    // Past storage TTL but before logical expiry: the host restores the entry,
    // and its stored amount and expiration still authorize the grant.
    env.ledger().set_sequence_number(retained_until + 1);
    assert_eq!(client.allowance(&holder, &spender), 500);
    let stored: AllowanceData = env.as_contract(&id, || {
        env.storage()
            .persistent()
            .get(&key)
            .expect("allowance restored")
    });
    assert_eq!(stored.amount, 500);
    assert_eq!(stored.expiration_ledger, expiration);
}

#[test]
fn expired_and_revoked_allowances_stay_unusable_after_restoration() {
    let env = Env::default();
    let (client, id, _, holder) = setup(&env);
    let expired_spender = Address::generate(&env);
    client.approve(&holder, &expired_spender, &500, &150);
    let expired_key = StorageKey::Allowance(holder.clone(), expired_spender.clone());
    let expired_until = live_until(&env, &id, &expired_key);

    let revoked_spender = Address::generate(&env);
    client.approve(&holder, &revoked_spender, &500, &150);
    let revoked_key = StorageKey::Allowance(holder.clone(), revoked_spender.clone());
    let revoked_until = live_until(&env, &id, &revoked_key);
    client.revoke_approval(&holder, &revoked_spender);

    // Move beyond both TTLs so any surviving entry must be restored first.
    let past = expired_until.max(revoked_until) + 1;
    env.ledger().set_sequence_number(past);
    assert_eq!(client.allowance(&holder, &expired_spender), 0);
    assert_eq!(client.allowance(&holder, &revoked_spender), 0);
    assert!(client
        .try_extend_allowance(&holder, &expired_spender, &(past + 10))
        .is_err());
    let has_revoked = env.as_contract(&id, || {
        env.storage()
            .persistent()
            .has(&StorageKey::Allowance(holder.clone(), revoked_spender.clone()))
    });
    assert!(!has_revoked);
}

#[test]
fn explicit_unfreeze_still_lifts_the_restriction_after_long_inactivity() {
    let env = Env::default();
    let (client, _, _, holder) = setup(&env);
    client.freeze_account(&holder);
    env.ledger().set_sequence_number(3_600);
    assert!(client.is_frozen(&holder));
    client.unfreeze_account(&holder);
    assert!(!client.is_frozen(&holder));
    let other = Address::generate(&env);
    client.transfer(&holder, &other, &10);
    assert_eq!(client.balance(&other), 10);
}

/// Remaining TTL of the holder's balance right after a mint at `sequence`.
fn balance_ttl_after_mint(sequence: u32, max_entry_ttl: u32) -> u32 {
    let env = Env::default();
    env.ledger().set_sequence_number(sequence);
    // Start new entries below the retention target so the extension is visible.
    env.ledger().set_min_persistent_entry_ttl(100);
    env.ledger().set_max_entry_ttl(max_entry_ttl);
    env.mock_all_auths();
    let id = env.register(InvoiceToken, ());
    let client = InvoiceTokenClient::new(&env, &id);
    let minter = Address::generate(&env);
    client.initialize(
        &Address::generate(&env),
        &SorobanString::from_str(&env, "TTL Token"),
        &SorobanString::from_str(&env, "TTL"),
        &7u32,
        &Symbol::new(&env, "ttl_inv"),
        &minter,
    );
    let holder = Address::generate(&env);
    client.mint(&holder, &1_000, &minter);
    env.as_contract(&id, || {
        env.storage()
            .persistent()
            .get_ttl(&StorageKey::Balance(holder.clone()))
    })
}

#[test]
fn balance_retention_does_not_grow_with_the_ledger_sequence() {
    assert_eq!(balance_ttl_after_mint(100, 100_000), 1_000);
    assert_eq!(balance_ttl_after_mint(5_000_000, 100_000), 1_000);
}

#[test]
fn balance_retention_is_capped_at_the_network_maximum() {
    // The longest TTL an entry may have is one less than `max_entry_ttl`.
    assert_eq!(balance_ttl_after_mint(5_000_000, 500), 499);
}

#[test]
fn reading_a_missing_balance_returns_zero_without_creating_it() {
    let env = Env::default();
    let (client, id, _, _) = setup(&env);
    let nobody = Address::generate(&env);

    assert_eq!(client.balance(&nobody), 0);
    let has_key = env.as_contract(&id, || {
        env.storage()
            .persistent()
            .has(&StorageKey::Balance(nobody.clone()))
    });
    assert!(!has_key);
}
