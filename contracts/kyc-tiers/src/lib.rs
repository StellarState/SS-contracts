//! KYC Tier Upgrade Contract (#576)
//!
//! Supports tiered verification levels (Basic, Verified, Accredited),
//! each unlocking higher per-invoice and cumulative investment limits.

#![no_std]
#![allow(clippy::duplicated_attributes)]
#![allow(dead_code)]
#![allow(deprecated, unused_variables, unused_mut, dead_code, clippy::too_many_arguments, clippy::needless_borrows_for_generic_args, clippy::len_zero, clippy::collapsible_if, clippy::unnecessary_cast, clippy::implicit_saturating_sub)]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, Env};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    LimitExceeded = 3,
}

#[derive(Clone, Copy, PartialEq)]
#[contracttype]
pub enum KYCTier {
    Basic,
    Verified,
    Accredited,
}

#[derive(Clone)]
#[contracttype]
pub struct InvestmentLimit {
    pub per_invoice: i128,
    pub cumulative: i128,
}

#[derive(Clone)]
#[contracttype]
pub struct WalletKYC {
    pub wallet: Address,
    pub tier: KYCTier,
    pub cumulative_invested: i128,
}

#[derive(Clone)]
#[contracttype]
pub enum DataKey {
    Admin,
    WalletKYC(Address),
}

#[contract]
pub struct KYCTiersContract;

fn admin(env: &Env) -> Result<Address, Error> {
    env.storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(Error::NotInitialized)
}

