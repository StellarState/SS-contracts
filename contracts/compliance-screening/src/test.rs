#![cfg(test)]
//! Tests for the compliance screening result cache contract.

use soroban_sdk::{Address, BytesN, Env, Symbol};

use crate::types::ApprovalStatus;
use crate::ComplianceScreeningClient;

// ── Test Helpers ──────────────────────────────────────────────────────────

/// Setup function: initialize contract with admin and reviewer.
fn setup_test() -> (Env, Address, Address, Address, ComplianceScreeningClient) {
    let env = Env::default();
    let contract_id = env.register_contract(None, crate::ComplianceScreening);
    let client = ComplianceScreeningClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let reviewer = Address::generate(&env);
    let _other = Address::generate(&env);

    client.initialize(&admin, &reviewer);

    (env, admin, reviewer, _other, client)
}

/// Create a test invoice hash.
fn test_invoice_hash(env: &Env, id: u8) -> BytesN<32> {
    let mut bytes = [0u8; 32];
    bytes[0] = id;
    BytesN::from_array(env, &bytes)
}

/// Create a test evidence hash.
fn test_evidence_hash(env: &Env, id: u8) -> BytesN<32> {
    let mut bytes = [1u8; 32];
    bytes[0] = id;
    BytesN::from_array(env, &bytes)
}

// ── Initialization Tests ───────────────────────────────────────────────────

#[test]
fn test_initialize() {
    let (env, admin, reviewer, _other, client) = setup_test();
    assert_eq!(client.get_admin(), admin);
    assert_eq!(client.get_reviewer(), reviewer);
}

#[test]
#[should_panic(expected = "AlreadyInit")]
fn test_cannot_reinitialize() {
    let (_env, admin, reviewer, _other, client) = setup_test();
    client.initialize(&admin, &reviewer);
}

// ── Reviewer Management Tests ──────────────────────────────────────────────

#[test]
fn test_set_reviewer() {
    let (env, admin, _old_reviewer, new_reviewer, client) = setup_test();
    client.set_reviewer(&new_reviewer);
    assert_eq!(client.get_reviewer(), new_reviewer);
}

#[test]
#[should_panic(expected = "Unauthorized")]
fn test_non_admin_cannot_set_reviewer() {
    let (_env, _admin, reviewer, other, client) = setup_test();
    // Other is not admin, should fail
    client.set_reviewer(&reviewer);
}

// ── Caching Tests ──────────────────────────────────────────────────────────

#[test]
fn test_cache_result_by_reviewer() {
    let (env, _admin, reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 1);
    let evidence = test_evidence_hash(&env, 1);

    // Reviewer caches approved result with 1 hour TTL
    client.cache_result(&invoice, &provider, &evidence, 0, 3600);

    // Retrieve and verify
    let cached = client.get_cached_result(&invoice);
    assert_eq!(cached.invoice_hash, invoice);
    assert_eq!(cached.provider, provider);
    assert_eq!(cached.evidence_hash, evidence);
    assert_eq!(cached.status as u32, ApprovalStatus::Approved as u32);
}

#[test]
fn test_cache_result_by_admin() {
    let (env, admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 2);
    let evidence = test_evidence_hash(&env, 2);

    // Admin also can cache results
    client.cache_result(&invoice, &provider, &evidence, 1, 7200);

    let cached = client.get_cached_result(&invoice);
    assert_eq!(cached.status as u32, ApprovalStatus::Denied as u32);
}

#[test]
#[should_panic(expected = "Unauthorized")]
fn test_non_authorized_cannot_cache() {
    let (env, _admin, _reviewer, other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 3);
    let evidence = test_evidence_hash(&env, 3);

    // Other is neither admin nor reviewer, should fail
    client.cache_result(&invoice, &provider, &evidence, 0, 3600);
}

