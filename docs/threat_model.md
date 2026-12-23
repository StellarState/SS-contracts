# StellarSettle Security Audit Preparation & Threat Model

This document formalizes the threat model, attack surface enumeration, and audit preparation checklist for the StellarSettle Soroban smart contract suite.

---

## 1. Scope & Assets Under Review

| Contract | Entry Points | Critical Assets |
| :--- | :--- | :--- |
| `invoice-escrow` | `create_escrow`, `fund_escrow`, `record_payment`, `cancel_escrow`, `refund`, `set_paused`, `upgrade` | Escrowed payment tokens, investor collateral |
| `invoice-token` | `mint`, `burn`, `transfer`, `approve`, `set_transfer_locked` | SEP-41 token balances, allowances |
| `payment-distributor` | `distribute`, `set_fee_bps` | Fee calculations, payout fan-out amounts |

---

## 2. Threat Categories

### T1 — Unauthorized Admin Actions
- **Vector:** Attacker calls `upgrade`, `set_paused`, or `set_fee_bps` without admin authorization.
- **Mitigation:** All admin functions require `require_auth(&config.admin)`. Admin address stored in instance storage, only settable at initialization.
- **Verification:** Unit tests assert `Unauthorized` error on non-admin callers.

### T2 — Reentrancy via Cross-Contract Calls
- **Vector:** Malicious token contract re-enters escrow during `fund_escrow` or `record_payment`.
- **Mitigation:** Soroban's execution model is single-threaded per invocation; cross-contract calls complete atomically. State updates occur before external token transfers (checks-effects-interactions pattern).
- **Verification:** Integration tests with mock token contracts that attempt recursive calls.

### T3 — Integer Overflow in Fee Calculations
- **Vector:** Crafted `amount` or `fee_bps` causes overflow in `amount * fee_bps / 10_000`.
- **Mitigation:** All arithmetic uses Rust's checked operations (`checked_mul`, `checked_div`). Overflow returns `Error::Overflow` (code 13).
- **Verification:** Property-based tests with boundary i128 values.

### T4 — Storage Key Collision
- **Vector:** Two different invoice IDs hash to the same storage key.
- **Mitigation:** Storage keys use typed enums (`StorageKey::Escrow(Symbol)`) which Soroban serializes deterministically. Symbol uniqueness is enforced by `EscrowExists` error guard.
- **Verification:** Fuzzing tests with random Symbol generation.

### T5 — Unauthorized Token Transfer During Lock
- **Vector:** Investor transfers invoice tokens while escrow is active, diluting settlement payouts.
- **Mitigation:** `set_transfer_locked(true)` is called during escrow creation; `transfer` checks this lock and returns `Unauthorized` when active.
- **Verification:** Unit tests assert transfer failure while locked, success after settlement.

---

## 3. Pre-Audit Checklist

- [ ] All contracts compile with zero warnings (`cargo clippy -- -D warnings`).
- [ ] 100% of public entry points have unit test coverage.
- [ ] Integration tests cover all state transitions in the escrow lifecycle.
- [ ] Property-based tests cover arithmetic boundary conditions.
- [ ] `cargo audit` reports zero known vulnerabilities.
- [ ] `cargo deny check` passes for license and advisory compliance.
- [ ] Code documentation (rustdoc) covers all public types and functions.
- [ ] Emergency pause mechanism tested for both activation and deactivation.
- [ ] Upgrade mechanism tested with WASM hash replacement.

---

## 4. References

- Contract source: [`contracts/invoice-escrow/src/lib.rs`](../contracts/invoice-escrow/src/lib.rs)
- Error catalog: [`docs/error_catalog.md`](error_catalog.md)
- State machine spec: [`docs/state-machine.md`](state-machine.md)
- Upgrade protocol: [`docs/upgrades.md`](upgrades.md)

---

## 5. Fund-holding contract inventory

Contracts that hold, move or authorize tokens, found by their use of the token
client. Roles are the privileged addresses kept in storage. No exploit detail is
published here: report vulnerabilities privately to the maintainers (a GitHub
private security advisory), not in a public issue or pull request.

Trust assumptions that apply to every entry:

- The payment token is a well-behaved SEP-41 token chosen by the admin at
  initialization.
- The admin (and any operator) is trusted to configure the contract, not to take
  user funds; admin keys should be a multisig.
- Cross-contract addresses (escrow, distributor, treasury) are set by the admin
  and trusted to call back honestly.