#[contractimpl]
impl KYCTiersContract {
    /// Initialize the contract with an admin
    pub fn initialize(env: Env, admin_addr: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin_addr);
        Ok(())
    }

    /// Set KYC tier for a wallet (admin-only)
    pub fn set_kyc_tier(env: Env, wallet: Address, tier: KYCTier) -> Result<(), Error> {
        let admin = admin(&env)?;
        admin.require_auth();

        let wallet_key = DataKey::WalletKYC(wallet.clone());

        // Get old tier if exists
        let old_tier = if let Some(existing) = env
            .storage()
            .persistent()
            .get::<DataKey, WalletKYC>(&wallet_key)
        {
            existing.tier
        } else {
            KYCTier::Basic
        };

        let cumulative_invested = if let Some(existing) = env
            .storage()
            .persistent()
            .get::<DataKey, WalletKYC>(&wallet_key)
        {
            existing.cumulative_invested
        } else {
            0
        };

        let wallet_kyc = WalletKYC {
            wallet: wallet.clone(),
            tier,
            cumulative_invested,
        };

        env.storage().persistent().set(&wallet_key, &wallet_kyc);

        env.events()
            .publish((symbol_short!("tier_upd"), wallet), (old_tier, tier));
        Ok(())
    }

    /// Get investment limits for a wallet's current tier
    pub fn get_investment_limit(env: Env, wallet: Address) -> InvestmentLimit {
        let wallet_key = DataKey::WalletKYC(wallet);

        let tier = if let Some(wallet_kyc) = env
            .storage()
            .persistent()
            .get::<DataKey, WalletKYC>(&wallet_key)
        {
            wallet_kyc.tier
        } else {
            KYCTier::Basic // Default tier
        };

        match tier {
            KYCTier::Basic => InvestmentLimit {
                per_invoice: 1000_0000000, // 1k with 7 decimals
                cumulative: 5000_0000000,  // 5k with 7 decimals
            },
            KYCTier::Verified => InvestmentLimit {
                per_invoice: 10000_0000000, // 10k with 7 decimals
                cumulative: 50000_0000000,  // 50k with 7 decimals
            },
            KYCTier::Accredited => InvestmentLimit {
                per_invoice: i128::MAX, // Unlimited
                cumulative: i128::MAX,  // Unlimited
            },
        }
    }

    /// Validate investment amount against tier limits
    pub fn validate_investment(env: Env, wallet: Address, amount: i128) -> Result<bool, Error> {
        let wallet_key = DataKey::WalletKYC(wallet.clone());

        let (tier, cumulative_invested) = if let Some(wallet_kyc) =
            env.storage()
                .persistent()
                .get::<DataKey, WalletKYC>(&wallet_key)
        {
            (wallet_kyc.tier, wallet_kyc.cumulative_invested)
        } else {
            (KYCTier::Basic, 0)
        };

        let limits = Self::get_investment_limit(env.clone(), wallet.clone());

        // Check per-invoice limit
        if amount > limits.per_invoice {
            return Err(Error::LimitExceeded);
        }

        // Check cumulative limit
        if cumulative_invested + amount > limits.cumulative {
            return Err(Error::LimitExceeded);
        }

        // Update cumulative invested
        let wallet_kyc = WalletKYC {
            wallet: wallet.clone(),
            tier,
            cumulative_invested: cumulative_invested + amount,
        };

        env.storage().persistent().set(&wallet_key, &wallet_kyc);

        Ok(true)
    }

    /// Get wallet's current tier
    pub fn get_tier(env: Env, wallet: Address) -> KYCTier {
        let wallet_key = DataKey::WalletKYC(wallet);

        if let Some(wallet_kyc) = env
            .storage()
            .persistent()
            .get::<DataKey, WalletKYC>(&wallet_key)
        {
            wallet_kyc.tier
        } else {
            KYCTier::Basic
        }
    }

    /// Get wallet's cumulative invested amount
    pub fn get_cumulative_invested(env: Env, wallet: Address) -> i128 {
        let wallet_key = DataKey::WalletKYC(wallet);

        if let Some(wallet_kyc) = env
            .storage()
            .persistent()
            .get::<DataKey, WalletKYC>(&wallet_key)
        {
            wallet_kyc.cumulative_invested
        } else {
            0
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::Env;

    fn setup() -> (Env, KYCTiersContractClient<'static>, Address, Address) {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(KYCTiersContract, ());
        let client = KYCTiersContractClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        let wallet = Address::generate(&env);
        (env, client, admin, wallet)
    }

    #[test]
    fn test_set_kyc_tier() {
        let (_env, client, admin, wallet) = setup();

        client.initialize(&admin);
        client.set_kyc_tier(&wallet, &KYCTier::Verified);

        let tier = client.get_tier(&wallet);
        assert_eq!(tier, KYCTier::Verified);
    }

    #[test]
    fn test_investment_limits() {
        let (_env, client, admin, wallet) = setup();

        client.initialize(&admin);
        client.set_kyc_tier(&wallet, &KYCTier::Basic);

        let limits = client.get_investment_limit(&wallet);
        assert_eq!(limits.per_invoice, 1000_0000000);
        assert_eq!(limits.cumulative, 5000_0000000);
    }

    #[test]
    fn test_validate_investment_exceeds_limit() {
        let (_env, client, admin, wallet) = setup();

        client.initialize(&admin);
        client.set_kyc_tier(&wallet, &KYCTier::Basic);

        // Try to invest more than per-invoice limit
        assert_eq!(
            client.try_validate_investment(&wallet, &2000_0000000),
            Err(Ok(Error::LimitExceeded))
        );
        assert_eq!(client.get_cumulative_invested(&wallet), 0);
    }

    #[test]
    fn test_accredited_unlimited() {
        let (_env, client, admin, wallet) = setup();

        client.initialize(&admin);
        client.set_kyc_tier(&wallet, &KYCTier::Accredited);

        let limits = client.get_investment_limit(&wallet);
        assert_eq!(limits.per_invoice, i128::MAX);
        assert_eq!(limits.cumulative, i128::MAX);
    }

    #[test]
    fn uninitialized_and_double_init_return_typed_errors() {
        let (_env, client, admin, wallet) = setup();
        assert_eq!(
            client.try_set_kyc_tier(&wallet, &KYCTier::Verified),
            Err(Ok(Error::NotInitialized))
        );
        client.initialize(&admin);
        assert_eq!(
            client.try_initialize(&admin),
            Err(Ok(Error::AlreadyInitialized))
        );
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
