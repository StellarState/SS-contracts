#!/usr/bin/env python3
"""Generates docs/events_spec.md and docs/events_spec.json from the Rust sources.

Every `env.events().publish(topics, data)` call and every `#[contractevent]`
struct under contracts/*/src is extracted (text only, no code is built or run).
For each event the spec records the contract, emitting function, topics, data
fields and, where it can be resolved from the function signature, their types.

Usage:
  python3 scripts/gen_events_spec.py          # regenerate both files
  python3 scripts/gen_events_spec.py --check  # fail when they are stale

Topic names reused with a different payload are listed under "Topic collisions".
"""
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
MD_PATH = ROOT / "docs" / "events_spec.md"
JSON_PATH = ROOT / "docs" / "events_spec.json"

TOPIC_NAME_RES = [
    re.compile(r'symbol_short!\(\s*"([^"]+)"\s*\)'),
    re.compile(r'Symbol::new\(\s*[^,]+,\s*"([^"]+)"\s*\)'),
    re.compile(r'Symbol::short\(\s*"([^"]+)"\s*\)'),
]
FN_RE = re.compile(r"\bfn\s+(\w+)\s*(?:<[^>]*>)?\s*\(")
PUBLISH_RE = re.compile(r"\.publish\(")
EVENT_STRUCT_RE = re.compile(
    r"#\[contractevent([^\]]*)\]\s*((?:#\[[^\]]*\]\s*)*)pub\s+struct\s+(\w+)\s*\{(.*?)\n\s*\}", re.S
)


def is_test_file(path):
    name = path.name
    return name in ("test.rs", "tests.rs") or name.endswith("_tests.rs") or name.endswith("_test.rs")


def strip_tests(text):
    match = re.search(r"#\[cfg\(test\)\]\s*(?:pub\s+)?mod\s+\w+\s*\{", text)
    return text[: match.start()] if match else text


def balanced(text, start, open_ch="(", close_ch=")"):
    """Returns the index just past the bracket that closes the one at `start`."""
    depth = 0
    i = start
    while i < len(text):
        ch = text[i]
        if ch == '"':
            i += 1
            while i < len(text) and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
        elif ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return len(text)


def split_top(text):
    parts, depth, current, i = [], 0, "", 0
    while i < len(text):
        ch = text[i]
        if ch == '"':
            j = i + 1
            while j < len(text) and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            current += text[i : j + 1]
            i = j + 1
            continue
        if ch in "([{<" and not (ch == "<" and not re.match(r"\w", text[i - 1 : i] or " ")):
            depth += 1
        elif ch in ")]}>":
            depth -= 1
        if ch == "," and depth == 0:
            parts.append(current.strip())
            current = ""
        else:
            current += ch
        i += 1
    if current.strip():
        parts.append(current.strip())
    return parts


def norm(text):
    return re.sub(r"\s+", " ", text).strip()


def param_types(fn_text):
    """Maps parameter names to types from a function parameter list."""
    types = {}
    for part in split_top(fn_text):
        if ":" in part:
            name, ty = part.split(":", 1)
            types[name.strip().lstrip("mut ").strip()] = norm(ty)
    return types


def resolve(expr, types):
    base = re.sub(r"\.clone\(\)$", "", expr.strip()).lstrip("&*").strip()
    return {"expr": norm(expr), "type": types.get(base, "").lstrip("&").strip() or None}


def tuple_items(expr):
    expr = expr.strip()
    if expr.startswith("(") and balanced(expr, 0) == len(expr):
        return split_top(expr[1:-1])
    return [expr] if expr else []


def topic_name(first):
    for rx in TOPIC_NAME_RES:
        match = rx.search(first)
        if match:
            return match.group(1)
    return f"<{norm(first)}>"


def extract_publishes(contract, path, text):
    events = []
    fns = [(m.start(), m.group(1), m.end() - 1) for m in FN_RE.finditer(text)]
    for match in PUBLISH_RE.finditer(text):
        start = match.end() - 1
        end = balanced(text, start)
        args = split_top(text[start + 1 : end - 1])
        if len(args) != 2:
            continue
        enclosing = [f for f in fns if f[0] < match.start()]
        fn_name, params = "?", {}
        body_start = 0
        if enclosing:
            fn_start, fn_name, paren = enclosing[-1]
            params = param_types(text[paren + 1 : balanced(text, paren) - 1])
            body_start = balanced(text, paren)
        topics_expr = args[0]
        if re.fullmatch(r"\w+", topics_expr):
            let = re.search(rf"let\s+{topics_expr}\s*(?::[^=]+)?=\s*", text[body_start : match.start()])
            if let:
                rhs_start = body_start + let.end()
                if text[rhs_start] == "(":
                    topics_expr = text[rhs_start : balanced(text, rhs_start)]
        topics = tuple_items(topics_expr)
        if not topics:
            continue
        events.append(
            {
                "contract": contract,
                "topic": topic_name(topics[0]),
                "kind": "publish",
                "function": fn_name,
                "file": str(path.relative_to(ROOT)),
                "topics": [resolve(t, params) for t in topics[1:]],
                "data": [resolve(d, params) for d in tuple_items(args[1])],
            }
        )
    return events


