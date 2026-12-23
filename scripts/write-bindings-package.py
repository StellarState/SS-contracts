#!/usr/bin/env python3
"""Write the versioned TypeScript package that typechecks generated clients."""
import json
import pathlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
BINDINGS = ROOT / "bindings"
TS = BINDINGS / "typescript"

rows = []
for line in (BINDINGS / "manifest.txt").read_text().splitlines():
    if not line or line.startswith("#"):
        continue
    wasm, _package = line.split("\t")
    rows.append(wasm)

pkg = {
    "name": "@stellarsettle/contract-clients",
    "version": "0.1.0",
    "private": True,
    "description": "Generated Soroban clients for every deployable StellarSettle contract. Publish this version with the GitHub release tag.",
    "scripts": {"typecheck": "tsc --noEmit -p tsconfig.json"},
    "devDependencies": {"typescript": "5.7.3"},
}
(BINDINGS / "package.json").write_text(json.dumps(pkg, indent=2) + "\n")

includes = []
for wasm in rows:
    index = TS / wasm / "src" / "index.ts"
    if index.exists():
        includes.append(f"typescript/{wasm}/src/**/*.ts")
    else:
        includes.append(f"typescript/{wasm}/**/*.ts")

tsconfig = {
    "compilerOptions": {
        "target": "ES2022",
        "module": "ESNext",
        "moduleResolution": "Bundler",
        "strict": True,
        "skipLibCheck": True,
        "noEmit": True,
        "types": [],
    },
    "include": includes,
}
(BINDINGS / "tsconfig.json").write_text(json.dumps(tsconfig, indent=2) + "\n")
print(f"Wrote bindings package for {len(rows)} clients")
