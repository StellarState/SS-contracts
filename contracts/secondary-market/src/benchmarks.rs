//! CPU and memory benchmarks for the secondary market contract (#954).
//! Output lines (`[bench] name: cpu=..., mem=...`) are read by
//! `scripts/compare_benchmarks.py`.
#![allow(deprecated)]

extern crate std;
use std::println;

use soroban_sdk::testutils::Address as _;
use soroban_sdk::{Address, BytesN, Env};

use crate::{SecondaryMarket, SecondaryMarketClient};

fn report(name: &str, env: &Env) {
    let budget = env.budget();
    let (cpu, mem) = (budget.cpu_instruction_cost(), budget.memory_bytes_cost());
    println!("[bench] {name}: cpu={cpu}, mem={mem}");
    assert!(cpu > 0);
}

#[test]
fn bench_market_initialize() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(SecondaryMarket, ());
    let client = SecondaryMarketClient::new(&env, &id);
    let admin = Address::generate(&env);
    env.budget().reset_tracker();
    client.initialize(&admin);
    report("market_initialize", &env);
}

#[test]
fn bench_market_get_listings() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(SecondaryMarket, ());
    let client = SecondaryMarketClient::new(&env, &id);
    client.initialize(&Address::generate(&env));
    let invoice = BytesN::from_array(&env, &[1u8; 32]);
    env.budget().reset_tracker();
    client.get_listings(&invoice);
    report("market_get_listings", &env);
}
