#!/usr/bin/env python3 -I
"""status-slice: `limits.refreshing` of the status_card seeds becomes the event's own `refreshing`.

The StatusSnapshot of core no longer carries a `refreshing` flag inside its limits (it is the request of the
card: `Item::Status { request }`); the seed event keeps one top-level `refreshing` key for the seeded
card that is still waiting. This script moves `"refreshing":true` out of `ev.limits` to `ev`, and drops
the `false` (the default). Idempotent. Usage: refreshing.py [ROOT]  (default: src/pages/session/cells/status/fixtures)
"""
import json
import pathlib
import sys

root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "src/pages/session/cells/status/fixtures")
changed = 0
for path in sorted(root.rglob("*.jsonl")):
    out = []
    dirty = False
    for line in path.read_text().splitlines():
        if line.startswith("{") and '"refreshing"' in line:
            obj = json.loads(line)
            ev = obj.get("ev", {})
            limits = ev.get("limits")
            if ev.get("kind") == "status_card" and isinstance(limits, dict) and "refreshing" in limits:
                flag = limits.pop("refreshing")
                if flag:
                    ev["refreshing"] = True
                line = json.dumps(obj, separators=(",", ":"), ensure_ascii=False)
                dirty = True
        out.append(line)
    if dirty:
        path.write_text("\n".join(out) + "\n")
        changed += 1
print(f"{changed} fixtures rewritten")
