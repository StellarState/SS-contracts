#![cfg(test)]
extern crate std;

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, Env, Symbol, TryFromVal, Val, Vec};

use crate::{FundingError, FundingThresholdContract, FundingThresholdContractClient, InvoiceState};

const NOW: u64 = 1_000;
const WINDOW: u64 = 500;
const ID: u64 = 1;

struct Ctx<'a> {
    env: Env,
    client: FundingThresholdContractClient<'a>,
}

/// Invoice 1 targets 1_000 with a 600 minimum and a 500 second window.
fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(FundingThresholdContract, ());
    let client = FundingThresholdContractClient::new(&env, &id);
    client.create_invoice(&ID, &1_000, &600, &WINDOW);
    Ctx { env, client }
}

/// All events whose first topic is `name`, as `(topics, data)`.
fn events_named(env: &Env, name: &str) -> std::vec::Vec<(Vec<Val>, Val)> {
    let mut found = std::vec::Vec::new();
    let all = env.events().all();
    for e in all.events().iter() {
        let soroban_sdk::xdr::ContractEventBody::V0(v0) = &e.body;
        let topics = Vec::<Val>::try_from_val(
            env,
            &soroban_sdk::xdr::ScVal::Vec(Some(v0.topics.clone().into())),
        )
        .unwrap();
        let data = Val::try_from_val(env, &v0.data).unwrap();
        if let Some(first) = topics.get(0) {
            if let Ok(sym) = Symbol::try_from_val(env, &first) {
                if sym == Symbol::new(env, name) {
                    found.push((topics, data));
                }
            }
        }
    }
    found
}

// ── create_invoice / get_invoice ───────────────────────────────────────────

#[test]
fn create_invoice_stores_terms_and_an_empty_investment_list() {
    let c = setup();
    let invoice = c.client.get_invoice(&ID).unwrap();
    assert_eq!(invoice.invoice_id, ID);
    assert_eq!(invoice.target_amount, 1_000);
    assert_eq!(invoice.min_funding_amount, 600);
    assert_eq!(invoice.current_funding, 0);
    assert_eq!(invoice.window_close, NOW + WINDOW);
    assert!(invoice.state == InvoiceState::Open);
    assert_eq!(c.client.get_investments(&ID).len(), 0);
}

#[test]
fn unknown_invoice_has_no_record_and_no_investments() {
    let c = setup();
    assert!(c.client.get_invoice(&99).is_none());
    assert_eq!(c.client.get_investments(&99).len(), 0);
}

// ── invest ─────────────────────────────────────────────────────────────────

#[test]
fn invest_records_the_amount_and_needs_the_investor_signature() {
    let c = setup();
    let investor = Address::generate(&c.env);
    c.client.invest(&ID, &investor, &250);
    assert_eq!(c.env.auths()[0].0, investor);

    assert_eq!(c.client.get_invoice(&ID).unwrap().current_funding, 250);
    let investments = c.client.get_investments(&ID);
    assert_eq!(investments.len(), 1);
    assert_eq!(investments.get(0).unwrap().investor, investor);
    assert_eq!(investments.get(0).unwrap().amount, 250);

    c.env.mock_auths(&[]);
    assert!(c.client.try_invest(&ID, &investor, &1).is_err());
    assert_eq!(c.client.get_invoice(&ID).unwrap().current_funding, 250);
}

#[test]
fn repeated_investments_from_one_investor_are_kept_separately() {
    let c = setup();
    let investor = Address::generate(&c.env);
    c.client.invest(&ID, &investor, &100);
    c.client.invest(&ID, &investor, &200);
    c.client.invest(&ID, &Address::generate(&c.env), &50);
    assert_eq!(c.client.get_invoice(&ID).unwrap().current_funding, 350);
    let investments = c.client.get_investments(&ID);
    assert_eq!(investments.len(), 3);
    assert_eq!(investments.get(0).unwrap().amount, 100);
    assert_eq!(investments.get(1).unwrap().amount, 200);
}

#[test]
fn invest_is_rejected_for_unknown_invoices_and_after_the_window() {
    let c = setup();
    let investor = Address::generate(&c.env);
    assert!(c.client.try_invest(&99, &investor, &10).is_err());

    // The last second of the window is still open; the close time is not.
    c.env.ledger().set_timestamp(NOW + WINDOW - 1);
    c.client.invest(&ID, &investor, &10);
    c.env.ledger().set_timestamp(NOW + WINDOW);
    assert!(c.client.try_invest(&ID, &investor, &10).is_err());
    assert_eq!(c.client.get_invoice(&ID).unwrap().current_funding, 10);
}

#[test]
fn invest_is_rejected_once_the_invoice_is_no_longer_open() {
    let c = setup();
    let investor = Address::generate(&c.env);
    c.client.invest(&ID, &investor, &700);
    c.env.ledger().set_timestamp(NOW + WINDOW);
    c.client.check_funding_threshold(&ID);
    c.env.ledger().set_timestamp(NOW);
    assert!(c.client.try_invest(&ID, &investor, &1).is_err());
}

