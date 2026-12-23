use soroban_sdk::{Address, Env, Symbol, Vec};

use crate::types::{DistributionState, FeePromotion, FeeTier, StorageKey};

/// Ledgers below which a `Distribution` persistent entry's TTL is extended
/// (~7 days at 5s/ledger). Issue #128.
const TTL_THRESHOLD: u32 = 120_960;
/// Ledgers to extend a `Distribution` persistent entry's TTL to when bumped
/// (~30 days at 5s/ledger). Issue #128.
const TTL_EXTEND_TO: u32 = 518_400;

/// Extend the TTL of a distribution's persistent storage entry so it survives
/// ledger pruning across the full lifetime of a long-lived invoice fee
/// schedule. Issue #128.
pub fn extend_ttl(env: &Env, escrow: &Address, invoice_id: &Symbol) {
    env.storage().persistent().extend_ttl(
        &StorageKey::Distribution(escrow.clone(), invoice_id.clone()),
        TTL_THRESHOLD,
        TTL_EXTEND_TO,
    );
}

pub fn set_admin(env: &Env, admin: &Address) {
    env.storage().instance().set(&StorageKey::Admin, admin);
}

pub fn get_admin(env: &Env) -> Option<Address> {
    env.storage().instance().get(&StorageKey::Admin)
}

pub fn set_fee_recipient(env: &Env, fee_recipient: &Address) {
    env.storage()
        .instance()
        .set(&StorageKey::FeeRecipient, fee_recipient);
}

pub fn get_fee_recipient(env: &Env) -> Option<Address> {
    env.storage().instance().get(&StorageKey::FeeRecipient)
}

/// Whitelisted escrow contract address accessors (Issue #121).
pub fn set_escrow_contract(env: &Env, escrow_contract: &Address) {
    env.storage()
        .instance()
        .set(&StorageKey::EscrowContract, escrow_contract);
}

pub fn get_escrow_contract(env: &Env) -> Option<Address> {
    env.storage().instance().get(&StorageKey::EscrowContract)
}

/// Re-entrancy guard flag accessors (Issue #127).
///
/// The guard is set on entry to a guarded entrypoint and cleared on exit, so it
/// only ever needs to be observable *within* one invocation. It therefore lives
/// in temporary storage rather than instance storage (issue #492):
///
///   * a re-entrant call necessarily happens in the same ledger, and temporary
///     entries are alive for the whole of it, so the guard is fully effective
///     for the case it exists to catch;
///   * temporary entries are much cheaper than instance entries and are not
///     part of the archived contract instance that every invocation has to
///     load, so a flag that is meaningless between calls should not be paying
///     rent there;
///   * it is self-healing. If any path ever left the flag set, an instance flag
///     would brick every guarded entrypoint until an admin manually intervened,
///     because nothing would clear it. A temporary entry expires on its own.
///
/// Soroban rolls back all storage writes when an invocation returns an error,
/// so a guard set on a path that then fails is cleared either way.
pub fn is_locked(env: &Env) -> bool {
    env.storage()
        .temporary()
        .get(&StorageKey::Locked)
        .unwrap_or(false)
}

pub fn set_lock(env: &Env, locked: bool) {
    env.storage().temporary().set(&StorageKey::Locked, &locked);
}

pub fn get_distribution(
    env: &Env,
    escrow: &Address,
    invoice_id: &Symbol,
) -> Option<DistributionState> {
    let data = env.storage().persistent().get(&StorageKey::Distribution(
        escrow.clone(),
        invoice_id.clone(),
    ));
    if data.is_some() {
        extend_ttl(env, escrow, invoice_id);
    }
    data
}

pub fn set_distribution(
    env: &Env,
    escrow: &Address,
    invoice_id: &Symbol,
    state: &DistributionState,
) {
    env.storage().persistent().set(
        &StorageKey::Distribution(escrow.clone(), invoice_id.clone()),
        state,
    );
    extend_ttl(env, escrow, invoice_id);
}

// ==================== Role-based access control (Issue #182) ====================

#[allow(dead_code)]
pub fn get_role_admin(env: &Env, role: &Symbol) -> Option<Address> {
    env.storage()
        .instance()
        .get(&StorageKey::RoleAdmin(role.clone()))
}

pub fn has_role(env: &Env, role: &Symbol, account: &Address) -> bool {
    env.storage()
        .instance()
        .get(&StorageKey::RoleGrant(role.clone(), account.clone()))
        .unwrap_or(false)
}

