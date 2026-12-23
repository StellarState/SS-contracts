# Invoice extensions: maturity and hardship

Two contracts can change when an invoice is treated as late. They answer
different questions and are not merged.

| Contract | Question | Changes | Limit |
|---|---|---|---|
| `invoice-extension` | May the maturity move? | The **maturity** (due date), by fraction-weighted vote | 51% approval, at most 90 days past the original maturity |
| `invoice-hardship-extension` | May this issuer have more time after the due date? | The **grace window** after the due date, plus a penalty pause | At most 30 days past the standard grace end |

## One effective maturity

`invoice-extension` owns the maturity. When a voted extension executes, the
admin calls `invoice-hardship-extension::update_due_date` with the new maturity.
The hardship contract then recomputes the standard grace end
(`due_date + grace_period_days`) and any hardship end
(`standard_grace_end + additional_days`). The due date can only move later.

## Precedence

1. The voted maturity is applied first and decides the due date.
2. The standard grace period is added to it.
3. Hardship days are added on top of the standard grace end. A hardship
   extension never moves the maturity and a voted extension never reduces
   hardship days.

So for maturity `M`, grace `G` days and hardship `H` days the last day without a
penalty is `M + G + H`.

## Penalties

Penalty accrual is paused while the hardship extension is active, that is until
`M + G + H`. Accrual contracts consult `is_penalty_paused` before accruing. A
voted extension moves that end date later with the maturity, so the pause window
stays consistent.

## Tests

`invoice-hardship-extension` tests cover a maturity update applied to an invoice
that already has a hardship extension (`a_voted_maturity_moves_the_due_date_and_the_extension_follows`).
