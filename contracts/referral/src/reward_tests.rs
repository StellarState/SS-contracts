#![cfg(test)]
extern crate std;

use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{Error, ReferralContract, ReferralContractClient};

struct Ctx<'a> {
    env: Env,
    admin: Address,
    referrer: Address,
    wallet: Address,
    client: ReferralContractClient<'a>,
}

fn inv(env: &Env, seed: u8) -> BytesN<32> {
    BytesN::from_array(env, &[seed; 32])
}

/// Cooldown of 100 ledgers and a reward cap of 50; `wallet` is referred.
fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_sequence_number(1_000);
    let id = env.register(ReferralContract, ());
    let client = ReferralContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin, &100, &50);
    let referrer = Address::generate(&env);
    let wallet = Address::generate(&env);
    client.register_referral(&wallet, &referrer);
    Ctx {
        env,
        admin,
        referrer,
        wallet,
        client,
    }
}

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

#[test]
fn initialize_runs_once_with_a_positive_cap() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(ReferralContract, ());
    let client = ReferralContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    assert_eq!(
        client.try_initialize(&admin, &10, &0),
        Err(Ok(Error::InvalidConfig))
    );
    client.initialize(&admin, &10, &5);
    assert_eq!(
        client.try_initialize(&admin, &10, &5),
        Err(Ok(Error::AlreadyInitialized))
    );
    assert_eq!(
        client.try_claim_reward(&Address::generate(&env), &inv(&env, 1), &10),
        Ok(Ok(None))
    );
}

#[test]
fn a_pair_pays_once_and_never_above_the_cap() {
    let c = setup();
    // 20% of 100 is 20, below the cap.
    assert_eq!(
        c.client.claim_reward(&c.wallet, &inv(&c.env, 1), &100),
        Some(20)
    );
    let paid = events_named(&c.env, "referral_reward_paid");
    assert_eq!(c.client.get_referral_stats(&c.referrer).total_earnings, 20);
    assert_eq!(paid.len(), 1);
    assert_eq!(
        <(Address, BytesN<32>, i128)>::try_from_val(&c.env, &paid[0].1).unwrap(),
        (c.wallet.clone(), inv(&c.env, 1), 20)
    );

    // The same pair is rejected even after the cooldown.
    c.env.ledger().set_sequence_number(1_500);
    assert_eq!(
        c.client.claim_reward(&c.wallet, &inv(&c.env, 1), &100),
        None
    );
    let rejected = events_named(&c.env, "referral_reward_rejected");
    assert_eq!(
        <(BytesN<32>, Symbol)>::try_from_val(&c.env, &rejected[0].1).unwrap(),
        (inv(&c.env, 1), Symbol::new(&c.env, "duplicate_pair"))
    );
    assert_eq!(c.client.get_referral_stats(&c.referrer).total_earnings, 20);

    // A large fee is capped at 50 rather than 20% of it.
    assert_eq!(
        c.client.claim_reward(&c.wallet, &inv(&c.env, 2), &10_000),
        Some(50)
    );
}

#[test]
fn rapid_repeats_wait_for_the_cooldown_from_the_accepted_ledger() {
    let c = setup();
    assert_eq!(
        c.client.claim_reward(&c.wallet, &inv(&c.env, 1), &100),
        Some(20)
    );

    // A different invoice right away is rejected by the cooldown.
    c.env.ledger().set_sequence_number(1_099);
    let elig = c.client.get_reward_eligibility(&c.wallet, &inv(&c.env, 2));
    assert!(!elig.eligible);
    assert_eq!(elig.reason, Symbol::new(&c.env, "cooldown"));
    assert_eq!(elig.next_eligible_ledger, 1_100);
    assert_eq!(
        c.client.claim_reward(&c.wallet, &inv(&c.env, 2), &100),
        None
    );

    // The rejection did not restart the cooldown: it ends 100 ledgers after
    // the accepted reward.
    c.env.ledger().set_sequence_number(1_100);
    assert!(
        c.client
            .get_reward_eligibility(&c.wallet, &inv(&c.env, 2))
            .eligible
    );
    assert_eq!(
        c.client.claim_reward(&c.wallet, &inv(&c.env, 2), &100),
        Some(20)
    );
    assert_eq!(c.client.get_referral_stats(&c.referrer).total_earnings, 40);
}

#[test]
fn wallets_without_a_referrer_and_bad_fees_are_rejected() {
    let c = setup();
    let stranger = Address::generate(&c.env);
    assert_eq!(
        c.client.claim_reward(&stranger, &inv(&c.env, 1), &100),
        None
    );
    let elig = c.client.get_reward_eligibility(&stranger, &inv(&c.env, 1));
    assert!(!elig.eligible);
    assert_eq!(elig.reason, Symbol::new(&c.env, "no_referrer"));

    assert_eq!(c.client.claim_reward(&c.wallet, &inv(&c.env, 1), &0), None);
    assert_eq!(c.client.get_referral_stats(&c.referrer).total_earnings, 0);
    // The rejected zero-fee request did not consume the pair.
    assert_eq!(
        c.client.claim_reward(&c.wallet, &inv(&c.env, 1), &100),
        Some(20)
    );
}

#[test]
fn only_the_admin_claims_and_limits_can_change() {
    let c = setup();
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_claim_reward(&c.wallet, &inv(&c.env, 1), &100)
        .is_err());
    assert!(c.client.try_set_reward_limits(&0, &10).is_err());
    c.env.mock_all_auths();
    c.client.set_reward_limits(&0, &10);
    assert_eq!(c.env.auths()[0].0, c.admin);
    assert_eq!(
        c.client.claim_reward(&c.wallet, &inv(&c.env, 1), &1_000),
        Some(10)
    );
    assert_eq!(
        c.client.claim_reward(&c.wallet, &inv(&c.env, 2), &1_000),
        Some(10)
    );
}
