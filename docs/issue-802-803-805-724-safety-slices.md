# Payment and alert safety slices

This document records the bounded implementation contracts for issues #802, #803,
#805, and #724.

## #802 — payment reference deduplication

Normalize a supplied reference before lookup and bind it to both invoice and payer.
Check the reference before changing paid state, retain compatibility for calls with
no reference, and emit a distinct rejection event for a replay.

## #803 — batch settlement receipts

Create one receipt per terminal invoice with gross amount, fee, investor payout,
and status. Receipt totals must be checked against the transfer totals before the
batch commits. Cursor reads must be bounded and deterministic.

## #805 — insurance claim evidence and payout cap

Persist the evidence hash and claimant with the claim state. Approval must validate
claimant authorization, invoice/insurance status, insured principal, and available
pool balance. A paid claim is terminal and cannot be paid again.

## #724 — severity-aware alert suppression

The ordinary suppression window remains in place for equal or lower severity. A
strict severity increase emits immediately, updates the latest record, and is
visible through `get_risk_status`; different risk types keep independent history.
