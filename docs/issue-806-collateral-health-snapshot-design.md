# Collateral health snapshots at investor actions

Issue #806: the first implementation slice defines the invariants for action-time
health records before storage and event wiring is expanded.

- `invest`, `top_up`, and `release` must calculate the ratio from the post-action
  collateral and exposure values.
- A snapshot is written only after all validation and arithmetic checks succeed;
  a rejected action must leave both the snapshot history and the collateral state
  unchanged.
- History should use a bounded cursor (`limit` plus `cursor`) and reject values
  outside the configured precision instead of silently truncating them.
- `latest_health` returns the most recent record while the count view exposes the
  bounded history size for indexers.
- `collateral_health_recorded` should include the action, ratio, total exposure,
  and ledger timestamp so an indexer can audit the exact mutation that produced it.

The existing collateral and investor-portfolio-health contracts remain the source
of truth for ratio calculation; this contract should not duplicate balances.
