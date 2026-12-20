"""Compares two Codex app-server schema folders and reports only breaking drift.

Usage: schema-breaking-diff.py <baseline-dir> <latest-dir>

Breaking means something the baseline had is gone or stricter in the latest: a removed file,
definition, property or enum value, or a property that became required. New definitions, new
optional properties and new enum values are additive and only counted. Exit code 1 when
anything breaking is found, 0 otherwise. Line endings are ignored.
"""
import json
import sys
from pathlib import Path


def load(path):
    return json.loads(path.read_text(encoding="utf-8"))


def shape(node, prefix, props, required, enums):
    """Collects property paths, required (path, name) pairs and enum values."""
    if isinstance(node, dict):
        for name, sub in node.get("properties", {}).items():
            props.add(f"{prefix}.{name}")
            shape(sub, f"{prefix}.{name}", props, required, enums)
        for name in node.get("required", []):
            required.add(f"{prefix}.{name}")
        for value in node.get("enum", []):
            enums.add(f"{prefix} = {value}")
        for key, sub in node.items():
            if key in ("properties", "required", "enum"):
                continue
            if key in ("definitions", "$defs"):
                for name, definition in sub.items():
                    props.add(f"{prefix}/{name}")
                    shape(definition, f"{prefix}/{name}", props, required, enums)
            else:
                shape(sub, prefix, props, required, enums)
    elif isinstance(node, list):
        for sub in node:
            shape(sub, prefix, props, required, enums)


def collect(path):
    props, required, enums = set(), set(), set()
    shape(load(path), path.name, props, required, enums)
    return props, required, enums


def main(base, latest):
    base, latest = Path(base), Path(latest)
    breaking, additive = [], 0
    for old in sorted(base.rglob("*.json")):
        rel = old.relative_to(base)
        new = latest / rel
        if not new.exists():
            breaking.append(f"removed file {rel}")
            continue
        (op, orq, oe), (np, nrq, ne) = collect(old), collect(new)
        breaking += [f"removed {x}" for x in sorted(op - np)]
        breaking += [f"removed enum value {x}" for x in sorted(oe - ne)]
        # Only properties the baseline already had: required fields of new definitions are additive.
        breaking += [f"newly required {x}" for x in sorted((nrq - orq) & op)]
        additive += len(np - op) + len(ne - oe)
    additive += len(list(latest.rglob("*.json"))) - len(list(base.rglob("*.json")))
    print(f"additive changes: {additive}; breaking changes: {len(breaking)}")
    for line in breaking[:50]:
        print(f"  BREAKING {line}")
    return 1 if breaking else 0


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:3]))
