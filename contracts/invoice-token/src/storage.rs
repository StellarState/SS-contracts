//! Storage helpers for balances, metadata, allowances, fees, roles, nonces, and history.

use soroban_sdk::{Address, Symbol, Vec};

use crate::types::{AllowanceData, OwnershipHistoryRecord, StorageKey, TokenMetadata};

/// Longest allowance window retained without restoration (~180 days at 5s/ledger).
///
/// Longer advertised windows are accepted, but the entry's TTL is capped at
/// this distance and a client must restore the entry before using the still
/// logically-live allowance after archival. Restoration keeps the stored amount
/// and expiration ledger; those values, not TTL, decide authorization.
pub const MAX_SUPPORTED_ALLOWANCE_WINDOW: u32 = 3_110_400;
/// Refresh an entry whenever its remaining TTL is even one ledger short of
/// the supported window, so retained state never outlives the advertised grant.
const ALLOWANCE_TTL_REFRESH_MARGIN: u32 = 1;

/// Refresh persistent state for a logically-live allowance using relative TTL
/// distances. `extend_ttl` takes distances from the current ledger, not an
/// absolute live-until ledger, so passing `expiration_ledger` directly would be
/// invalid. The target is clamped to the supported window and to the network
/// maximum; clients must restore longer-lived grants after archival.
fn refresh_allowance_ttl(env: &soroban_sdk::Env, key: &StorageKey, expiration_ledger: u32) {
    let current_ledger = env.ledger().sequence();
    if expiration_ledger <= current_ledger {
        return;
    }
    let window = expiration_ledger - current_ledger;
    let extend_to = window
        .min(MAX_SUPPORTED_ALLOWANCE_WINDOW)
        .min(env.storage().max_ttl());
    if extend_to == 0 {
        return;
    }
    let threshold = extend_to.saturating_sub(ALLOWANCE_TTL_REFRESH_MARGIN);
    env.storage()
        .persistent()
        .extend_ttl(key, threshold, extend_to);
}

/// Load token metadata from instance storage.
pub fn get_metadata(env: &soroban_sdk::Env) -> Option<TokenMetadata> {
    env.storage().instance().get(&StorageKey::Metadata)
}

/// Save token metadata to instance storage.
pub fn set_metadata(env: &soroban_sdk::Env, meta: &TokenMetadata) {
    env.storage().instance().set(&StorageKey::Metadata, meta);
}

/// Load total supply from instance storage.
pub fn get_total_supply(env: &soroban_sdk::Env) -> i128 {
    env.storage()
        .instance()
        .get(&StorageKey::TotalSupply)
        .unwrap_or(0)
}

/// Save total supply to instance storage.
pub fn set_total_supply(env: &soroban_sdk::Env, amount: i128) {
    env.storage()
        .instance()
        .set(&StorageKey::TotalSupply, &amount);
}

/// Get balance for an address (persistent storage).
/// Auto-extends the storage key TTL on access to prevent expiration during active use.
pub fn get_balance(env: &soroban_sdk::Env, addr: &Address) -> i128 {
    let key = StorageKey::Balance(addr.clone());
    let balance = env.storage().persistent().get(&key).unwrap_or(0);
    bump_account(env, addr);
    balance
}

/// Retention policy (#698): an account's balance and its freeze restriction are
/// refreshed together, so an active claim and its compliance metadata never
/// need restoration at different times. Each entry is only extended when it
/// exists, extension never shortens a lifetime, and it changes neither balances
/// nor total supply. A restriction that is archived is not read as "not
/// frozen": reading archived persistent state fails until it is restored, so
/// transfer and burn guards cannot treat unavailable metadata as permission.
/// Clients restore the `Frozen` key together with the `Balance` key.
fn bump_account(env: &soroban_sdk::Env, addr: &Address) {
    let current_ledger = env.ledger().sequence();
    for key in [
        StorageKey::Balance(addr.clone()),
        StorageKey::Frozen(addr.clone()),
    ] {
        if env.storage().persistent().has(&key) {
            env.storage().persistent().extend_ttl(
                &key,
                current_ledger + 1_000,
                current_ledger + 1_000,
            );
        }
    }
}

/// Set balance for an address (persistent storage).
pub fn set_balance(env: &soroban_sdk::Env, addr: &Address, amount: i128) {
    if amount == 0 {
        env.storage()
            .persistent()
            .remove(&StorageKey::Balance(addr.clone()));
    } else {
        env.storage()
            .persistent()
            .set(&StorageKey::Balance(addr.clone()), &amount);
    }
}

/// Check whether an account is frozen.
pub fn is_account_frozen(env: &soroban_sdk::Env, account: &Address) -> bool {
    let frozen: Option<bool> = env
        .storage()
        .persistent()
        .get(&StorageKey::Frozen(account.clone()));
    if frozen.is_some() {
        bump_account(env, account);
    }
    frozen.unwrap_or(false)
}

/// Update an account's frozen state, removing unrestricted entries from storage.
pub fn set_account_frozen(env: &soroban_sdk::Env, account: &Address, frozen: bool) {
    let key = StorageKey::Frozen(account.clone());
    if frozen {
        env.storage().persistent().set(&key, &true);
        bump_account(env, account);
    } else {
        env.storage().persistent().remove(&key);
    }
}