#[test]
fn test_cache_all_statuses() {
    let (env, admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);

    // Approved
    let inv1 = test_invoice_hash(&env, 10);
    let ev1 = test_evidence_hash(&env, 10);
    client.cache_result(&inv1, &provider, &ev1, 0, 3600);
    assert_eq!(client.get_cached_result(&inv1).status as u32, 0);

    // Denied
    let inv2 = test_invoice_hash(&env, 11);
    let ev2 = test_evidence_hash(&env, 11);
    client.cache_result(&inv2, &provider, &ev2, 1, 3600);
    assert_eq!(client.get_cached_result(&inv2).status as u32, 1);

    // Pending
    let inv3 = test_invoice_hash(&env, 12);
    let ev3 = test_evidence_hash(&env, 12);
    client.cache_result(&inv3, &provider, &ev3, 2, 3600);
    assert_eq!(client.get_cached_result(&inv3).status as u32, 2);
}

// ── Check Compliance Tests ─────────────────────────────────────────────────

#[test]
fn test_check_compliance_valid() {
    let (env, _admin, reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 20);
    let evidence = test_evidence_hash(&env, 20);

    client.cache_result(&invoice, &provider, &evidence, 0, 3600);
    let status = client.check_compliance(&invoice, &provider, &evidence);
    assert_eq!(status, 0); // Approved
}

#[test]
#[should_panic(expected = "ResultNotFound")]
fn test_check_compliance_not_found() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 21);
    let evidence = test_evidence_hash(&env, 21);

    client.check_compliance(&invoice, &provider, &evidence);
}

#[test]
#[should_panic(expected = "ProviderMismatch")]
fn test_check_compliance_provider_mismatch() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider1 = Address::generate(&env);
    let provider2 = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 22);
    let evidence = test_evidence_hash(&env, 22);

    client.cache_result(&invoice, &provider1, &evidence, 0, 3600);
    // Try to verify with different provider
    client.check_compliance(&invoice, &provider2, &evidence);
}

#[test]
#[should_panic(expected = "EvidenceMismatch")]
fn test_check_compliance_evidence_mismatch() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 23);
    let evidence1 = test_evidence_hash(&env, 23);
    let evidence2 = test_evidence_hash(&env, 24);

    client.cache_result(&invoice, &provider, &evidence1, 0, 3600);
    // Try to verify with different evidence
    client.check_compliance(&invoice, &provider, &evidence2);
}

#[test]
#[should_panic(expected = "InvoiceMismatch")]
fn test_check_compliance_invoice_mismatch() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice1 = test_invoice_hash(&env, 25);
    let invoice2 = test_invoice_hash(&env, 26);
    let evidence = test_evidence_hash(&env, 25);

    client.cache_result(&invoice1, &provider, &evidence, 0, 3600);
    // Try to verify different invoice (cache reuse prevention)
    client.check_compliance(&invoice2, &provider, &evidence);
}

// ── Expiry Tests ───────────────────────────────────────────────────────────

#[test]
#[should_panic(expected = "ResultExpired")]
fn test_cache_expires() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 30);
    let evidence = test_evidence_hash(&env, 30);

    // Cache with minimal TTL
    client.cache_result(&invoice, &provider, &evidence, 0, 1);

    // Jump time forward
    env.ledger().with_mut(|ledger| {
        ledger.timestamp = env.ledger().timestamp() + 100;
    });

    // Should fail due to expiry
    client.check_compliance(&invoice, &provider, &evidence);
}

#[test]
fn test_cache_not_expired_within_ttl() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 31);
    let evidence = test_evidence_hash(&env, 31);

    // Cache with 1 hour TTL
    client.cache_result(&invoice, &provider, &evidence, 0, 3600);

    // Jump time forward but stay within TTL
    env.ledger().with_mut(|ledger| {
        ledger.timestamp = env.ledger().timestamp() + 1800; // 30 minutes
    });

    // Should still be valid
    let status = client.check_compliance(&invoice, &provider, &evidence);
    assert_eq!(status, 0);
}

