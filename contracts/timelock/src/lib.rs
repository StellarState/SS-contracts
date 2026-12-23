#![no_std]
#![allow(clippy::duplicated_attributes)]
#![allow(dead_code)]
#![allow(
    deprecated,
    unused_variables,
    unused_mut,
    dead_code,
    clippy::too_many_arguments,
    clippy::needless_borrows_for_generic_args,
    clippy::len_zero,
    clippy::collapsible_if,
    clippy::unnecessary_cast,
    clippy::implicit_saturating_sub
)]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, Address, Env, String, Symbol, Vec,
};

/// Issue #586 / #938: Canonical timelock for sensitive admin parameter changes.
///
/// Wraps all sensitive protocol parameter changes behind a timelock requiring
/// a minimum delay (48h by default) between proposal and execution.
/// `timelock-controller` is deprecated; see `docs/issue-938-timelock-consolidation.md`.

pub const MIN_DELAY_SECONDS: u64 = 172800; // 48 hours

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum TimelockError {
    NotAdmin = 1,
    TimeNotReached = 2,
    ProposalNotFound = 3,
    ProposalAlreadyExecuted = 4,
    ProposalCancelled = 5,
    AlreadyInitialized = 6,
    NotInitialized = 7,
    InvalidDelay = 8,
}

#[contracttype]
#[derive(Clone)]
pub struct Change {
    pub proposal_id: u64,
    pub target: Address,
    pub function: String,
    pub params: Vec<String>,
    pub eta: u64, // Execution time (timestamp)
    pub proposer: Address,
    pub executed: bool,
    pub cancelled: bool,
}

#[contracttype]
pub enum DataKey {
    Admin,
    ProposalCount,
    Proposal(u64),
    MinDelay,
}

#[contract]
pub struct TimelockContract;

#[contractimpl]
impl TimelockContract {
    pub fn initialize(env: Env, admin: Address) -> Result<(), TimelockError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(TimelockError::AlreadyInitialized);
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::ProposalCount, &0u64);
        env.storage()
            .instance()
            .set(&DataKey::MinDelay, &MIN_DELAY_SECONDS);
        Ok(())
    }

    /// Admin-only: update the minimum delay applied to newly proposed changes.
    /// Pending proposals keep the eta recorded when they were proposed.
    pub fn set_min_delay(env: Env, admin: Address, new_delay: u64) -> Result<(), TimelockError> {
        admin.require_auth();
        Self::require_admin(&env, &admin)?;
        if new_delay == 0 {
            return Err(TimelockError::InvalidDelay);
        }
        env.storage().instance().set(&DataKey::MinDelay, &new_delay);
        Ok(())
    }

    /// View: current minimum delay in seconds.
    pub fn get_min_delay(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::MinDelay)
            .unwrap_or(MIN_DELAY_SECONDS)
    }

    /// View: current admin.
    pub fn get_admin(env: Env) -> Result<Address, TimelockError> {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(TimelockError::NotInitialized)
    }

    /// Propose a parameter change (admin only)
    pub fn propose_change(
        env: Env,
        admin: Address,
        target: Address,
        function: String,
        params: Vec<String>,
    ) -> u64 {
        admin.require_auth();
        Self::require_admin(&env, &admin).expect("Not admin");

        let proposal_id: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ProposalCount)
            .unwrap_or(0);

        let next_id = proposal_id + 1;
        let current_time = env.ledger().timestamp();
        let delay = Self::get_min_delay(env.clone());
        let eta = current_time + delay;

        let change = Change {
            proposal_id: next_id,
            target: target.clone(),
            function: function.clone(),
            params: params.clone(),
            eta,
            proposer: admin.clone(),
            executed: false,
            cancelled: false,
        };

        env.storage()
            .instance()
            .set(&DataKey::Proposal(next_id), &change);
        env.storage()
            .instance()
            .set(&DataKey::ProposalCount, &next_id);

        // Emit ChangeProposed event
        env.events().publish(
            (Symbol::new(&env, "ChangeProposed"), next_id),
            (target, function, eta),
        );

        next_id
    }

    /// Execute a change after the timelock has passed
    pub fn execute_change(env: Env, proposal_id: u64) -> Result<(), TimelockError> {
        let change: Change = env
            .storage()
            .instance()
            .get(&DataKey::Proposal(proposal_id))
            .ok_or(TimelockError::ProposalNotFound)?;

        if change.executed {
            return Err(TimelockError::ProposalAlreadyExecuted);
        }

        if change.cancelled {
            return Err(TimelockError::ProposalCancelled);
        }

        let current_time = env.ledger().timestamp();
        if current_time < change.eta {
            return Err(TimelockError::TimeNotReached);
        }

        // Mark as executed
        let mut updated_change = change.clone();
        updated_change.executed = true;
        env.storage()
            .instance()
            .set(&DataKey::Proposal(proposal_id), &updated_change);

        // Emit ChangeExecuted event
        env.events().publish(
            (Symbol::new(&env, "ChangeExecuted"), proposal_id),
            (change.target, change.function),
        );

        Ok(())
    }

    /// Cancel a pending proposal (admin only)
    pub fn cancel_change(env: Env, admin: Address, proposal_id: u64) -> Result<(), TimelockError> {
        admin.require_auth();
        Self::require_admin(&env, &admin)?;

        let change: Change = env
            .storage()
            .instance()
            .get(&DataKey::Proposal(proposal_id))
            .ok_or(TimelockError::ProposalNotFound)?;

        if change.executed {
            return Err(TimelockError::ProposalAlreadyExecuted);
        }

        if change.cancelled {
            return Err(TimelockError::ProposalCancelled);
        }

        // Mark as cancelled
        let mut updated_change = change.clone();
        updated_change.cancelled = true;
        env.storage()
            .instance()
            .set(&DataKey::Proposal(proposal_id), &updated_change);

        // Emit ChangeCancelled event
        env.events()
            .publish((Symbol::new(&env, "ChangeCancelled"), proposal_id), admin);

        Ok(())
    }

    /// View: a single change by proposal id, including executed or cancelled ones.
    pub fn get_change(env: Env, proposal_id: u64) -> Result<Change, TimelockError> {
        env.storage()
            .instance()
            .get(&DataKey::Proposal(proposal_id))
            .ok_or(TimelockError::ProposalNotFound)
    }

    /// Get all pending (not executed, not cancelled) changes
    pub fn get_pending_changes(env: Env) -> Vec<Change> {
        let count: u64 = env
            .storage()
            .instance()
            .get(&DataKey::ProposalCount)
            .unwrap_or(0);

        let mut pending = Vec::new(&env);

        for id in 1..=count {
            if let Some(change) = env
                .storage()
                .instance()
                .get::<_, Change>(&DataKey::Proposal(id))
            {
                if !change.executed && !change.cancelled {
                    pending.push_back(change);
                }
            }
        }

        pending
    }

    fn require_admin(env: &Env, address: &Address) -> Result<(), TimelockError> {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(TimelockError::NotInitialized)?;

        if admin != *address {
            return Err(TimelockError::NotAdmin);
        }
        Ok(())
    }
}

#[cfg(test)]
mod test;

// Standard contract metadata (see docs/contract_metadata.md). The values come
// from Cargo metadata so they cannot drift from the package manifest.
soroban_sdk::contractmeta!(key = "name", val = env!("CARGO_PKG_NAME"));
soroban_sdk::contractmeta!(key = "version", val = env!("CARGO_PKG_VERSION"));
soroban_sdk::contractmeta!(
    key = "source",
    val = "https://github.com/StellarState/SS-contracts"
);
