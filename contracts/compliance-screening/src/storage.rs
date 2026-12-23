//! Storage helpers for the compliance screening result cache contract.

use soroban_sdk::{BytesN, Env};

use crate::types::{Config, ScreeningResult, StorageKey};

/// Ledgers below which a persistent entry's TTL is extended (~7 days at 5s/ledger).
pub const TTL_THRESHOLD: u32 = 120_960;
/// Minimum TTL extension in ledger units (~60 days).
pub const MIN_TTL_EXTEND: u32 = 1_036_800;

fn extend_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD, MIN_TTL_EXTEND);
}

fn bump_persistent(env: &Env, key: &StorageKey) {
    env.storage()
        .persistent()
        .extend_ttl(key, TTL_THRESHOLD, MIN_TTL_EXTEND);
}

/// Load the global config from instance storage.
pub fn get_config(env: &Env) -> Option<Config> {
    extend_instance(env);
    env.storage().instance().get(&StorageKey::Config)
}

/// Save the global config to instance storage.
pub fn set_config(env: &Env, config: &Config) {
    env.storage().instance().set(&StorageKey::Config, config);
    extend_instance(env);
}

/// Check whether the contract has been initialized.
pub fn is_initialized(env: &Env) -> bool {
    extend_instance(env);
    env.storage()
        .instance()
        .get(&StorageKey::Initialized)
        .unwrap_or(false)
}

/// Mark the contract as initialized.
pub fn set_initialized(env: &Env) {
    env.storage()
        .instance()
        .set(&StorageKey::Initialized, &true);
    extend_instance(env);
}

/// Load a cached screening result by invoice hash.
pub fn get_screening_result(env: &Env, invoice_hash: &BytesN<32>) -> Option<ScreeningResult> {
    let key = StorageKey::ScreeningResult(invoice_hash.clone());
    let result = env.storage().persistent().get(&key);
    if result.is_some() {
        bump_persistent(env, &key);
    }
    result
}

/// Save a screening result by invoice hash.
pub fn set_screening_result(env: &Env, result: &ScreeningResult) {
    let key = StorageKey::ScreeningResult(result.invoice_hash.clone());
    env.storage().persistent().set(&key, result);
    bump_persistent(env, &key);
}
