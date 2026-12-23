#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{contract, contractimpl, contracttype, Address, Env};

use crate::admin::{self, AdminError};
use crate::math::{mul_bps, Rounding};
use crate::ttl;

#[contracttype]
enum Key {
    Admin,
    Record(u32),
}

#[contract]
struct Dummy;

#[contractimpl]
impl Dummy {
    pub fn noop(_env: Env) {}
}

fn register(env: &Env) -> Address {
    env.register(Dummy, ())
}

// ── math ───────────────────────────────────────────────────────────────────

#[test]
fn mul_bps_rounds_down_and_up() {
    assert_eq!(mul_bps(1_000, 250, Rounding::Down), Some(25));
    assert_eq!(mul_bps(1_001, 250, Rounding::Down), Some(25));
    assert_eq!(mul_bps(1_001, 250, Rounding::Up), Some(26));
    // Exact results are not rounded up.
    assert_eq!(mul_bps(1_000, 250, Rounding::Up), Some(25));
    assert_eq!(mul_bps(0, 250, Rounding::Up), Some(0));
    assert_eq!(mul_bps(7, 10_000, Rounding::Up), Some(7));
}

#[test]
fn mul_bps_reports_overflow() {
    assert_eq!(mul_bps(i128::MAX, 2, Rounding::Down), None);
    assert_eq!(mul_bps(i128::MAX, 2, Rounding::Up), None);
}

// ── admin ──────────────────────────────────────────────────────────────────

#[test]
fn admin_round_trip_and_require() {
    let env = Env::default();
    env.mock_all_auths();
    let id = register(&env);
    let admin_addr = Address::generate(&env);
    env.as_contract(&id, || {
        assert_eq!(admin::get(&env, &Key::Admin), None);
        assert_eq!(
            admin::require(&env, &Key::Admin),
            Err(AdminError::NotInitialized)
        );
        admin::set(&env, &Key::Admin, &admin_addr);
        assert_eq!(admin::get(&env, &Key::Admin), Some(admin_addr.clone()));
        assert_eq!(admin::require(&env, &Key::Admin), Ok(admin_addr.clone()));
    });
}

// ── ttl ────────────────────────────────────────────────────────────────────

#[test]
fn extended_entries_survive_past_the_default_ttl() {
    let env = Env::default();
    let id = register(&env);
    env.as_contract(&id, || {
        env.storage().persistent().set(&Key::Record(1), &42u32);
        ttl::extend_persistent(&env, &Key::Record(1));
        // Missing keys are ignored rather than panicking.
        ttl::extend_persistent(&env, &Key::Record(2));
        ttl::extend_instance(&env);
    });

    env.ledger().with_mut(|l| l.sequence_number += 1_000_000);
    env.as_contract(&id, || {
        assert_eq!(
            env.storage().persistent().get::<_, u32>(&Key::Record(1)),
            Some(42)
        );
    });
}
