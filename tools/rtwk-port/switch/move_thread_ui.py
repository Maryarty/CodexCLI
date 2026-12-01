"""`ThreadUi` moves from `widgets/` to `pages/session/` (sp-page S): it now holds the page's own
controllers (`ComposerControllers`, `TranscriptModes`, `CopyWish`, `Presented`), and a widget never
imports a page (`tests/rules/layers.rs` `widgets_never_import_pages`).

    python3 -I tools/rtwk-port/switch/move_thread_ui.py codex-rs/tui-rtwk

`git mv src/widgets/thread_ui.rs src/pages/session/thread_ui.rs`, the module line from
`widgets/mod.rs` to `pages/session/mod.rs`, and every path `widgets::thread_ui` (src and tests) to
`pages::session::thread_ui`. Idempotent.
"""
import re
import subprocess
import sys
from pathlib import Path


def main() -> None:
    crate = Path(sys.argv[1])
    old, new = crate / "src/widgets/thread_ui.rs", crate / "src/pages/session/thread_ui.rs"
    if old.exists():
        subprocess.run(["git", "mv", str(old), str(new)], check=True)
    widgets = crate / "src/widgets/mod.rs"
    text = widgets.read_text()
    if "pub mod thread_ui;\n" in text:
        widgets.write_text(text.replace("pub mod thread_ui;\n", "", 1))
    session = crate / "src/pages/session/mod.rs"
    text = session.read_text()
    if "pub mod thread_ui;" not in text:
        session.write_text(text.replace("mod transcript_header;\n", "pub mod thread_ui;\nmod transcript_header;\n", 1))
    rules = [
        (r"crate::widgets::thread_ui\b", "crate::pages::session::thread_ui"),
        (r"codex_tui_rtwk::widgets::thread_ui\b", "codex_tui_rtwk::pages::session::thread_ui"),
        (r"super::thread_ui::ThreadUi", "crate::pages::session::thread_ui::ThreadUi"),
    ]
    for tree in ("src", "tests"):
        for path in sorted((crate / tree).rglob("*.rs")):
            text = path.read_text()
            out = text
            for pattern, to in rules:
                out = re.sub(pattern, to, out)
            if out != text:
                path.write_text(out)
                print(path)


if __name__ == "__main__":
    main()
