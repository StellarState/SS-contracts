//! Circuit Breaker Contract (#578)
//!
//! Monitors platform metrics and automatically pauses operations when
//! anomaly thresholds are breached, protecting users during incidents.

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
    CircuitBreakerActive = 3,
}

#[derive(Clone, Copy, PartialEq)]
#[contracttype]
pub enum MetricType {
    HourlyVolume,
    SingleInvestment,
    DefaultRate,
}

#[derive(Clone)]
#[contracttype]
pub struct Threshold {
    pub metric_type: MetricType,
    pub max_value: i128,
}

#[derive(Clone)]
#[contracttype]
pub struct MetricRecord {
    pub metric_type: MetricType,
    pub value: i128,
    pub timestamp: u64,
}

#[derive(Clone)]
#[contracttype]
pub enum DataKey {
    Admin,
    Paused,
    Threshold(MetricType),
    HourlyVolume,
    HourlyVolumeStartTime,
}

#[contract]
pub struct CircuitBreakerContract;

fn admin(env: &Env) -> Result<Address, Error> {
    env.storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(Error::NotInitialized)
}

#[contractimpl]
impl CircuitBreakerContract {
    /// Initialize the contract with an admin
    pub fn initialize(env: Env, admin_addr: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin_addr);
        env.storage().instance().set(&DataKey::Paused, &false);
        env.storage().instance().set(&DataKey::HourlyVolume, &0i128);
        env.storage()
            .instance()
            .set(&DataKey::HourlyVolumeStartTime, &env.ledger().timestamp());
        Ok(())
    }

    /// Set threshold for a metric type (admin-only)
    pub fn set_threshold(env: Env, metric_type: MetricType, max_value: i128) -> Result<(), Error> {
        let admin = admin(&env)?;
        admin.require_auth();

        let threshold = Threshold {
            metric_type,
            max_value,
        };

        env.storage()
            .instance()
            .set(&DataKey::Threshold(metric_type), &threshold);

        env.events()
            .publish((symbol_short!("set_thr"), metric_type), max_value);
        Ok(())
    }

    /// Record a metric value from platform contracts
    pub fn record_metric(env: Env, metric_type: MetricType, value: i128) -> Result<(), Error> {
        // Check if circuit breaker is already tripped
        let is_paused: bool = env
            .storage()
            .instance()
            .get(&DataKey::Paused)
            .unwrap_or(false);
        if is_paused {
            return Err(Error::CircuitBreakerActive);
        }

        // Get threshold for this metric type
        let threshold_key = DataKey::Threshold(metric_type);
        let threshold: Option<Threshold> = env.storage().instance().get(&threshold_key);

        if let Some(threshold) = threshold {
            // Handle hourly volume specially (accumulative)
            if metric_type == MetricType::HourlyVolume {
                let current_time = env.ledger().timestamp();
                let start_time: u64 = env
                    .storage()
                    .instance()
                    .get(&DataKey::HourlyVolumeStartTime)
                    .unwrap_or(current_time);

                // Reset if more than 1 hour has passed
                if current_time - start_time >= 3600 {
                    env.storage().instance().set(&DataKey::HourlyVolume, &value);
                    env.storage()
                        .instance()
                        .set(&DataKey::HourlyVolumeStartTime, &current_time);
                } else {
                    let current_volume: i128 = env
                        .storage()
                        .instance()
                        .get(&DataKey::HourlyVolume)
                        .unwrap_or(0);
                    let new_volume = current_volume + value;
                    env.storage()
                        .instance()
                        .set(&DataKey::HourlyVolume, &new_volume);

                    // Check if threshold breached
                    if new_volume > threshold.max_value {
                        Self::trip_circuit_breaker(
                            env.clone(),
                            metric_type,
                            threshold.max_value,
                            new_volume,
                        );
                        return Ok(());
                    }
                }
            } else {
                // For non-accumulative metrics, check directly
                if value > threshold.max_value {
                    Self::trip_circuit_breaker(env, metric_type, threshold.max_value, value);
                    return Ok(());
                }
            }
        }

        // Record the metric
        env.events()
            .publish((symbol_short!("metric"), metric_type), value);
        Ok(())
    }

    /// Internal function to trip the circuit breaker
    fn trip_circuit_breaker(env: Env, metric_type: MetricType, threshold: i128, observed: i128) {
        env.storage().instance().set(&DataKey::Paused, &true);

        env.events().publish(
            (symbol_short!("tripped"), metric_type),
            (threshold, observed),
        );
    }

    /// Resume operations after investigation (admin-only)
    pub fn resume_operations(env: Env) -> Result<(), Error> {
        let admin = admin(&env)?;
        admin.require_auth();

        env.storage().instance().set(&DataKey::Paused, &false);

        // Reset hourly volume tracking
        env.storage().instance().set(&DataKey::HourlyVolume, &0i128);
        env.storage()
            .instance()
            .set(&DataKey::HourlyVolumeStartTime, &env.ledger().timestamp());

        env.events().publish((symbol_short!("resumed"),), ());
        Ok(())
    }

    /// Check if circuit breaker is active
    pub fn is_paused(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&DataKey::Paused)
            .unwrap_or(false)
    }

    /// Validate operation (called by investment/settlement contracts)
    pub fn validate_operation(env: Env) -> Result<(), Error> {
        let is_paused: bool = env
            .storage()
            .instance()
            .get(&DataKey::Paused)
            .unwrap_or(false);
        if is_paused {
            return Err(Error::CircuitBreakerActive);
        }
        Ok(())
    }

    /// Get threshold for a metric type
    pub fn get_threshold(env: Env, metric_type: MetricType) -> Option<i128> {
        env.storage()
            .instance()
            .get::<DataKey, Threshold>(&DataKey::Threshold(metric_type))
            .map(|t| t.max_value)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::Env;

    fn setup() -> (Env, CircuitBreakerContractClient<'static>, Address) {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(CircuitBreakerContract, ());
        let client = CircuitBreakerContractClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        (env, client, admin)
    }

    #[test]
    fn test_set_threshold() {
        let (_env, client, admin) = setup();
        client.initialize(&admin);

        client.set_threshold(&MetricType::SingleInvestment, &1000000);

        let threshold = client.get_threshold(&MetricType::SingleInvestment);
        assert_eq!(threshold, Some(1000000));
    }

    #[test]
    fn test_circuit_breaker_trips() {
        let (_env, client, admin) = setup();
        client.initialize(&admin);

        // Set threshold
        client.set_threshold(&MetricType::SingleInvestment, &1000000);

        // Record metric that exceeds threshold
        client.record_metric(&MetricType::SingleInvestment, &2000000);

        // Circuit breaker should be tripped
        assert!(client.is_paused());

        assert_eq!(
            client.try_validate_operation(),
            Err(Ok(Error::CircuitBreakerActive))
        );
        assert_eq!(
            client.try_record_metric(&MetricType::SingleInvestment, &1),
            Err(Ok(Error::CircuitBreakerActive))
        );
    }

    #[test]
    fn test_resume_operations() {
        let (_env, client, admin) = setup();
        client.initialize(&admin);

        client.set_threshold(&MetricType::SingleInvestment, &1000000);
        client.record_metric(&MetricType::SingleInvestment, &2000000);

        assert!(client.is_paused());

        // Resume
        client.resume_operations();
        assert!(!client.is_paused());
    }

    #[test]
    fn uninitialized_and_double_init_return_typed_errors() {
        let (_env, client, admin) = setup();
        assert_eq!(
            client.try_set_threshold(&MetricType::DefaultRate, &1),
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
