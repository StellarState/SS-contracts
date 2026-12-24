# Co-investment overlap (#941)

## Decision

Both crates stay. They solve different funding shapes:

- `invoice-co-investment` runs syndicates: create, join, execute, and cancel.
- `invoice-co-investment-pool` runs pools: create, join, exit, and execute.

Neither capability is dropped. Syndicate cancel remains the refund path for an open syndicate. Pool exit remains the refund path for an open pool.

## Open positions

Open syndicates can still be executed or cancelled on `invoice-co-investment`. Open pools can still be executed or exited on `invoice-co-investment-pool`. Do not move funds between the two contracts.
