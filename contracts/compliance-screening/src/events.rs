#![allow(deprecated)]
//! Event definitions for the compliance screening result cache contract.

use soroban_sdk::{Address, BytesN, Env, Symbol};

/// Emit when a compliance screening result is cached or updated.
pub fn compliance_result_updated(
    env: &Env,
    invoice_hash: &BytesN<32>,
    provider: &Address,
    status: u32,
    evidence_hash: &BytesN<32>,
    expires_at: u64,
    timestamp: u64,
) {
    env.events().publish(
        (Symbol::new(env, "ResultUpdated"), invoice_hash.clone()),
        (
            provider.clone(),
            status,
            evidence_hash.clone(),
            expires_at,
            timestamp,
        ),
    );
}

/// Emit when a cached compliance result expires and is rejected.
pub fn compliance_result_expired(
    env: &Env,
    invoice_hash: &BytesN<32>,
    provider: &Address,
    timestamp: u64,
) {
    env.events().publish(
        (Symbol::new(env, "ResultExpired"), invoice_hash.clone()),
        (provider.clone(), timestamp),
    );
}
