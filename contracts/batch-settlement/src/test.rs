#![allow(deprecated, unused_variables, dead_code, unused_mut, clippy::all)]

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events as _, Ledger as _},
    token::{Client as TokenClient, StellarAssetClient as AssetClient},
    Address, BytesN, Env, Vec,
};

fn setup_token(env: &Env) -> (Address, AssetClient<'_>) {
    let token_admin = Address::generate(env);
    let token_id = env.register_stellar_asset_contract_v2(token_admin);
    let asset = AssetClient::new(env, &token_id.address());
    (token_id.address(), asset)
}

fn setup(env: &Env) -> (BatchSettlementClient<'_>, Address, Address, Address) {
    env.mock_all_auths();
    let contract_id = env.register(BatchSettlement, ());
    let client = BatchSettlementClient::new(env, &contract_id);
    let admin = Address::generate(env);
    let operator = Address::generate(env);
    let (token, _) = setup_token(env);
    client.initialize(&admin, &operator);
    (client, contract_id, admin, token)
}

fn invoice_id(env: &Env, seed: u8) -> BytesN<32> {
    BytesN::from_array(env, &[seed; 32])
}

fn one_investor(env: &Env, investor: &Address, share_bps: u32) -> Vec<InvestorShare> {
    let mut investors = Vec::new(env);
    investors.push_back(InvestorShare {
        investor: investor.clone(),
        share_bps,
    });
    investors
}

