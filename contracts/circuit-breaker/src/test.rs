use super::*;
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _};
use soroban_sdk::xdr::{ContractEvent, ContractEventBody, ScVal};
use soroban_sdk::{Address, Env, Symbol, TryFromVal, Val, Vec};

fn setup(env: &Env) -> (Address, Address, CircuitBreakerContractClient<'_>) {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let contract_id = env.register_contract(None, CircuitBreakerContract);
    let client = CircuitBreakerContractClient::new(env, &contract_id);
    client.initialize(&admin);
    (contract_id, admin, client)
}

fn parse_event(env: &Env, event: &ContractEvent) -> (Vec<Val>, Val) {
    let ContractEventBody::V0(v0) = &event.body;
    let raw_topics = ScVal::Vec(Some(v0.topics.clone().into()));
    let topics = Vec::<Val>::try_from_val(env, &raw_topics).unwrap();
    let data = Val::try_from_val(env, &v0.data).unwrap();
    (topics, data)
}

fn event_count(env: &Env, name: &str) -> u32 {
    let mut count = 0;
    for event in env.events().all().events().iter() {
        let (topics, _) = parse_event(env, event);
        let topic = Symbol::try_from_val(env, &topics.get(0).unwrap()).unwrap();
        if topic == Symbol::new(env, name) {
            count += 1;
        }
    }
    count
}

#[test]
fn initialize_sets_the_initial_state() {
    let env = Env::default();
    let (_, admin, client) = setup(&env);

    assert!(!client.is_paused());
    assert_eq!(client.get_threshold(&MetricType::HourlyVolume), None);
    assert_eq!(client.get_threshold(&MetricType::SingleInvestment), None);
    assert_eq!(client.get_threshold(&MetricType::DefaultRate), None);

    let admin_recorded = env.as_contract(&env.register_contract(None, CircuitBreakerContract), || {
        env.storage().instance().get::<DataKey, Address>(&DataKey::Admin)
    });
    assert!(admin_recorded.is_err() || admin_recorded.unwrap().is_none());
}

#[test]
fn initialize_rejects_double_initialization() {
    let env = Env::default();
    let (_, admin, client) = setup(&env);
    assert!(client.try_initialize(&admin).is_err());
}

#[test]
fn initialize_requires_the_admin_signature() {
    let env = Env::default();
    let contract_id = env.register_contract(None, CircuitBreakerContract);
    let client = CircuitBreakerContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);

    env.mock_auths(&[]);
    let result = client.try_initialize(&admin);

    // This test documents the security requirement. A missing
    // admin.require_auth() in the contract will make this assertion fail.
    assert!(result.is_err());
}

#[test]
fn calls_before_initialization_fail_except_read_only_queries() {
    let env = Env::default();
    let contract_id = env.register_contract(None, CircuitBreakerContract);
    let client = CircuitBreakerContractClient::new(&env, &contract_id);

    assert!(!client.is_paused());
    assert_eq!(client.get_threshold(&MetricType::HourlyVolume), None);

    assert!(client.try_set_threshold(&MetricType::HourlyVolume, &100).is_err());
    assert!(client.try_resume_operations().is_err());
}

#[test]
fn set_threshold_accepts_success_and_zero_boundary() {
    let env = Env::default();
    let (_, _, client) = setup(&env);

    client.set_threshold(&MetricType::HourlyVolume, &0);
    assert_eq!(client.get_threshold(&MetricType::HourlyVolume), Some(0));

    client.set_threshold(&MetricType::SingleInvestment, &i128::MAX);
    assert_eq!(
        client.get_threshold(&MetricType::SingleInvestment),
        Some(i128::MAX)
    );

    assert_eq!(event_count(&env, "set_thr"), 2);
}

