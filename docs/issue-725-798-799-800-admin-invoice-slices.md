# Invoice and administration safety slices

This document records the bounded implementation contracts for issues #725, #798,
#799, and #800.

## #725 — distinguish missing rates

Oracle reads first verify instance initialization, then return a dedicated
missing-rate error for an absent invoice key. The wrapper returning basis points
must preserve the same distinction and must not mutate storage.

## #798 — emergency admin rotation

Rotation is a proposal, acceptance, and timelocked handoff. Both the current and
replacement admins authorize the handoff; expiry and cancellation invalidate the
pending proposal, and the completed event identifies the new authority.

## #799 — signed invoice amendments

An amendment stores the proposed amount, due date, terms hash, revision, and
quorum state. Funding and settlement cannot execute against an unapproved revision;
stale or rejected revisions leave the original invoice metadata unchanged.

## #800 — batch invoice cancellation

Cancellation is bounded to 20 ids and validates every invoice before the first
mutation. Funded invoices are rejected, mixed valid/invalid batches are atomic,
and each successful cancellation emits one event.
