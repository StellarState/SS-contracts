# Contract metadata

Every deployable contract (a crate under `contracts/` with the `cdylib` crate
type) declares three `contractmeta!` entries at the end of its `src/lib.rs`.
They are stored in the `contractmetav0` section of the built WASM, so a
deployed contract can be traced back to its source.

| Key | Value | Source |
|---|---|---|
| `name` | Crate name | `env!("CARGO_PKG_NAME")` |
| `version` | Crate version | `env!("CARGO_PKG_VERSION")` |
| `source` | Source repository URL | fixed string |

`name` and `version` come from Cargo metadata, so they cannot drift from the
package manifest. Bump the crate `version` in `Cargo.toml` for a release and
the WASM follows.

## Adding a contract

Copy the block from any existing contract into the new crate's `src/lib.rs`:

```rust
soroban_sdk::contractmeta!(key = "name", val = env!("CARGO_PKG_NAME"));
soroban_sdk::contractmeta!(key = "version", val = env!("CARGO_PKG_VERSION"));
soroban_sdk::contractmeta!(
    key = "source",
    val = "https://github.com/StellarState/SS-contracts"
);
```

## Checking

`python3 scripts/check_contract_meta.py` fails when a deployable contract is
missing one of the keys. It runs in the `Contract Metadata` workflow on every
pull request.

To read the metadata of a built WASM, use the Stellar CLI:

```bash
stellar contract inspect --wasm target/wasm32v1-none/release/<crate>.wasm
```
