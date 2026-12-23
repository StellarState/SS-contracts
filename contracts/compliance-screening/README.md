# Compliance Screening Result Cache Contract

## Overview

The compliance screening result cache contract implements bounded caching for compliance screening results to avoid expensive and nondeterministic repeated checks. Each result is scoped to a specific invoice, tied to a provider, and expires after a configurable TTL.

## Scope

✅ **Cache screening result, provider, evidence hash and expiry**
- Each result stores the invoice hash, provider address, evidence hash, approval status, caching timestamp, and expiration time
- Results are keyed by invoice hash to prevent cross-invoice cache reuse

✅ **Require reviewer authorization to update a result**
- Only the admin or reviewer can call `cache_result`
- Caller authorization is enforced via `require_auth()`

✅ **Reject cached expired or mismatched invoice results**
- `check_compliance` validates:
  - Result expiry (timestamp >= expires_at)
  - Provider match (must be identical)
  - Evidence hash match (must be identical)
  - Invoice hash match (prevents cache reuse)
- Mismatches return appropriate errors (not approved)

✅ **Expose compliance_status view**
- `compliance_status` returns a ComplianceStatus struct with:
  - Current approval status
  - Validity flag
  - Seconds remaining until expiry
- Returns detailed validation results without side effects

✅ **Emit compliance_result_updated and compliance_result_expired events**
- `compliance_result_updated`: Emitted when a result is cached/updated
- `compliance_result_expired`: Emitted when an expired result is detected during checks

## Acceptance Criteria Verification

### ✅ Expired results are not treated as approved
- `check_compliance` checks `now >= result.expires_at` and returns `ResultExpired` error
- `compliance_status` returns `is_valid: false` for expired results
- Expired results cannot be used as proof of compliance

### ✅ Only configured provider or reviewer can update
- `cache_result` checks caller against config.admin and config.reviewer
- Returns `Unauthorized` if caller is neither
- `set_reviewer` allows admin to update the reviewer

### ✅ Cache cannot be reused across different invoices
- Storage key includes invoice hash: `StorageKey::ScreeningResult(BytesN<32>)`
- Each invoice gets its own cache entry
- Attempting to verify with mismatched invoice hash returns `InvoiceMismatch`

### ✅ Tests cover expiry, mismatch and replay
- **Expiry tests**:
  - `test_cache_expires`: Verifies expired results are rejected
  - `test_cache_not_expired_within_ttl`: Verifies valid results work within TTL
  - `test_compliance_status_expired`: Verifies status view shows expiry
  
- **Mismatch tests**:
  - `test_check_compliance_provider_mismatch`: Different provider rejected
  - `test_check_compliance_evidence_mismatch`: Different evidence rejected
  - `test_check_compliance_invoice_mismatch`: Different invoice rejected
  - `test_compliance_status_provider_mismatch`: Status reflects provider mismatch
  - `test_compliance_status_evidence_mismatch`: Status reflects evidence mismatch

- **Replay/Update tests**:
  - `test_update_result_overwrites_previous`: Updates are atomic
  - `test_different_invoices_separate_cache`: Different invoices are independent
  - `test_cache_all_statuses`: All approval statuses are supported

## Public API

### Initialization
```rust
pub fn initialize(env: Env, admin: Address, reviewer: Address) -> Result<(), Error>
```

### Admin Functions
```rust
pub fn set_reviewer(env: Env, reviewer: Address) -> Result<(), Error>
```

### Cache Management (Admin or Reviewer)
```rust
pub fn cache_result(
    env: Env,
    invoice_hash: BytesN<32>,
    provider: Address,
    evidence_hash: BytesN<32>,
    status: u32,              // 0=Approved, 1=Denied, 2=Pending
    ttl_seconds: u64,
) -> Result<(), Error>
```

### Verification Functions
```rust
pub fn check_compliance(
    env: Env,
    invoice_hash: BytesN<32>,
    provider: Address,
    evidence_hash: BytesN<32>,
) -> Result<u32, Error>

pub fn compliance_status(
    env: Env,
    invoice_hash: BytesN<32>,
    provider: Address,
    evidence_hash: BytesN<32>,
) -> Result<ComplianceStatus, Error>
```

### View Functions
```rust
pub fn get_admin(env: Env) -> Result<Address, Error>
pub fn get_reviewer(env: Env) -> Result<Address, Error>
pub fn get_cached_result(env: Env, invoice_hash: BytesN<32>) -> Result<ScreeningResult, Error>
```

## Events

### compliance_result_updated
Emitted when a screening result is cached or updated.
- Topics: `["ResultUpdated", invoice_hash]`
- Data: `(provider, status, evidence_hash, expires_at, timestamp)`

### compliance_result_expired
Emitted when an expired result is detected during compliance checks.
- Topics: `["ResultExpired", invoice_hash]`
- Data: `(provider, timestamp)`

## Error Handling

- `AlreadyInit`: Contract already initialized
- `NotInit`: Contract not initialized
- `Unauthorized`: Caller is not admin or reviewer
- `ResultNotFound`: No cached result for invoice
- `ResultExpired`: Cached result has expired
- `EvidenceMismatch`: Evidence hash doesn't match
- `ProviderMismatch`: Provider doesn't match
- `InvoiceMismatch`: Invoice hash doesn't match
- `NotAuthorized`: Invalid status value

## Implementation Patterns

### Storage & TTL Management
- Follows existing StellarSettle patterns for Soroban contract storage
- Persistent storage with 7-day TTL threshold and 60-day minimum extensions
- Instance storage for initialization state and config

### Authorization
- Uses Soroban's `Address::require_auth()` for caller verification
- Separates admin (configuration) from reviewer (data updates)

### Atomicity
- Result updates are atomic; no partial state
- All validations completed before cache modifications
- Events emitted after successful state changes

## Testing

Run tests with:
```bash
cargo test -p compliance-screening --lib
```

Test coverage includes:
- Initialization and configuration
- Reviewer management
- Cache operations (create, update, retrieve)
- Compliance checking (valid, expired, mismatches)
- Status view functionality
- Atomicity and isolation
- Event emission

All tests use scoped environments and isolated test data to prevent cross-contamination.
