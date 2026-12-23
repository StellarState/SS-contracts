# Portfolio snapshot overlap (#939)

## Decision

The two crates keep separate roles:

- `portfolio-snapshot` stores per-wallet portfolio snapshots and remains the excluded historical snapshot crate.
- `portfolio-nav-snapshot` is the workspace member that records daily NAV.

They no longer share an entrypoint name. NAV writes go through `take_nav_snapshot`. The old `take_portfolio_snapshot` name remains as an alias on the NAV crate so existing clients and stored snapshots stay readable.

## Stored snapshots

NAV records are still keyed by wallet and UTC day. Renaming the write entrypoint does not change storage keys, so previously stored NAV values remain readable through `get_portfolio_nav` and `get_portfolio_nav_range`.

Retention and pruning stay on `portfolio-snapshot`, which already owns snapshot history. The NAV crate keeps one record per wallet per day and rejects a duplicate day with `DuplicateSnapshot`.
