use super::*;
use soroban_sdk::testutils::{Address as _, Events as _, Ledger as _};
use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
use soroban_sdk::xdr::{ContractEvent, ContractEventBody, ScVal};
use soroban_sdk::{
    Address, BytesN, Env, Symbol, TryFromVal, TryIntoVal, Val, Vec,
};

struct Ctx<'a> {
    client: EscapeHatchClient<'a>,
    token: TokenClient<'a>,
    admin: Address,
    issuer: Address,
    a: Address,
    b: Address,
    inv: BytesN<32>,
}

fn set_ledger(env: &Env, sequence: u32) {
    env.ledger().with_mut(|li| li.sequence_number = sequence);
}

fn setup(env: &Env) -> Ctx<'_> {
    env.mock_all_auths();
    let admin = Address::generate(env);
    let token_id = env.register_stellar_asset_contract_v2(admin.clone());
    let token = token_id.address();
    let asset = StellarAssetClient::new(env, &token);

    let (a, b) = (Address::generate(env), Address::generate(env));
    asset.mint(&a, &300);
    asset.mint(&b, &100);

    let contract_id = env.register(EscapeHatch, ());
    let client = EscapeHatchClient::new(env, &contract_id);
    client.initialize(&admin, &token);

    let inv = BytesN::from_array(env, &[1; 32]);
    client.list_invoice(&admin, &inv);
    client.fund(&a, &inv, &300);
    client.fund(&b, &inv, &100);

    let issuer = Address::generate(env);
    client.disburse(&admin, &inv, &issuer, &200);

    set_ledger(env, 10);
    client.pause(&admin);

    Ctx {
        client,
        token: TokenClient::new(env, &token),
        admin,
        issuer,
        a,
        b,
        inv,
    }
}

fn parse_event(env: &Env, event: &ContractEvent) -> (Vec<Val>, Val) {
    let ContractEventBody::V0(v0) = &event.body;
    let raw_topics = ScVal::Vec(Some(v0.topics.clone().into()));
    let topics = Vec::<Val>::try_from_val(env, &raw_topics).unwrap();
    let data = Val::try_from_val(env, &v0.data).unwrap();
    (topics, data)
}

fn event_count(env: &Env, name: &str) -> u32 {
    let mut count = 0;
    for event in env.events().all().events().iter() {
        let (topics, _) = parse_event(env, event);
        let topic = Symbol::try_from_val(env, &topics.get(0).unwrap()).unwrap();
        if topic == Symbol::new(env, name) {
            count += 1;
        }
    }
    count
}

#[test]
fn initialize_requires_auth_and_sets_the_contract() {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let token_id = env.register_stellar_asset_contract_v2(admin.clone());
    let token = token_id.address();
    let contract_id = env.register(EscapeHatch, ());
    let client = EscapeHatchClient::new(&env, &contract_id);

    client.initialize(&admin, &token);
    assert_eq!(client.paused_since(), None);
    assert_eq!(client.vault_balance(&BytesN::from_array(&env, &[9; 32])), 0);
}