def snake(name):
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def extract_structs(contract, path, text):
    events = []
    for match in EVENT_STRUCT_RE.finditer(text):
        attrs, name, body = match.group(1), match.group(3), match.group(4)
        topic_override = re.search(r'topics\s*=\s*\[\s*"([^"]+)"', attrs)
        topics, data, pending_topic = [], [], False
        for line in body.splitlines():
            stripped = line.strip()
            if stripped.startswith("#[topic]"):
                pending_topic = True
                continue
            field = re.match(r"(?:pub\s+)?(\w+)\s*:\s*(.+?),?$", stripped)
            if field and not stripped.startswith("//"):
                item = {"expr": field.group(1), "type": norm(field.group(2))}
                (topics if pending_topic else data).append(item)
                pending_topic = False
        events.append(
            {
                "contract": contract,
                "topic": topic_override.group(1) if topic_override else snake(name),
                "kind": "contractevent",
                "function": name,
                "file": str(path.relative_to(ROOT)),
                "topics": topics,
                "data": data,
            }
        )
    return events


def collect():
    events = []
    for path in sorted(ROOT.glob("contracts/*/src/**/*.rs")):
        if is_test_file(path):
            continue
        contract = path.relative_to(ROOT / "contracts").parts[0]
        text = strip_tests(path.read_text())
        events += extract_publishes(contract, path, text)
        events += extract_structs(contract, path, text)
    events.sort(key=lambda e: (e["contract"], e["topic"], e["function"], e["file"]))
    return events


def shape(event):
    return (len(event["topics"]), tuple(d["expr"] for d in event["data"]))


def collisions(events):
    by_topic = {}
    for event in events:
        by_topic.setdefault(event["topic"], []).append(event)
    found = []
    for topic, group in sorted(by_topic.items()):
        if topic.startswith("<"):
            continue
        shapes = {shape(e) for e in group}
        if len(shapes) > 1:
            found.append(
                {
                    "topic": topic,
                    "emitters": sorted({f"{e['contract']}::{e['function']}" for e in group}),
                    "payloads": sorted({", ".join(s[1]) for s in shapes}),
                }
            )
    return found


def fmt_items(items):
    return ", ".join(f"{i['expr']}: {i['type']}" if i["type"] else i["expr"] for i in items)


def render_markdown(events, found):
    lines = [
        "# Contract event specification",
        "",
        "Generated by `python3 scripts/gen_events_spec.py` from every `publish` call and",
        "`#[contractevent]` struct in `contracts/*/src`. Do not edit by hand; CI fails when",
        "it is stale. The same data is available as [events_spec.json](events_spec.json).",
        "Hand-written payload descriptions for the core contracts are in [events_guide.md](events_guide.md).",
        "",
        "Field types are shown when they can be read from the emitting function's",
        "signature; otherwise only the expression is listed.",
        "",
        f"{len(events)} events across {len({e['contract'] for e in events})} contracts.",
        "",
        "## Topic collisions",
        "",
    ]
    if found:
        lines.append("Topic names used with different payloads:")
        lines.append("")
        for item in found:
            lines.append(f"- `{item['topic']}`: {', '.join(item['emitters'])}")
    else:
        lines.append("None.")
    lines.append("")
    current = None
    for event in events:
        if event["contract"] != current:
            current = event["contract"]
            lines += [f"## {current}", "", "| Topic | Emitted by | Extra topics | Data |", "| --- | --- | --- | --- |"]
        topics = fmt_items(event["topics"]).replace("|", "\\|") or "-"
        data = fmt_items(event["data"]).replace("|", "\\|") or "-"
        lines.append(f"| `{event['topic']}` | `{event['function']}` | {topics} | {data} |")
        nxt = events[events.index(event) + 1] if events.index(event) + 1 < len(events) else None
        if nxt is None or nxt["contract"] != current:
            lines.append("")
    return "\n".join(lines).rstrip("\n") + "\n"


def main():
    check = "--check" in sys.argv[1:]
    events = collect()
    found = collisions(events)
    new_json = json.dumps({"events": events, "collisions": found}, indent=2, sort_keys=True) + "\n"
    new_md = render_markdown(events, found)
    for item in found:
        print(f"collision: topic {item['topic']} emitted with different payloads by {', '.join(item['emitters'])}")
    if not check:
        JSON_PATH.write_text(new_json)
        MD_PATH.write_text(new_md)
        print(f"Wrote {MD_PATH.relative_to(ROOT)} and {JSON_PATH.relative_to(ROOT)} ({len(events)} events)")
        return 0
    old_json = JSON_PATH.read_text() if JSON_PATH.exists() else ""
    old_md = MD_PATH.read_text() if MD_PATH.exists() else ""
    if old_json != new_json or old_md != new_md:
        print("Event spec is stale. Run: python3 scripts/gen_events_spec.py")
        return 1
    print("Event spec is up to date")
    return 0


if __name__ == "__main__":
    sys.exit(main())
