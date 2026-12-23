//! Error types for the compliance screening result cache contract.
use soroban_sdk::contracterror;

/// Errors that can occur during compliance screening operations.
#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    /// Contract has already been initialized.
    AlreadyInit = 1,
    /// Contract has not been initialized.
    NotInit = 2,
    /// Caller is not the authorized admin or reviewer.
    Unauthorized = 3,
    /// Screening result not found for the given invoice.
    ResultNotFound = 4,
    /// Cached result has expired and cannot be used.
    ResultExpired = 5,
    /// Evidence hash does not match cached result.
    EvidenceMismatch = 6,
    /// Screening provider does not match cached result.
    ProviderMismatch = 7,
    /// Invoice hash mismatch: cannot reuse cache across different invoices.
    InvoiceMismatch = 8,
    /// Caller is not authorized to update screening results.
    NotAuthorized = 9,
}
