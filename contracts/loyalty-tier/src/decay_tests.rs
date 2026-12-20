#![cfg(test)]
extern crate std;

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, Env, Symbol, TryFromVal, Val, Vec};

use crate::{LoyaltyTier, LoyaltyTierClient, Tier};

const START: u32 = 1_000;
const INTERVAL: u32 = 100;

struct Ctx<'a> {
    env: Env,
    wallet: Address,
    client: LoyaltyTierClient<'a>,
}

/// A platinum wallet whose last activity was at ledger 1_000, with decay every
/// 100 ledgers down to a Silver floor.
fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_sequence_number(START);
    let id = env.register(LoyaltyTier, ());
    let client = LoyaltyTierClient::new(&env, &id);
    client.initialize(&Address::generate(&env), &Address::generate(&env));
    client.set_decay_config(&INTERVAL, &Tier::Silver);
    let wallet = Address::generate(&env);
    assert_eq!(client.update_loyalty(&wallet, &600_000), Tier::Platinum);
    Ctx {
        env,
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
fn an_inactive_tier_decays_one_step_per_interval_and_stops_at_the_floor() {
    let c = setup();
    let at = |ledger: u32| {
        c.env.ledger().set_sequence_number(ledger);
        c.client.get_effective_tier(&c.wallet)
    };
    let fresh = at(START + INTERVAL - 1);
    assert_eq!(fresh.tier, Tier::Platinum);
    assert_eq!(fresh.next_decay_ledger, Some(START + INTERVAL));

    let first = at(START + INTERVAL);
    assert_eq!(first.tier, Tier::Gold);
    assert_eq!(first.next_decay_ledger, Some(START + 2 * INTERVAL));
    assert_eq!(at(START + 2 * INTERVAL - 1).tier, Tier::Gold);

    // Silver is the floor: it is reached and never bypassed.
    let floor = at(START + 2 * INTERVAL);
    assert_eq!(floor.tier, Tier::Silver);
    assert_eq!(floor.next_decay_ledger, None);
    assert_eq!(at(START + 50 * INTERVAL).tier, Tier::Silver);
    // The stored volume tier is untouched.
    assert_eq!(c.client.get_loyalty_tier(&c.wallet).tier, Tier::Platinum);
}

#[test]
fn activity_restarts_the_decay_clock() {
    let c = setup();
    c.env.ledger().set_sequence_number(START + INTERVAL + 50);
    assert_eq!(c.client.get_effective_tier(&c.wallet).tier, Tier::Gold);

    c.client.record_activity(&c.wallet);
    let recorded = events_named(&c.env, "loyalty_activity_recorded");
    assert_eq!(recorded.len(), 1);
    assert_eq!(c.client.get_effective_tier(&c.wallet).tier, Tier::Platinum);

    c.env
        .ledger()
        .set_sequence_number(START + INTERVAL + 50 + INTERVAL);
    assert_eq!(c.client.get_effective_tier(&c.wallet).tier, Tier::Gold);
}

#[test]
fn decay_is_announced_once_per_new_tier() {
    let c = setup();
    c.env.ledger().set_sequence_number(START + INTERVAL);
    assert_eq!(c.client.apply_decay(&c.wallet), Tier::Gold);
    let decayed = events_named(&c.env, "loyalty_tier_decayed");
    assert_eq!(decayed.len(), 1);
    assert_eq!(
        <(u32, u32, u32)>::try_from_val(&c.env, &decayed[0].1).unwrap(),
        (Tier::Platinum as u32, Tier::Gold as u32, START + INTERVAL)
    );

    // Calling again without a further decay emits nothing.
    assert_eq!(c.client.apply_decay(&c.wallet), Tier::Gold);
    assert_eq!(events_named(&c.env, "loyalty_tier_decayed").len(), 0);

    // The next step announces Gold -> Silver.
    c.env.ledger().set_sequence_number(START + 2 * INTERVAL);
    c.client.apply_decay(&c.wallet);
    let decayed = events_named(&c.env, "loyalty_tier_decayed");
    assert_eq!(
        <(u32, u32, u32)>::try_from_val(&c.env, &decayed[0].1).unwrap(),
        (Tier::Gold as u32, Tier::Silver as u32, START + 2 * INTERVAL)
    );
}

#[test]
fn decay_is_off_by_default_and_wallets_below_the_floor_do_not_decay() {
    let c = setup();
    c.client.set_decay_config(&0, &Tier::Bronze);
    c.env.ledger().set_sequence_number(START + 10_000);
    assert_eq!(c.client.get_effective_tier(&c.wallet).tier, Tier::Platinum);

    // A Bronze wallet stays Bronze with a Silver floor (the floor never promotes).
    c.client.set_decay_config(&INTERVAL, &Tier::Silver);
    let small = Address::generate(&c.env);
    c.client.update_loyalty(&small, &1);
    c.env.ledger().set_sequence_number(START + 20_000);
    assert_eq!(c.client.get_effective_tier(&small).tier, Tier::Bronze);
    // A wallet that never had activity is unaffected.
    let idle = Address::generate(&c.env);
    assert_eq!(c.client.get_effective_tier(&idle).tier, Tier::Bronze);
}

#[test]
fn activity_updates_and_decay_settings_need_authorization() {
    let c = setup();
    c.env.mock_auths(&[]);
    assert!(c.client.try_record_activity(&c.wallet).is_err());
    assert!(c.client.try_set_decay_config(&5, &Tier::Gold).is_err());
    assert!(c.client.try_update_loyalty(&c.wallet, &10).is_err());
}
