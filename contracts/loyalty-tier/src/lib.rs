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

mod errors;
mod events;
mod types;

#[cfg(test)]
mod test;

pub use errors::Error;
use soroban_sdk::{contract, contractimpl, Address, Env};
pub use types::{DecayConfig, EffectiveTier, LoyaltyInfo, LoyaltyThresholds, StorageKey, Tier};

#[contract]
pub struct LoyaltyTier;

fn default_thresholds() -> LoyaltyThresholds {
    LoyaltyThresholds {
        silver: 10_000,
        gold: 100_000,
        platinum: 500_000,
    }
}

fn valid_thresholds(t: &LoyaltyThresholds) -> bool {
    t.silver > 0 && t.silver < t.gold && t.gold < t.platinum
}

fn resolve_tier(volume: i128, t: &LoyaltyThresholds) -> Tier {
    if volume >= t.platinum {
        Tier::Platinum
    } else if volume >= t.gold {
        Tier::Gold
    } else if volume >= t.silver {
        Tier::Silver
    } else {
        Tier::Bronze
    }
}

fn next_threshold(tier: Tier, t: &LoyaltyThresholds) -> Option<i128> {
    match tier {
        Tier::Bronze => Some(t.silver),
        Tier::Silver => Some(t.gold),
        Tier::Gold => Some(t.platinum),
        Tier::Platinum => None,
    }
}

fn load_thresholds(env: &Env) -> Result<LoyaltyThresholds, Error> {
    env.storage()
        .instance()
        .get(&StorageKey::Thresholds)
        .ok_or(Error::NotInitialized)
}

fn tier_from(value: u32) -> Tier {
    match value {
        0 => Tier::Bronze,
        1 => Tier::Silver,
        2 => Tier::Gold,
        _ => Tier::Platinum,
    }
}

fn load_decay(env: &Env) -> DecayConfig {
    env.storage()
        .instance()
        .get(&StorageKey::DecayConfig)
        .unwrap_or(DecayConfig {
            interval_ledgers: 0,
            floor_tier: Tier::Bronze,
        })
}

/// The tier after inactivity decay and the ledger of the next decay step.
fn effective_tier(env: &Env, wallet: &Address, base: Tier) -> EffectiveTier {
    let config = load_decay(env);
    let last: Option<u32> = env
        .storage()
        .persistent()
        .get(&StorageKey::LastActivity(wallet.clone()));
    let (Some(last), true) = (last, config.interval_ledgers > 0) else {
        return EffectiveTier {
            tier: base,
            next_decay_ledger: None,
        };
    };
    let steps = env.ledger().sequence().saturating_sub(last) / config.interval_ledgers;
    let floor = config.floor_tier as u32;
    let base_index = base as u32;
    let index = if base_index <= floor {
        base_index
    } else {
        base_index.saturating_sub(steps).max(floor)
    };
    let next_decay_ledger = if index > floor {
        Some(
            last.saturating_add(
                steps
                    .saturating_add(1)
                    .saturating_mul(config.interval_ledgers),
            ),
        )
    } else {
        None
    };
    EffectiveTier {
        tier: tier_from(index),
        next_decay_ledger,
    }
}

/// Record qualifying activity: restart the decay clock.
fn record_activity_for(env: &Env, wallet: &Address) {
    let ledger = env.ledger().sequence();
    env.storage()
        .persistent()
        .set(&StorageKey::LastActivity(wallet.clone()), &ledger);
    env.storage()
        .persistent()
        .remove(&StorageKey::AnnouncedTier(wallet.clone()));
    events::loyalty_activity_recorded(env, wallet, ledger);
}

fn load_volume(env: &Env, wallet: &Address) -> i128 {
    env.storage()
        .persistent()
        .get(&StorageKey::Volume(wallet.clone()))
        .unwrap_or(0)
}

#[contractimpl]
impl LoyaltyTier {
    pub fn initialize(env: Env, admin: Address, escrow: Address) -> Result<(), Error> {
        if env.storage().instance().has(&StorageKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&StorageKey::Admin, &admin);
        env.storage().instance().set(&StorageKey::Escrow, &escrow);
        env.storage()
            .instance()
            .set(&StorageKey::Thresholds, &default_thresholds());
        Ok(())
    }

