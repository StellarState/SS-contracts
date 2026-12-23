#!/usr/bin/env bash
# Build every deployable contract and write Rust and TypeScript clients
# into bindings/. CI fails when this output drifts from the committed tree.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

python3 scripts/sync-bindings-manifest.py --check

if ! command -v stellar >/dev/null 2>&1; then
  echo "stellar CLI is required (27.0.0). Install: cargo install stellar-cli --locked --version 27.0.0 --no-default-features" >&2
  exit 1
fi

mapfile -t packages < <(python3 scripts/sync-bindings-manifest.py --packages)
args=()
for package in "${packages[@]}"; do
  args+=(-p "$package")
done

echo "Building ${#packages[@]} contract WASM artifacts..."
CARGO_INCREMENTAL=0 cargo build --release --target wasm32v1-none "${args[@]}"

rm -rf bindings/rust bindings/typescript
mkdir -p bindings/rust bindings/typescript

while IFS=$'\t' read -r wasm package; do
  case "$wasm" in
    ""|\#*) continue ;;
  esac
  artifact="target/wasm32v1-none/release/${wasm}.wasm"
  if [[ ! -s "$artifact" ]]; then
    echo "missing WASM for ${package}: ${artifact}" >&2
    exit 1
  fi
  echo "bindings: ${package}"
  stellar contract bindings rust --wasm "$artifact" > "bindings/rust/${wasm}.rs"
  stellar contract bindings typescript \
    --wasm "$artifact" \
    --output-dir "bindings/typescript/${wasm}" \
    --overwrite
done < bindings/manifest.txt

python3 scripts/write-bindings-package.py
echo "Generated clients for ${#packages[@]} contracts in bindings/"
