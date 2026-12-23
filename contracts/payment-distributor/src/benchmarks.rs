//! CPU and memory benchmarks for the payment distributor contract (#954).
//! Output lines (`[bench] name: cpu=..., mem=...`) are read by
//! `scripts/compare_benchmarks.py`.
#![allow(deprecated)]

extern crate std;
use std::println;

use soroban_sdk::testutils::Address as _;
use soroban_sdk::{Address, Env};

use crate::{PaymentDistributor, PaymentDistributorClient};

fn report(name: &str, env: &Env) {
    let budget = env.budget();
    let (cpu, mem) = (budget.cpu_instruction_cost(), budget.memory_bytes_cost());
    println!("[bench] {name}: cpu={cpu}, mem={mem}");
    assert!(cpu > 0);
}

#[test]
fn bench_distributor_initialize() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(PaymentDistributor, ());
    let client = PaymentDistributorClient::new(&env, &id);
    let admin = Address::generate(&env);
    env.budget().reset_tracker();
    client.initialize(&admin);
    report("distributor_initialize", &env);
}

#[test]
fn bench_distributor_set_fee_recipient() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(PaymentDistributor, ());
    let client = PaymentDistributorClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    let recipient = Address::generate(&env);
    env.budget().reset_tracker();
    client.set_fee_recipient(&admin, &recipient);
    report("distributor_set_fee_recipient", &env);
}
