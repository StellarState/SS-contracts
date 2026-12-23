//! CPU and memory benchmarks for the invoice token contract (#954).
//! Output lines (`[bench] name: cpu=..., mem=...`) are read by
//! `scripts/compare_benchmarks.py`.
#![allow(deprecated)]

extern crate std;
use std::println;

use soroban_sdk::testutils::Address as _;
use soroban_sdk::{symbol_short, Address, Env, String};

use crate::{InvoiceToken, InvoiceTokenClient};

fn setup(env: &Env) -> (InvoiceTokenClient<'_>, Address, Address) {
    env.mock_all_auths();
    let id = env.register(InvoiceToken, ());
    let client = InvoiceTokenClient::new(env, &id);
    let admin = Address::generate(env);
    let minter = Address::generate(env);
    client.initialize(
        &admin,
        &String::from_str(env, "Invoice"),
        &String::from_str(env, "INV"),
        &7,
        &symbol_short!("INV1"),
        &minter,
    );
    (client, admin, minter)
}

fn report(name: &str, env: &Env) {
    let budget = env.budget();
    let (cpu, mem) = (budget.cpu_instruction_cost(), budget.memory_bytes_cost());
    println!("[bench] {name}: cpu={cpu}, mem={mem}");
    assert!(cpu > 0);
}

#[test]
fn bench_token_initialize() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(InvoiceToken, ());
    let client = InvoiceTokenClient::new(&env, &id);
    let admin = Address::generate(&env);
    let minter = Address::generate(&env);
    env.budget().reset_tracker();
    client.initialize(
        &admin,
        &String::from_str(&env, "Invoice"),
        &String::from_str(&env, "INV"),
        &7,
        &symbol_short!("INV1"),
        &minter,
    );
    report("token_initialize", &env);
}

#[test]
fn bench_token_mint() {
    let env = Env::default();
    let (client, _admin, minter) = setup(&env);
    let to = Address::generate(&env);
    env.budget().reset_tracker();
    client.mint(&to, &1_000, &minter);
    report("token_mint", &env);
}

#[test]
fn bench_token_balance() {
    let env = Env::default();
    let (client, _admin, minter) = setup(&env);
    let to = Address::generate(&env);
    client.mint(&to, &1_000, &minter);
    env.budget().reset_tracker();
    client.balance(&to);
    report("token_balance", &env);
}
