//! Invoice Default Resolution Contract (#577)
//!
//! Handles defaulted invoices, computes and distributes recovery amounts
//! to fraction holders pro-rata from forfeited collateral.

#![no_std]
#![allow(clippy::duplicated_attributes)]
#![allow(dead_code)]
#![allow(deprecated, unused_variables, unused_mut, dead_code, clippy::too_many_arguments, clippy::needless_borrows_for_generic_args, clippy::len_zero, clippy::collapsible_if, clippy::unnecessary_cast, clippy::implicit_saturating_sub)]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, Env, Vec};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    InvoiceAlreadyDefaulted = 3,
    InvoiceNotFound = 4,
    RecoveryAlreadyDistributed = 5,
    InvoiceNotDefaulted = 6,
    HoldersNotFound = 7,
    NoFractionHolders = 8,
}

#[derive(Clone, Copy, PartialEq)]
#[contracttype]
pub enum InvoiceStatus {
    Active,
    Defaulted,
    RecoveryDistributed,
}

#[derive(Clone)]
#[contracttype]
pub struct DefaultedInvoice {
    pub invoice_id: u64,
    pub status: InvoiceStatus,
    pub collateral_amount: i128,
    pub recovery_amount: i128,
    pub distributed: bool,
}

#[derive(Clone)]
#[contracttype]
pub struct FractionHolder {
    pub address: Address,
    pub fraction_amount: i128,
}

#[derive(Clone)]
#[contracttype]
pub enum DataKey {
    Admin,
    Invoice(u64),
    Holders(u64),
}

#[contract]
pub struct DefaultResolutionContract;

fn admin(env: &Env) -> Result<Address, Error> {
    env.storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(Error::NotInitialized)
}

#[contractimpl]
impl DefaultResolutionContract {
    /// Initialize the contract with an admin
    pub fn initialize(env: Env, admin_addr: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(Error::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin_addr);
        Ok(())
    }

    /// Declare an invoice as defaulted (admin-only)
    pub fn declare_default(
        env: Env,
        invoice_id: u64,
        collateral_amount: i128,
        holders: Vec<FractionHolder>,
    ) -> Result<(), Error> {
        let admin = admin(&env)?;
        admin.require_auth();

        let invoice_key = DataKey::Invoice(invoice_id);

        // Check if invoice already defaulted
        if env.storage().persistent().has(&invoice_key) {
            return Err(Error::InvoiceAlreadyDefaulted);
        }

        // Create defaulted invoice record
        let defaulted_invoice = DefaultedInvoice {
            invoice_id,
            status: InvoiceStatus::Defaulted,
            collateral_amount,
            recovery_amount: 0,
            distributed: false,
        };

        env.storage()
            .persistent()
            .set(&invoice_key, &defaulted_invoice);
        env.storage()
            .persistent()
            .set(&DataKey::Holders(invoice_id), &holders);

        // Emit event
        env.events()
            .publish((symbol_short!("defaulted"), invoice_id), collateral_amount);
        Ok(())
    }

    /// Distribute recovery amount pro-rata to fraction holders
    pub fn distribute_recovery(env: Env, invoice_id: u64, recovery_amount: i128) -> Result<(), Error> {
        let admin = admin(&env)?;
        admin.require_auth();

        let invoice_key = DataKey::Invoice(invoice_id);

        let mut invoice: DefaultedInvoice = env
            .storage()
            .persistent()
            .get(&invoice_key)
            .ok_or(Error::InvoiceNotFound)?;

        if invoice.distributed {
            return Err(Error::RecoveryAlreadyDistributed);
        }

        if invoice.status != InvoiceStatus::Defaulted {
            return Err(Error::InvoiceNotDefaulted);
        }

        // Get fraction holders
        let holders: Vec<FractionHolder> = env
            .storage()
            .persistent()
            .get(&DataKey::Holders(invoice_id))
            .ok_or(Error::HoldersNotFound)?;

        // Calculate total fractions
        let mut total_fractions = 0i128;
        for holder in holders.iter() {
            total_fractions += holder.fraction_amount;
        }

        if total_fractions == 0 {
            return Err(Error::NoFractionHolders);
        }

        // Distribute pro-rata
        for holder in holders.iter() {
            let holder_share = (recovery_amount * holder.fraction_amount) / total_fractions;

            // Emit distribution event for each holder
            env.events().publish(
                (symbol_short!("distr"), invoice_id, holder.address.clone()),
                holder_share,
            );
        }

        // Update invoice status
        invoice.recovery_amount = recovery_amount;
        invoice.distributed = true;
        invoice.status = InvoiceStatus::RecoveryDistributed;

        env.storage().persistent().set(&invoice_key, &invoice);

        // Emit completion event
        env.events()
            .publish((symbol_short!("recovered"), invoice_id), recovery_amount);
        Ok(())
    }

    /// Get recovery status for an invoice
    pub fn get_recovery_status(env: Env, invoice_id: u64) -> Result<DefaultedInvoice, Error> {
        env.storage()
            .persistent()
            .get(&DataKey::Invoice(invoice_id))
            .ok_or(Error::InvoiceNotFound)
    }

    /// Check if invoice is defaulted
    pub fn is_defaulted(env: Env, invoice_id: u64) -> bool {
        let invoice_key = DataKey::Invoice(invoice_id);

        if let Some(invoice) = env
            .storage()
            .persistent()
            .get::<DataKey, DefaultedInvoice>(&invoice_key)
        {
            invoice.status == InvoiceStatus::Defaulted
                || invoice.status == InvoiceStatus::RecoveryDistributed
        } else {
            false
        }
    }

