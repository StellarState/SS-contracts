# Soroban Storage TTL Extension Best Practices

This guide documents the storage strategy, TTL (Time-To-Live) extension policies, and rent mitigation patterns for StellarSettle smart contracts on Soroban.

---

## 1. Soroban Storage Categories

StellarSettle contracts utilize all three Soroban storage tiers:

| Storage Type | Use Case in StellarSettle | Default Lifetime | TTL Management |
| :--- | :--- | :--- | :--- |
| **Instance Storage** | Contract admin, fee BPS, global pause flag | Tied to contract instance | Extended on every admin invocation |
| **Persistent Storage** | Escrow records, token balances, allowances | Long-term (~6 months default) | Extended automatically during `fund_escrow` and `record_payment` |
| **Temporary Storage** | Nonce tracking, ephemeral signature verification | Short-term (~30 days) | Let expire naturally |

---

## 2. TTL Extension Constants

```rust
pub const INSTANCE_BUMP_AMOUNT: u32 = 518_400; // ~30 days in ledgers (5s/ledger)
pub const INSTANCE_LIFETIME_THRESHOLD: u32 = 100_000;

pub const PERSISTENT_BUMP_AMOUNT: u32 = 1_036_800; // ~60 days in ledgers
pub const PERSISTENT_LIFETIME_THRESHOLD: u32 = 200_000;
```

---

## 3. Best Practices for Developers

1. **Auto-bump on Mutative Calls:** Every state-modifying call (`create_escrow`, `fund_escrow`, `record_payment`) MUST call `env.storage().persistent().extend_ttl(...)` on affected keys.
2. **Off-Chain Keeper Bumping:** Indexers and front-ends should monitor key TTLs using RPC and call `extend_ttl` if an active escrow approaches the threshold.
3. **Storage Cleanup:** Expired or settled escrows can have their persistent entries archived or cleared to reclaim storage rent.

---

---

## 4. Choosing a tier (audit notes)

