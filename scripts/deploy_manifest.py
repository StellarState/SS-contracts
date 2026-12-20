#!/usr/bin/env python3
"""Deploys and initializes every contract declared in deploy/manifest.json.

Contracts are processed in dependency order (`depends_on`). Each contract is
deployed and initialized, then the `wiring` calls run. Addresses and WASM hashes
are recorded per network in deployments/<network>.json after every step, so a
rerun skips completed steps and resumes after a failure.

Usage:
  python3 scripts/deploy_manifest.py --dry-run     # print the plan, send nothing
  python3 scripts/deploy_manifest.py --confirm     # deploy

Environment: STELLAR_NETWORK, STELLAR_SECRET_KEY, plus every $VARIABLE used in
the manifest (see .env.example). STELLAR_CLI selects the CLI binary (default
"stellar"). WASM files are read from WASM_DIR
(default target/wasm32v1-none/release).
"""
import hashlib
import json
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "deploy" / "manifest.json"


def load_env_file():
    env_file = ROOT / ".env"
    if not env_file.exists():
        return
    for line in env_file.read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        os.environ.setdefault(key.strip(), value.strip().strip('"').strip("'"))


def order(contracts):
    by_name = {c["name"]: c for c in contracts}
    ordered, state = [], {}

    def visit(name):
        if state.get(name) == "done":
            return
        if state.get(name) == "visiting":
            sys.exit(f"error: dependency cycle at {name}")
        if name not in by_name:
            sys.exit(f"error: unknown dependency {name}")
        state[name] = "visiting"
        for dep in by_name[name].get("depends_on", []):
            visit(dep)
        state[name] = "done"
        ordered.append(by_name[name])

    for contract in contracts:
        visit(contract["name"])
    return ordered


def resolve(value, deployed, dry_run):
    if value.startswith("@"):
        name = value[1:]
        if name in deployed:
            return deployed[name]["address"]
        if dry_run:
            return f"<{name} address>"
        sys.exit(f"error: {name} has no recorded address")
    if value.startswith("$"):
        var = value[1:]
        if var in os.environ:
            return os.environ[var]
        if dry_run:
            return f"<{var}>"
        sys.exit(f"error: environment variable {var} is not set")
    return value


def run(cmd, dry_run):
    shown = [c if c != os.environ.get("STELLAR_SECRET_KEY") else "<secret>" for c in cmd]
    print("  $ " + " ".join(shown))
    if dry_run:
        return ""
    result = subprocess.run(cmd, check=True, capture_output=True, text=True)
    return result.stdout.strip()


def invoke(cli, source, network, address, function, args, dry_run):
    cmd = [cli, "contract", "invoke", "--id", address, "--source", source, "--network", network, "--", function]
    for key, value in args.items():
        cmd += [f"--{key}", value]
    run(cmd, dry_run)


def main():
    dry_run = "--dry-run" in sys.argv[1:]
    confirm = "--confirm" in sys.argv[1:]
    if not dry_run and not confirm:
        sys.exit("error: pass --dry-run to print the plan or --confirm to deploy")
    load_env_file()

    network = os.environ.get("STELLAR_NETWORK", "testnet" if dry_run else "")
    source = os.environ.get("STELLAR_SECRET_KEY", "<secret>" if dry_run else "")
    if not network or not source:
        sys.exit("error: set STELLAR_NETWORK and STELLAR_SECRET_KEY")
    cli = os.environ.get("STELLAR_CLI", "stellar")
    wasm_dir = pathlib.Path(os.environ.get("WASM_DIR", ROOT / "target" / "wasm32v1-none" / "release"))

    manifest = json.loads(MANIFEST.read_text())
    state_path = ROOT / "deployments" / f"{network}.json"
    state = {"contracts": {}, "wiring": []}
    if state_path.exists():
        state = json.loads(state_path.read_text())
    deployed = state["contracts"]

    def save():
        if dry_run:
            return
        state_path.parent.mkdir(exist_ok=True)
        state_path.write_text(json.dumps(state, indent=2, sort_keys=True) + "\n")

    print(f"Network: {network}{' (dry run, nothing is sent)' if dry_run else ''}")
    for contract in order(manifest["contracts"]):
        name = contract["name"]
        record = deployed.get(name, {})
        print(f"[{name}]")
        wasm = wasm_dir / f"{contract['wasm']}.wasm"
        if record.get("address"):
            print(f"  deploy: skipped, already at {record['address']}")
        else:
            if not dry_run and not wasm.exists():
                sys.exit(f"error: {wasm} not found; build the contracts first")
            wasm_hash = hashlib.sha256(wasm.read_bytes()).hexdigest() if wasm.exists() else "<wasm hash>"
            address = run(
                [cli, "contract", "deploy", "--wasm", str(wasm), "--source", source, "--network", network],
                dry_run,
            ) or f"<{name} address>"
            record = {"address": address, "wasm_hash": wasm_hash, "initialized": False}
            deployed[name] = record
            save()
        init = contract.get("init")
        if not init:
            continue
        if record.get("initialized"):
            print("  init: skipped, already initialized")
            continue
        args = {k: resolve(v, deployed, dry_run) for k, v in init["args"].items()}
        invoke(cli, source, network, record["address"], "initialize", args, dry_run)
        record["initialized"] = True
        save()

    for step in manifest.get("wiring", []):
        key = f"{step['contract']}.{step['function']}"
        print(f"[wire {key}]")
        if key in state["wiring"]:
            print("  skipped, already done")
            continue
        for dep in [step["contract"], *step.get("depends_on", [])]:
            if dep not in deployed:
                sys.exit(f"error: {dep} is not deployed")
        args = {k: resolve(v, deployed, dry_run) for k, v in step["args"].items()}
        invoke(cli, source, network, deployed[step["contract"]]["address"], step["function"], args, dry_run)
        state["wiring"].append(key)
        save()

    print("Done." if not dry_run else "Dry run complete; no transactions were sent.")


if __name__ == "__main__":
    main()
