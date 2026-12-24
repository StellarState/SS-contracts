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

mod events;
mod types;

#[cfg(test)]
mod test;

use soroban_sdk::{contract, contracterror, contractimpl, Address, Env, Vec};
pub use types::{AlertPreference, EventType, StorageKey};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    PreferenceMissing = 1,
}

#[contract]
pub struct AlertSubscription;

fn default_preferences(env: &Env) -> Vec<AlertPreference> {
    let mut prefs = Vec::new(env);
    for event_type in [
        EventType::Settlement,
        EventType::KycExpiry,
        EventType::WatchlistChange,
        EventType::AutoInvest,
        EventType::MaturityApproaching,
    ] {
        prefs.push_back(AlertPreference {
            event_type,
            enabled: true,
        });
    }
    prefs
}

fn load_preferences(env: &Env, wallet: &Address) -> Vec<AlertPreference> {
    env.storage()
        .persistent()
        .get(&StorageKey::Preferences(wallet.clone()))
        .unwrap_or_else(|| default_preferences(env))
}

#[contractimpl]
impl AlertSubscription {
    /// Wallet-only: update alert preferences. Event types that are not listed
    /// keep their current value. Emits `AlertPreferenceUpdated` with the
    /// preferences whose value actually changed.
    pub fn set_alert_preferences(
        env: Env,
        wallet: Address,
        preferences: Vec<AlertPreference>,
    ) -> Result<(), Error> {
        wallet.require_auth();

        let mut current = load_preferences(&env, &wallet);
        let mut changed = Vec::new(&env);

        for pref in preferences.iter() {
            for i in 0..current.len() {
                let existing = current.get(i).ok_or(Error::PreferenceMissing)?;
                if existing.event_type == pref.event_type {
                    if existing.enabled != pref.enabled {
                        current.set(i, pref.clone());
                        changed.push_back(pref.clone());
                    }
                    break;
                }
            }
        }

        env.storage()
            .persistent()
            .set(&StorageKey::Preferences(wallet.clone()), &current);

        if !changed.is_empty() {
            events::alert_preference_updated(&env, &wallet, &changed);
        }
        Ok(())
    }

    /// View: all preferences for a wallet (all enabled by default).
    pub fn get_alert_preferences(env: Env, wallet: Address) -> Vec<AlertPreference> {
        load_preferences(&env, &wallet)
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