#[test]
fn set_threshold_rejects_a_non_admin_caller() {
    let env = Env::default();
    let (_, _, client) = setup(&env);

    env.mock_auths(&[]);
    assert!(client
        .try_set_threshold(&MetricType::DefaultRate, &100)
        .is_err());

    assert_eq!(client.get_threshold(&MetricType::DefaultRate), None);
}

#[test]
fn direct_metric_at_exact_threshold_does_not_trip() {
    let env = Env::default();
    let (_, _, client) = setup(&env);

    client.set_threshold(&MetricType::SingleInvestment, &100);
    client.record_metric(&MetricType::SingleInvestment, &100);

    assert!(!client.is_paused());
    assert_eq!(event_count(&env, "metric"), 1);
    assert_eq!(event_count(&env, "tripped"), 0);
}

#[test]
fn direct_metric_above_threshold_trips_and_is_not_replaced() {
    let env = Env::default();
    let (_, _, client) = setup(&env);

    client.set_threshold(&MetricType::SingleInvestment, &100);
    client.record_metric(&MetricType::SingleInvestment, &101);

    assert!(client.is_paused());
    assert_eq!(event_count(&env, "tripped"), 1);

    assert!(client.try_record_metric(&MetricType::DefaultRate, &1).is_err());
    assert!(client.try_validate_operation().is_err());

    assert_eq!(
        client.try_set_threshold(&MetricType::DefaultRate, &50),
        Ok(())
    );
}

#[test]
fn hourly_volume_accumulates_and_trips_at_the_first_breach() {
    let env = Env::default();
    let (_, _, client) = setup(&env);

    client.set_threshold(&MetricType::HourlyVolume, &100);
    client.record_metric(&MetricType::HourlyVolume, &60);
    assert!(!client.is_paused());

    client.record_metric(&MetricType::HourlyVolume, &40);
    assert!(!client.is_paused());

    client.record_metric(&MetricType::HourlyVolume, &1);
    assert!(client.is_paused());
    assert_eq!(event_count(&env, "tripped"), 1);
}

#[test]
fn hourly_volume_resets_after_one_hour() {
    let env = Env::default();
    env.ledger().set_timestamp(1_000);
    let (_, _, client) = setup(&env);

    client.set_threshold(&MetricType::HourlyVolume, &100);
    client.record_metric(&MetricType::HourlyVolume, &100);
    assert!(!client.is_paused());

    env.ledger().set_timestamp(1_000 + 3_600);
    client.record_metric(&MetricType::HourlyVolume, &1);
    assert!(!client.is_paused());
}

#[test]
fn resume_operations_requires_admin_auth_and_clears_pause_state() {
    let env = Env::default();
    let (_, _, client) = setup(&env);

    client.set_threshold(&MetricType::DefaultRate, &10);
    client.record_metric(&MetricType::DefaultRate, &11);
    assert!(client.is_paused());

    env.mock_auths(&[]);
    assert!(client.try_resume_operations().is_err());
    assert!(client.is_paused());

    env.mock_all_auths();
    client.resume_operations();
    assert!(!client.is_paused());
    client.validate_operation();
    assert_eq!(event_count(&env, "resumed"), 1);
}

#[test]
fn validate_operation_succeeds_only_when_not_paused() {
    let env = Env::default();
    let (_, _, client) = setup(&env);

    client.validate_operation();

    client.set_threshold(&MetricType::DefaultRate, &0);
    client.record_metric(&MetricType::DefaultRate, &1);
    assert!(client.is_paused());
    assert!(client.try_validate_operation().is_err());
}

#[test]
fn negative_values_are_stored_without_overflow_for_direct_metrics() {
    let env = Env::default();
    let (_, _, client) = setup(&env);

    client.set_threshold(&MetricType::DefaultRate, &-1);
    assert_eq!(client.get_threshold(&MetricType::DefaultRate), Some(-1));

    client.record_metric(&MetricType::DefaultRate, &-1);
    assert!(!client.is_paused());

    client.record_metric(&MetricType::DefaultRate, &0);
    assert!(client.is_paused());
}