    /// Called by the authorised escrow contract on each investment.
    pub fn update_loyalty(
        env: Env,
        wallet: Address,
        investment_amount: i128,
    ) -> Result<Tier, Error> {
        let escrow: Address = env
            .storage()
            .instance()
            .get(&StorageKey::Escrow)
            .ok_or(Error::NotInitialized)?;
        escrow.require_auth();

        if investment_amount <= 0 {
            return Err(Error::InvalidAmount);
        }

        let thresholds = load_thresholds(&env)?;
        let old_volume = load_volume(&env, &wallet);
        let new_volume = old_volume
            .checked_add(investment_amount)
            .ok_or(Error::Overflow)?;
        env.storage()
            .persistent()
            .set(&StorageKey::Volume(wallet.clone()), &new_volume);

        let old_tier = resolve_tier(old_volume, &thresholds);
        let new_tier = resolve_tier(new_volume, &thresholds);
        if new_tier > old_tier {
            events::loyalty_tier_upgraded(&env, &wallet, old_tier, new_tier, new_volume);
        }
        record_activity_for(&env, &wallet);

        Ok(new_tier)
    }

    /// Called by the authorised escrow contract for qualifying activity that is
    /// not an investment, for example a transfer: restarts the decay clock.
    pub fn record_activity(env: Env, wallet: Address) -> Result<(), Error> {
        let escrow: Address = env
            .storage()
            .instance()
            .get(&StorageKey::Escrow)
            .ok_or(Error::NotInitialized)?;
        escrow.require_auth();
        record_activity_for(&env, &wallet);
        Ok(())
    }

    /// Admin-only: configure inactivity decay. An interval of 0 turns it off.
    pub fn set_decay_config(
        env: Env,
        interval_ledgers: u32,
        floor_tier: Tier,
    ) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&StorageKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();
        env.storage().instance().set(
            &StorageKey::DecayConfig,
            &DecayConfig {
                interval_ledgers,
                floor_tier,
            },
        );
        Ok(())
    }

    /// The tier after inactivity decay and the ledger of the next decay step.
    pub fn get_effective_tier(env: Env, wallet: Address) -> Result<EffectiveTier, Error> {
        let thresholds = load_thresholds(&env)?;
        let base = resolve_tier(load_volume(&env, &wallet), &thresholds);
        Ok(effective_tier(&env, &wallet, base))
    }

    /// Announce a decay: emits `loyalty_tier_decayed` once per newly reached
    /// effective tier. Anyone may call it; it only reports state.
    pub fn apply_decay(env: Env, wallet: Address) -> Result<Tier, Error> {
        let thresholds = load_thresholds(&env)?;
        let base = resolve_tier(load_volume(&env, &wallet), &thresholds);
        let effective = effective_tier(&env, &wallet, base).tier;
        let announced: Option<u32> = env
            .storage()
            .persistent()
            .get(&StorageKey::AnnouncedTier(wallet.clone()));
        let from = announced.map(tier_from).unwrap_or(base);
        if effective < from {
            env.storage().persistent().set(
                &StorageKey::AnnouncedTier(wallet.clone()),
                &(effective as u32),
            );
            events::loyalty_tier_decayed(&env, &wallet, from, effective, env.ledger().sequence());
        }
        Ok(effective)
    }

    pub fn set_loyalty_thresholds(env: Env, thresholds: LoyaltyThresholds) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&StorageKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();

        if !valid_thresholds(&thresholds) {
            return Err(Error::InvalidThresholds);
        }

        env.storage()
            .instance()
            .set(&StorageKey::Thresholds, &thresholds);
        events::loyalty_thresholds_updated(
            &env,
            thresholds.silver,
            thresholds.gold,
            thresholds.platinum,
        );
        Ok(())
    }

    pub fn get_loyalty_thresholds(env: Env) -> Result<LoyaltyThresholds, Error> {
        load_thresholds(&env)
    }

    pub fn get_loyalty_tier(env: Env, wallet: Address) -> Result<LoyaltyInfo, Error> {
        let thresholds = load_thresholds(&env)?;
        let cumulative_volume = load_volume(&env, &wallet);
        let tier = resolve_tier(cumulative_volume, &thresholds);
        Ok(LoyaltyInfo {
            tier,
            cumulative_volume,
            next_threshold: next_threshold(tier, &thresholds),
        })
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
mod decay_tests;
