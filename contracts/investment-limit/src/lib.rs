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
    contract, contracterror, contractimpl, contracttype, symbol_short, Address, BytesN, Env,
};

const DEFAULT_LIMIT_BPS: u32 = 2_000;
const MAX_BPS: u32 = 10_000;

/// Extend when fewer than ~30 days (17_280 ledgers a day) remain...
const TTL_THRESHOLD: u32 = 518_400;
/// ...to ~180 days.
const TTL_EXTEND_TO: u32 = 3_110_400;

/// Storage keys and retention policy.
///
/// All keys are `persistent` and are extended to `TTL_EXTEND_TO` whenever a
/// state-changing call writes or reads them; the instance is extended on
/// every state-changing entrypoint.
/// - `Limit`: investor concentration limit; kept while the investor is active.
/// - `Total`: investor running total; kept while any position is open.
/// - `Position`: per-invoice position; kept while the invoice is relevant.
#[derive(Clone)]
#[contracttype]
enum DataKey {
    Limit(Address),
    Total(Address),
    Position(Address, BytesN<32>),
}

fn bump_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);
}

fn bump(env: &Env, key: &DataKey) {
    if env.storage().persistent().has(key) {
        env.storage()
            .persistent()
            .extend_ttl(key, TTL_THRESHOLD, TTL_EXTEND_TO);
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[contracterror]
#[repr(u32)]
pub enum Error {
    InvalidAmount = 1,
    InvalidLimit = 2,
    ConcentrationLimitExceeded = 3,
    ArithmeticOverflow = 4,
}

#[contract]
pub struct InvestmentLimit;

fn limit(env: &Env, investor: &Address) -> u32 {
    env.storage()
        .persistent()
        .get(&DataKey::Limit(investor.clone()))
        .unwrap_or(DEFAULT_LIMIT_BPS)
}
fn position(env: &Env, investor: &Address, invoice: &BytesN<32>) -> i128 {
    env.storage()
        .persistent()
        .get(&DataKey::Position(investor.clone(), invoice.clone()))
        .unwrap_or(0)
}
fn total(env: &Env, investor: &Address) -> i128 {
    env.storage()
        .persistent()
        .get(&DataKey::Total(investor.clone()))
        .unwrap_or(0)
}

#[contractimpl]
impl InvestmentLimit {
    pub fn set_concentration_limit(
        env: Env,
        investor: Address,
        limit_bps: u32,
    ) -> Result<(), Error> {
        investor.require_auth();
        if limit_bps == 0 || limit_bps > MAX_BPS {
            return Err(Error::InvalidLimit);
        }
        bump_instance(&env);
        let key = DataKey::Limit(investor);
        env.storage().persistent().set(&key, &limit_bps);
        bump(&env, &key);
        Ok(())
    }
    pub fn get_concentration_limit(env: Env, investor: Address) -> u32 {
        limit(&env, &investor)
    }
    pub fn check_concentration(
        env: Env,
        investor: Address,
        invoice: BytesN<32>,
        new_amount: i128,
    ) -> Result<bool, Error> {
        if new_amount < 0 {
            return Err(Error::InvalidAmount);
        }
        let current_total = total(&env, &investor);
        let projected_total = current_total
            .checked_add(new_amount)
            .ok_or(Error::ArithmeticOverflow)?;
        if projected_total == 0 {
            return Ok(true);
        }
        let projected_invoice = position(&env, &investor, &invoice)
            .checked_add(new_amount)
            .ok_or(Error::ArithmeticOverflow)?;
        Ok(projected_invoice
            .checked_mul(MAX_BPS as i128)
            .ok_or(Error::ArithmeticOverflow)?
            <= projected_total
                .checked_mul(limit(&env, &investor) as i128)
                .ok_or(Error::ArithmeticOverflow)?)
    }
    pub fn invest(
        env: Env,
        investor: Address,
        invoice: BytesN<32>,
        amount: i128,
    ) -> Result<(), Error> {
        investor.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        bump_instance(&env);
        bump(&env, &DataKey::Limit(investor.clone()));
        bump(&env, &DataKey::Total(investor.clone()));
        bump(&env, &DataKey::Position(investor.clone(), invoice.clone()));
        if !Self::check_concentration(env.clone(), investor.clone(), invoice.clone(), amount)? {
            return Err(Error::ConcentrationLimitExceeded);
        }
        let next_position = position(&env, &investor, &invoice)
            .checked_add(amount)
            .ok_or(Error::ArithmeticOverflow)?;
        let next_total = total(&env, &investor)
            .checked_add(amount)
            .ok_or(Error::ArithmeticOverflow)?;
        let position_key = DataKey::Position(investor.clone(), invoice.clone());
        let total_key = DataKey::Total(investor.clone());
        env.storage()
            .persistent()
            .set(&position_key, &next_position);
        env.storage().persistent().set(&total_key, &next_total);
        bump(&env, &position_key);
        bump(&env, &total_key);
        env.events()
            .publish((symbol_short!("invest"), investor, invoice), amount);
        Ok(())
    }
    pub fn get_concentration(
        env: Env,
        investor: Address,
        invoice: BytesN<32>,
    ) -> Result<u32, Error> {
        let current_total = total(&env, &investor);
        if current_total == 0 {
            return Ok(0);
        }
        Ok((position(&env, &investor, &invoice)
            .checked_mul(MAX_BPS as i128)
            .ok_or(Error::ArithmeticOverflow)?
            / current_total) as u32)
    }
    pub fn get_position(env: Env, investor: Address, invoice: BytesN<32>) -> i128 {
        position(&env, &investor, &invoice)
    }
    pub fn get_total(env: Env, investor: Address) -> i128 {
        total(&env, &investor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::testutils::{Address as _, Ledger as _};

    #[test]
    fn records_survive_past_default_ttl() {
        let env = Env::default();
        env.mock_all_auths();
        let contract = env.register(InvestmentLimit, ());
        let client = InvestmentLimitClient::new(&env, &contract);
        let investor = Address::generate(&env);
        let invoice = BytesN::from_array(&env, &[1; 32]);
        client.set_concentration_limit(&investor, &10_000);
        client.invest(&investor, &invoice, &100);

        env.ledger().with_mut(|li| li.sequence_number += 1_000_000);
        assert_eq!(client.get_concentration_limit(&investor), 10_000);
        assert_eq!(client.get_position(&investor, &invoice), 100);
        assert_eq!(client.get_total(&investor), 100);
    }

    #[test]
    fn enforces_default_limit() {
        let env = Env::default();
        env.mock_all_auths();
        let contract = env.register(InvestmentLimit, ());
        let client = InvestmentLimitClient::new(&env, &contract);
        let investor = Address::generate(&env);
        let invoice_a = BytesN::from_array(&env, &[1; 32]);
        assert_eq!(
            client.try_invest(&investor, &invoice_a, &100),
            Err(Ok(Error::ConcentrationLimitExceeded))
        );
        assert_eq!(client.get_concentration(&investor, &invoice_a), 0);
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
