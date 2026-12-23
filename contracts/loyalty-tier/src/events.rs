use crate::types::Tier;
use soroban_sdk::{Address, Env, Symbol};

pub fn loyalty_tier_upgraded(
    env: &Env,
    wallet: &Address,
    old_tier: Tier,
    new_tier: Tier,
    cumulative_volume: i128,
) {
    let topics = (Symbol::new(env, "LoyaltyTierUpgraded"), wallet.clone());
    env.events().publish(
        topics,
        (old_tier as u32, new_tier as u32, cumulative_volume),
    );
}

pub fn loyalty_thresholds_updated(env: &Env, silver: i128, gold: i128, platinum: i128) {
    let topics = (Symbol::new(env, "LoyaltyThresholdsUpdated"),);
    env.events().publish(topics, (silver, gold, platinum));
}

pub fn loyalty_activity_recorded(env: &Env, wallet: &Address, ledger: u32) {
    let topics = (
        Symbol::new(env, "loyalty_activity_recorded"),
        wallet.clone(),
    );
    env.events().publish(topics, ledger);
}

pub fn loyalty_tier_decayed(env: &Env, wallet: &Address, from: Tier, to: Tier, ledger: u32) {
    let topics = (Symbol::new(env, "loyalty_tier_decayed"), wallet.clone());
    env.events()
        .publish(topics, (from as u32, to as u32, ledger));
}