// ── check_funding_threshold ────────────────────────────────────────────────

#[test]
fn check_before_the_window_closes_or_for_unknown_invoices_fails() {
    let c = setup();
    assert_eq!(
        c.client.try_check_funding_threshold(&ID),
        Err(Ok(FundingError::WindowStillOpen))
    );
    c.env.ledger().set_timestamp(NOW + WINDOW - 1);
    assert_eq!(
        c.client.try_check_funding_threshold(&ID),
        Err(Ok(FundingError::WindowStillOpen))
    );
    assert_eq!(
        c.client.try_check_funding_threshold(&99),
        Err(Ok(FundingError::InvoiceNotFound))
    );
}

#[test]
fn funding_exactly_at_the_minimum_goes_live() {
    let c = setup();
    c.client.invest(&ID, &Address::generate(&c.env), &600);
    c.env.ledger().set_timestamp(NOW + WINDOW);
    c.client.check_funding_threshold(&ID);

    assert!(c.client.get_invoice(&ID).unwrap().state == InvoiceState::Live);
    let success = events_named(&c.env, "FundingSuccess");
    assert_eq!(success.len(), 1);
    assert_eq!(i128::try_from_val(&c.env, &success[0].1).unwrap(), 600);
    assert_eq!(events_named(&c.env, "Refund").len(), 0);
}

#[test]
fn funding_above_the_target_still_goes_live() {
    let c = setup();
    c.client.invest(&ID, &Address::generate(&c.env), &1_500);
    c.env.ledger().set_timestamp(NOW + WINDOW);
    c.client.check_funding_threshold(&ID);
    assert!(c.client.get_invoice(&ID).unwrap().state == InvoiceState::Live);
}

#[test]
fn funding_one_below_the_minimum_fails_and_refunds_every_investment() {
    let c = setup();
    let a = Address::generate(&c.env);
    let b = Address::generate(&c.env);
    c.client.invest(&ID, &a, &300);
    c.client.invest(&ID, &b, &200);
    c.client.invest(&ID, &a, &99);
    c.env.ledger().set_timestamp(NOW + WINDOW);
    c.client.check_funding_threshold(&ID);

    assert!(c.client.get_invoice(&ID).unwrap().state == InvoiceState::FundingFailed);
    let refunds = events_named(&c.env, "Refund");
    assert_eq!(refunds.len(), 3);
    assert_eq!(
        <(Address, i128)>::try_from_val(&c.env, &refunds[0].1).unwrap(),
        (a.clone(), 300)
    );
    assert_eq!(
        <(Address, i128)>::try_from_val(&c.env, &refunds[1].1).unwrap(),
        (b, 200)
    );
    assert_eq!(
        <(Address, i128)>::try_from_val(&c.env, &refunds[2].1).unwrap(),
        (a, 99)
    );

    let missed = events_named(&c.env, "FundingThresholdMissed");
    assert_eq!(missed.len(), 1);
    assert_eq!(
        <(i128, i128, i128)>::try_from_val(&c.env, &missed[0].1).unwrap(),
        (1_000, 600, 599)
    );
}

#[test]
fn an_invoice_can_only_be_checked_once() {
    let c = setup();
    c.env.ledger().set_timestamp(NOW + WINDOW);
    c.client.check_funding_threshold(&ID);
    assert!(c.client.get_invoice(&ID).unwrap().state == InvoiceState::FundingFailed);
    assert_eq!(
        c.client.try_check_funding_threshold(&ID),
        Err(Ok(FundingError::AlreadyChecked))
    );
}

#[test]
fn ttl_extended_on_create_and_state_changes() {
    let c = setup();
    // Record survives past the default archival threshold.
    // With TTL_THRESHOLD = 518_400 and TTL_EXTEND_TO = 3_110_400,
    // advancing 1_000_000 ledgers leaves ~2_110_400 ledgers of life.
    c.env.ledger().set_sequence(c.env.ledger().sequence() + 1_000_000);

    // Invoice and investments must still be readable.
    let invoice = c.client.get_invoice(&ID);
    assert!(invoice.is_some());
    let investments = c.client.get_investments(&ID);
    assert_eq!(investments.len(), 0);

    // Further state changes extend the TTL again.
    let investor = Address::generate(&c.env);
    c.env.ledger().set_timestamp(NOW);
    c.client.invest(&ID, &investor, &500);
    c.env.ledger().set_sequence(c.env.ledger().sequence() + 1_000_000);

    let invoice = c.client.get_invoice(&ID);
    assert!(invoice.is_some());
    let investments = c.client.get_investments(&ID);
    assert_eq!(investments.len(), 1);
}
