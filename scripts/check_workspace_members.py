#!/usr/bin/env python3
"""Fails when a crate under contracts/ is neither a workspace member nor excluded.

Reads the root Cargo.toml as text; nothing is built or run.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
text = (ROOT / "Cargo.toml").read_text()


def listed(key):
    match = re.search(rf"^{key}\s*=\s*\[(.*?)\]", text, re.S | re.M)
    return set(re.findall(r'"contracts/([^"]+)"', match.group(1))) if match else set()


members, excluded = listed("members"), listed("exclude")
crates = {p.parent.name for p in ROOT.glob("contracts/*/Cargo.toml")}
problems = []
for crate in sorted(crates - members - excluded):
    problems.append(f"contracts/{crate} is neither a workspace member nor excluded")
for crate in sorted(members & excluded):
    problems.append(f"contracts/{crate} is both a member and excluded")
for crate in sorted((members | excluded) - crates):
    problems.append(f"contracts/{crate} is listed but has no Cargo.toml")
if problems:
    print("\n".join(problems))
    print("Add the crate to `members`, or to `exclude` with a row in docs/workspace_crates.md.")
    sys.exit(1)
print(f"{len(members)} members, {len(excluded)} excluded, all crates accounted for")
