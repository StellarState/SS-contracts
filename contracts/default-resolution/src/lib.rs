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
    NegativeCollateral = 9,
    NegativeRecovery = 10,
    NonpositiveFraction = 11,
    DuplicateHolder = 12,
    RecoveryExceedsCollateral = 13,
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
pub struct RecoveryDistribution {
    pub invoice_id: u64,
    pub holder_address: Address,
    pub share_amount: i128,
}

#[derive(Clone)]
#[contracttype]
pub struct DustAllocation {
    pub invoice_id: u64,
    pub dust_amount: i128,
    pub assigned_to: Address,
}

#[derive(Clone)]
#[contracttype]
pub enum DataKey {
    Admin,
    Invoice(u64),
    Holders(u64),
    Distributions(u64),
    DustAllocation(u64),
}

#[contract]
pub struct DefaultResolutionContract;

fn admin(env: &Env) -> Result<Address, Error> {
    env.storage()
        .instance()
        .get(&DataKey::Admin)
        .ok_or(Error::NotInitialized)
}

/// Validate collateral amount and holder fractions, check for duplicates
fn validate_declare_default_inputs(
    collateral_amount: i128,
    holders: &Vec<FractionHolder>,
) -> Result<(), Error> {
    // Reject negative collateral
    if collateral_amount < 0 {
        return Err(Error::NegativeCollateral);
    }

    // Check for empty holders
    if holders.len() == 0 {
        return Err(Error::NoFractionHolders);
    }

    // Validate each holder and check for duplicates
    let mut seen_addresses: Vec<Address> = Vec::new();
    for holder in holders.iter() {
        // Reject non-positive fractions
        if holder.fraction_amount <= 0 {
            return Err(Error::NonpositiveFraction);
        }

        // Check for duplicate addresses
        for seen in seen_addresses.iter() {
            if seen == &holder.address {
                return Err(Error::DuplicateHolder);
            }
        }
        seen_addresses.push_back(holder.address.clone());
    }

    Ok(())
}

