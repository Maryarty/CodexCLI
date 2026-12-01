"""Applies the mechanical part of the thread-UI switch (sp-page S): reads `cargo check` output and
rewrites each error site the rules below name, at the exact line and column the compiler gives.

    python3 -I tools/rtwk-port/switch/fix_from_check.py <check-output.txt> <crate dir>

Rules (error kind, the receiver type, the name -> the rewrite):
  field  ThreadUi.draft          -> composer.draft
  field  ThreadUi.composer_node  -> composer.node
  method ComposerControllers.<m> -> text.<m>   (the call was the draft's TextEditingController's)
"""
import re
import sys
from collections import defaultdict
from pathlib import Path

FIELD = {("ThreadUi", "draft"): "composer.draft", ("ThreadUi", "composer_node"): "composer.node"}
METHODS = {"text", "listenable", "reset", "clear", "insert", "selection", "set_selection", "set_text"}


def edits(out: str):
    block = re.compile(r"error(?:\[E\d+\])?: ([^\n]*)\n\s+--> ([^\n:]+):(\d+):(\d+)")
    for m in block.finditer(out):
        msg, path, line, col = m.group(1), m.group(2), int(m.group(3)), int(m.group(4))
        f = re.match(r"no field `(\w+)` on type `([^`]*)`", msg)
        owner = f and re.search(r"\bThreadUi\b", f.group(2)) and "ThreadUi"
        if owner and (owner, f.group(1)) in FIELD:
            yield path, line, col, f.group(1), FIELD[(owner, f.group(1))]
            continue
        g = re.match(r"no method named `(\w+)` found for [^`]*`&?(?:mut )?(\w+)", msg)
        if g and g.group(2) == "ComposerControllers" and g.group(1) in METHODS:
            yield path, line, col, g.group(1), "text." + g.group(1)


def main() -> None:
    out, crate = Path(sys.argv[1]).read_text(), Path(sys.argv[2])
    sites = defaultdict(set)
    for path, line, col, old, new in edits(out):
        sites[(crate / path) if not Path(path).is_absolute() else Path(path)].add((line, col, old, new))
    for path, found in sites.items():
        lines = path.read_text().split("\n")
        for line, col, old, new in sorted(found, reverse=True):
            text = lines[line - 1]
            at = col - 1
            if text[at : at + len(old)] != old:
                print(f"skip {path}:{line}:{col}: `{old}` not there")
                continue
            lines[line - 1] = text[:at] + new + text[at + len(old) :]
        path.write_text("\n".join(lines))
        print(f"{path}: {len(found)}")


main()
