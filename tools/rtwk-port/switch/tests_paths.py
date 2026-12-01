"""The path rename of the transcript/composer switch (sp-page S) in the tests: the modules the
tests of the new design import (`pages::session::composer_v2`, `transcript_v2`) are now
`composer` and `transcript`, and the test files named `*_v2*` lose the `v2`.

    python3 -I tools/rtwk-port/switch/tests_paths.py codex-rs/tui-rtwk/tests

Text (`session::composer_v2` -> `session::composer`, the same for transcript, `composer_v2::` in
the files' docs) and file names (`FILES`, `git mv`).
"""
import re
import subprocess
import sys
from pathlib import Path

FILES = {
    "pages/composer_v2_chords.rs": "pages/composer_chord_keys.rs",
    "pages/composer_v2_draft.rs": "pages/composer_draft_keys.rs",
    "pages/composer_v2_effects.rs": "pages/composer_effects.rs",
    "pages/composer_v2_history.rs": "pages/composer_history_keys.rs",
    "pages/composer_v2_images.rs": "pages/composer_image_rows.rs",
    "pages/composer_v2_layers.rs": "pages/composer_layers.rs",
    "pages/composer_v2_paste.rs": "pages/composer_paste.rs",
    "pages/composer_v2_popups.rs": "pages/composer_popups.rs",
    "pages/composer_v2_vim.rs": "pages/composer_vim_keys.rs",
    "pages/transcript_v2.rs": "pages/transcript_modes.rs",
}

RULES = [
    (r"session::composer_v2\b", "session::composer"),
    (r"session::transcript_v2\b", "session::transcript"),
    (r"`composer_v2::", "`composer::"),
    (r"`transcript_v2::", "`transcript::"),
    (r"composer_v2_popups\.rs", "composer_popups.rs"),
    (r"`composer_v2`", "`composer`"),
]


def main() -> None:
    root = Path(sys.argv[1])
    for old, new in FILES.items():
        if (root / old).exists():
            subprocess.run(["git", "mv", str(root / old), str(root / new)], check=True)
    for path in sorted(root.rglob("*.rs")):
        text = path.read_text()
        new = text
        for pattern, repl in RULES:
            new = re.sub(pattern, repl, new)
        if new != text:
            path.write_text(new)
            print(path)


if __name__ == "__main__":
    main()
