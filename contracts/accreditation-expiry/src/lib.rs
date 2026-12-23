//! Accreditation Expiry Enforcement Contract (#575)
//!
//! Tracks wallet accreditation expiry dates, blocks investment on expired
//! accreditation, and emits renewal reminders 30 days before expiry.

#![no_std]
#![allow(clippy::duplicated_attributes)]
#![allow(dead_code)]
#![allow(deprecated, unused_variables, unused_mut, dead_code, clippy::too_many_arguments, clippy::needless_borrows_for_generic_args, clippy::len_zero, clippy::collapsible_if, clippy::unnecessary_cast, clippy::implicit_saturating_sub)]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, Env};

const SECONDS_PER_DAY: u64 = 86400;
const EXPIRY_WARNING_DAYS: u64 = 30;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    AccreditationExpired = 3,
    AccreditationNotFound = 4,
}

#[derive(Clone)]
#[contracttype]
pub struct Accreditation {
    pub wallet: Address,
    pub expiry_timestamp: u64,
    pub valid: bool,
}

#[derive(Clone)]
#[contracttype]
pub enum DataKey {
    Admin,
    Accreditation(Address),
}

#[derive(Clone)]
#[contracttype]
pub struct AccreditationStatus {
    pub valid: bool,
    pub expiry_timestamp: u64,
    pub days_remaining: i64,
}

#[contract]
pub struct AccreditationExpiryContract;

fn admin(env: &Env) -> Result<Address, Error> {
    env.storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(Error::NotInitialized)
}

#[contractimpl]
impl AccreditationExpiryContract {
    /// Initialize the contract with an admin
    pub fn initialize(env: Env, admin_addr: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin_addr);
        Ok(())
    }

    /// Set or update accreditation for a wallet (admin-only)
    pub fn set_accreditation(env: Env, wallet: Address, expiry_timestamp: u64) -> Result<(), Error> {
        let admin = admin(&env)?;
        admin.require_auth();

        let current_time = env.ledger().timestamp();

        // Emit expiring soon event if expiry is within 30 days
        let days_until_expiry =
            (expiry_timestamp as i64 - current_time as i64) / SECONDS_PER_DAY as i64;
        if days_until_expiry > 0 && days_until_expiry <= EXPIRY_WARNING_DAYS as i64 {
            env.events().publish(
                (symbol_short!("expiring"), wallet.clone()),
                days_until_expiry,
            );
        }

        let accreditation = Accreditation {
            wallet: wallet.clone(),
            expiry_timestamp,
            valid: true,
        };

        env.storage()
            .persistent()
            .set(&DataKey::Accreditation(wallet.clone()), &accreditation);

        env.events()
            .publish((symbol_short!("set_accr"), wallet), expiry_timestamp);
        Ok(())
    }

    /// Check accreditation status for a wallet
    pub fn check_accreditation(env: Env, wallet: Address) -> AccreditationStatus {
        let accreditation_key = DataKey::Accreditation(wallet);

        let Some(accreditation) = env
            .storage()
            .persistent()
            .get::<DataKey, Accreditation>(&accreditation_key)
        else {
            return AccreditationStatus {
                valid: false,
                expiry_timestamp: 0,
                days_remaining: 0,
            };
        };

        let current_time = env.ledger().timestamp();
        let is_valid = accreditation.valid && current_time < accreditation.expiry_timestamp;

        let days_remaining = if accreditation.expiry_timestamp > current_time {
            ((accreditation.expiry_timestamp - current_time) / SECONDS_PER_DAY) as i64
        } else {
            0
        };

        AccreditationStatus {
            valid: is_valid,
            expiry_timestamp: accreditation.expiry_timestamp,
            days_remaining,
        }
    }

    /// Revoke accreditation immediately (admin-only)
    pub fn revoke_accreditation(env: Env, wallet: Address) -> Result<(), Error> {
        let admin = admin(&env)?;
        admin.require_auth();

        let accreditation_key = DataKey::Accreditation(wallet.clone());

        if let Some(mut accreditation) = env
            .storage()
            .persistent()
            .get::<DataKey, Accreditation>(&accreditation_key)
        {
            accreditation.valid = false;
            env.storage()
                .persistent()
                .set(&accreditation_key, &accreditation);

            env.events().publish((symbol_short!("revoked"), wallet), ());
            Ok(())
        } else {
            Err(Error::AccreditationNotFound)
        }
    }

    /// Validate investment (called by investment contract)
    /// Returns true if accreditation is valid, otherwise AccreditationExpired.
    pub fn validate_investment(env: Env, wallet: Address) -> Result<bool, Error> {
        let status = Self::check_accreditation(env.clone(), wallet.clone());

        if !status.valid {
            return Err(Error::AccreditationExpired);
        }

        // Emit warning if expiring soon
        if status.days_remaining <= EXPIRY_WARNING_DAYS as i64 && status.days_remaining > 0 {
            env.events()
                .publish((symbol_short!("expiring"), wallet), status.days_remaining);
        }

        Ok(true)
    }

    /// Get admin address
    pub fn get_admin(env: Env) -> Result<Address, Error> {
        admin(&env)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::testutils::{Address as _, Ledger};
    use soroban_sdk::Env;

    fn setup() -> (Env, AccreditationExpiryContractClient<'static>, Address, Address) {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(AccreditationExpiryContract, ());
        let client = AccreditationExpiryContractClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        let wallet = Address::generate(&env);
        (env, client, admin, wallet)
    }

    #[test]
    fn test_set_and_check_accreditation() {
        let (env, client, admin, wallet) = setup();

        client.initialize(&admin);

        // Set accreditation 60 days in future
        let expiry = env.ledger().timestamp() + (60 * SECONDS_PER_DAY);
        client.set_accreditation(&wallet, &expiry);

        let status = client.check_accreditation(&wallet);
        assert!(status.valid);
        assert_eq!(status.expiry_timestamp, expiry);
        assert_eq!(status.days_remaining, 60);
    }

    #[test]
    fn test_revoke_accreditation() {
        let (env, client, admin, wallet) = setup();

        client.initialize(&admin);

        let expiry = env.ledger().timestamp() + (60 * SECONDS_PER_DAY);
        client.set_accreditation(&wallet, &expiry);

        // Revoke
        client.revoke_accreditation(&wallet);

        let status = client.check_accreditation(&wallet);
        assert!(!status.valid);
    }

    #[test]
    fn test_validate_investment_expired() {
        let (env, client, admin, wallet) = setup();

        client.initialize(&admin);

        // Set expiry in the past. Ledger time starts at zero, so move it forward first.
        env.ledger().set_timestamp(2 * SECONDS_PER_DAY);
        let expiry = env.ledger().timestamp() - SECONDS_PER_DAY;
        client.set_accreditation(&wallet, &expiry);

        assert_eq!(
            client.try_validate_investment(&wallet),
            Err(Ok(Error::AccreditationExpired))
        );
    }

    #[test]
    fn initialize_twice_and_uninitialized_calls_return_typed_errors() {
        let (_env, client, admin, wallet) = setup();
        assert_eq!(client.try_get_admin(), Err(Ok(Error::NotInitialized)));
        assert_eq!(
            client.try_set_accreditation(&wallet, &1),
            Err(Ok(Error::NotInitialized))
        );
        client.initialize(&admin);
        assert_eq!(
            client.try_initialize(&admin),
            Err(Ok(Error::AlreadyInitialized))
        );
        assert_eq!(
            client.try_revoke_accreditation(&wallet),
            Err(Ok(Error::AccreditationNotFound))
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
