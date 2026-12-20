#!/usr/bin/env bash
# =============================================================================
# StellarSettle – local developer environment validator (#837)
# =============================================================================
#
# Checks that the machine can build and test the contracts: operating system,
# Rust toolchain, required rustup targets and the Stellar CLI. It only reads
# versions; it performs no network access and changes no state (rustup
# auto-install is disabled, so a missing toolchain is reported, not downloaded).
#
# Usage:
#   bash scripts/check-dev-env.sh              # full check
#   bash scripts/check-dev-env.sh --skip-cli   # skip the Stellar CLI (used by CI)
#
# Exit codes:
#   0  environment is ready
#   2  unsupported operating system
#   10 a required tool is missing
#   11 a tool has the wrong version (or the pinned toolchain is not installed)
#   12 a required WASM target is missing
#
# The pinned Rust channel and targets come from rust-toolchain.toml, the same
# file scripts/check-toolchain-sync.sh keeps in sync with CI.
# =============================================================================

set -uo pipefail

# Pinned versions. Keep in step with DEVELOPMENT.md.
MIN_RUST_VERSION="1.80.0"
STELLAR_CLI_VERSION="22.0.0"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

# Never let rustup download anything while we only want to inspect.
export RUSTUP_AUTO_INSTALL=0

SKIP_CLI=false
for arg in "$@"; do
  [[ "${arg}" == "--skip-cli" ]] && SKIP_CLI=true
done

exit_code=0
fail() { # fail <code> <message> <remediation>
  echo "[FAIL] $2" >&2
  echo "       fix: $3" >&2
  # Report the first failure's category; keep checking to list everything.
  [[ ${exit_code} -eq 0 ]] && exit_code=$1
}
ok() { echo "[ OK ] $*"; }

# version_ge <actual> <minimum>: true when actual >= minimum (dotted numbers).
version_ge() {
  [[ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" == "$2" ]]
}

# ---------------------------------------------------------------------------
# Operating system
# ---------------------------------------------------------------------------
case "$(uname -s)" in
  Linux | Darwin) ok "operating system: $(uname -s)" ;;
  *)
    fail 2 "unsupported operating system: $(uname -s)" \
      "use Linux or macOS, or WSL2 on Windows"
    echo "Environment check failed (exit ${exit_code})" >&2
    exit "${exit_code}"
    ;;
esac

# ---------------------------------------------------------------------------
# Rust toolchain
# ---------------------------------------------------------------------------
for tool in rustup rustc cargo; do
  if command -v "${tool}" >/dev/null 2>&1; then
    ok "found ${tool}"
  else
    fail 10 "${tool} is not installed" \
      "install Rust from https://rustup.rs and re-open the shell"
  fi
done

channel=$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' rust-toolchain.toml | head -n1)

if command -v rustc >/dev/null 2>&1; then
  if rustc_version=$(rustc --version 2>/dev/null | awk '{print $2}') && [[ -n "${rustc_version}" ]]; then
    if [[ "${channel}" =~ ^[0-9]+\.[0-9]+(\.[0-9]+)?$ && "${rustc_version}" != "${channel}"* ]]; then
      fail 11 "rustc ${rustc_version} does not match the pinned channel ${channel}" \
        "rustup toolchain install ${channel}"
    elif version_ge "${rustc_version%%-*}" "${MIN_RUST_VERSION}"; then
      ok "rustc ${rustc_version} (pinned channel: ${channel})"
    else
      fail 11 "rustc ${rustc_version} is older than ${MIN_RUST_VERSION}" \
        "rustup update (or: rustup toolchain install ${channel})"
    fi
  else
    fail 11 "the pinned toolchain '${channel}' is not installed" \
      "rustup toolchain install ${channel}"
  fi
fi

# ---------------------------------------------------------------------------
# WASM targets listed in rust-toolchain.toml
# ---------------------------------------------------------------------------
if command -v rustup >/dev/null 2>&1; then
  required_targets=$(sed -n 's/^[[:space:]]*targets[[:space:]]*=[[:space:]]*\[\(.*\)\].*/\1/p' rust-toolchain.toml | tr -d '" ' | tr ',' '\n')
  if installed_targets=$(rustup target list --installed 2>/dev/null); then
    for target in ${required_targets}; do
      if grep -qx "${target}" <<<"${installed_targets}"; then
        ok "target ${target}"
      else
        fail 12 "missing target ${target}" "rustup target add ${target}"
      fi
    done
  else
    fail 11 "could not list targets: the pinned toolchain is not installed" \
      "rustup toolchain install ${channel}"
  fi
fi

# ---------------------------------------------------------------------------
# Stellar CLI
# ---------------------------------------------------------------------------
if [[ "${SKIP_CLI}" == "true" ]]; then
  echo "[skip] Stellar CLI check"
else
  cli=""
  for candidate in stellar soroban; do
    command -v "${candidate}" >/dev/null 2>&1 && { cli="${candidate}"; break; }
  done
  if [[ -z "${cli}" ]]; then
    fail 10 "Stellar CLI (stellar or soroban) is not installed" \
      "cargo install --locked stellar-cli --version ${STELLAR_CLI_VERSION}"
  else
    cli_version=$("${cli}" --version 2>/dev/null | head -n1 | awk '{print $2}')
    if [[ "${cli_version}" == "${STELLAR_CLI_VERSION}" ]]; then
      ok "${cli} ${cli_version}"
    else
      fail 11 "${cli} ${cli_version:-unknown} found, ${STELLAR_CLI_VERSION} required" \
        "cargo install --locked stellar-cli --version ${STELLAR_CLI_VERSION}"
    fi
  fi
fi

if [[ ${exit_code} -ne 0 ]]; then
  echo "Environment check failed (exit ${exit_code})" >&2
else
  echo "Environment is ready."
fi
exit "${exit_code}"
