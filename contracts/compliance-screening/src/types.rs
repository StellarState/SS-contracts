//! Data types for the compliance screening result cache contract.

use soroban_sdk::{contracttype, Address, BytesN};

/// Compliance screening approval status.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ApprovalStatus {
    /// Screening approved / passed compliance.
    Approved = 0,
    /// Screening denied / failed compliance.
    Denied = 1,
    /// Screening pending / inconclusive.
    Pending = 2,
}

/// Storage key enum for instance and persistent storage.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StorageKey {
    /// Instance: global config (admin, reviewer).
    Config,
    /// Instance: initialization flag.
    Initialized,
    /// Persistent: screening result cache by invoice hash.
    ScreeningResult(BytesN<32>),
}

/// Global configuration.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    /// Admin authorized to manage reviewers and configure the contract.
    pub admin: Address,
    /// Reviewer authorized to update screening results.
    pub reviewer: Address,
}

/// Cached compliance screening result for an invoice.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScreeningResult {
    /// Hash of the screened invoice (prevents cache reuse across invoices).
    pub invoice_hash: BytesN<32>,
    /// Compliance provider that performed the screening.
    pub provider: Address,
    /// Hash of supporting evidence.
    pub evidence_hash: BytesN<32>,
    /// Screening approval status.
    pub status: ApprovalStatus,
    /// Ledger timestamp when result was cached.
    pub cached_at: u64,
    /// Ledger timestamp when result expires.
    pub expires_at: u64,
}

/// Compliance status view combining invoice metadata with approval status.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ComplianceStatus {
    /// Invoice hash being checked.
    pub invoice_hash: BytesN<32>,
    /// Current approval status (or error if expired/mismatched).
    pub status: ApprovalStatus,
    /// Whether the cached result is still valid.
    pub is_valid: bool,
    /// Seconds remaining before expiry (0 if expired).
    pub seconds_until_expiry: i64,
}
