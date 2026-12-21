#![cfg(test)]

use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::{Address, BytesN, Env, Symbol, TryFromVal, Val, Vec};

use crate::{EarlyRepayment, EarlyRepaymentClient, Error, RepaymentQuote, Terms};

const NOW: u64 = 1_000_000;
const DAY: u64 = 86_400;

struct Ctx<'a> {
    env: Env,
    admin: Address,
    issuer: Address,
    holder_a: Address,
    holder_b: Address,
    token: Address,
    invoice: BytesN<32>,
    client: EarlyRepaymentClient<'a>,
}

fn setup<'a>() -> Ctx<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(EarlyRepayment, ());
    let client = EarlyRepaymentClient::new(&env, &id);
    let admin = Address::generate(&env);
    client.initialize(&admin);
    let issuer = Address::generate(&env);
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    StellarAssetClient::new(&env, &token).mint(&issuer, &20_000);
    Ctx {
        admin,
        issuer,
        holder_a: Address::generate(&env),
        holder_b: Address::generate(&env),
        token,
        invoice: BytesN::from_array(&env, &[1u8; 32]),
        client,
        env,
    }
}

impl Ctx<'_> {
    /// Principal 10_000 and yield 365 maturing in `days` days.
    fn terms(&self, days: u64) -> Terms {
        Terms {
            issuer: self.issuer.clone(),
            token: self.token.clone(),
            principal: 10_000,
            yield_amount: 365,
            maturity: NOW + days * DAY,
            total_shares: 1_000,
            repaid: false,
        }
    }

    /// Registers the invoice and two holders with 600 and 400 shares.
    fn open(&self, days: u64) {
        self.client
            .register_invoice(&self.invoice, &self.terms(days));
        self.client.set_holder(&self.invoice, &self.holder_a, &600);
        self.client.set_holder(&self.invoice, &self.holder_b, &400);
    }

    fn balance(&self, who: &Address) -> i128 {
        TokenClient::new(&self.env, &self.token).balance(who)
    }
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

// ── initialize / register_invoice ──────────────────────────────────────────

#[test]
fn initialize_requires_admin_auth_and_runs_once() {
    let env = Env::default();
    let id = env.register(EarlyRepayment, ());
    let client = EarlyRepaymentClient::new(&env, &id);
    let admin = Address::generate(&env);
    assert!(client.try_initialize(&admin).is_err());

    env.mock_all_auths();
    client.initialize(&admin);
    assert_eq!(env.auths()[0].0, admin);
    assert_eq!(
        client.try_initialize(&admin),
        Err(Ok(Error::AlreadyInitialized))
    );
}

#[test]
fn register_invoice_before_initialize_fails() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(NOW);
    let id = env.register(EarlyRepayment, ());
    let client = EarlyRepaymentClient::new(&env, &id);
    let terms = Terms {
        issuer: Address::generate(&env),
        token: Address::generate(&env),
        principal: 1,
        yield_amount: 0,
        maturity: NOW + 1,
        total_shares: 1,
        repaid: false,
    };
    assert_eq!(
        client.try_register_invoice(&BytesN::from_array(&env, &[1u8; 32]), &terms),
        Err(Ok(Error::NotInitialized))
    );
}

#[test]
fn register_invoice_needs_admin_and_valid_terms() {
    let c = setup();
    c.client.register_invoice(&c.invoice, &c.terms(100));
    assert_eq!(c.env.auths()[0].0, c.admin);

    let other = BytesN::from_array(&c.env, &[2u8; 32]);
    let mut bad = c.terms(100);
    bad.principal = 0;
    assert_eq!(
        c.client.try_register_invoice(&other, &bad),
        Err(Ok(Error::InvalidTerms))
    );
    let mut bad = c.terms(100);
    bad.yield_amount = -1;
    assert_eq!(
        c.client.try_register_invoice(&other, &bad),
        Err(Ok(Error::InvalidTerms))
    );
    let mut bad = c.terms(100);
    bad.total_shares = 0;
    assert_eq!(
        c.client.try_register_invoice(&other, &bad),
        Err(Ok(Error::InvalidTerms))
    );
    let mut bad = c.terms(100);
    bad.maturity = NOW;
    assert_eq!(
        c.client.try_register_invoice(&other, &bad),
        Err(Ok(Error::InvalidTerms))
    );

    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_register_invoice(&other, &c.terms(100))
        .is_err());
}

// ── set_holder ─────────────────────────────────────────────────────────────

