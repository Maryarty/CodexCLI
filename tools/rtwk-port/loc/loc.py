#!/usr/bin/env python3
"""Production and test lines of Rust, the same rules for the oracle and the port.

    python3 -I tools/rtwk-port/loc/loc.py                 # table of features.spec
    python3 -I tools/rtwk-port/loc/loc.py --json          # the same as JSON
    python3 -I tools/rtwk-port/loc/loc.py --files session # the files of one feature
    python3 -I tools/rtwk-port/loc/loc.py --rtwk ~/.cache/codexcli/rtwk-pin-5001

Rules (identical for both sides; README.md):
- a line counts when it holds code after comments are removed; blank lines,
  `//` / `/* */` comments (nested) and doc comments do not count; a string
  literal spanning lines counts each line it is on;
- test code is counted apart, never dropped: a file is test code when a path
  component is `tests`, `test_support`, `fixtures` or `snapshots`, or its stem
  is `tests`, ends in `_tests`/`_test`, or starts with `test_`; inside a
  production file, an item under `#[cfg(test)]` (a `mod {}`, a fn, a `use`)
  is test code;
- a feature is a set of globs relative to codex-rs/ (`**` any depth); a glob
  `path.rs::name` is the item `fn name` (its attributes, signature and body),
  so a feature that is a few functions of a large oracle file is comparable
  with a port feature that is whole files; `!glob` removes files;
- `--rtwk PATH` adds the code rtwk took in for the port: commits on the pin
  whose subject matches a pattern of rtwk-commits.txt (no merges), their
  added code lines in `crates/*/src/**.rs` outside tests, by the same line
  rule. A lower bound: work done for the port under another name is not seen.
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))  # the checkout
CODEX = os.path.join(ROOT, "codex-rs")

TEST_DIRS = {"tests", "test_support", "fixtures", "snapshots"}


def is_test_path(rel: str) -> bool:
    parts = rel.split("/")
    if any(p in TEST_DIRS for p in parts[:-1]):
        return True
    stem = parts[-1][:-3] if parts[-1].endswith(".rs") else parts[-1]
    return (
        stem == "tests"
        or stem.endswith("_tests")
        or stem.endswith("_test")
        or stem.startswith("test_")
        or stem.endswith("_test_support")
    )


# ------------------------------------------------------------------ lexer --

def strip(text: str) -> list[str]:
    """Each line with its comments removed and its literals emptied
    (`"…"` → `""`, `'x'` → `''`), so braces and words are code only."""
    out, cur = [], []
    i, n = 0, len(text)
    depth = 0  # block comment nesting
    while i < n:
        c = text[i]
        if c == "\n":
            out.append("".join(cur))
            cur = []
            i += 1
            continue
        if depth:
            if text.startswith("/*", i):
                depth += 1
                i += 2
            elif text.startswith("*/", i):
                depth -= 1
                i += 2
            else:
                i += 1
            continue
        if text.startswith("//", i):
            while i < n and text[i] != "\n":
                i += 1
            continue
        if text.startswith("/*", i):
            depth = 1
            i += 2
            continue
        m = re.match(r'b?r(#*)"', text[i : i + 260]) if c in "rb" else None
        if m and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            end = '"' + m.group(1)
            j = text.find(end, i + m.end())
            j = n if j < 0 else j + len(end)
            lit = text[i:j]
            cur.append('""')
            for _ in range(lit.count("\n")):
                out.append("".join(cur))
                cur = ['""']
            i = j
            continue
        if c == '"' or (c == "b" and text.startswith('b"', i)):
            j = i + (2 if c == "b" else 1)
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            lit = text[i : j + 1]
            cur.append('""')
            for _ in range(lit.count("\n")):
                out.append("".join(cur))
                cur = ['""']
            i = j + 1
            continue
        if c == "'":
            # a char literal ('x', '\n', '\u{..}', '{'), else a lifetime
            m = re.match(r"'(\\(u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'", text[i : i + 14])
            if m:
                cur.append("''")
                i += m.end()
                continue
        cur.append(c)
        i += 1
    out.append("".join(cur))
    return out


CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*(test\b|all\s*\(\s*test\b)")


def test_lines(lines: list[str]) -> set[int]:
    """Lines of the items under `#[cfg(test)]`."""
    marked: set[int] = set()
    i = 0
    while i < len(lines):
        m = CFG_TEST.search(lines[i])
        if not m:
            i += 1
            continue
        start = i
        # the rest of this line after the attribute, then the item
        j, col = i, m.end()
        depth, seen_brace = 0, False
        bracket = 0
        done = False
        while j < len(lines) and not done:
            seg = lines[j][col:] if j == i else lines[j]
            for ch in seg:
                if ch == "[":
                    bracket += 1
                elif ch == "]":
                    bracket -= 1
                elif bracket > 0:
                    continue
                elif ch == "{":
                    depth += 1
                    seen_brace = True
                elif ch == "}":
                    depth -= 1
                    if seen_brace and depth == 0:
                        done = True
                        break
                elif ch == ";" and depth == 0:
                    done = True
                    break
            if not done:
                j += 1
        marked.update(range(start, min(j, len(lines) - 1) + 1))
        i = j + 1
    return marked


def item_lines(lines: list[str], name: str) -> set[int]:
    """Lines of `fn name` (attributes above it, signature, body)."""
    pat = re.compile(r"\bfn\s+" + re.escape(name) + r"\b")
    for i, ln in enumerate(lines):
        if not pat.search(ln):
            continue
        start = i
        while start > 0 and lines[start - 1].strip().startswith("#["):
            start -= 1
        depth, seen = 0, False
        for j in range(i, len(lines)):
            for ch in lines[j]:
                if ch == "{":
                    depth += 1
                    seen = True
                elif ch == "}":
                    depth -= 1
                    if seen and depth == 0:
                        return set(range(start, j + 1))
                elif ch == ";" and not seen and depth == 0:
                    return set(range(start, j + 1))
        return set(range(start, len(lines)))
    raise SystemExit(f"loc: fn {name} not found")


def count_text(text: str, rel: str, only: frozenset[str] = frozenset()) -> tuple[int, int]:
    """(production, test) code lines of a file, or of its items `only`."""
    lines = strip(text)
    code = [k for k, ln in enumerate(lines) if ln.strip()]
    if only:
        keep = set().union(*(item_lines(lines, name) for name in only))
        code = [k for k in code if k in keep]
    if is_test_path(rel):
        return 0, len(code)
    tests = test_lines(lines)
    t = sum(1 for k in code if k in tests)
    return len(code) - t, t


# ---------------------------------------------------------------- features --

def parse_spec(path: str) -> list[tuple[str, str, list[str]]]:
    """`[feature]` then `oracle|port glob…` lines (continued by indentation)."""
    out: list[tuple[str, str, list[str]]] = []
    feature = None
    for raw in open(path, encoding="utf-8"):
        line = raw.split("#", 1)[0].rstrip()
        if not line.strip():
            continue
        if line.startswith("["):
            feature = line.strip()[1:-1]
            continue
        if line[0].isspace() and out:
            out[-1][2].extend(line.split())
            continue
        side, *globs = line.split()
        if side not in ("oracle", "port") or feature is None:
            raise SystemExit(f"loc: bad spec line: {raw!r}")
        out.append((feature, side, globs))
    return out


_rs_files: list[str] | None = None


def rs_files() -> list[str]:
    global _rs_files
    if _rs_files is None:
        found = []
        for top in ("tui/src", "tui/tests", "tui-rtwk/src", "tui-rtwk/core/src", "tui-rtwk/host/src",
                    "tui-rtwk/tests", "tui-rtwk/core/tests", "tui-rtwk/host/tests"):
            for r, ds, fs in os.walk(os.path.join(CODEX, top)):
                ds[:] = sorted(d for d in ds if d != "target")
                for f in sorted(fs):
                    if f.endswith(".rs"):
                        found.append(os.path.relpath(os.path.join(r, f), CODEX))
        _rs_files = found
    return _rs_files


def glob_re(g: str) -> re.Pattern[str]:
    rx = ""
    i = 0
    while i < len(g):
        if g.startswith("**/", i):
            rx += "(?:.*/)?"
            i += 3
        elif g.startswith("**", i):
            rx += ".*"
            i += 2
        elif g[i] == "*":
            rx += "[^/]*"
            i += 1
        elif g[i] == "?":
            rx += "[^/]"
            i += 1
        else:
            rx += re.escape(g[i])
            i += 1
    return re.compile(rx + r"\Z")


def select(globs: list[str]) -> list[tuple[str, frozenset[str]]]:
    """The files the globs pick, each with the items picked of it (none: whole)."""
    picked: dict[str, set[str] | None] = {}
    for g in globs:
        neg = g.startswith("!")
        g = g[1:] if neg else g
        g, _, item = g.partition("::")
        rx = glob_re(g)
        hits = [f for f in rs_files() if rx.match(f)]
        if not hits and not neg:
            raise SystemExit(f"loc: glob matches nothing: {g}")
        for f in hits:
            if neg:
                picked.pop(f, None)
            elif not item:
                picked[f] = None
            elif f not in picked or picked[f] is not None:
                picked.setdefault(f, set()).add(item)
    return sorted((f, frozenset(items or ())) for f, items in picked.items())


def measure(spec: str) -> dict:
    rows: dict[str, dict] = {}
    for feature, side, globs in parse_spec(spec):
        r = rows.setdefault(feature, {})
        files = select(globs)
        prod = test = 0
        per = []
        for f, item in files:
            p, t = count_text(open(os.path.join(CODEX, f), encoding="utf-8", errors="replace").read(), f, item)
            prod += p
            test += t
            per.append((f + "".join(f"::{i}" for i in sorted(item)), p, t))
        r[side] = {"prod": prod, "test": test, "files": sum(1 for _, p, _ in per if p), "per": per}
    return rows


# -------------------------------------------------------------------- rtwk --

def rtwk_added(repo: str) -> dict:
    pats = [ln.strip() for ln in open(os.path.join(HERE, "rtwk-commits.txt"), encoding="utf-8")
            if ln.strip() and not ln.startswith("#")]
    rx = re.compile("|".join(f"(?:{p})" for p in pats), re.I)
    log = subprocess.run(["git", "-C", repo, "log", "--no-merges", "--format=%H %s"],
                         check=True, capture_output=True, text=True).stdout.splitlines()
    commits = [ln.split(" ", 1) for ln in log if rx.search(ln.split(" ", 1)[1] if " " in ln else "")]
    added = 0
    for sha, _ in commits:
        diff = subprocess.run(["git", "-C", repo, "show", "--format=", "-U0", sha, "--", "crates/*/src/**.rs",
                               "crates/*/src/*.rs"], check=True, capture_output=True, text=True,
                              errors="replace").stdout
        cur, buf = None, []

        def flush():
            nonlocal added
            if cur and not is_test_path(cur):
                added += sum(1 for ln in strip("\n".join(buf)) if ln.strip())

        for ln in diff.splitlines():
            if ln.startswith("+++ "):
                flush()
                cur, buf = (ln[6:] if ln.startswith("+++ b/") else None), []
            elif ln.startswith("+") and not ln.startswith("+++"):
                buf.append(ln[1:])
        flush()
    head = subprocess.run(["git", "-C", repo, "rev-parse", "--short=9", "HEAD"], check=True,
                          capture_output=True, text=True).stdout.strip()
    return {"pin": head, "commits": len(commits), "added_code_lines": added}


# --------------------------------------------------------------------- main --

def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--spec", default=os.path.join(HERE, "features.spec"))
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--files", metavar="FEATURE")
    ap.add_argument("--rtwk", metavar="PATH")
    a = ap.parse_args()
    rev = subprocess.run(["git", "-C", ROOT, "rev-parse", "--short=9", "HEAD"], capture_output=True,
                         text=True).stdout.strip()
    rows = measure(a.spec)
    extra = rtwk_added(os.path.expanduser(a.rtwk)) if a.rtwk else None
    if a.json:
        slim = {f: {s: {k: v for k, v in d.items() if k != "per"} for s, d in r.items()} for f, r in rows.items()}
        print(json.dumps({"rev": rev, "features": slim, "rtwk": extra}, indent=1))
        return 0
    if a.files:
        for side, d in rows[a.files].items():
            print(f"## {a.files} {side}: prod {d['prod']} test {d['test']}")
            for f, p, t in sorted(d["per"], key=lambda x: -x[1]):
                print(f"{p:7d} {t:7d}  {f}")
        return 0
    print(f"checkout {rev}; production / test code lines (tools/rtwk-port/loc)")
    print(f"{'feature':24} {'oracle':>8} {'port':>8} {'port%':>6} {'o.files':>7} {'p.files':>7} {'o.test':>8} {'p.test':>8}")
    for f, r in rows.items():
        o, p = r.get("oracle", {}), r.get("port", {})
        pct = f"{100 * p['prod'] / o['prod']:.0f}" if o and p and o["prod"] else "-"
        print(f"{f:24} {o.get('prod', '-'):>8} {p.get('prod', '-'):>8} {pct:>6} {o.get('files', '-'):>7} "
              f"{p.get('files', '-'):>7} {o.get('test', '-'):>8} {p.get('test', '-'):>8}")
    if extra:
        print(f"rtwk for the port (pin {extra['pin']}): {extra['commits']} commits, "
              f"+{extra['added_code_lines']} code lines added in crates/*/src (lower bound)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
