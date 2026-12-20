# Workspace crate inventory

Every directory under `contracts/` is either a workspace member (built, linted and
tested by CI) or listed in `exclude` in the root `Cargo.toml`. CI runs
`python3 scripts/check_workspace_members.py` and fails when a crate is neither,
so a new crate cannot be added unnoticed.

## Members

All members use the workspace `soroban-sdk` version
(`soroban-sdk = { workspace = true }`).

`funding_threshold` and `ipfs_registry` were moved from a private `soroban-sdk 21`
pin to the workspace version and joined the workspace here, so `cargo test --all`
runs their tests.

## Excluded

These crates are not built by CI. Each needs its build, `clippy -D warnings` and
tests checked against the workspace toolchain before it can become a member:
move it from `exclude` to `members`, fix what fails, and update this table.

| Crate | Status | Reason |
| --- | --- | --- |
| `accreditation-expiry` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `circuit-breaker` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `default-resolution` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `escape-hatch` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `fee-config` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `fee-treasury` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `fraud-registry` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `invoice-auto-rollover` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `invoice-extension` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `invoice-greylisting` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `invoice-impact-reporting` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `invoice-insurance` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `invoice-rating` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `invoice-registry` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `kyc-tiers` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `platform-pause` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `pool-rebalance` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `portfolio-snapshot` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `price-cap` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `referral` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `referral-tier-upgrade` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `reputation` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `secondary-fee` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `timelock-controller` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `upgrade-proxy` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `waitlist` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `watchlist` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `yield-accrual` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `yield-booster` | excluded | Not yet built, linted or tested with the workspace toolchain. |
| `yield-vesting` | excluded | Not yet built, linted or tested with the workspace toolchain. |
