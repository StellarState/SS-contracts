# Shared contract helpers (`ss-common`)

`contracts/common` is a library crate with no contract entrypoints. It holds
helpers that many contracts used to repeat with small variations.

Add it to a contract with:

```toml
[dependencies]
ss-common = { workspace = true }
```

## TTL (`ss_common::ttl`)

```rust
use ss_common::ttl;

ttl::extend_instance(&env);                 // on every state-changing entrypoint
env.storage().persistent().set(&key, &v);
ttl::extend_persistent(&env, &key);         // after writing or reading a record
```

`TTL_THRESHOLD` (~30 days) and `TTL_EXTEND_TO` (~180 days) are the shared
constants. `extend_persistent` ignores missing keys.

## Admin (`ss_common::admin`)

The contract keeps its own key type and error enum:

```rust
fn admin(env: &Env) -> Result<Address, Error> {
    ss_common::admin::get(env, &StorageKey::Admin).ok_or(Error::NotInitialized)
}

fn require_admin(env: &Env) -> Result<(), Error> {
    ss_common::admin::require(env, &StorageKey::Admin)
        .map(|_| ())
        .map_err(|_| Error::NotInitialized)
}
```

## Basis points (`ss_common::math`)

`mul_bps(amount, bps, Rounding::Down | Rounding::Up)` returns
`amount * bps / 10_000`, or `None` on overflow. `Down` is plain integer
division; `Up` rounds any remainder up. Use it for fees and discounts where the
rounding direction is a decision, not an accident.

## Migrated contracts

`collateral`, `invoice-settlement`, `overcollateral-reward` and `grace-interest`
use the admin helpers; `fee-discount` uses `mul_bps`. Behavior is unchanged: the
helpers perform the same storage reads, authorization and integer division the
local code did.