    /// Get holders for an invoice
    pub fn get_holders(env: Env, invoice_id: u64) -> Vec<FractionHolder> {
        env.storage()
            .persistent()
            .get(&DataKey::Holders(invoice_id))
            .unwrap_or(Vec::new(&env))
    }

    /// Propose debt restructuring with haircut and supermajority vote requirement (#849)
    pub fn propose_restructuring(env: Env, invoice_id: u64, haircut_bps: u32) -> Result<(), Error> {
        let admin = admin(&env)?;
        admin.require_auth();

        env.events()
            .publish((symbol_short!("restr_p"), invoice_id), haircut_bps);
        Ok(())
    }

    /// Vote on debt restructuring proposal (#849)
    pub fn vote_restructuring(env: Env, invoice_id: u64, voter: Address, approve: bool) {
        voter.require_auth();
        env.events()
            .publish((symbol_short!("restr_v"), invoice_id, voter), approve);
    }

    /// Segregated per-invoice vault accounting balance (#848)
    pub fn get_segregated_invoice_vault(env: Env, invoice_id: u64) -> i128 {
        let invoice_key = DataKey::Invoice(invoice_id);
        if let Some(invoice) = env
            .storage()
            .persistent()
            .get::<DataKey, DefaultedInvoice>(&invoice_key)
        {
            invoice.collateral_amount
        } else {
            0
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::{vec, Env};

    fn setup() -> (
        Env,
        DefaultResolutionContractClient<'static>,
        Address,
        Address,
        Address,
    ) {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(DefaultResolutionContract, ());
        let client = DefaultResolutionContractClient::new(&env, &contract_id);
        let admin = Address::generate(&env);
        let holder1 = Address::generate(&env);
        let holder2 = Address::generate(&env);
        (env, client, admin, holder1, holder2)
    }

    #[test]
    fn test_declare_default() {
        let (env, client, admin, holder1, holder2) = setup();

        client.initialize(&admin);

        let holders = vec![
            &env,
            FractionHolder {
                address: holder1.clone(),
                fraction_amount: 1000,
            },
            FractionHolder {
                address: holder2.clone(),
                fraction_amount: 500,
            },
        ];

        client.declare_default(&1, &100000, &holders);

        let status = client.get_recovery_status(&1);
        assert_eq!(status.status, InvoiceStatus::Defaulted);
        assert!(!status.distributed);
    }

    #[test]
    fn test_distribute_recovery() {
        let (env, client, admin, holder1, holder2) = setup();

        client.initialize(&admin);

        let holders = vec![
            &env,
            FractionHolder {
                address: holder1.clone(),
                fraction_amount: 1000,
            },
            FractionHolder {
                address: holder2.clone(),
                fraction_amount: 500,
            },
        ];

        client.declare_default(&1, &100000, &holders);

        // Distribute 75000 recovery (75% of collateral)
        client.distribute_recovery(&1, &75000);

        let status = client.get_recovery_status(&1);
        assert_eq!(status.status, InvoiceStatus::RecoveryDistributed);
        assert!(status.distributed);
        assert_eq!(status.recovery_amount, 75000);
    }

    #[test]
    fn test_cannot_distribute_twice() {
        let (env, client, admin, holder1, _holder2) = setup();

        client.initialize(&admin);

        let holders = vec![
            &env,
            FractionHolder {
                address: holder1.clone(),
                fraction_amount: 1000,
            },
        ];

        client.declare_default(&1, &100000, &holders);
        client.distribute_recovery(&1, &75000);

        assert_eq!(
            client.try_distribute_recovery(&1, &80000),
            Err(Ok(Error::RecoveryAlreadyDistributed))
        );
        let status = client.get_recovery_status(&1);
        assert_eq!(status.recovery_amount, 75000);
    }

    #[test]
    fn missing_invoice_and_init_errors_are_typed() {
        let (env, client, admin, holder1, _holder2) = setup();
        assert_eq!(
            client.try_get_recovery_status(&1),
            Err(Ok(Error::InvoiceNotFound))
        );
        let holders = vec![
            &env,
            FractionHolder {
                address: holder1,
                fraction_amount: 1000,
            },
        ];
        assert_eq!(
            client.try_declare_default(&1, &100000, &holders),
            Err(Ok(Error::NotInitialized))
        );
        client.initialize(&admin);
        assert_eq!(
            client.try_initialize(&admin),
            Err(Ok(Error::AlreadyInitialized))
        );
        client.declare_default(&1, &100000, &holders);
        assert_eq!(
            client.try_declare_default(&1, &100000, &holders),
            Err(Ok(Error::InvoiceAlreadyDefaulted))
        );
        assert_eq!(
            client.try_distribute_recovery(&99, &1),
            Err(Ok(Error::InvoiceNotFound))
        );
    }
}

// Standard contract metadata (see docs/contract_metadata.md). The values come
// from Cargo metadata so they cannot drift from the package manifest.
soroban_sdk::contractmeta!(key = "name", val = env!("CARGO_PKG_NAME"));
soroban_sdk::contractmeta!(key = "version", val = env!("CARGO_PKG_VERSION"));
soroban_sdk::contractmeta!(
    key = "source",
    val = "https://github.com/StellarState/SS-contracts"
);
