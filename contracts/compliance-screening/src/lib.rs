//! Compliance screening result cache contract for StellarSettle.
//!
//! Caches compliance screening results to avoid expensive repeated checks.
//! Each result is scoped to a specific invoice (by hash), tied to a provider,
//! and expires after a configurable TTL. Only the admin or reviewer can update
//! cached results. Expired or mismatched results are rejected.

#![no_std]
#![allow(clippy::duplicated_attributes)]
#![allow(dead_code)]
#![allow(deprecated, unused_variables, unused_mut, dead_code, clippy::too_many_arguments, clippy::needless_borrows_for_generic_args, clippy::len_zero, clippy::collapsible_if, clippy::unnecessary_cast, clippy::implicit_saturating_sub)]
#![allow(clippy::too_many_arguments, deprecated)]

mod errors;
mod events;
mod storage;
mod test;
mod types;

use soroban_sdk::{contract, contractimpl, Address, BytesN, Env, Symbol};

use errors::Error;
use types::{ApprovalStatus, ComplianceStatus, Config, ScreeningResult};

#[contract]
pub struct ComplianceScreening;

#[contractimpl]
impl ComplianceScreening {
    /// Initialize the contract with an admin and reviewer.
    pub fn initialize(env: Env, admin: Address, reviewer: Address) -> Result<(), Error> {
        if storage::is_initialized(&env) {
            return Err(Error::AlreadyInit);
        }
        admin.require_auth();
        storage::set_config(&env, &Config { admin, reviewer });
        storage::set_initialized(&env);
        Ok(())
    }

    // ── Reviewer and Admin Management ──────────────────────────────────

    /// Admin-only: update the reviewer authorized to update screening results.
    pub fn set_reviewer(env: Env, reviewer: Address) -> Result<(), Error> {
        let mut config = storage::get_config(&env).ok_or(Error::NotInit)?;
        config.admin.require_auth();
        config.reviewer = reviewer;
        storage::set_config(&env, &config);
        Ok(())
    }

    /// View: get the current admin.
    pub fn get_admin(env: Env) -> Result<Address, Error> {
        storage::get_config(&env)
            .ok_or(Error::NotInit)
            .map(|c| c.admin)
    }

    /// View: get the current reviewer.
    pub fn get_reviewer(env: Env) -> Result<Address, Error> {
        storage::get_config(&env)
            .ok_or(Error::NotInit)
            .map(|c| c.reviewer)
    }

    // ── Compliance Result Cache ────────────────────────────────────────

    /// Admin or reviewer: cache a screening result for an invoice.
    /// 
    /// Parameters:
    /// - invoice_hash: Hash of the invoice being screened (prevents cache reuse).
    /// - provider: Address of the compliance provider that performed screening.
    /// - evidence_hash: Hash of off-chain supporting evidence.
    /// - status: Screening approval status (Approved, Denied, or Pending).
    /// - ttl_seconds: Time in seconds before the cache entry expires.
    ///
    /// Emits: `compliance_result_updated` event.
    pub fn cache_result(
        env: Env,
        invoice_hash: BytesN<32>,
        provider: Address,
        evidence_hash: BytesN<32>,
        status: u32,
        ttl_seconds: u64,
    ) -> Result<(), Error> {
        let config = storage::get_config(&env).ok_or(Error::NotInit)?;
        let caller = env.invoker();

        // Verify caller is admin or reviewer
        if caller != config.admin && caller != config.reviewer {
            return Err(Error::Unauthorized);
        }

        caller.require_auth();

        // Parse and validate status
        let approval_status = match status {
            0 => ApprovalStatus::Approved,
            1 => ApprovalStatus::Denied,
            2 => ApprovalStatus::Pending,
            _ => return Err(Error::NotAuthorized),
        };

        let now = env.ledger().timestamp();
        let expires_at = now + ttl_seconds;

        let result = ScreeningResult {
            invoice_hash: invoice_hash.clone(),
            provider: provider.clone(),
            evidence_hash: evidence_hash.clone(),
            status: approval_status,
            cached_at: now,
            expires_at,
        };

        storage::set_screening_result(&env, &result);
        events::compliance_result_updated(
            &env,
            &invoice_hash,
            &provider,
            status,
            &evidence_hash,
            expires_at,
            now,
        );

        Ok(())
    }

    /// Check a cached screening result against an invoice and evidence.
    /// Returns the status if valid, or error if expired, mismatched, or not found.
    ///
    /// Parameters:
    /// - invoice_hash: Hash of the invoice to check.
    /// - provider: Expected compliance provider (must match cached result).
    /// - evidence_hash: Expected evidence hash (must match cached result).
    ///
    /// Returns: ApprovalStatus if valid, Error otherwise.
    pub fn check_compliance(
        env: Env,
        invoice_hash: BytesN<32>,
        provider: Address,
        evidence_hash: BytesN<32>,
    ) -> Result<u32, Error> {
        storage::get_config(&env).ok_or(Error::NotInit)?;

        let result = storage::get_screening_result(&env, &invoice_hash)
            .ok_or(Error::ResultNotFound)?;

        let now = env.ledger().timestamp();

        // Check expiry
        if now >= result.expires_at {
            events::compliance_result_expired(&env, &invoice_hash, &result.provider, now);
            return Err(Error::ResultExpired);
        }

        // Check provider match
        if result.provider != provider {
            return Err(Error::ProviderMismatch);
        }

        // Check evidence match
        if result.evidence_hash != evidence_hash {
            return Err(Error::EvidenceMismatch);
        }

        // Check invoice match (implicit by storage key, but validate explicitly)
        if result.invoice_hash != invoice_hash {
            return Err(Error::InvoiceMismatch);
        }

        Ok(result.status as u32)
    }

    /// View: get the compliance status for an invoice with metadata.
    pub fn compliance_status(
        env: Env,
        invoice_hash: BytesN<32>,
        provider: Address,
        evidence_hash: BytesN<32>,
    ) -> Result<ComplianceStatus, Error> {
        storage::get_config(&env).ok_or(Error::NotInit)?;

        let result = storage::get_screening_result(&env, &invoice_hash)
            .ok_or(Error::ResultNotFound)?;

        let now = env.ledger().timestamp();
        let is_valid = now < result.expires_at
            && result.provider == provider
            && result.evidence_hash == evidence_hash
            && result.invoice_hash == invoice_hash;

        let seconds_until_expiry = if now < result.expires_at {
            (result.expires_at - now) as i64
        } else {
            0
        };

        Ok(ComplianceStatus {
            invoice_hash,
            status: result.status,
            is_valid,
            seconds_until_expiry,
        })
    }

    /// View: get the raw cached result for an invoice, if it exists.
    pub fn get_cached_result(env: Env, invoice_hash: BytesN<32>) -> Result<ScreeningResult, Error> {
        storage::get_config(&env).ok_or(Error::NotInit)?;
        storage::get_screening_result(&env, &invoice_hash).ok_or(Error::ResultNotFound)
    }
}

// Standard contract metadata (see docs/contract_metadata.md). The values come
// from Cargo metadata so they cannot drift from the package manifest.
soroban_sdk::contractmeta!(key = "name", val = env!("CARGO_PKG_NAME"));
soroban_sdk::contractmeta!(key = "version", val = env!("CARGO_PKG_VERSION"));
soroban_sdk::contractmeta!(
    key = "source",
    val = "https://github.com/StellarState/SS-contracts"
);
