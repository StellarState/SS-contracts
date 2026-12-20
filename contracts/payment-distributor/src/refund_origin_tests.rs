//! Tests for origin-bound refunds (#701).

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

// ── #701: refunds honor the configured escrow origin ───────────────────────

#[test]
fn refund_from_a_non_bound_origin_is_rejected_without_side_effects() {
    let c = setup(1_000);
    let funder = Address::generate(&c.env);
    let (addresses, amounts) = c.refund_payload(&funder);
    let intruder = Address::generate(&c.env);

    assert_eq!(
        c.client.try_distribute_refund(
            &intruder,
            &c.invoice("INV1"),
            &addresses,
            &amounts,
            &ESCROW_STATUS_REFUNDED,
        ),
        Err(Ok(Error::UnauthorizedEscrow))
    );
    assert_eq!(c.balance(&funder), 0);
    assert_eq!(c.balance(&c.client.address), 1_000);
    assert!(
        !c.client
            .get_distribution_state(&intruder, &c.invoice("INV1"))
            .refund_distributed
    );

    // The bound escrow can still submit the same refund afterwards.
    c.client.distribute_refund(
        &c.escrow,
        &c.invoice("INV1"),
        &addresses,
        &amounts,
        &ESCROW_STATUS_REFUNDED,
    );
    assert_eq!(c.balance(&funder), 100);
}

#[test]
fn refund_is_open_when_no_escrow_is_bound() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(PaymentDistributor, ());
    let client = PaymentDistributorClient::new(&env, &id);
    client.initialize(&Address::generate(&env));
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    StellarAssetClient::new(&env, &token).mint(&id, &500);
    let funder = Address::generate(&env);
    let anyone = Address::generate(&env);
    client.distribute_refund(
        &anyone,
        &Symbol::new(&env, "INV1"),
        &soroban_sdk::vec![&env, token.clone(), funder.clone()],
        &soroban_sdk::vec![&env, 100i128],
        &ESCROW_STATUS_REFUNDED,
    );
    assert_eq!(TokenClient::new(&env, &token).balance(&funder), 100);
}

#[test]
fn updating_the_bound_escrow_locks_out_the_old_origin_for_refunds() {
    let c = setup(1_000);
    let funder = Address::generate(&c.env);
    let (addresses, amounts) = c.refund_payload(&funder);
    let new_escrow = Address::generate(&c.env);
    c.client.set_escrow_contract(&c.admin, &new_escrow);

    assert_eq!(
        c.client.try_distribute_refund(
            &c.escrow,
            &c.invoice("INV1"),
            &addresses,
            &amounts,
            &ESCROW_STATUS_REFUNDED,
        ),
        Err(Ok(Error::UnauthorizedEscrow))
    );
    c.client.distribute_refund(
        &new_escrow,
        &c.invoice("INV1"),
        &addresses,
        &amounts,
        &ESCROW_STATUS_REFUNDED,
    );
    assert_eq!(c.balance(&funder), 100);
}
