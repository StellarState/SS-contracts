# CI workflows

Every check runs once per pull request. The workflows in `.github/workflows/`:

| Workflow | Purpose |
|---|---|
| `ci.yml` | Main pipeline: TypeScript SDK, toolchain sync, format, clippy, native build, tests, WASM build and size checks, audit, cargo-deny, ShellCheck. Superseded runs of the same pull request are cancelled (`concurrency`). Cargo output is cached with `rust-cache`. |
| `contract-acceptance.yml` | Acceptance run for pushes to `main` and operational script validation. |
| `benchmarks.yml`, `coverage.yml`, `smoke-test.yml`, `client-bindings.yml` | Specialised jobs. `client-bindings.yml` builds every contract in `bindings/manifest.txt`, regenerates clients, and fails if the committed bindings are stale. |
| `malware-scan.yml`, `secret-scan-allowlist.yml`, `institutional-controls.yml` | Security and compliance controls. |
| `pr-check.yml`, `pr-target-check.yml` | Pull request hygiene (target branch `dev`). |
| `release.yml` | Release builds. |

## History

`contract-ci.yml` ("Smart Contracts CI") was removed. It ran `cargo build`,
`cargo test`, `cargo fmt --check` and `cargo clippy -D warnings`, all of which
`ci.yml` already runs. Its one extra step, a native `cargo build`, was kept in
`ci.yml` as "Build workspace natively".

If branch protection lists the old `Smart Contracts CI / test` check as
required, replace it with `CI / Lint, Test & Build WASM (stable)`.