#[test]
fn initialize_rejects_double_initialization() {
    let env = Env::default();
    let c = setup(&env);
    assert_eq!(
        c.client.try_initialize(&c.admin, &Address::generate(&env)),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn calls_before_initialization_return_not_initialized() {
    let env = Env::default();
    let admin = Address::generate(&env);
    let token = Address::generate(&env);
    let contract_id = env.register(EscapeHatch, ());
    let client = EscapeHatchClient::new(&env, &contract_id);
    let inv = BytesN::from_array(&env, &[1; 32]);

    assert_eq!(client.try_pause(&admin), Err(Ok(Error::NotInitialized)));
    assert_eq!(client.try_unpause(&admin), Err(Ok(Error::NotInitialized)));
    assert_eq!(
        client.try_list_invoice(&admin, &inv),
        Err(Ok(Error::NotInitialized))
    );
    assert_eq!(
        client.try_disburse(&admin, &inv, &Address::generate(&env), &1),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn initialize_rejects_missing_authorization() {
    let env = Env::default();
    let admin = Address::generate(&env);
    let token = Address::generate(&env);
    let contract_id = env.register(EscapeHatch, ());
    let client = EscapeHatchClient::new(&env, &contract_id);

    env.mock_auths(&[]);
    assert!(client.try_initialize(&admin, &token).is_err());
}

#[test]
fn pause_starts_and_restarts_the_timer_idempotently() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token = Address::generate(&env);
    let contract_id = env.register(EscapeHatch, ());
    let client = EscapeHatchClient::new(&env, &contract_id);
    client.initialize(&admin, &token);

    set_ledger(&env, 100);
    assert_eq!(client.pause(&admin), ());
    assert_eq!(client.paused_since(), Some(100));

    set_ledger(&env, 150);
    assert_eq!(client.pause(&admin), ());
    assert_eq!(client.paused_since(), Some(100));
}

#[test]
fn pause_and_unpause_require_admin_authorization() {
    let env = Env::default();
    let c = setup(&env);
    let impostor = Address::generate(&env);

    assert_eq!(
        c.client.try_pause(&impostor),
        Err(Ok(Error::Unauthorized))
    );
    assert_eq!(
        c.client.try_unpause(&impostor),
        Err(Ok(Error::Unauthorized))
    );

    env.mock_auths(&[]);
    assert!(c.client.try_pause(&c.admin).is_err());
    assert!(c.client.try_unpause(&c.admin).is_err());
}

#[test]
fn unpause_clears_the_escape_timer() {
    let env = Env::default();
    let c = setup(&env);

    c.client.unpause(&c.admin);
    assert_eq!(c.client.paused_since(), None);
    assert!(!c.client.escape_enabled());

    set_ledger(&env, 100);
    c.client.pause(&c.admin);
    assert_eq!(c.client.paused_since(), Some(100));
}

#[test]
fn escape_delay_boundary_is_exact() {
    let env = Env::default();
    let c = setup(&env);

    set_ledger(&env, 10 + ESCAPE_DELAY_LEDGERS - 1);
    assert!(!c.client.escape_enabled());

    set_ledger(&env, 10 + ESCAPE_DELAY_LEDGERS);
    assert!(c.client.escape_enabled());
}

#[test]
fn escape_reverts_before_delay() {
    let env = Env::default();
    let c = setup(&env);

    set_ledger(&env, 10 + ESCAPE_DELAY_LEDGERS - 1);
    assert_eq!(
        c.client.try_escape_withdraw(&c.a, &c.inv),
        Err(Ok(Error::EscapeNotEnabled))
    );
}

#[test]
fn unpause_before_delay_resets_the_timer() {
    let env = Env::default();
    let c = setup(&env);

    c.client.unpause(&c.admin);
    set_ledger(&env, 100);
    c.client.pause(&c.admin);

    set_ledger(&env, 100 + ESCAPE_DELAY_LEDGERS - 1);
    assert!(!c.client.escape_enabled());

    set_ledger(&env, 100 + ESCAPE_DELAY_LEDGERS);
    assert!(c.client.escape_enabled());
}

#[test]
fn list_invoice_succeeds_once_and_rejects_duplicate() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token = Address::generate(&env);
    let contract_id = env.register(EscapeHatch, ());
    let client = EscapeHatchClient::new(&env, &contract_id);
    client.initialize(&admin, &token);

    let inv = BytesN::from_array(&env, &[7; 32]);
    assert_eq!(client.list_invoice(&admin, &inv), ());
    assert_eq!(
        client.try_list_invoice(&admin, &inv),
        Err(Ok(Error::InvoiceExists))
    );
}

#[test]
fn list_invoice_rejects_non_admin_and_paused_protocol() {
    let env = Env::default();
    let c = setup(&env);
    let other = BytesN::from_array(&env, &[2; 32]);

    assert_eq!(
        c.client.try_list_invoice(&Address::generate(&env), &other),
        Err(Ok(Error::Unauthorized))
    );

    set_ledger(&env, 10 + ESCAPE_DELAY_LEDGERS);
    assert_eq!(
        c.client.try_list_invoice(&c.admin, &other),
        Err(Ok(Error::Paused))
    );
}

#[test]
fn fund_accepts_exact_amount_and_updates_all_balances() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token_id = env.register_stellar_asset_contract_v2(admin.clone());
    let token = token_id.address();
    let asset = StellarAssetClient::new(&env, &token);
    let investor = Address::generate(&env);
    asset.mint(&investor, &500);

    let contract_id = env.register(EscapeHatch, ());
    let client = EscapeHatchClient::new(&env, &contract_id);
    client.initialize(&admin, &token);

    let inv = BytesN::from_array(&env, &[3; 32]);
    client.list_invoice(&admin, &inv);
    client.fund(&investor, &inv, &125);

    let token_client = TokenClient::new(&env, &token);
    assert_eq!(token_client.balance(&investor), 375);
    assert_eq!(client.vault_balance(&inv), 125);

    let other = Address::generate(&env);
    assert_eq!(
        client.try_escape_withdraw(&other, &inv),
        Err(Ok(Error::EscapeNotEnabled))
    );
}

#[test]
fn fund_rejects_invalid_amount_unknown_invoice_authorization_and_pause() {
    let env = Env::default();
    let c = setup(&env);
    let unknown = BytesN::from_array(&env, &[8; 32]);

    assert_eq!(
        c.client.try_fund(&c.a, &c.inv, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        c.client.try_fund(&c.a, &c.inv, &-1),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        c.client.try_fund(&c.a, &unknown, &1),
        Err(Ok(Error::InvoiceNotFound))
    );

    env.mock_auths(&[]);
    assert!(c.client.try_fund(&c.a, &c.inv, &1).is_err());

    env.mock_all_auths();
    assert_eq!(
        c.client.try_fund(&c.a, &c.inv, &1),
        Err(Ok(Error::Paused))
    );
}

#[test]
fn disburse_updates_exact_vault_and_token_balances() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token_id = env.register_stellar_asset_contract_v2(admin.clone());
    let token = token_id.address();
    let asset = StellarAssetClient::new(&env, &token);

    let contract_id = env.register(EscapeHatch, ());
    let client = EscapeHatchClient::new(&env, &contract_id);
    client.initialize(&admin, &token);

    let inv = BytesN::from_array(&env, &[4; 32]);
    client.list_invoice(&admin, &inv);
    let investor = Address::generate(&env);
    asset.mint(&investor, &300);
    client.fund(&investor, &inv, &300);

    let issuer = Address::generate(&env);
    client.disburse(&admin, &inv, &issuer, &75);

    assert_eq!(client.vault_balance(&inv), 225);
    assert_eq!(TokenClient::new(&env, &token).balance(&issuer), 75);
}

#[test]
fn disburse_rejects_authorization_and_invalid_amounts() {
    let env = Env::default();
    let c = setup(&env);

    assert_eq!(
        c.client.try_disburse(
            &Address::generate(&env),
            &c.inv,
            &Address::generate(&env),
            &1
        ),
        Err(Ok(Error::Unauthorized))
    );

    assert_eq!(
        c.client.try_disburse(&c.admin, &c.inv, &c.issuer, &0),
        Err(Ok(Error::InsufficientVault))
    );
    assert_eq!(
        c.client.try_disburse(&c.admin, &c.inv, &c.issuer, &201),
        Err(Ok(Error::InsufficientVault))
    );
    assert_eq!(c.client.vault_balance(&c.inv), 200);

    env.mock_auths(&[]);
    assert!(c
        .client
        .try_disburse(&c.admin, &c.inv, &c.issuer, &1)
        .is_err());
}

#[test]
fn escape_withdraw_pays_exact_pro_rata_shares_once() {
    let env = Env::default();
    let c = setup(&env);

    set_ledger(&env, 10 + ESCAPE_DELAY_LEDGERS);
    assert_eq!(c.client.escape_withdraw(&c.a, &c.inv), 150);
    assert_eq!(c.client.escape_withdraw(&c.b, &c.inv), 50);

    assert_eq!(c.token.balance(&c.a), 150);
    assert_eq!(c.token.balance(&c.b), 50);
    assert_eq!(c.client.vault_balance(&c.inv), 0);

    assert_eq!(
        c.client.try_escape_withdraw(&c.a, &c.inv),
        Err(Ok(Error::AlreadyWithdrawn))
    );
}

#[test]
fn escape_withdraw_rejects_missing_position_and_unauthorized_caller() {
    let env = Env::default();
    let c = setup(&env);
    set_ledger(&env, 10 + ESCAPE_DELAY_LEDGERS);

    let stranger = Address::generate(&env);
    assert_eq!(
        c.client.try_escape_withdraw(&stranger, &c.inv),
        Err(Ok(Error::NoPosition))
    );

    env.mock_auths(&[]);
    assert!(c.client.try_escape_withdraw(&c.a, &c.inv).is_err());
}

#[test]
fn escape_withdraw_caps_share_by_remaining_vault() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let token_id = env.register_stellar_asset_contract_v2(admin.clone());
    let token = token_id.address();
    let asset = StellarAssetClient::new(&env, &token);

    let investor = Address::generate(&env);
    asset.mint(&investor, &500);

    let contract_id = env.register(EscapeHatch, ());
    let client = EscapeHatchClient::new(&env, &contract_id);
    client.initialize(&admin, &token);

    let inv = BytesN::from_array(&env, &[5; 32]);
    client.list_invoice(&admin, &inv);
    client.fund(&investor, &inv, &500);
    client.disburse(
        &admin,
        &inv,
        &Address::generate(&env),
        &400,
    );

    set_ledger(&env, 10);
    client.pause(&admin);
    set_ledger(&env, 10 + ESCAPE_DELAY_LEDGERS);

    assert_eq!(client.escape_withdraw(&investor, &inv), 100);
    assert_eq!(client.vault_balance(&inv), 0);
    assert_eq!(TokenClient::new(&env, &token).balance(&investor), 100);
}

#[test]
fn escape_withdraw_emits_the_required_event_with_exact_share() {
    let env = Env::default();
    let c = setup(&env);
    set_ledger(&env, 10 + ESCAPE_DELAY_LEDGERS);

    assert_eq!(c.client.escape_withdraw(&c.a, &c.inv), 150);
    assert_eq!(event_count(&env, "escape_withdrawn"), 1);

    for event in env.events().all().events().iter() {
        let (topics, data) = parse_event(&env, event);
        let topic = Symbol::try_from_val(&env, &topics.get(0).unwrap()).unwrap();
        if topic == Symbol::new(&env, "escape_withdrawn") {
            let (invoice_id, share): (BytesN<32>, i128) =
                data.try_into_val(&env).unwrap();
            assert_eq!(invoice_id, c.inv);
            assert_eq!(share, 150);
        }
    }
}
