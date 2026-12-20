//! Storage TTL constants and helpers.
//!
//! Ledgers close roughly every 5 seconds, so a day is about 17_280 ledgers.

use soroban_sdk::{Env, IntoVal, Val};

/// Extend an entry when fewer than ~30 days of life remain...
pub const TTL_THRESHOLD: u32 = 518_400;
/// ...to ~180 days.
pub const TTL_EXTEND_TO: u32 = 3_110_400;

/// Extends the contract instance (admin, configuration) storage.
pub fn extend_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);
}

/// Extends a persistent entry if it exists. Does nothing for a missing key, so
/// it is safe to call on keys that may not have been written yet.
pub fn extend_persistent<K: IntoVal<Env, Val>>(env: &Env, key: &K) {
    if env.storage().persistent().has(key) {
        env.storage()
            .persistent()
            .extend_ttl(key, TTL_THRESHOLD, TTL_EXTEND_TO);
    }
}
