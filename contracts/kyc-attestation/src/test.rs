#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{Error, KycAttestation, KycAttestationClient};

struct Ctx<'a> {
    env: Env,
    oracle: Address,
    wallet: Address,
    client: KycAttestationClient<'a>,
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_sequence_number(100);
    let id = env.register(KycAttestation, ());
    let client = KycAttestationClient::new(&env, &id);
    let oracle = Address::generate(&env);
    client.initialize(&oracle);
    let wallet = Address::generate(&env);
    Ctx {
        env,
        oracle,
        wallet,
        client,
    }
}

fn hash(env: &Env, seed: u8) -> BytesN<32> {
    BytesN::from_array(env, &[seed; 32])
}

/// Finds the most recent event whose first topic is `name`.
fn find_event(env: &Env, name: &str) -> Option<(Vec<Val>, Val)> {
    let all = env.events().all();
    for e in all.events().iter().rev() {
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
                    return Some((topics, data));
                }
            }
        }
    }
    None
}

#[test]
fn initialize_needs_the_oracle_and_runs_once() {
    let env = Env::default();
    let id = env.register(KycAttestation, ());
    let client = KycAttestationClient::new(&env, &id);
    let oracle = Address::generate(&env);
    assert!(client.try_initialize(&oracle).is_err());
    env.mock_all_auths();
    client.initialize(&oracle);
    assert_eq!(env.auths()[0].0, oracle);
    assert_eq!(
        client.try_initialize(&oracle),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn attest_before_initialize_fails() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(KycAttestation, ());
    let client = KycAttestationClient::new(&env, &id);
    let wallet = Address::generate(&env);
    assert_eq!(
        client.try_attest(&wallet, &hash(&env, 1), &500),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn unattested_wallets_are_not_verified() {
    let c = setup();
    assert!(!c.client.is_verified(&c.wallet));
    assert_eq!(
        c.client.try_get_attestation(&c.wallet),
        Err(Ok(Error::NotAttested))
    );
}

#[test]
fn attest_stores_the_credential_and_emits_event() {
    let c = setup();
    c.client.attest(&c.wallet, &hash(&c.env, 7), &500);
    assert_eq!(c.env.auths()[0].0, c.oracle);

    assert!(c.client.is_verified(&c.wallet));
    let a = c.client.get_attestation(&c.wallet);
    assert_eq!(a.credential_hash, hash(&c.env, 7));
    assert_eq!(a.attested_ledger, 100);
    assert_eq!(a.expiry_ledger, 500);

    let (topics, data) = find_event(&c.env, "WalletAttested").expect("WalletAttested event");
    assert_eq!(
        Address::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        c.wallet
    );
    assert_eq!(
        <(BytesN<32>, u32)>::try_from_val(&c.env, &data).unwrap(),
        (hash(&c.env, 7), 500)
    );
}

#[test]
fn only_the_oracle_can_attest_and_the_expiry_must_be_in_the_future() {
    let c = setup();
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_attest(&c.wallet, &hash(&c.env, 1), &500)
        .is_err());
    assert!(!c.client.is_verified(&c.wallet));

    c.env.mock_all_auths();
    assert_eq!(
        c.client.try_attest(&c.wallet, &hash(&c.env, 1), &100),
        Err(Ok(Error::InvalidExpiry))
    );
    assert_eq!(
        c.client.try_attest(&c.wallet, &hash(&c.env, 1), &50),
        Err(Ok(Error::InvalidExpiry))
    );
    c.client.attest(&c.wallet, &hash(&c.env, 1), &101);
}

#[test]
fn verification_lapses_after_the_expiry_ledger() {
    let c = setup();
    c.client.attest(&c.wallet, &hash(&c.env, 1), &200);
    c.env.ledger().set_sequence_number(200);
    assert!(c.client.is_verified(&c.wallet));
    c.env.ledger().set_sequence_number(201);
    assert!(!c.client.is_verified(&c.wallet));
    // The record stays readable and a fresh attestation restores verification.
    assert_eq!(c.client.get_attestation(&c.wallet).expiry_ledger, 200);
    c.client.attest(&c.wallet, &hash(&c.env, 2), &400);
    assert!(c.client.is_verified(&c.wallet));
}

#[test]
fn revoke_invalidates_immediately_and_emits_event() {
    let c = setup();
    c.client.attest(&c.wallet, &hash(&c.env, 1), &500);
    c.client.revoke(&c.wallet);
    assert_eq!(c.env.auths()[0].0, c.oracle);
    assert!(!c.client.is_verified(&c.wallet));
    assert_eq!(
        c.client.try_get_attestation(&c.wallet),
        Err(Ok(Error::NotAttested))
    );

    let (topics, data) = find_event(&c.env, "AttestationRevoked").expect("revoked event");
    assert_eq!(
        Address::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        c.wallet
    );
    assert_eq!(u32::try_from_val(&c.env, &data).unwrap(), 100);

    assert_eq!(c.client.try_revoke(&c.wallet), Err(Ok(Error::NotAttested)));
}

#[test]
fn only_the_oracle_can_revoke() {
    let c = setup();
    c.client.attest(&c.wallet, &hash(&c.env, 1), &500);
    c.env.mock_auths(&[]);
    assert!(c.client.try_revoke(&c.wallet).is_err());
    assert!(c.client.is_verified(&c.wallet));
}

#[test]
fn wallets_are_independent() {
    let c = setup();
    let other = Address::generate(&c.env);
    c.client.attest(&c.wallet, &hash(&c.env, 1), &500);
    assert!(!c.client.is_verified(&other));
    c.client.attest(&other, &hash(&c.env, 2), &600);
    c.client.revoke(&c.wallet);
    assert!(c.client.is_verified(&other));
}
