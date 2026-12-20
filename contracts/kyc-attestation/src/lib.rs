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
