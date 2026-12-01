"""Renames the old `ComposerDraft` calls the page made on `ui.draft` to the controllers that own
them now (sp-page S). A pattern table over the crate's sources; run after `fix_from_check.py` has
moved `ui.draft` to `ui.composer.draft`:

    python3 -I tools/rtwk-port/switch/retarget.py codex-rs/tui-rtwk/src

What it leaves (a different shape, not a rename) is edited by hand.
"""
import re
import sys
from pathlib import Path

X = r"([\w.]*?)composer\.draft\."
RULES = [
    (X + r"search_state\(\)\.is_none\(\)", r"!\1composer.history.searching()"),
    (X + r"search_state\(\)\.is_some\(\)", r"\1composer.history.searching()"),
    (X + r"searching\(\)", r"\1composer.history.searching()"),
    (X + r"mentions\(\)", r"\1composer.mentions"),
    (X + r"slash\(\)", r"\1composer.slash"),
    (X + r"remote_selected\(\)", r"\1composer.remote.selected()"),
    (X + r"in_burst\(\)", r"\1composer.burst.in_burst()"),
    (X + r"flags\(\)", r"\1draft_flags()"),
    (X + r"expanded\(&[\w.]+\.composer\)", r"\1composer.draft.sent_text()"),
    (X + r"remote_count\(\)", r"\1composer.remote.len()"),
    (X + r"remote_images\(\)", r"\1composer.remote.urls()"),
]


def main() -> None:
    root = Path(sys.argv[1])
    for path in sorted(root.rglob("*.rs")):
        text = path.read_text()
        new = text
        for pattern, repl in RULES:
            new = re.sub(pattern, repl, new)
        if new != text:
            path.write_text(new)
            print(path)


main()
