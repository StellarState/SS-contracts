//! KYC attestation contract for StellarSettle.
//!
//! Stores verified credential *hashes* for wallets, allowing the invoice and
//! investment contracts to check KYC status on-chain without ever exposing
//! personal data. The raw identity document never touches the ledger; only the
//! 32-byte SHA-256 hash of the off-chain credential is recorded.
//!
//! # Roles
//! * **Oracle** – the platform's KYC service account; the only address allowed
//!   to call [`attest`] and [`revoke`].
//!
//! # Public interface
//! | Function | Description |
//! |---|---|
//! | `initialize(oracle)` | One-time setup; records the oracle address. |
//! | `attest(wallet, credential_hash, expiry_ledger)` | Oracle attests KYC for a wallet. |
//! | `revoke(wallet)` | Oracle immediately invalidates an attestation. |
//! | `is_verified(wallet)` | Returns `true` iff the wallet has a live, unexpired, non-revoked attestation. |
//! | `get_attestation(wallet)` | Returns `(credential_hash, attested_ledger, expiry_ledger)`. |
//! | `get_oracle()` | Returns the configured oracle address. |

#![no_std]

mod errors;
mod events;
mod storage;
mod types;

pub use errors::Error;
pub use types::{Attestation, StorageKey};

use soroban_sdk::{contract, contractimpl, Address, BytesN, Env, String};

/// Reject the zero address (all-zero 32-byte Ed25519 key).
fn ensure_non_zero_address(env: &Env, address: &Address) -> Result<(), Error> {
    let zero_str = String::from_str(
        env,
        "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF",
    );
    let zero = Address::from_string(&zero_str);
    if *address == zero {
        return Err(Error::InvalidAddress);
    }
    Ok(())
//! KYC attestation contract (#734).
//!
//! A platform KYC oracle attests that a wallet passed verification by storing a
//! hash of the credential and the ledger the attestation expires at. Other
//! contracts call `is_verified` before accepting an investment; no personal
//! data is stored, only the credential hash.
//!
//! An attestation is valid through its `expiry_ledger` (inclusive).

#![no_std]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, Address, BytesN, Env, Symbol,
};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    Oracle,
    Attestation(Address),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Attestation {
    pub credential_hash: BytesN<32>,
    pub attested_ledger: u32,
    pub expiry_ledger: u32,
}

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    InvalidExpiry = 3,
    NotAttested = 4,
}

#[contract]
pub struct KycAttestation;

#[contractimpl]
impl KycAttestation {
    // ── Initialisation ────────────────────────────────────────────────────────

    /// One-time setup. Records the KYC oracle address that is exclusively
    /// allowed to call `attest` and `revoke`.
    ///
    /// # Errors
    /// * [`Error::AlreadyInit`]  – called more than once.
    /// * [`Error::InvalidAddress`] – `oracle` is the zero address.
    pub fn initialize(env: Env, oracle: Address) -> Result<(), Error> {
        ensure_non_zero_address(&env, &oracle)?;
        if storage::get_oracle(&env).is_some() {
            return Err(Error::AlreadyInit);
        }
        oracle.require_auth();
        storage::set_oracle(&env, &oracle);
        Ok(())
    }

    // ── Oracle-only mutations ─────────────────────────────────────────────────