#[test]
fn set_holder_needs_the_issuer_and_positive_shares() {
    let c = setup();
    assert_eq!(
        c.client.try_set_holder(&c.invoice, &c.holder_a, &10),
        Err(Ok(Error::InvoiceNotFound))
    );
    c.client.register_invoice(&c.invoice, &c.terms(100));
    c.client.set_holder(&c.invoice, &c.holder_a, &600);
    assert_eq!(c.env.auths()[0].0, c.issuer);
    assert_eq!(
        c.client.try_set_holder(&c.invoice, &c.holder_a, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert_eq!(
        c.client.try_set_holder(&c.invoice, &c.holder_a, &-1),
        Err(Ok(Error::InvalidAmount))
    );
    c.env.mock_auths(&[]);
    assert!(c
        .client
        .try_set_holder(&c.invoice, &c.holder_b, &1)
        .is_err());
}

// ── quote ──────────────────────────────────────────────────────────────────

#[test]
fn quote_scales_the_penalty_with_the_days_remaining() {
    let c = setup();
    c.open(100);
    // 365 yield over 365 days is 1 per day: 100 days early costs 100.
    assert_eq!(
        c.client.get_early_repayment_quote(&c.invoice),
        RepaymentQuote {
            principal: 10_000,
            penalty: 100,
            investor_payout: 10_265,
            required_amount: 10_100,
        }
    );
    // A partial day is not counted.
    c.env.ledger().set_timestamp(NOW + 1);
    assert_eq!(c.client.get_early_repayment_quote(&c.invoice).penalty, 100);
    c.env.ledger().set_timestamp(NOW + DAY);
    assert_eq!(c.client.get_early_repayment_quote(&c.invoice).penalty, 99);
}

#[test]
fn quote_at_and_after_the_due_date_has_no_penalty() {
    let c = setup();
    c.open(10);
    let expected = RepaymentQuote {
        principal: 10_000,
        penalty: 0,
        investor_payout: 10_365,
        required_amount: 10_000,
    };
    c.env.ledger().set_timestamp(NOW + 10 * DAY);
    assert_eq!(c.client.get_early_repayment_quote(&c.invoice), expected);
    c.env.ledger().set_timestamp(NOW + 30 * DAY);
    assert_eq!(c.client.get_early_repayment_quote(&c.invoice), expected);
}

#[test]
fn quote_errors_for_unknown_invoices_and_overflow() {
    let c = setup();
    assert_eq!(
        c.client.try_get_early_repayment_quote(&c.invoice),
        Err(Ok(Error::InvoiceNotFound))
    );
    let mut huge = c.terms(2);
    huge.yield_amount = i128::MAX;
    c.client.register_invoice(&c.invoice, &huge);
    assert_eq!(
        c.client.try_get_early_repayment_quote(&c.invoice),
        Err(Ok(Error::Overflow))
    );
}

// ── early_repay ────────────────────────────────────────────────────────────

#[test]
fn early_repay_pays_holders_pro_rata_and_emits_event() {
    let c = setup();
    c.open(100);
    let quote = c.client.get_early_repayment_quote(&c.invoice);
    // The issuer funds exactly the amount the holders are owed.
    c.client.early_repay(&c.invoice, &quote.investor_payout);
    assert_eq!(c.env.auths()[0].0, c.issuer);

    // 600/1000 and 400/1000 of 10_265.
    assert_eq!(c.balance(&c.holder_a), 6_159);
    assert_eq!(c.balance(&c.holder_b), 4_106);
    assert_eq!(c.balance(&c.issuer), 20_000 - 10_265);
    assert_eq!(c.balance(&c.client.address), 0);

    let (topics, data) = find_event(&c.env, "EarlyRepaymentExecuted").expect("event");
    assert_eq!(
        BytesN::<32>::try_from_val(&c.env, &topics.get(1).unwrap()).unwrap(),
        c.invoice
    );
    assert_eq!(
        <(i128, i128)>::try_from_val(&c.env, &data).unwrap(),
        (quote.penalty, quote.investor_payout)
    );
}

#[test]
fn early_repay_at_the_due_date_pays_principal_plus_full_yield() {
    let c = setup();
    c.open(10);
    c.env.ledger().set_timestamp(NOW + 10 * DAY);
    c.client.early_repay(&c.invoice, &10_365);
    assert_eq!(c.balance(&c.holder_a) + c.balance(&c.holder_b), 10_365 - 1);
}

#[test]
fn early_repay_rejects_underpayment_repeat_and_missing_holders() {
    let c = setup();
    c.client.register_invoice(&c.invoice, &c.terms(100));
    // No holders yet.
    assert_eq!(
        c.client.try_early_repay(&c.invoice, &10_265),
        Err(Ok(Error::NoHolders))
    );
    c.client.set_holder(&c.invoice, &c.holder_a, &1_000);

    // Below the required amount (principal plus penalty).
    assert_eq!(
        c.client.try_early_repay(&c.invoice, &10_099),
        Err(Ok(Error::InsufficientPayment))
    );
    assert_eq!(c.balance(&c.issuer), 20_000);

    c.client.early_repay(&c.invoice, &10_265);
    assert_eq!(
        c.client.try_early_repay(&c.invoice, &10_265),
        Err(Ok(Error::AlreadyRepaid))
    );
    assert_eq!(c.balance(&c.holder_a), 10_265);
}

#[test]
fn early_repay_needs_the_issuer_and_a_known_invoice() {
    let c = setup();
    assert_eq!(
        c.client.try_early_repay(&c.invoice, &1),
        Err(Ok(Error::InvoiceNotFound))
    );
    c.open(100);
    c.env.mock_auths(&[]);
    assert!(c.client.try_early_repay(&c.invoice, &10_265).is_err());
    assert_eq!(c.balance(&c.issuer), 20_000);
}

#[test]
fn ttl_extended_on_register_set_holder_and_early_repay() {
    let c = setup();
    // Register invoice and advance far into the future.
    c.client.register_invoice(&c.invoice, &c.terms(100));
    c.env.ledger().set_sequence(c.env.ledger().sequence() + 1_000_000);

    // Invoice terms must still be readable.
    let quote = c.client.get_early_repayment_quote(&c.invoice);
    assert!(quote.is_ok());

    // Set a holder and advance again.
    c.client.set_holder(&c.invoice, &c.holder_a, &1_000);
    c.env.ledger().set_sequence(c.env.ledger().sequence() + 1_000_000);

    // Invoice and holder data must still be readable.
    let quote = c.client.get_early_repayment_quote(&c.invoice);
    assert!(quote.is_ok());

    // Execute early repayment and advance again.
    let amount = quote.unwrap().investor_payout;
    c.client.early_repay(&c.invoice, &amount);
    c.env.ledger().set_sequence(c.env.ledger().sequence() + 1_000_000);

    // Data must still be readable after repayment.
    let quote = c.client.get_early_repayment_quote(&c.invoice);
    assert!(quote.is_ok());
    assert!(quote.unwrap().investor_payout > 0);
}
