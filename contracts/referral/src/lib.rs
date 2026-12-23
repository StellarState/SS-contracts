#![no_std]
#![allow(clippy::duplicated_attributes)]
#![allow(dead_code)]
#![allow(deprecated)]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, Address, BytesN, Env, Symbol,
};

/// Issue #585: Referral reward contract for investor acquisition incentives
///
/// Rewards investors for bringing new wallets to the platform, distributing
/// 20% of the platform fee on the referred wallet's first investment.
const REFERRAL_REWARD_BPS: i128 = 2000; // 20% in basis points
const BPS_DENOMINATOR: i128 = 10000;

#[contracttype]
#[derive(Clone)]
pub struct ReferralStats {
    pub referred_count: u32,
    pub total_earnings: i128,
}

/// Errors of the anti-farming reward flow (Issue #827).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    InvalidConfig = 3,
}

/// Whether a (wallet, invoice) reward request would be accepted right now.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RewardEligibility {
    pub eligible: bool,
    /// `ok`, `no_referrer`, `duplicate_pair` or `cooldown`.
    pub reason: Symbol,
    /// First ledger a reward can be accepted again, 0 when no cooldown applies.
    pub next_eligible_ledger: u32,
}

#[contracttype]
pub enum DataKey {
    Admin,
    /// Minimum ledgers between two accepted rewards of one referrer.
    CooldownLedgers,
    /// Largest reward a single qualification can pay.
    RewardCap,
    /// (referred wallet, invoice) pair that already produced a reward.
    RewardedPair(Address, BytesN<32>),
    /// Ledger of the referrer's last accepted reward.
    LastRewardLedger(Address),
    Referrer(Address),        // wallet -> referrer address
    FirstInvestment(Address), // wallet -> bool (has made first investment)
    Stats(Address),           // referrer -> ReferralStats
}

#[contract]
pub struct ReferralContract;

#[contractimpl]
impl ReferralContract {
    /// Register a referral link between wallet and referrer
    pub fn register_referral(env: Env, wallet: Address, referrer: Address) {
        wallet.require_auth();

        // Reject self-referral
        if wallet == referrer {
            panic!("Self-referral not allowed");
        }

        // Only register if wallet hasn't been referred yet
        if env
            .storage()
            .persistent()
            .has(&DataKey::Referrer(wallet.clone()))
        {
            panic!("Wallet already referred");
        }

        env.storage()
            .persistent()
            .set(&DataKey::Referrer(wallet.clone()), &referrer);

        // Initialize first investment flag
        env.storage()
            .persistent()
            .set(&DataKey::FirstInvestment(wallet.clone()), &false);

        // Update referrer stats
        let mut stats = Self::get_referral_stats(env.clone(), referrer.clone());
        stats.referred_count += 1;
        env.storage()
            .persistent()
            .set(&DataKey::Stats(referrer.clone()), &stats);

        env.events().publish(
            (Symbol::new(&env, "ReferralRegistered"), wallet.clone()),
            referrer,
        );
    }

    /// Process first investment and pay referral reward
    pub fn on_first_investment(env: Env, wallet: Address, fee_amount: i128) -> Option<i128> {
        // Check if this is the first investment
        let is_first: bool = env
            .storage()
            .persistent()
            .get(&DataKey::FirstInvestment(wallet.clone()))
            .unwrap_or(false);

        if is_first {
            // Not first investment, no reward
            return None;
        }

        // Mark as invested
        env.storage()
            .persistent()
            .set(&DataKey::FirstInvestment(wallet.clone()), &true);

        // Check if wallet has a referrer
        let referrer: Option<Address> = env
            .storage()
            .persistent()
            .get(&DataKey::Referrer(wallet.clone()));

        if let Some(referrer_address) = referrer {
            // Calculate referral reward: 20% of platform fee
            let reward = (fee_amount * REFERRAL_REWARD_BPS) / BPS_DENOMINATOR;

            // Update referrer stats
            let mut stats = Self::get_referral_stats(env.clone(), referrer_address.clone());
            stats.total_earnings += reward;
            env.storage()
                .persistent()
                .set(&DataKey::Stats(referrer_address.clone()), &stats);

            // Emit ReferralRewardPaid event
            env.events().publish(
                (
                    Symbol::new(&env, "ReferralRewardPaid"),
                    referrer_address.clone(),
                ),
                (wallet, reward),
            );

            Some(reward)
        } else {
            // No referrer, no reward
            None
        }
    }

    /// Get referral statistics for a referrer
    pub fn get_referral_stats(env: Env, referrer: Address) -> ReferralStats {
        env.storage()
            .persistent()
            .get(&DataKey::Stats(referrer))
            .unwrap_or(ReferralStats {
                referred_count: 0,
                total_earnings: 0,
            })
    }

    /// Check if a wallet has a referrer
    pub fn get_referrer(env: Env, wallet: Address) -> Option<Address> {
        env.storage().persistent().get(&DataKey::Referrer(wallet))
    }

    /// Check if wallet has made first investment
    pub fn has_invested(env: Env, wallet: Address) -> bool {
        env.storage()
            .persistent()
            .get(&DataKey::FirstInvestment(wallet))
            .unwrap_or(false)
    }

