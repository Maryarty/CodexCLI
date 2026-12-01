#!/usr/bin/env python3 -I
"""Drops the overlay variant from the transcript tests (sp-page S).

The transcript sheet with the pager's chrome (`Open::view_overlay`) was a test-only stand-in,
and the new page shows the details in place, so a test that ran its body twice, `for overlay in
[false, true]`, runs the chat's variant once:

- `for overlay in [false, true] { body }` becomes `body`, dedented;
- `fn f(overlay: bool, ..)` and the calls `f(overlay, ..)` / `f(true, ..)` lose that argument;
- `if overlay { open.view_overlay() } else { open }.open()` becomes `open.open()`;
- `overlay {overlay}, ` leaves the assertion messages.

Usage: overlay_variant.py FILE... (idempotent; the files are rewritten in place).
"""
import re
import sys


def dedent_loops(lines):
    out = []
    i = 0
    while i < len(lines):
        m = re.match(r"^(\s*)for overlay in \[false, true\] \{$", lines[i])
        if not m:
            out.append(lines[i])
            i += 1
            continue
        indent = m.group(1)
        j = i + 1
        while lines[j] != indent + "}":
            j += 1
        body = lines[i + 1 : j]
        out.extend(dedent_loops([l[4:] if l.startswith(indent + "    ") else l for l in body]))
        i = j + 1
    return out


def rewrite(text):
    text = text.replace(
        "if overlay { open.view_overlay() } else { open }.open()", "open.open()"
    )
    text = re.sub(r"\(overlay: bool, ", "(", text)
    text = re.sub(r"\(overlay: bool\)", "()", text)
    text = re.sub(r"\(overlay, ", "(", text)
    text = re.sub(r"\bwheel_reader\((?:true|false), ", "wheel_reader(", text)
    text = text.replace("overlay {overlay}, ", "")
    lines = dedent_loops(text.split("\n"))
    return "\n".join(lines)


for path in sys.argv[1:]:
    text = open(path).read()
    new = rewrite(text)
    if new != text:
        open(path, "w").write(new)
        print("rewrote", path)