#[allow(dead_code)]
pub fn set_role_grant(env: &Env, role: &Symbol, account: &Address, granted: bool) {
    let key = StorageKey::RoleGrant(role.clone(), account.clone());
    if granted {
        env.storage().instance().set(&key, &true);
    } else {
        env.storage().instance().remove(&key);
    }
}

#[allow(dead_code)]
pub fn get_fee_tiers(env: &Env) -> Option<Vec<FeeTier>> {
    env.storage().instance().get(&StorageKey::FeeTiers)
}

#[allow(dead_code)]
pub fn set_fee_tiers(env: &Env, tiers: &Vec<FeeTier>) {
    env.storage().instance().set(&StorageKey::FeeTiers, tiers);
}

pub fn get_fee_promotion(env: &Env) -> Option<FeePromotion> {
    env.storage().instance().get(&StorageKey::FeePromotion)
}

pub fn set_fee_promotion(env: &Env, promotion: &Option<FeePromotion>) {
    match promotion {
        Some(p) => env.storage().instance().set(&StorageKey::FeePromotion, p),
        None => env.storage().instance().remove(&StorageKey::FeePromotion),
    }
}

pub fn get_investor_bonus_bps(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&StorageKey::InvestorBonusBps)
        .unwrap_or(0)
}

pub fn set_investor_bonus_bps(env: &Env, bonus_bps: u32) {
    env.storage()
        .instance()
        .set(&StorageKey::InvestorBonusBps, &bonus_bps);
}

/// Attributed reserves (Issue #702).
///
/// `TokenReserved` is the part of the contract's balance of a token that is
/// earmarked for pending invoice payouts; `InvoiceReserve` is each invoice's
/// share of it. Unreserved balance is the only part that may be refunded as
/// surplus or swept as dust.
pub fn get_token_reserved(env: &Env, token: &Address) -> i128 {
    env.storage()
        .persistent()
        .get(&StorageKey::TokenReserved(token.clone()))
        .unwrap_or(0)
}

pub fn get_invoice_reserve(
    env: &Env,
    escrow: &Address,
    token: &Address,
    invoice_id: &Symbol,
) -> i128 {
    env.storage()
        .persistent()
        .get(&StorageKey::InvoiceReserve(
            escrow.clone(),
            token.clone(),
            invoice_id.clone(),
        ))
        .unwrap_or(0)
}

fn set_reserves(
    env: &Env,
    escrow: &Address,
    token: &Address,
    invoice_id: &Symbol,
    invoice_reserve: i128,
    token_reserved: i128,
) {
    let invoice_key = StorageKey::InvoiceReserve(escrow.clone(), token.clone(), invoice_id.clone());
    let token_key = StorageKey::TokenReserved(token.clone());
    env.storage()
        .persistent()
        .set(&invoice_key, &invoice_reserve);
    env.storage().persistent().set(&token_key, &token_reserved);
    env.storage()
        .persistent()
        .extend_ttl(&invoice_key, TTL_THRESHOLD, TTL_EXTEND_TO);
    env.storage()
        .persistent()
        .extend_ttl(&token_key, TTL_THRESHOLD, TTL_EXTEND_TO);
}

/// Earmark `amount` of `token` for one invoice.
pub fn add_invoice_reserve(
    env: &Env,
    escrow: &Address,
    token: &Address,
    invoice_id: &Symbol,
    amount: i128,
) -> Option<()> {
    let invoice_reserve =
        get_invoice_reserve(env, escrow, token, invoice_id).checked_add(amount)?;
    let token_reserved = get_token_reserved(env, token).checked_add(amount)?;
    set_reserves(
        env,
        escrow,
        token,
        invoice_id,
        invoice_reserve,
        token_reserved,
    );
    Some(())
}

/// Release up to `amount` of an invoice's reserve (never below zero) and
/// return how much was released.
pub fn release_invoice_reserve(
    env: &Env,
    escrow: &Address,
    token: &Address,
    invoice_id: &Symbol,
    amount: i128,
) -> i128 {
    let invoice_reserve = get_invoice_reserve(env, escrow, token, invoice_id);
    let released = if amount < invoice_reserve {
        amount
    } else {
        invoice_reserve
    };
    if released > 0 {
        let token_reserved = get_token_reserved(env, token);
        set_reserves(
            env,
            escrow,
            token,
            invoice_id,
            invoice_reserve - released,
            token_reserved - released,
        );
    }
    released
}