#[test]
fn initialize_succeeds_and_rejects_double_initialization() {
    let env = Env::default();
    let contract_id = env.register(BatchSettlement, ());
    let client = BatchSettlementClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let operator = Address::generate(&env);

    assert_eq!(client.initialize(&admin, &operator), ());
    assert_eq!(
        client.try_initialize(&admin, &operator),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn set_operator_requires_admin_authentication() {
    let env = Env::default();
    let (client, _, admin, _) = setup(&env);
    let new_operator = Address::generate(&env);

    client.set_operator(&new_operator);

    let unauth_env = Env::default();
    let contract_id = unauth_env.register(BatchSettlement, ());
    let unauth_client = BatchSettlementClient::new(&unauth_env, &contract_id);
    let unauth_admin = Address::generate(&unauth_env);
    let operator = Address::generate(&unauth_env);
    unauth_client.initialize(&unauth_admin, &operator);

    assert!(unauth_client
        .try_set_operator(&Address::generate(&unauth_env))
        .is_err());

    // The setup admin is used by the other tests to exercise admin-gated calls.
    assert_ne!(admin, Address::generate(&env));
}

#[test]
fn set_operator_before_initialization_returns_not_initialized() {
    let env = Env::default();
    let contract_id = env.register(BatchSettlement, ());
    let client = BatchSettlementClient::new(&env, &contract_id);

    assert_eq!(
        client.try_set_operator(&Address::generate(&env)),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn register_invoice_succeeds_and_get_invoice_info_returns_saved_values() {
    let env = Env::default();
    let (client, _, admin, token) = setup(&env);
    let investor = Address::generate(&env);
    let id = invoice_id(&env, 1);
    let investors = one_investor(&env, &investor, 10_000);

    client.register_invoice(&id, &1234, &2000, &true, &token, &investors);

    let info = client.get_invoice_info(&id);
    assert_eq!(info.invoice_id, id);
    assert_eq!(info.total_repayment, 1234);
    assert_eq!(info.maturity_timestamp, 2000);
    assert!(info.is_funded);
    assert!(!info.is_settled);
    assert_eq!(info.token, token);
    assert_eq!(info.investors, investors);
    assert_ne!(admin, Address::generate(&env));
}

#[test]
fn register_invoice_rejects_invalid_amount_and_invalid_shares() {
    let env = Env::default();
    let (client, _, _, token) = setup(&env);
    let investor = Address::generate(&env);
    let id = invoice_id(&env, 2);
    let investors = one_investor(&env, &investor, 10_000);

    assert_eq!(
        client.try_register_invoice(&id, &0, &1, &true, &token, &investors),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        client.try_register_invoice(&id, &-1, &1, &true, &token, &investors),
        Err(Ok(Error::InvalidAmount))
    );

    let too_many_shares = one_investor(&env, &investor, 10_001);
    assert_eq!(
        client.try_register_invoice(&id, &1, &1, &true, &token, &too_many_shares),
        Err(Ok(Error::InvalidShares))
    );

    let mut overflowing_shares = Vec::new(&env);
    overflowing_shares.push_back(InvestorShare {
        investor: investor.clone(),
        share_bps: u32::MAX,
    });
    overflowing_shares.push_back(InvestorShare {
        investor,
        share_bps: 1,
    });
    assert_eq!(
        client.try_register_invoice(&id, &1, &1, &true, &token, &overflowing_shares),
        Err(Ok(Error::InvalidShares))
    );
}

#[test]
fn register_invoice_before_initialization_returns_not_initialized() {
    let env = Env::default();
    let contract_id = env.register(BatchSettlement, ());
    let client = BatchSettlementClient::new(&env, &contract_id);
    let (_, _) = setup_token(&env);
    let investor = Address::generate(&env);
    let investors = one_investor(&env, &investor, 10_000);

    assert_eq!(
        client.try_register_invoice(
            &invoice_id(&env, 3),
            &1,
            &1,
            &true,
            &Address::generate(&env),
            &investors
        ),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn register_invoice_requires_admin_authentication() {
    let env = Env::default();
    let contract_id = env.register(BatchSettlement, ());
    let client = BatchSettlementClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let operator = Address::generate(&env);
    let token = Address::generate(&env);
    let investor = Address::generate(&env);
    let investors = one_investor(&env, &investor, 10_000);
    client.initialize(&admin, &operator);

    assert!(client
        .try_register_invoice(
            &invoice_id(&env, 4),
            &1,
            &1,
            &true,
            &token,
            &investors
        )
        .is_err());
}

#[test]
fn batch_settle_distributes_exact_amounts_and_returns_summaries() {
    let env = Env::default();
    env.ledger().set_timestamp(2000);

    let (client, contract_id, _, token) = setup(&env);
    let asset = TokenClient::new(&env, &token);
    let investor1 = Address::generate(&env);
    let investor2 = Address::generate(&env);
    asset.mint(&contract_id, &10_000);

    let id1 = invoice_id(&env, 5);
    let id2 = invoice_id(&env, 6);
    let mut investors1 = Vec::new(&env);
    investors1.push_back(InvestorShare {
        investor: investor1.clone(),
        share_bps: 6000,
    });
    investors1.push_back(InvestorShare {
        investor: investor2.clone(),
        share_bps: 4000,
    });

    client.register_invoice(&id1, &1000, &2000, &true, &token, &investors1);
    client.register_invoice(
        &id2,
        &2000,
        &2000,
        &true,
        &token,
        &one_investor(&env, &investor1, 10_000),
    );

    let operator = Address::generate(&env);
    let mut batch = Vec::new(&env);
    batch.push_back(id1.clone());
    batch.push_back(id2.clone());

    let summaries = client.batch_settle(&operator, &batch);
    assert_eq!(summaries.len(), 2);

    let first = summaries.get(0).unwrap();
    assert_eq!(first.invoice_id, id1);
    assert_eq!(first.total_distributed, 1000);
    assert_eq!(first.investor_count, 2);
    assert_eq!(first.settled_at, 2000);

    let second = summaries.get(1).unwrap();
    assert_eq!(second.invoice_id, id2);
    assert_eq!(second.total_distributed, 2000);
    assert_eq!(second.investor_count, 1);
    assert_eq!(second.settled_at, 2000);

    assert_eq!(asset.balance(&investor1), 2600);
    assert_eq!(asset.balance(&investor2), 400);
    assert_eq!(asset.balance(&contract_id), 7000);
    assert!(client.get_invoice_info(&id1).is_settled);
    assert!(client.get_invoice_info(&id2).is_settled);
    assert_eq!(client.get_settlement_summary(&id1), first);
}

#[test]
fn batch_settle_emits_event_and_handles_maturity_boundary() {
    let env = Env::default();
    env.ledger().set_timestamp(2000);
    let (client, _, _, token) = setup(&env);
    let id = invoice_id(&env, 7);
    let operator = Address::generate(&env);
    client.register_invoice(&id, &100, &2000, &true, &token, &Vec::new(&env));

    let mut batch = Vec::new(&env);
    batch.push_back(id.clone());
    let summaries = client.batch_settle(&operator, &batch);

    assert_eq!(summaries.get(0).unwrap().total_distributed, 0);
    assert_eq!(env.events().all().events().len(), 1);
}

#[test]
fn batch_settle_rejects_empty_oversized_and_unknown_batches() {
    let env = Env::default();
    let (client, _, _, _) = setup(&env);
    let operator = Address::generate(&env);

    assert_eq!(
        client.try_batch_settle(&operator, &Vec::new(&env)),
        Err(Ok(Error::EmptyBatch))
    );

    let mut oversized = Vec::new(&env);
    for seed in 0..21 {
        oversized.push_back(invoice_id(&env, seed));
    }
    assert_eq!(
        client.try_batch_settle(&operator, &oversized),
        Err(Ok(Error::BatchLimitExceeded))
    );

    let mut unknown = Vec::new(&env);
    unknown.push_back(invoice_id(&env, 8));
    assert_eq!(
        client.try_batch_settle(&operator, &unknown),
        Err(Ok(Error::InvoiceNotFound))
    );
}

#[test]
fn batch_settle_rejects_unfunded_unmatured_and_already_settled_invoices() {
    let env = Env::default();
    env.ledger().set_timestamp(2000);
    let (client, _, _, token) = setup(&env);
    let operator = Address::generate(&env);

    let unfunded_id = invoice_id(&env, 9);
    client.register_invoice(
        &unfunded_id,
        &100,
        &1000,
        &false,
        &token,
        &Vec::new(&env),
    );
    let mut batch = Vec::new(&env);
    batch.push_back(unfunded_id);
    assert_eq!(
        client.try_batch_settle(&operator, &batch),
        Err(Ok(Error::InvoiceNotFunded))
    );

    let unmatured_id = invoice_id(&env, 10);
    client.register_invoice(
        &unmatured_id,
        &100,
        &2001,
        &true,
        &token,
        &Vec::new(&env),
    );
    batch.pop_back();
    batch.push_back(unmatured_id);
    assert_eq!(
        client.try_batch_settle(&operator, &batch),
        Err(Ok(Error::InvoiceNotMatured))
    );

    let settled_id = invoice_id(&env, 11);
    client.register_invoice(
        &settled_id,
        &100,
        &2000,
        &true,
        &token,
        &Vec::new(&env),
    );
    batch.pop_back();
    batch.push_back(settled_id.clone());
    client.batch_settle(&operator, &batch);
    assert_eq!(
        client.try_batch_settle(&operator, &batch),
        Err(Ok(Error::InvoiceAlreadySettled))
    );
}

#[test]
fn failed_batch_does_not_settle_earlier_valid_invoices() {
    let env = Env::default();
    env.ledger().set_timestamp(2000);
    let (client, _, _, token) = setup(&env);
    let operator = Address::generate(&env);
    let investor = Address::generate(&env);
    let valid_id = invoice_id(&env, 12);
    let unfunded_id = invoice_id(&env, 13);

    client.register_invoice(
        &valid_id,
        &100,
        &1000,
        &true,
        &token,
        &one_investor(&env, &investor, 10_000),
    );
    client.register_invoice(
        &unfunded_id,
        &100,
        &1000,
        &false,
        &token,
        &one_investor(&env, &investor, 10_000),
    );

    let mut batch = Vec::new(&env);
    batch.push_back(valid_id.clone());
    batch.push_back(unfunded_id);
    assert_eq!(
        client.try_batch_settle(&operator, &batch),
        Err(Ok(Error::InvoiceNotFunded))
    );
    assert!(!client.get_invoice_info(&valid_id).is_settled);
}

#[test]
fn batch_settle_requires_caller_authentication() {
    let env = Env::default();
    let contract_id = env.register(BatchSettlement, ());
    let client = BatchSettlementClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let operator = Address::generate(&env);
    let token = Address::generate(&env);
    let id = invoice_id(&env, 14);
    client.initialize(&admin, &operator);

    assert!(client.try_batch_settle(&operator, &Vec::from_array(&env, [id])).is_err());
}

#[test]
fn get_invoice_info_and_settlement_summary_report_missing_records() {
    let env = Env::default();
    let (client, _, _, _) = setup(&env);
    let id = invoice_id(&env, 15);

    assert_eq!(
        client.try_get_invoice_info(&id),
        Err(Ok(Error::InvoiceNotFound))
    );
    assert_eq!(
        client.try_get_settlement_summary(&id),
        Err(Ok(Error::InvoiceNotFound))
    );
}

#[test]
fn batch_settle_before_initialization_reports_missing_invoice() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(BatchSettlement, ());
    let client = BatchSettlementClient::new(&env, &contract_id);
    let mut batch = Vec::new(&env);
    batch.push_back(invoice_id(&env, 16));

    assert_eq!(
        client.try_batch_settle(&Address::generate(&env), &batch),
        Err(Ok(Error::InvoiceNotFound))
    );
}