/// Get allowance (from, spender). Returns 0 if expired or not set.
pub fn get_allowance(
    env: &soroban_sdk::Env,
    from: &Address,
    spender: &Address,
    current_ledger: u32,
) -> i128 {
    let key = StorageKey::Allowance(from.clone(), spender.clone());
    let data: Option<AllowanceData> = env.storage().persistent().get(&key);
    match data {
        Some(a) if a.expiration_ledger >= current_ledger => a.amount,
        _ => 0,
    }
}

/// Set allowance (from, spender) -> (amount, expiration_ledger).
/// Removes the key when amount is 0 to save persistent storage.
pub fn set_allowance(
    env: &soroban_sdk::Env,
    from: &Address,
    spender: &Address,
    amount: i128,
    expiration_ledger: u32,
) {
    let key = StorageKey::Allowance(from.clone(), spender.clone());
    if amount == 0 {
        env.storage().persistent().remove(&key);
    } else {
        env.storage().persistent().set(
            &key,
            &AllowanceData {
                amount,
                expiration_ledger,
            },
        );
        refresh_allowance_ttl(env, &key, expiration_ledger);
    }
}

/// Get raw allowance data (for decreasing allowance on transfer_from/burn_from).
pub fn get_allowance_data(
    env: &soroban_sdk::Env,
    from: &Address,
    spender: &Address,
) -> Option<AllowanceData> {
    let key = StorageKey::Allowance(from.clone(), spender.clone());
    let data: Option<AllowanceData> = env.storage().persistent().get(&key);
    if let Some(ref allowance) = data {
        refresh_allowance_ttl(env, &key, allowance.expiration_ledger);
    }
    data
}

// ==================== Fee (Issue #113) ====================

/// Get fee basis points from instance storage. Returns 0 if not set.
pub fn get_fee_bps(env: &soroban_sdk::Env) -> i128 {
    env.storage()
        .instance()
        .get(&StorageKey::FeeBps)
        .unwrap_or(0)
}

/// Save fee basis points to instance storage.
pub fn set_fee_bps(env: &soroban_sdk::Env, bps: i128) {
    env.storage().instance().set(&StorageKey::FeeBps, &bps);
}

// ==================== Role Admin (Issue #108) ====================

/// Get the admin address for a specific role. Returns None if unset.
pub fn get_role_admin(env: &soroban_sdk::Env, role: &Symbol) -> Option<Address> {
    env.storage()
        .instance()
        .get(&StorageKey::RoleAdmin(role.clone()))
}

/// Set the admin address for a specific role.
pub fn set_role_admin(env: &soroban_sdk::Env, role: &Symbol, admin: &Address) {
    env.storage()
        .instance()
        .set(&StorageKey::RoleAdmin(role.clone()), admin);
}

/// Check whether `account` has been granted `role`.
pub fn has_role(env: &soroban_sdk::Env, role: &Symbol, account: &Address) -> bool {
    env.storage()
        .instance()
        .get(&StorageKey::RoleGrant(role.clone(), account.clone()))
        .unwrap_or(false)
}

/// Grant or revoke `role` for `account`.
pub fn set_role_grant(env: &soroban_sdk::Env, role: &Symbol, account: &Address, granted: bool) {
    let key = StorageKey::RoleGrant(role.clone(), account.clone());
    if granted {
        env.storage().instance().set(&key, &true);
    } else {
        env.storage().instance().remove(&key);
    }
}

// ==================== Nonce (Issue #106) ====================

/// Get the current nonce for an address. Starts at 0.
pub fn get_nonce(env: &soroban_sdk::Env, addr: &Address) -> u64 {
    env.storage()
        .persistent()
        .get(&StorageKey::Nonce(addr.clone()))
        .unwrap_or(0u64)
}

/// Increment and return the new nonce for an address.
#[allow(dead_code)]
pub fn increment_nonce(env: &soroban_sdk::Env, addr: &Address) -> u64 {
    let current = get_nonce(env, addr);
    let new_nonce = current + 1;
    env.storage()
        .persistent()
        .set(&StorageKey::Nonce(addr.clone()), &new_nonce);
    new_nonce
}

// ==================== Ownership History (Issue #111) ====================

/// Get the full ownership history for an address. Returns empty Vec if none.
pub fn get_token_history(env: &soroban_sdk::Env, addr: &Address) -> Vec<OwnershipHistoryRecord> {
    env.storage()
        .persistent()
        .get(&StorageKey::History(addr.clone()))
        .unwrap_or_else(|| soroban_sdk::Vec::new(env))
}

/// Append an ownership history record for an address.
pub fn append_token_history(
    env: &soroban_sdk::Env,
    addr: &Address,
    record: &OwnershipHistoryRecord,
) {
    let key = StorageKey::History(addr.clone());
    let mut history: Vec<OwnershipHistoryRecord> = env
        .storage()
        .persistent()
        .get(&key)
        .unwrap_or_else(|| soroban_sdk::Vec::new(env));
    history.push_back(record.clone());
    env.storage().persistent().set(&key, &history);
}

// ==================== Allowance Expiration Extension ====================

/// Extend the expiration ledger of an existing allowance in place, leaving its amount untouched.
pub fn extend_allowance_expiration(
    env: &soroban_sdk::Env,
    from: &Address,
    spender: &Address,
    new_expiration_ledger: u32,
) {
    let key = StorageKey::Allowance(from.clone(), spender.clone());
    if let Some(mut data) = env.storage().persistent().get::<_, AllowanceData>(&key) {
        data.expiration_ledger = new_expiration_ledger;
        env.storage().persistent().set(&key, &data);
        refresh_allowance_ttl(env, &key, new_expiration_ledger);
    }
}