Reference for [#492](https://github.com/StellarState/SS-contracts/issues/492).

The issue asked for temporary counters to be moved out of persistent/instance
storage to cut state rent. This document records what was actually audited, what
was changed, and — more importantly — what looked like a transient counter but is
lifetime data and must not be moved.

### How to pick a tier

| Tier | Rent | Lifetime | Use for |
| --- | --- | --- | --- |
| `temporary` | free | Until TTL (~5 min, or until the next ledger close) | Values only meaningful inside a single invocation. Cleared on error by the host's write rollback. |
| `instance` | archived with the contract | As long as the contract lives | Configuration and small hot-path data that is read on nearly every invocation and is cheap to keep archived. |
| `persistent` | rent-billed, needs `extend_ttl` | Indefinite, until explicitly removed | Balances, escrows, positions, nonces, and anything that must survive restarts. |

The failure mode to avoid: putting lifetime data in `temporary`. It does not error
— it silently disappears at TTL and reads back as the default value.

### Changes

#### `payment-distributor` — `StorageKey::Locked` → `temporary`

The re-entrancy guard is set at the top of a guarded entrypoint and cleared by
`release_lock` on the success path; any error path rolls the write back via the
host. The flag therefore has no meaning between invocations, so it does not
belong in the archived instance that every invocation has to load.

Beyond the rent argument this is a robustness improvement: if any path ever left
the flag set, an instance entry would permanently block every guarded
entrypoint until an admin intervened, because nothing would clear it. A
temporary entry expires on its own.

`set_lock(env, false)` writes `false` rather than removing the entry, so the
key is present-but-unset outside a guarded call. `is_locked()` reads it through
`.unwrap_or(false)`, so this is correct; tests should assert on `is_locked()`
rather than on `has()`.

### Deliberately not migrated

These are the entries the issue's wording points at. All are lifetime data.

#### `invoice-escrow` — `StorageKey::EscrowCount` (instance)

This is a monotonic counter, not a scratch value. It is the `total_count` for
`get_escrows` pagination, and each `create_escrow` writes the new invoice id at
`EscrowIdByIndex[count]` before incrementing. Moving the counter to `temporary`
would reset it to `0` on expiry, which makes `get_escrows` see
`start >= total_count` and return an **empty list for every escrow in existence**
— silent data loss with no error anywhere. The rent saved is a single instance
entry. Not worth it.

#### `invoice-escrow` — `StorageKey::EscrowIdByIndex` (persistent)

Already in the correct tier, and the same reasoning applies: the index →
invoice-id map is the pagination index itself.

#### `invoice-token` — `StorageKey::Nonce` (persistent)

Monotonic replay-protection counter. It must not reset while the token is
deployed, or previously-valid signatures could be replayed.

### Full inventory

#### invoice-escrow

| Key | Tier | Verdict |
| --- | --- | --- |
| `Config` | instance | Correct — read on most entrypoints. |
| `EmergencyConfig` | instance | Correct. |
| `EscrowCount` | instance | Correct — lifetime counter, see above. |
| `MaxInvestors` | instance | Correct — cap, persists for the contract's life. |
| `CategoryFee` | instance | Correct — configuration. |
| `PendingParamChange` | instance | Correct — short-lived by design, but the timelock is measured in ledger time and must survive across the delay. |
| `Escrow` | persistent | Correct. |
| `EscrowIdByIndex` | persistent | Correct. |
| `FunderAmount` | persistent | Correct — per-funder accounting. |
| `Nonce` | persistent | Correct. |
| `BuyerWhitelist` | persistent | Correct. |
| `Invoice` / `InvoiceRecord` | persistent | Correct. |
| `EmergencyApprovals` | persistent | Correct — multi-sig votes must survive. |
| `InvestorPosition` | persistent | Correct — balances. |
| `InvestorCount` | persistent | Correct — lifetime counter. |
| `Dispute` | persistent | Correct. |
| `InstallmentSchedule` | persistent | Correct. |

#### payment-distributor

| Key | Tier | Verdict |
| --- | --- | --- |
| `Locked` | **temporary** | **Changed in this PR** — transient guard. |
| `Admin` | instance | Correct. |
| `FeeRecipient` | instance | Correct. |
| `EscrowContract` | instance | Correct. |
| `RoleAdmin` / `RoleGrant` | instance | Correct. |
| `FeeTiers` | instance | Correct — small, read per distribution. |
| `InvestorBonusBps` | instance | Correct. |
| `Distribution` | persistent | Correct — per-escrow accounting, already `extend_ttl`'d. |

#### invoice-token

| Key | Tier | Verdict |
| --- | --- | --- |
| `Metadata` | instance | Correct. |
| `TotalSupply` | instance | Correct — a scalar read on nearly every transfer. |
| `FeeBps` | instance | Correct. |
| `RoleAdmin` / `RoleGrant` | instance | Correct. |
| `Balance` | persistent | Correct. |
| `Frozen` | persistent | Correct. |
| `Allowance` | persistent | Correct. |
| `Nonce` | persistent | Correct — see above. |
| `History` | persistent | Correct. |

### Note on the `invoice-token` allowance accessors

`storage::get_allowance` and `storage::get_allowance_data` in `invoice-token`
read the same `Allowance` key, and `get_allowance` is a thinner variant that
takes the ledger timestamp separately. Both are used internally
(`get_allowance` at `lib.rs:154`, `get_allowance_data` at the three
`approve`/`transfer`/`burn` sites), so neither is dead — but the pair is
redundant API surface and the two call conventions are easy to mix up. Worth
collapsing into one accessor in a separate cleanup; noted here only because it
showed up during the tier audit. It is not a tiering problem.

---

## 5. Key namespaces and migration rules

Each Soroban contract has an isolated storage namespace. Within a contract,
all persistent and instance keys must use one `StorageKey` or `DataKey` enum.
Variant names are unique and are checked in CI by:

```text
python scripts/check_storage_keys.py
```

Do not reuse a retired variant name for a different value. Keep legacy keys in
the same enum with an explicit `Legacy` prefix until their migration window is
closed; removing a variant is a storage migration, not a cleanup-only change.

### Migration compatibility rules

1. **Never mutate key discriminant enum ordering**: Storage keys must maintain stable numeric tag serialization.
2. **Nullable extensions**: New storage fields must be wrapped in `Option<T>` or assigned explicit defaults on read.
3. **Segregated vaults**: Accounting keys for invoices are isolated per ID to prevent cross-invoice fund mixing.

---

## References

- Key reference (generated): [`storage_reference.md`](storage_reference.md). Regenerate with `python3 scripts/gen_storage_reference.py`; `python3 scripts/check_storage_keys.py` runs in CI and fails on duplicate or undocumented keys.
- Contract implementation: [`contracts/invoice-escrow/src/lib.rs`](../contracts/invoice-escrow/src/lib.rs)
- Gas costs: [`docs/benchmarks.md`](benchmarks.md)