    /// Record (or renew) a KYC attestation for `wallet`.
    ///
    /// Calling `attest` on a wallet that already has a live attestation
    /// *replaces* it with the new data (re-attestation / credential rotation).
    ///
    /// # Arguments
    /// * `oracle` – must match the configured oracle address.
    /// * `wallet` – the investor's on-chain account.
    /// * `credential_hash` – 32-byte hash of the off-chain KYC credential.
    /// * `expiry_ledger` – ledger sequence at which the attestation expires;
    ///   must be strictly greater than the current ledger.
    ///
    /// # Errors
    /// * [`Error::NotInit`] – contract not yet initialised.
    /// * [`Error::Unauthorized`] – `oracle` does not match the stored oracle.
    /// * [`Error::InvalidAddress`] – `wallet` is the zero address.
    /// * [`Error::InvalidExpiry`] – `expiry_ledger` ≤ current ledger.
    ///
    /// # Events
    /// Emits [`WalletAttested`](events::wallet_attested).
    pub fn attest(
        env: Env,
        oracle: Address,
fn oracle(env: &Env) -> Result<Address, Error> {
    env.storage()
        .instance()
        .get(&DataKey::Oracle)
        .ok_or(Error::NotInitialized)
}

#[contractimpl]
impl KycAttestation {
    /// Sets the KYC oracle, the only address allowed to attest and revoke.
    pub fn initialize(env: Env, oracle: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Oracle) {
            return Err(Error::AlreadyInitialized);
        }
        oracle.require_auth();
        env.storage().instance().set(&DataKey::Oracle, &oracle);
        Ok(())
    }

    /// Oracle-only: stores (or replaces) the attestation of `wallet`. The expiry
    /// must be a future ledger.
    pub fn attest(
        env: Env,
        wallet: Address,
        credential_hash: BytesN<32>,
        expiry_ledger: u32,
    ) -> Result<(), Error> {
        let stored_oracle = storage::get_oracle(&env).ok_or(Error::NotInit)?;
        if oracle != stored_oracle {
            return Err(Error::Unauthorized);
        }
        oracle.require_auth();
        ensure_non_zero_address(&env, &wallet)?;

        let current_ledger = env.ledger().sequence();
        if expiry_ledger <= current_ledger {
            return Err(Error::InvalidExpiry);
        }

        let attested_ledger = current_ledger;
        let record = Attestation {
            credential_hash: credential_hash.clone(),
            attested_ledger,
            expiry_ledger,
            revoked: false,
        };
        storage::set_attestation(&env, &wallet, &record);

        events::wallet_attested(
            &env,
            &wallet,
            &credential_hash,
            attested_ledger,
            expiry_ledger,
        oracle(&env)?.require_auth();
        let now = env.ledger().sequence();
        if expiry_ledger <= now {
            return Err(Error::InvalidExpiry);
        }
        env.storage().persistent().set(
            &DataKey::Attestation(wallet.clone()),
            &Attestation {
                credential_hash: credential_hash.clone(),
                attested_ledger: now,
                expiry_ledger,
            },
        );
        env.events().publish(
            (Symbol::new(&env, "WalletAttested"), wallet),
            (credential_hash, expiry_ledger),
        );
        Ok(())
    }

    /// Oracle-only: immediately invalidate `wallet`'s attestation.
    ///
    /// After this call, [`is_verified`] returns `false` for `wallet`
    /// regardless of the recorded expiry.
    ///
    /// # Errors
    /// * [`Error::NotInit`] – contract not yet initialised.
    /// * [`Error::Unauthorized`] – `oracle` does not match the stored oracle.
    /// * [`Error::InvalidAddress`] – `wallet` is the zero address.
    /// * [`Error::NotAttested`] – no attestation record exists for `wallet`.
    ///
    /// # Events
    /// Emits [`AttestationRevoked`](events::attestation_revoked).
    pub fn revoke(env: Env, oracle: Address, wallet: Address) -> Result<(), Error> {
        let stored_oracle = storage::get_oracle(&env).ok_or(Error::NotInit)?;
        if oracle != stored_oracle {
            return Err(Error::Unauthorized);
        }
        oracle.require_auth();
        ensure_non_zero_address(&env, &wallet)?;

        let mut record = storage::get_attestation(&env, &wallet).ok_or(Error::NotAttested)?;
        record.revoked = true;
        storage::set_attestation(&env, &wallet, &record);

        let revoked_at_ledger = env.ledger().sequence();
        events::attestation_revoked(&env, &wallet, revoked_at_ledger);
        Ok(())
    }

    // ── View functions ────────────────────────────────────────────────────────

    /// Returns `true` iff the wallet has a valid, unexpired, non-revoked
    /// KYC attestation.
    ///
    /// This is the primary hook for the invoice and investment contracts.
    /// No auth required – callable by anyone (including cross-contract calls).
    pub fn is_verified(env: Env, wallet: Address) -> bool {
        match storage::get_attestation(&env, &wallet) {
            None => false,
            Some(record) => !record.revoked && env.ledger().sequence() < record.expiry_ledger,
        }
    }

    /// Returns the full attestation record for `wallet`.
    ///
    /// # Returns
    /// `(credential_hash, attested_ledger, expiry_ledger)`
    ///
    /// # Errors
    /// * [`Error::NotInit`] – contract not yet initialised.
    /// * [`Error::NotAttested`] – no attestation record exists for `wallet`.
    pub fn get_attestation(env: Env, wallet: Address) -> Result<(BytesN<32>, u32, u32), Error> {
        storage::get_oracle(&env).ok_or(Error::NotInit)?;
        let record = storage::get_attestation(&env, &wallet).ok_or(Error::NotAttested)?;
        Ok((
            record.credential_hash,
            record.attested_ledger,
            record.expiry_ledger,
        ))
    }

    /// Returns the configured KYC oracle address.
    ///
    /// # Errors
    /// * [`Error::NotInit`] – contract not yet initialised.
    pub fn get_oracle(env: Env) -> Result<Address, Error> {
        storage::get_oracle(&env).ok_or(Error::NotInit)
    }
}

    /// True while the wallet has an attestation that has not expired or been
    /// revoked.
    pub fn is_verified(env: Env, wallet: Address) -> bool {
        match env
            .storage()
            .persistent()
            .get::<_, Attestation>(&DataKey::Attestation(wallet))
        {
            Some(attestation) => env.ledger().sequence() <= attestation.expiry_ledger,
            None => false,
        }
    }

    /// Oracle-only: invalidates the attestation of `wallet` immediately.
    pub fn revoke(env: Env, wallet: Address) -> Result<(), Error> {
        oracle(&env)?.require_auth();
        let key = DataKey::Attestation(wallet.clone());
        if !env.storage().persistent().has(&key) {
            return Err(Error::NotAttested);
        }
        env.storage().persistent().remove(&key);
        env.events().publish(
            (Symbol::new(&env, "AttestationRevoked"), wallet),
            env.ledger().sequence(),
        );
        Ok(())
    }

    /// The stored attestation of `wallet`, including expired ones until they are
    /// replaced or revoked.
    pub fn get_attestation(env: Env, wallet: Address) -> Result<Attestation, Error> {
        env.storage()
            .persistent()
            .get(&DataKey::Attestation(wallet))
            .ok_or(Error::NotAttested)
    }
}

// Standard contract metadata (see docs/contract_metadata.md).
soroban_sdk::contractmeta!(key = "name", val = env!("CARGO_PKG_NAME"));
soroban_sdk::contractmeta!(key = "version", val = env!("CARGO_PKG_VERSION"));
soroban_sdk::contractmeta!(
    key = "source",
    val = "https://github.com/StellarState/SS-contracts"
);

#[cfg(test)]
mod test;
