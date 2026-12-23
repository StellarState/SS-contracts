# Test snapshot policy

Soroban's test utilities write a `test_snapshots/<test_name>.<n>.json` file for
every test run. These record the ledger state of one run. They are **disposable
output**, not reviewed artifacts: they change whenever a test or the SDK
changes, inflate diffs and cause merge conflicts.

## Rules

1. Files under `test_snapshots/`, `testsnapshot/`, `testsnapshots/` and any
   `*.snap` file are generated and **must not be committed**. They are
   ignored in `.gitignore`, so running the tests leaves the tree clean.
2. Evidence that a change must be reviewed (for example an exact event or
   storage layout) belongs in a test assertion, or, if it must be a file, in
   `tests/golden/`. Files there are the only snapshots that may be tracked.
3. Every file in `tests/golden/` must be listed in the table below with its
   purpose. Changing one is a deliberate act: regenerate it, review the diff and
   explain it in the pull request.
4. `.gitattributes` marks `tests/golden/**` as generated so diffs are collapsed
   by default.

## Kept snapshots

| File | Purpose |
|---|---|
| _none_ | No snapshot is currently regression evidence. |

## CI

`scripts/check_snapshots.sh` runs on every pull request. It fails when a
disposable snapshot is tracked, or when a file in `tests/golden/` is not listed
above.

## Workflow

- Run `cargo test` as usual; the generated files stay untracked.
- If you add a golden file, put it in `tests/golden/`, list it in the table and
  run `scripts/check_snapshots.sh`.
