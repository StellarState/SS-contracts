#!/usr/bin/env python3
"""Fails when a deployable contract does not declare the standard metadata keys.

A crate is deployable when its Cargo.toml lists the `cdylib` crate type.
See docs/contract_metadata.md.
"""
import pathlib
import sys

KEYS = ("name", "version", "source")
root = pathlib.Path(__file__).resolve().parent.parent
missing = []
for manifest in sorted(root.glob("contracts/*/Cargo.toml")):
    if "cdylib" not in manifest.read_text():
        continue
    lib = manifest.parent / "src" / "lib.rs"
    text = lib.read_text() if lib.exists() else ""
    for key in KEYS:
        if f'key = "{key}"' not in text:
            missing.append(f"{manifest.parent.name}: missing contractmeta key '{key}'")
if missing:
    print("\n".join(missing))
    sys.exit(1)
print("All deployable contracts declare", ", ".join(KEYS))
