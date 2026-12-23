#![no_std]
#![allow(clippy::duplicated_attributes)]
#![allow(dead_code)]
#![allow(
    deprecated,
    unused_variables,
    unused_mut,
    dead_code,
    clippy::too_many_arguments,
    clippy::needless_borrows_for_generic_args,
    clippy::len_zero,
    clippy::collapsible_if,
    clippy::unnecessary_cast,
    clippy::implicit_saturating_sub
)]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, Address, BytesN, Env, Symbol, Vec,
};

pub const HOUR: u64 = 3_600;
pub const FOUR_HOURS: u64 = 14_400;
pub const DAY: u64 = 86_400;

#[derive(Clone)]
#[contracttype]
enum DataKey {
    Admin,
    Publisher(Address),
    Observations(BytesN<32>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[contracttype]
pub struct Observation {
    pub price: i128,
    pub recorded_at: u64,
}

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    InvalidPrice = 3,
    InvalidWindow = 4,
    InsufficientObservations = 5,
    Overflow = 6,
    /// The newest observation is older than the requested window.
    StaleData = 7,
}

#[contract]
pub struct TwapOracle;

#[contractimpl]
impl TwapOracle {
    /// Initialises the contract and records the admin address.
    ///
    /// Must be called before any other state-mutating function.
    /// Returns `AlreadyInitialized` if called a second time.
    pub fn initialize(env: Env, admin: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        Ok(())
    }

    /// Registers `publisher` as an authorised price-recording operator.
    ///
    /// Only the admin may call this function.
    /// Returns `NotInitialized` when called before `initialize`.
    pub fn add_publisher(env: Env, publisher: Address) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();
        env.storage()
            .persistent()
            .set(&DataKey::Publisher(publisher), &true);
        Ok(())
    }

    /// Removes `publisher` from the set of authorised recording operators.
    ///
    /// Only the admin may call this function.  After revocation the address
    /// cannot append new observations or emit `TWAPUpdated`.
    /// Returns `NotInitialized` when called before `initialize`.
    pub fn remove_publisher(env: Env, publisher: Address) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();
        env.storage()
            .persistent()
            .remove(&DataKey::Publisher(publisher));
        Ok(())
    }

    /// Returns `true` if `publisher` is currently registered.
    pub fn is_publisher(env: Env, publisher: Address) -> bool {
        env.storage()
            .persistent()
            .get::<_, bool>(&DataKey::Publisher(publisher))
            .unwrap_or(false)
    }

    /// Records a timestamped price observation for `invoice_id`.
    ///
    /// `caller` must be a registered publisher and must authorise this call.
    ///
    /// Returns:
    /// - `NotInitialized`      – contract has not been initialised yet.
    /// - `UnauthorizedPublisher` – `caller` is not a registered publisher.
    /// - `InvalidPrice`        – `price` is zero or negative.
    ///
    /// Rejected calls leave the existing observation vector and any derived
    /// TWAP unchanged.
    pub fn record_price(
        env: Env,
        caller: Address,
        invoice_id: BytesN<32>,
        price: i128,
    ) -> Result<(), Error> {
        // 1. Gate on initialisation before touching any other state.
        if !env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::NotInitialized);
        }

        // 2. Authenticate the caller as a registered publisher.
        let registered: bool = env
            .storage()
            .persistent()
            .get::<_, bool>(&DataKey::Publisher(caller.clone()))
            .unwrap_or(false);
        if !registered {
            return Err(Error::UnauthorizedPublisher);
        }
        caller.require_auth();

        // 3. Validate the price.
        if price <= 0 {
            return Err(Error::InvalidPrice);
        }

        // 4. Prune stale observations and append the new one.
        let now = env.ledger().timestamp();
        let key = DataKey::Observations(invoice_id.clone());
        let old: Vec<Observation> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or(Vec::new(&env));
        // Keep every observation inside the 24-hour window plus the newest one
        // at or before its start: that predecessor prices the interval until the
        // first in-window observation. Anything older is redundant.
        let window_start = now.saturating_sub(DAY);
        let mut predecessor: Option<Observation> = None;
        let mut kept = Vec::new(&env);
        for item in old.iter() {
            if item.recorded_at <= window_start {
                predecessor = Some(item);
            } else {
                kept.push_back(item);
            }
        }
        if let Some(previous) = predecessor {
            kept.push_front(previous);
        }
        kept.push_back(Observation {
            price,
            recorded_at: now,
        });
        env.storage().persistent().set(&key, &kept);
        env.events()
            .publish((Symbol::new(&env, "TWAPUpdated"), invoice_id), (price, now));
        Ok(())
    }

    /// Computes the time-weighted average price over `window_seconds`.
    ///
    /// `window_seconds` must be one of `HOUR`, `FOUR_HOURS`, or `DAY`.
    pub fn get_twap(env: Env, invoice_id: BytesN<32>, window_seconds: u64) -> Result<i128, Error> {
        if window_seconds != HOUR && window_seconds != FOUR_HOURS && window_seconds != DAY {
            return Err(Error::InvalidWindow);
        }
        let now = env.ledger().timestamp();
        let start = now.saturating_sub(window_seconds);
        let items: Vec<Observation> = env
            .storage()
            .persistent()
            .get(&DataKey::Observations(invoice_id))
            .unwrap_or(Vec::new(&env));
        if items.len() < 2 {
            return Err(Error::InsufficientObservations);
        }
        // Freshness: the last price is only extended to `now` while it is no
        // older than the requested window (inclusive). Older data is stale.
        let newest = items.get(items.len() - 1).unwrap();
        if now.saturating_sub(newest.recorded_at) > window_seconds {
            return Err(Error::StaleData);
        }
        let mut weighted = 0i128;
        let mut duration = 0u64;
        let mut previous: Option<Observation> = None;
        for item in items.iter() {
            if item.recorded_at > now {
                break;
            }
            if let Some(prev) = previous {
                let from = prev.recorded_at.max(start);
                let to = item.recorded_at.min(now);
                if to > from {
                    weighted = weighted
                        .checked_add(
                            prev.price
                                .checked_mul((to - from) as i128)
                                .ok_or(Error::Overflow)?,
                        )
                        .ok_or(Error::Overflow)?;
                    duration += to - from;
                }
            }
            previous = Some(item);
        }
        if let Some(prev) = previous {
            let from = prev.recorded_at.max(start);
            if now > from {
                weighted = weighted
                    .checked_add(
                        prev.price
                            .checked_mul((now - from) as i128)
                            .ok_or(Error::Overflow)?,
                    )
                    .ok_or(Error::Overflow)?;
                duration += now - from;
            }
        }
        if duration == 0 {
            return Err(Error::InsufficientObservations);
        }
        Ok(weighted / duration as i128)
    }
    /// Ledger timestamp of the latest recorded price, if any.
    pub fn get_last_recorded(env: Env, invoice_id: BytesN<32>) -> Option<u64> {
        let items: Vec<Observation> = env
            .storage()
            .persistent()
            .get(&DataKey::Observations(invoice_id))
            .unwrap_or(Vec::new(&env));
        items.last().map(|item| item.recorded_at)
    }

    pub fn get_observations(env: Env, invoice_id: BytesN<32>) -> Vec<Observation> {
        env.storage()
            .persistent()
            .get(&DataKey::Observations(invoice_id))
            .unwrap_or(Vec::new(&env))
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
#[cfg(test)]
mod test;
