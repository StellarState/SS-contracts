#![cfg(test)]

use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, Address, Env};

#[test]
fn renewal_starts_a_fresh_reminder_cycle() {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register_contract(None, AccreditationRenewalContract);
    let client = AccreditationRenewalContractClient::new(&env, &id);
    let admin = Address::generate(&env);
    let operator = Address::generate(&env);
    let wallet = Address::generate(&env);
    client.initialize(&admin, &operator);

    let day = 86_400u64;
    env.ledger().set_timestamp(0);
    client.set_accreditation_expiry(&admin, &wallet, &(60 * day));
    assert_eq!(client.check_accreditation_reminders(), 1);

    env.ledger().set_timestamp(54 * day);
    assert_eq!(client.check_accreditation_reminders(), 2);

    client.set_accreditation_expiry(&admin, &wallet, &(114 * day));
    assert_eq!(client.check_accreditation_reminders(), 1);
    assert_eq!(client.check_accreditation_reminders(), 0);
}
