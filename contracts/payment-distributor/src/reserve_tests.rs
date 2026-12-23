//! Tests for attributed invoice reserves (#702).

#![cfg(test)]
#![allow(deprecated)]

use super::*;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::{Address, Env, Symbol};

struct Ctx<'a> {
    env: Env,
    admin: Address,
    escrow: Address,
    token: Address,
    client: PaymentDistributorClient<'a>,
}

/// A distributor bound to `escrow` and holding `held` units of `token`.
fn setup<'a>(held: i128) -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(PaymentDistributor, ());
    let client = PaymentDistributorClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    let escrow = Address::generate(&env);
    client.set_escrow_contract(&admin, &escrow);
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    StellarAssetClient::new(&env, &token).mint(&id, &held);
    Ctx {
        env,
        admin,
        escrow,
        token,
        client,
    }
}

impl Ctx<'_> {
    fn balance(&self, who: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(who)
    }

    fn invoice(&self, name: &str) -> Symbol {
        Symbol::new(&self.env, name)
    }

    fn refund_payload(
        &self,
        funder: &Address,
    ) -> (soroban_sdk::Vec<Address>, soroban_sdk::Vec<i128>) {
        (
            soroban_sdk::vec![&self.env, self.token.clone(), funder.clone()],
            soroban_sdk::vec![&self.env, 100i128],
        )
    }
}

// ── #702: reserves are attributed per invoice ──────────────────────────────

#[test]
fn invoice_refund_returns_only_that_invoices_reserve_once() {
    let c = setup(1_000);
    c.client
        .reserve_for_invoice(&c.escrow, &c.token, &c.invoice("A"), &300);
    c.client
        .reserve_for_invoice(&c.escrow, &c.token, &c.invoice("B"), &500);

    assert_eq!(
        c.client
            .refund_invoice_excess(&c.escrow, &c.token, &c.invoice("A")),
        300
    );
    assert_eq!(c.balance(&c.escrow), 300);
    assert_eq!(c.balance(&c.client.address), 700);

    // The same residual cannot be reclaimed twice.
    assert_eq!(
        c.client
            .try_refund_invoice_excess(&c.escrow, &c.token, &c.invoice("A")),
        Err(Ok(Error::NothingToRefund))
    );
    // Invoice B still holds its own reserve.
    assert_eq!(
        c.client
            .refund_invoice_excess(&c.escrow, &c.token, &c.invoice("B")),
        500
    );
    assert_eq!(c.balance(&c.client.address), 200);
}

#[test]
fn dust_and_excess_refunds_leave_reserved_funds_alone() {
    let c = setup(1_000);
    c.client
        .reserve_for_invoice(&c.escrow, &c.token, &c.invoice("A"), &600);

    // 400 is unreserved dust; the fee recipient (the admin) receives only that.
    assert_eq!(c.client.sweep_dust(&c.admin, &c.token), 400);
    assert_eq!(c.balance(&c.admin), 400);
    assert_eq!(c.balance(&c.client.address), 600);
    assert_eq!(
        c.client.try_sweep_dust(&c.admin, &c.token),
        Err(Ok(Error::NothingToSweep))
    );
    assert_eq!(
        c.client
            .try_refund_excess(&c.escrow, &c.token, &c.invoice("A")),
        Err(Ok(Error::NothingToRefund))
    );

    // Extra unreserved funds can be refunded without touching the reserve.
    StellarAssetClient::new(&c.env, &c.token).mint(&c.client.address, &50);
    assert_eq!(
        c.client.refund_excess(&c.escrow, &c.token, &c.invoice("A")),
        50
    );
    assert_eq!(c.balance(&c.client.address), 600);
}

#[test]
fn reserving_more_than_the_unreserved_balance_is_rejected() {
    let c = setup(1_000);
    c.client
        .reserve_for_invoice(&c.escrow, &c.token, &c.invoice("A"), &700);
    assert_eq!(
        c.client
            .try_reserve_for_invoice(&c.escrow, &c.token, &c.invoice("B"), &301),
        Err(Ok(Error::InsufficientBalance))
    );
    assert_eq!(
        c.client
            .try_reserve_for_invoice(&c.escrow, &c.token, &c.invoice("B"), &0),
        Err(Ok(Error::InvalidAmount))
    );
    let intruder = Address::generate(&c.env);
    assert_eq!(
        c.client
            .try_reserve_for_invoice(&intruder, &c.token, &c.invoice("B"), &1),
        Err(Ok(Error::UnauthorizedEscrow))
    );
    assert_eq!(
        c.client
            .try_refund_invoice_excess(&intruder, &c.token, &c.invoice("A")),
        Err(Ok(Error::UnauthorizedEscrow))
    );
}
