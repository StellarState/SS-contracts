//! Invoice NAV oracle (#665).
//!
//! Computes the fair value of one invoice fraction from three inputs and stores
//! the latest value for floor pricing and health scores.
//!
//! ```text
//! gross        = principal_per_fraction + outstanding_yield
//! time_bps     = min(days_to_maturity * 2, 5_000)
//! discount_bps = credit_tier_discount_bps + time_bps
//! nav          = gross * (10_000 - discount_bps) / 10_000   (rounded down)
//! ```
//!
//! A stored NAV is flagged stale once it is older than one hour.

#![no_std]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, Address, BytesN, Env, Symbol,
};

const SECONDS_PER_DAY: u64 = 86_400;
const BPS: i128 = 10_000;
/// Time discount per day to maturity, in basis points.
const DAILY_TIME_DISCOUNT_BPS: u64 = 2;
const MAX_TIME_DISCOUNT_BPS: u64 = 5_000;
/// Highest credit tier discount a term may carry, in basis points.
const MAX_CREDIT_DISCOUNT_BPS: u32 = 5_000;
/// A NAV older than this many seconds is stale.
pub const STALE_AFTER_SECONDS: u64 = 3_600;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    Admin,
    Operator,
    Terms(BytesN<32>),
    Nav(BytesN<32>),
}

/// Inputs to the NAV formula for one invoice.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvoiceTerms {
    pub principal_per_fraction: i128,
    pub outstanding_yield: i128,
    pub maturity: u64,
    pub credit_tier_discount_bps: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NavComputation {
    pub nav_per_fraction: i128,
    pub outstanding_yield: i128,
    pub days_to_maturity: u64,
    pub credit_tier_discount_bps: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NavRecord {
    pub nav_per_fraction: i128,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NavInfo {
    pub nav_per_fraction: i128,
    pub age_seconds: u64,
    pub stale: bool,
}

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    InvalidTerms = 3,
    InvoiceNotFound = 4,
    NavNotRecorded = 5,
    Overflow = 6,
}

#[contract]
pub struct InvoiceNavOracle;

fn load<T: soroban_sdk::TryFromVal<Env, soroban_sdk::Val>>(
    env: &Env,
    key: &DataKey,
    missing: Error,
) -> Result<T, Error> {
    env.storage().persistent().get(key).ok_or(missing)
}

fn compute(env: &Env, terms: &InvoiceTerms) -> Result<NavComputation, Error> {
    let now = env.ledger().timestamp();
    let days_to_maturity = terms.maturity.saturating_sub(now) / SECONDS_PER_DAY;
    let time_bps = days_to_maturity
        .saturating_mul(DAILY_TIME_DISCOUNT_BPS)
        .min(MAX_TIME_DISCOUNT_BPS);
    let discount_bps = terms.credit_tier_discount_bps as i128 + time_bps as i128;
    let gross = terms
        .principal_per_fraction
        .checked_add(terms.outstanding_yield)
        .ok_or(Error::Overflow)?;
    let nav = gross
        .checked_mul(BPS - discount_bps)
        .ok_or(Error::Overflow)?
        / BPS;
    Ok(NavComputation {
        nav_per_fraction: nav,
        outstanding_yield: terms.outstanding_yield,
        days_to_maturity,
        credit_tier_discount_bps: terms.credit_tier_discount_bps,
    })
}

#[contractimpl]
impl InvoiceNavOracle {
    pub fn initialize(env: Env, admin: Address, operator: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Operator, &operator);
        Ok(())
    }

    /// Admin-only: record the NAV inputs of an invoice.
    pub fn set_invoice_terms(
        env: Env,
        invoice_id: BytesN<32>,
        terms: InvoiceTerms,
    ) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();
        if terms.principal_per_fraction <= 0
            || terms.outstanding_yield < 0
            || terms.credit_tier_discount_bps > MAX_CREDIT_DISCOUNT_BPS
        {
            return Err(Error::InvalidTerms);
        }
        env.storage()
            .persistent()
            .set(&DataKey::Terms(invoice_id), &terms);
        Ok(())
    }

    /// The NAV per fraction right now and the inputs it was computed from.
    pub fn compute_nav(env: Env, invoice_id: BytesN<32>) -> Result<NavComputation, Error> {
        let terms: InvoiceTerms = load(&env, &DataKey::Terms(invoice_id), Error::InvoiceNotFound)?;
        compute(&env, &terms)
    }

    /// Operator-only: compute the NAV and store it as the latest value.
    pub fn update_nav(env: Env, invoice_id: BytesN<32>) -> Result<i128, Error> {
        let operator: Address = env
            .storage()
            .instance()
            .get(&DataKey::Operator)
            .ok_or(Error::NotInitialized)?;
        operator.require_auth();
        let terms: InvoiceTerms = load(
            &env,
            &DataKey::Terms(invoice_id.clone()),
            Error::InvoiceNotFound,
        )?;
        let computed = compute(&env, &terms)?;
        let now = env.ledger().timestamp();
        env.storage().persistent().set(
            &DataKey::Nav(invoice_id.clone()),
            &NavRecord {
                nav_per_fraction: computed.nav_per_fraction,
                updated_at: now,
            },
        );
        env.events().publish(
            (Symbol::new(&env, "NAVUpdated"), invoice_id),
            (computed.nav_per_fraction, now),
        );
        Ok(computed.nav_per_fraction)
    }

    /// The stored NAV, its age in seconds and whether it is stale (older than
    /// one hour; exactly one hour is still fresh).
    pub fn get_nav(env: Env, invoice_id: BytesN<32>) -> Result<NavInfo, Error> {
        let record: NavRecord = load(&env, &DataKey::Nav(invoice_id), Error::NavNotRecorded)?;
        let age_seconds = env.ledger().timestamp().saturating_sub(record.updated_at);
        Ok(NavInfo {
            nav_per_fraction: record.nav_per_fraction,
            age_seconds,
            stale: age_seconds > STALE_AFTER_SECONDS,
        })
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
