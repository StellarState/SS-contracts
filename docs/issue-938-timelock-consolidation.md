# Timelock consolidation (#938)

## Decision

`contracts/timelock` is the canonical delay contract. It is already a workspace member, stores pending parameter changes, and exposes propose, execute, cancel, and pending-change views.

`contracts/timelock-controller` stays in the tree as a deprecated crate. It is excluded from the workspace. New deployments must use `timelock`.

## Comparison

| Behaviour | `timelock` | `timelock-controller` |
| --- | --- | --- |
| Default delay | 48 hours | 48 hours |
| Authorization | Admin proposes and cancels | Proposer queues; admin executes or cancels |
| Cancellation | Admin cancels a pending proposal | Admin cancels a queued action |
| Views | Pending changes, single change, min delay, admin | Config and queued actions |
| Errors | Typed `TimelockError` | Typed `Error` |

## Safeguards ported onto `timelock`

- Initialization is idempotent-safe: a second `initialize` returns `AlreadyInitialized`.
- Admin can raise or lower the delay for *new* proposals. Pending proposals keep the eta recorded when they were proposed, so a delay change cannot make an existing action executable twice or skip its original wait.
- `get_change` reads executed and cancelled proposals so operators can audit history.

## Pending actions

Existing `timelock` proposals remain on the original contract. Do not migrate them onto `timelock-controller`. After the delay, execute or cancel them on `timelock`. Queued `timelock-controller` actions, if any deployment still has them, must be executed or cancelled on that controller before the controller is retired.
