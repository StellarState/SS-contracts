//! Admin storage and authorization helpers.
//!
//! The admin is kept in instance storage under a key chosen by the contract,
//! so each contract keeps its own `DataKey`/`StorageKey` layout.

use soroban_sdk::{Address, Env, IntoVal, Val};

/// Returned by [`require`] when no admin has been stored yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdminError {
    NotInitialized,
}

/// Stores `admin` under `key`.
pub fn set<K: IntoVal<Env, Val>>(env: &Env, key: &K, admin: &Address) {
    env.storage().instance().set(key, admin);
}

/// Reads the admin stored under `key`.
pub fn get<K: IntoVal<Env, Val>>(env: &Env, key: &K) -> Option<Address> {
    env.storage().instance().get(key)
}

/// Loads the admin and requires its authorization. Returns the admin address.
pub fn require<K: IntoVal<Env, Val>>(env: &Env, key: &K) -> Result<Address, AdminError> {
    let admin = get(env, key).ok_or(AdminError::NotInitialized)?;
    admin.require_auth();
    Ok(admin)
}