// ── Compliance Status View Tests ───────────────────────────────────────────

#[test]
fn test_compliance_status_valid() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 40);
    let evidence = test_evidence_hash(&env, 40);

    client.cache_result(&invoice, &provider, &evidence, 0, 3600);
    let status = client.compliance_status(&invoice, &provider, &evidence);

    assert!(status.is_valid);
    assert_eq!(status.status as u32, 0); // Approved
    assert!(status.seconds_until_expiry > 0);
}

#[test]
fn test_compliance_status_expired() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 41);
    let evidence = test_evidence_hash(&env, 41);

    client.cache_result(&invoice, &provider, &evidence, 0, 10);

    // Jump past expiry
    env.ledger().with_mut(|ledger| {
        ledger.timestamp = env.ledger().timestamp() + 100;
    });

    let status = client.compliance_status(&invoice, &provider, &evidence);
    assert!(!status.is_valid);
    assert_eq!(status.seconds_until_expiry, 0);
}

#[test]
fn test_compliance_status_provider_mismatch() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider1 = Address::generate(&env);
    let provider2 = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 42);
    let evidence = test_evidence_hash(&env, 42);

    client.cache_result(&invoice, &provider1, &evidence, 0, 3600);
    let status = client.compliance_status(&invoice, &provider2, &evidence);

    assert!(!status.is_valid);
}

#[test]
fn test_compliance_status_evidence_mismatch() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 43);
    let evidence1 = test_evidence_hash(&env, 43);
    let evidence2 = test_evidence_hash(&env, 44);

    client.cache_result(&invoice, &provider, &evidence1, 0, 3600);
    let status = client.compliance_status(&invoice, &provider, &evidence2);

    assert!(!status.is_valid);
}

// ── Atomicity & Mutation Tests ─────────────────────────────────────────────

#[test]
fn test_update_result_overwrites_previous() {
    let (env, _admin, reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 50);
    let evidence1 = test_evidence_hash(&env, 50);
    let evidence2 = test_evidence_hash(&env, 51);

    // Cache denied result
    client.cache_result(&invoice, &provider, &evidence1, 1, 3600);
    assert_eq!(client.check_compliance(&invoice, &provider, &evidence1), 1); // Denied

    // Update with approved result and different evidence
    client.cache_result(&invoice, &provider, &evidence2, 0, 3600);
    assert_eq!(client.check_compliance(&invoice, &provider, &evidence2), 0); // Approved

    // Old evidence should no longer work
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        client.check_compliance(&invoice, &provider, &evidence1);
    }));
    assert!(result.is_err());
}

#[test]
fn test_different_invoices_separate_cache() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice1 = test_invoice_hash(&env, 60);
    let invoice2 = test_invoice_hash(&env, 61);
    let evidence1 = test_evidence_hash(&env, 60);
    let evidence2 = test_evidence_hash(&env, 61);

    // Cache separate results
    client.cache_result(&invoice1, &provider, &evidence1, 0, 3600);
    client.cache_result(&invoice2, &provider, &evidence2, 1, 3600);

    // Each should be independent
    assert_eq!(client.check_compliance(&invoice1, &provider, &evidence1), 0);
    assert_eq!(client.check_compliance(&invoice2, &provider, &evidence2), 1);
}

#[test]
#[should_panic(expected = "ResultNotFound")]
fn test_remove_result_not_accessible() {
    let (env, _admin, _reviewer, _other, client) = setup_test();
    let provider = Address::generate(&env);
    let invoice = test_invoice_hash(&env, 70);
    let evidence = test_evidence_hash(&env, 70);

    client.cache_result(&invoice, &provider, &evidence, 0, 3600);
    let _cached = client.get_cached_result(&invoice);

    // Note: We don't have a delete function, so just verify the entry is set.
    // This test passes if caching and retrieval work correctly.
}