    /// Admin setup of the anti-farming rules (Issue #827).
    pub fn initialize(
        env: Env,
        admin: Address,
        cooldown_ledgers: u32,
        reward_cap: i128,
    ) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        if reward_cap <= 0 {
            return Err(Error::InvalidConfig);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage()
            .instance()
            .set(&DataKey::CooldownLedgers, &cooldown_ledgers);
        env.storage()
            .instance()
            .set(&DataKey::RewardCap, &reward_cap);
        Ok(())
    }

    /// Admin-only: change the cooldown and the per-reward cap.
    pub fn set_reward_limits(
        env: Env,
        cooldown_ledgers: u32,
        reward_cap: i128,
    ) -> Result<(), Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();
        if reward_cap <= 0 {
            return Err(Error::InvalidConfig);
        }
        env.storage()
            .instance()
            .set(&DataKey::CooldownLedgers, &cooldown_ledgers);
        env.storage()
            .instance()
            .set(&DataKey::RewardCap, &reward_cap);
        Ok(())
    }

    /// View: would a reward for `wallet` investing in `invoice_id` be accepted now?
    pub fn get_reward_eligibility(
        env: Env,
        wallet: Address,
        invoice_id: BytesN<32>,
    ) -> RewardEligibility {
        let Some(referrer) = Self::get_referrer(env.clone(), wallet.clone()) else {
            return RewardEligibility {
                eligible: false,
                reason: Symbol::new(&env, "no_referrer"),
                next_eligible_ledger: 0,
            };
        };
        if env
            .storage()
            .persistent()
            .has(&DataKey::RewardedPair(wallet, invoice_id))
        {
            return RewardEligibility {
                eligible: false,
                reason: Symbol::new(&env, "duplicate_pair"),
                next_eligible_ledger: 0,
            };
        }
        let cooldown: u32 = env
            .storage()
            .instance()
            .get(&DataKey::CooldownLedgers)
            .unwrap_or(0);
        let last: Option<u32> = env
            .storage()
            .persistent()
            .get(&DataKey::LastRewardLedger(referrer));
        if let Some(last_ledger) = last {
            let next = last_ledger.saturating_add(cooldown);
            if env.ledger().sequence() < next {
                return RewardEligibility {
                    eligible: false,
                    reason: Symbol::new(&env, "cooldown"),
                    next_eligible_ledger: next,
                };
            }
        }
        RewardEligibility {
            eligible: true,
            reason: Symbol::new(&env, "ok"),
            next_eligible_ledger: 0,
        }
    }

    /// Pay a referral reward for `wallet` investing in `invoice_id` (Issue #827).
    ///
    /// Accepted only once per (wallet, invoice) pair and at least
    /// `cooldown_ledgers` after the referrer's previous accepted reward. The
    /// reward is `fee_amount * 20%`, never above the configured cap. A rejected
    /// request pays nothing, records nothing and emits
    /// `referral_reward_rejected` with the reason; an accepted one emits
    /// `referral_reward_paid`. Requires the admin's authorization.
    pub fn claim_reward(
        env: Env,
        wallet: Address,
        invoice_id: BytesN<32>,
        fee_amount: i128,
    ) -> Result<Option<i128>, Error> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(Error::NotInitialized)?;
        admin.require_auth();

        let eligibility =
            Self::get_reward_eligibility(env.clone(), wallet.clone(), invoice_id.clone());
        let reason = if fee_amount <= 0 {
            Symbol::new(&env, "invalid_fee")
        } else {
            eligibility.reason.clone()
        };
        if fee_amount <= 0 || !eligibility.eligible {
            env.events().publish(
                (Symbol::new(&env, "referral_reward_rejected"), wallet),
                (invoice_id, reason),
            );
            return Ok(None);
        }

        let referrer: Address = Self::get_referrer(env.clone(), wallet.clone()).unwrap();
        let cap: i128 = env
            .storage()
            .instance()
            .get(&DataKey::RewardCap)
            .ok_or(Error::NotInitialized)?;
        let base = (fee_amount * REFERRAL_REWARD_BPS) / BPS_DENOMINATOR;
        let reward = if base > cap { cap } else { base };

        env.storage().persistent().set(
            &DataKey::RewardedPair(wallet.clone(), invoice_id.clone()),
            &true,
        );
        env.storage().persistent().set(
            &DataKey::LastRewardLedger(referrer.clone()),
            &env.ledger().sequence(),
        );
        let mut stats = Self::get_referral_stats(env.clone(), referrer.clone());
        stats.total_earnings += reward;
        env.storage()
            .persistent()
            .set(&DataKey::Stats(referrer.clone()), &stats);
        env.events().publish(
            (Symbol::new(&env, "referral_reward_paid"), referrer),
            (wallet, invoice_id, reward),
        );
        Ok(Some(reward))
    }

    /// Calculate potential reward for a fee amount
    pub fn calculate_reward(fee_amount: i128) -> i128 {
        (fee_amount * REFERRAL_REWARD_BPS) / BPS_DENOMINATOR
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
mod reward_tests;