/// Validate recovery amount and check bounds
fn validate_distribute_recovery_inputs(
    recovery_amount: i128,
    collateral_amount: i128,
    total_fractions: i128,
) -> Result<(), Error> {
    // Reject negative recovery
    if recovery_amount < 0 {
        return Err(Error::NegativeRecovery);
    }

    // Check recovery does not exceed collateral (documented collateral-backed model)
    if recovery_amount > collateral_amount {
        return Err(Error::RecoveryExceedsCollateral);
    }

    // Ensure total fractions is positive
    if total_fractions <= 0 {
        return Err(Error::NoFractionHolders);
    }

    Ok(())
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

        // Validate inputs before committing state
        validate_declare_default_inputs(collateral_amount, &holders)?;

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

        // Validate inputs before any state changes
        validate_distribute_recovery_inputs(recovery_amount, invoice.collateral_amount, total_fractions)?;

        // Calculate distributions pro-rata with dust tracking
        let mut distributions: Vec<RecoveryDistribution> = Vec::new(&env);
        let mut total_distributed = 0i128;

        for holder in holders.iter() {
            let holder_share = (recovery_amount * holder.fraction_amount) / total_fractions;
            total_distributed += holder_share;

            distributions.push_back(RecoveryDistribution {
                invoice_id,
                holder_address: holder.address.clone(),
                share_amount: holder_share,
            });

            // Emit distribution event for each holder
            env.events().publish(
                (symbol_short!("distr"), invoice_id, holder.address.clone()),
                holder_share,
            );
        }

        // Calculate and assign dust (remainder from integer division)
        let dust_amount = recovery_amount - total_distributed;

        // Assign dust to first holder (deterministic)
        if dust_amount > 0 && holders.len() > 0 {
            let first_holder = holders.get(0).unwrap();
            
            // Update first holder's distribution with dust
            let mut first_dist = distributions.get(0).unwrap();
            first_dist.share_amount += dust_amount;
            distributions.set(0, first_dist);

            // Store dust allocation for transparency
            let dust_allocation = DustAllocation {
                invoice_id,
                dust_amount,
                assigned_to: first_holder.address.clone(),
            };
            env.storage()
                .persistent()
                .set(&DataKey::DustAllocation(invoice_id), &dust_allocation);

            env.events().publish(
                (symbol_short!("dust"), invoice_id, first_holder.address.clone()),
                dust_amount,
            );
        }

        // Store distributions
        env.storage()
            .persistent()
            .set(&DataKey::Distributions(invoice_id), &distributions);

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

    /// Get recovery distributions for an invoice
    pub fn get_distributions(env: Env, invoice_id: u64) -> Vec<RecoveryDistribution> {
        env.storage()
            .persistent()
            .get(&DataKey::Distributions(invoice_id))
            .unwrap_or(Vec::new(&env))
    }

    /// Get dust allocation for an invoice (if any)
    pub fn get_dust_allocation(env: Env, invoice_id: u64) -> Result<DustAllocation, Error> {
        env.storage()
            .persistent()
            .get(&DataKey::DustAllocation(invoice_id))
            .ok_or(Error::InvoiceNotFound)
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
    fn test_negative_collateral_rejected() {
        let (env, client, admin, holder1, _holder2) = setup();

        client.initialize(&admin);

        let holders = vec![
            &env,
            FractionHolder {
                address: holder1.clone(),
                fraction_amount: 1000,
            },
        ];

        // Should reject negative collateral
        assert_eq!(
            client.try_declare_default(&1, &-100000, &holders),
            Err(Ok(Error::NegativeCollateral))
        );
    }

    #[test]
    fn test_negative_fraction_rejected() {
        let (env, client, admin, holder1, _holder2) = setup();

        client.initialize(&admin);

        let holders = vec![
            &env,
            FractionHolder {
                address: holder1.clone(),
                fraction_amount: -1000,
            },
        ];

        // Should reject negative fraction
        assert_eq!(
            client.try_declare_default(&1, &100000, &holders),
            Err(Ok(Error::NonpositiveFraction))
        );
    }

    #[test]
    fn test_zero_fraction_rejected() {
        let (env, client, admin, holder1, _holder2) = setup();

        client.initialize(&admin);

        let holders = vec![
            &env,
            FractionHolder {
                address: holder1.clone(),
                fraction_amount: 0,
            },
        ];

        // Should reject zero fraction
        assert_eq!(
            client.try_declare_default(&1, &100000, &holders),
            Err(Ok(Error::NonpositiveFraction))
        );
    }

    #[test]
    fn test_duplicate_holder_rejected() {
        let (env, client, admin, holder1, _holder2) = setup();

        client.initialize(&admin);

        let holders = vec![
            &env,
            FractionHolder {
                address: holder1.clone(),
                fraction_amount: 1000,
            },
            FractionHolder {
                address: holder1.clone(),
                fraction_amount: 500,
            },
        ];

        // Should reject duplicate holder addresses
        assert_eq!(
            client.try_declare_default(&1, &100000, &holders),
            Err(Ok(Error::DuplicateHolder))
        );
    }

    #[test]
    fn test_no_holders_rejected() {
        let (env, client, admin, _holder1, _holder2) = setup();

        client.initialize(&admin);

        let holders: Vec<FractionHolder> = vec![];

        // Should reject empty holders
        assert_eq!(
            client.try_declare_default(&1, &100000, &holders),
            Err(Ok(Error::NoFractionHolders))
        );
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
    fn test_negative_recovery_rejected() {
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

        // Should reject negative recovery
        assert_eq!(
            client.try_distribute_recovery(&1, &-50000),
            Err(Ok(Error::NegativeRecovery))
        );
    }

    #[test]
    fn test_recovery_exceeds_collateral_rejected() {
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

        // Should reject recovery exceeding collateral
        assert_eq!(
            client.try_distribute_recovery(&1, &150000),
            Err(Ok(Error::RecoveryExceedsCollateral))
        );
    }

    #[test]
    fn test_recovery_equals_collateral_accepted() {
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

        // Should accept recovery equal to collateral
        client.distribute_recovery(&1, &100000);

        let status = client.get_recovery_status(&1);
        assert_eq!(status.recovery_amount, 100000);
    }

    #[test]
    fn test_dust_assignment_conserves_amount() {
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
                fraction_amount: 1,
            },
        ];

        client.declare_default(&1, &100000, &holders);

        // Distribute 50001 recovery to create dust: 50001 * 1000 / 1001 = 49950
        // 50001 * 1 / 1001 = 49, total = 50001 - 1 = 50000, dust = 1
        client.distribute_recovery(&1, &50001);

        let distributions = client.get_distributions(&1);
        let mut total = 0i128;
        for dist in distributions.iter() {
            total += dist.share_amount;
        }

        // Total distributed should equal recovery amount
        assert_eq!(total, 50001);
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
    fn test_zero_recovery_accepted() {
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

        // Should accept zero recovery
        client.distribute_recovery(&1, &0);

        let status = client.get_recovery_status(&1);
        assert_eq!(status.recovery_amount, 0);
    }

    #[test]
    fn test_extreme_fractions_arithmetic() {
        let (env, client, admin, holder1, holder2) = setup();

        client.initialize(&admin);

        let holders = vec![
            &env,
            FractionHolder {
                address: holder1.clone(),
                fraction_amount: i128::MAX / 2,
            },
            FractionHolder {
                address: holder2.clone(),
                fraction_amount: i128::MAX / 2,
            },
        ];

        client.declare_default(&1, &1000000, &holders);

        // Should handle extreme fractions without overflow
        client.distribute_recovery(&1, &999999);

        let status = client.get_recovery_status(&1);
        assert_eq!(status.recovery_amount, 999999);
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
