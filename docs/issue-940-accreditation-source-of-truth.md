# Accreditation source of truth (#940)

## Decision

`accreditation-registry` is the eligibility source of truth. Callers that need a yes/no investment check use `check_eligible`. Invoice escrow's accreditation callback continues to call `is_accredited` on the configured callback contract, which today is `kyc-whitelist`.

`accreditation-renewal` keeps reminder sweeps. It reads expiry timestamps for reminder delivery and does not decide eligibility.

`accreditation-expiry` is excluded from the workspace and is deprecated as an eligibility store. New writes of tier or eligibility must go to `accreditation-registry`.

## Expiry

Expired accreditation is rejected by `check_eligible` on the registry. Reminder sweeps still run on `accreditation-renewal` and do not grant eligibility.

## Migration

1. Copy any remaining expiry records into the registry as the matching tier, or mark the wallet ineligible if the accreditation has expired.
2. Point eligibility callers at `accreditation-registry`.
3. Leave reminder sweeps on `accreditation-renewal` until those records have been copied.
4. Stop writing new accreditation rows to `accreditation-expiry`.
