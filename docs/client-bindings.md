# Client bindings

`bindings/manifest.txt` is the list of deployable contracts. A contract is deployable when it is a workspace member whose library builds a `cdylib`. `contracts/common` is shared Rust and is not deployed.

`scripts/generate-client-bindings.sh` builds each WASM file from that manifest and writes:

- `bindings/rust/<contract>.rs`
- `bindings/typescript/<contract>/`

`bindings/package.json` versions the generated TypeScript package (`@stellarsettle/contract-clients`). Release publishes that version with the git tag. CI regenerates the clients and fails if the committed tree is stale, then typechecks the package.

## Add a contract

1. Add the crate to the workspace `members` list with `crate-type = ["cdylib", "rlib"]`.
2. Refresh the manifest: `python3 scripts/sync-bindings-manifest.py`
3. Regenerate clients: `bash scripts/generate-client-bindings.sh`
4. Typecheck: `npm install --prefix bindings && npm run typecheck --prefix bindings`
5. Commit `bindings/manifest.txt`, `bindings/package.json`, `bindings/tsconfig.json`, and the new client files.

The same manifest is read by `.github/workflows/client-bindings.yml` and by `scripts/package-wasm.sh` during release.