| Contract | Moves funds | Privileged roles | Depends on | Tests |
| --- | --- | --- | --- | --- |
| `auto-invest` | yes | Admin, Operator | - | [tests](../contracts/auto-invest/src/test.rs) |
| `batch-settlement` | yes | Admin, Operator | - | [tests](../contracts/batch-settlement/src/test.rs) |
| `bulk-listing` | yes | FeeRecipient | - | [tests](../contracts/bulk-listing/src/test.rs) |
| `collateral` | yes | Admin | - | follow-up: add tests |
| `dividend-reinvestment` | yes | Admin | - | follow-up: add tests |
| `early-repayment` | yes | Admin | - | follow-up: add tests |
| `escape-hatch` | yes | Admin | - | [tests](../contracts/escape-hatch/src/test.rs) |
| `exit-fee-schedule` | yes | none stored | - | [tests](../contracts/exit-fee-schedule/src/test.rs) |
| `fee-treasury` | yes | Admin | - | [tests](../contracts/fee-treasury/src/test.rs) |
| `grace-interest` | yes | Admin | - | [tests](../contracts/grace-interest/src/test.rs) |
| `invoice-co-investment-pool` | yes | Admin, Escrow | - | [tests](../contracts/invoice-co-investment-pool/src/test.rs) |
| `invoice-co-investment` | yes | none stored | - | [tests](../contracts/invoice-co-investment/src/test.rs) |
| `invoice-escrow` | yes | Admin, Escrow | invoice-token, payment-distributor | [tests](../contracts/invoice-escrow/src/test.rs) |
| `invoice-insurance` | yes | Admin | - | [tests](../contracts/invoice-insurance/src/test.rs) |
| `invoice-milestone` | yes | Admin | - | [tests](../contracts/invoice-milestone/src/test.rs) |
| `invoice-pool` | yes | Admin | - | [tests](../contracts/invoice-pool/src/test.rs) |
| `invoice-refund` | yes | none stored | - | [tests](../contracts/invoice-refund/src/test.rs) |
| `invoice-settlement` | yes | Admin, Treasury | - | [tests](../contracts/invoice-settlement/src/test.rs) |
| `invoice-snapshot` | yes | Admin | - | [tests](../contracts/invoice-snapshot/src/test.rs) |
| `invoice-token` | ledger only | none stored | - | [tests](../contracts/invoice-token/src/test.rs) |
| `onboarding-bonus` | yes | Admin, Escrow | - | [tests](../contracts/onboarding-bonus/src/test.rs) |
| `operator-approvals` | yes | Admin | - | [tests](../contracts/operator-approvals/src/test.rs) |
| `order-book` | yes | Admin | - | [tests](../contracts/order-book/src/test.rs) |
| `partial-settlement` | yes | Admin | - | [tests](../contracts/partial-settlement/src/test.rs) |
| `payment-distributor` | yes | Admin, Escrow, FeeRecipient | invoice-escrow, invoice-token | [tests](../contracts/payment-distributor/src/test.rs) |
| `rate-auction` | yes | Admin | - | [tests](../contracts/rate-auction/src/test.rs) |
| `secondary-fee` | yes | Admin, Treasury | - | [tests](../contracts/secondary-fee/src/test.rs) |
| `secondary-market` | yes | Admin | - | [tests](../contracts/secondary-market/src/test.rs) |
| `staking-rewards` | yes | Admin | - | [tests](../contracts/staking-rewards/src/test.rs) |
| `underwriter-staking` | yes | none stored | - | [tests](../contracts/underwriter-staking/src/test.rs) |
| `yield-booster` | yes | Admin | - | [tests](../contracts/yield-booster/src/test.rs) |
| `yield-vesting` | yes | Admin | - | [tests](../contracts/yield-vesting/src/test.rs) |

## 6. Invariants

| ID | Invariant | Evidence |
| --- | --- | --- |
| I1 | Only the stored role can call a privileged entrypoint. | Authorization tests in each contract's test module (table above); [institutional controls](../contracts/invoice-escrow/tests/institutional_controls.rs). |
| I2 | A contract never pays out more than it recorded as received for that purpose (checked arithmetic, no silent overflow). | [refund fuzz test](../contracts/invoice-escrow/tests/fuzz_refund.rs), [thresholds](../contracts/invoice-escrow/tests/thresholds.rs); other contracts: follow-up, one conservation test per contract. |
| I3 | A settled, refunded or cancelled item cannot pay out a second time. | Per-contract tests of the `AlreadySettled`/`AlreadyRefunded` style errors; contracts marked "follow-up" above. |
| I4 | While paused or locked, funds do not move. | [escrow pause tests](../contracts/invoice-escrow/src/test.rs); other pausable contracts: follow-up. |

## 7. Keeping this file current

Any pull request that changes who can move funds, adds a fund-holding contract or
changes an invariant must update this file; the pull request template asks for it.
