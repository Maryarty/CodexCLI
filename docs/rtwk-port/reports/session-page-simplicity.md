# Session Page Simplicity Measurement (`sp-simplicity`)

Measured against `docs/rtwk-port/architecture.md` ("Primary architectural objective" and "How it is measured").

Three implementations compared:

| Label | Source | Revision |
|---|---|---|
| **Oracle** | `codex-rs/tui` | `3d86e43b075a` (`docs/rtwk-port/ORACLE_REF`; identical to `HEAD:codex-rs/tui`) |
| **Old port** | `codex-rs/tui-rtwk` | `ad69689d3` (pre-Session-Page refactor: `ChatState`, `ChatMsg`, `session/`, `key_actions/`, `held<T>`) |
| **HEAD** | `codex-rs/tui-rtwk` | `ff799fc3c` (`sp-page` tip after Batch Q2 native passes) |

All counts below are **measured** from the git trees using the Rust lexer and `#[cfg(test)]` detector in `tools/rtwk-port/loc/loc.py` (excluding `tests/`, `test_support/`, `fixtures/`, `snapshots/`, `*_tests.rs`/`*_test.rs`/`tests.rs`, `#[cfg(test)]` items, `//` and nested `/* */` comments, doc comments, and blank lines). Wherever a figure is an **engineering judgement** rather than a direct count, it is marked **(judgement)**.

---

## Functional Scope Definition

The Session Page scope is defined identically by **function** across all three implementations: the chat screen — transcript/history cells, composer/bottom pane, footer/status line, pager/transcript overlay, approvals and question sheets, and side pane. Non-session routes/dialogs (onboarding, startup prompts, `/import`, `/resume`, `/usage`, `/agents`, `/config` settings, `/feedback`, generic `select` pickers, ambient pets, voice settings) are excluded from the scope and included only in the whole-crate totals.

| Functional bucket | Oracle (`codex-rs/tui/src/...`) | Port UI (`codex-rs/tui-rtwk/src/...`) | Port Core (`codex-rs/tui-rtwk/core/src/...`) |
|---|---|---|---|
| **Chat shell, glue, overlays & status** | `chatwidget.rs`, `chatwidget/**`, `app_backtrack*`, `empty_state_animation*`, `backend_banners*`, `terminal_title.rs`, `turn_tip.rs`, `shimmer.rs`, `summary_shimmer.rs`, `startup_draft*.rs`, `session_lock*`, `app/{owned_transcript,input/select_mode,footer_selection,composer_hints,pane_motion,quick_dials,turn_tips,safety_recourse,empty_state_policy,workspace_hud,history_ui,history_pagination,history_completion}.rs`, `bottom_pane/{mod,bottom_pane_view,view_stack,actionable_banner,composer_gap,empty_state_policy,hook_status,pending_input_preview,pending_thread_approvals,shortcut_overlay*,startup,status_surface_preview,warnings}.rs` | `pages/session/**` excluding the 5 buckets below (includes `session_page.rs`, `action_table.rs`, `actions.rs`, `banners.rs`, `backtrack/`, `blossom/`, `bottom_pane/`, `chat_keys.rs`, `composer_slot/`, `external_writer.rs`, `hook_reveal.rs`, `intents.rs`, `leader.rs`, `live/`, `mod.rs`, `open.rs`, `page_actions/`, `rename.rs`, `slice.rs`, `status/`, `status_surfaces.rs`, `strings.rs`, `thread_ui.rs`, `transcript_ui.rs`, `window_title.rs`; at `ad69689d3`: also `session/`, `key_actions/`, `keys.rs`), plus `widgets/{directives,thread_ui,thread_scope,key_guard}.rs` | `screens/chat*`, `screens/backtrack.rs`, `screens/tips.rs`, `kit/backtrack.rs` |
| **Transcript, cells, renderers & pager** | `transcript_view*`, `transcript_mode.rs`, `transcript_reflow.rs`, `transcript_image*`, `thread_transcript*`, `pager_overlay*`, `markdown_copy*`, `insert_history.rs`, `rendered_selection.rs`, `text_selection.rs`, `history_cell/**`, `exec_cell/**`, `streaming/**`, `inline_visualization*`, `markdown_render*`, `markdown.rs`, `markdown_stream.rs`, `markdown_text_merge.rs`, `diff_render.rs`, `diff_model.rs`, `table_detect.rs`, `live_wrap.rs`, `wrapping.rs`, `status/**` | `pages/session/transcript/**`, `pages/session/{reading,transcript_header,transcript_slot,transcript_pane,transcript_activity,activity}.rs`, `pages/session/cells/**`, `widgets/{finder,markdown,markdown/**,url_text}.rs` | `screens/transcript*`, `screens/cells*`, `screens/status*` |
| **Composer & popovers** | `bottom_pane/chat_composer*` (excl. `sparkle*`, `passive_hints.rs`, `footer_state.rs`), `bottom_pane/chat_composer_history*`, `bottom_pane/textarea*`, `bottom_pane/paste_burst.rs`, `vim_search.rs`, `bottom_pane/{command_popup,file_search_popup,skill_popup,mention_usage,popup_consts,slash_commands,prompt_args}.rs`, `bottom_pane/mentions_v2/**`, `mention_codec.rs`, `task_mentions.rs` | `pages/session/composer/**`, `pages/session/popovers/**`, `pages/session/popup.rs`, `widgets/composer_draft*` | `screens/composer*`, `screens/popovers.rs`, `kit/vim/**`, `kit/{paste,paste_burst,history}.rs`, `kit/mentions/**` |
| **Footer, status line & sparkle** | `bottom_pane/{footer,status_line,status_line_style,effort_status_line,effort_ignition,effort_ignition_styles,shortcut_hud,unified_exec_footer}.rs`, `footer_hint.rs`, `status_indicator_widget*`, `bottom_pane/chat_composer/{sparkle,sparkle_field,passive_hints,footer_state}.rs`, `statusline_metrics.rs`, `statusline_provider*`, `ui_tree*`, `shortcut_help.rs` | `pages/session/footer/**`, `widgets/{status_line,composer_sparkle,adaptive_row}.rs` | *(none separate; thread status lives in `core/src/threads/status.rs`)* |
| **Approvals & question sheets** | `bottom_pane/{approval_overlay,apply_patch_header,action_required_title,mcp_server_elicitation,user_verification,app_link_view,questions}.rs`, `bottom_pane/request_user_input/**`, `bottom_pane/async_questions/**`, `async_question_reply.rs`, `approval_events.rs`, `auto_review_denials.rs` | `sheets/approvals/**`, `features/async_questions/**` | `screens/approvals*`, `features/async_questions/**`, `question_reply.rs` |
| **Side pane & sidebar** | `app/{side,side_companion,side_focus,side_pane,sidebar,sidebar_agent_status,sidebar_close,sidebar_document*,sidebar_files,sidebar_loading,sidebar_subagents}.rs`, `sidebar_{chooser,image,tab_strip}.rs` | `pages/session/{side_pane.rs,side_pane/**,side_tabs.rs}`, `features/side/**` | `features/side/**` |

*(Note: in the oracle, `chatwidget/` mixes UI state with thread/turn/protocol state that the port separates into `core/src/threads/**` — 11,099 prod LOC at `ad69689d3`, 11,284 at `HEAD`. Both UI-only and UI+Core ratios are reported below so neither side is distorted.)*

---

## 1. Production LOC (No Tests, No Comments, No Blank Lines)

| Scope / Bucket | Oracle (`tui`) | Old port (`ad69689d3`) | HEAD (`ff799fc3c`) | Port/Oracle (Old → HEAD) |
|---|---:|---:|---:|---:|
| Chat shell, glue, overlays & status (UI only) | 47,921 | 9,784 | 9,929 | 20.4% → **20.7%** |
| Transcript, cells, renderers & pager (UI only) | 32,612 | 22,852 | 27,630 | 70.1% → **84.7%** |
| Composer & popovers (UI only) | 15,808 | 8,286 | 10,513 | 52.4% → **66.5%** |
| Footer, status line & sparkle (UI only) | 5,432 | 3,922 | 4,473 | 72.2% → **82.3%** |
| Approvals & question sheets (UI only) | 7,578 | 5,765 | 6,531 | 76.1% → **86.2%** |
| Side pane & sidebar (UI only) | 7,156 | 1,584 | 1,895 | 22.1% → **26.5%** |
| **Session Page scope — UI only (`tui-rtwk/src`)** | **116,507** | **52,193** | **60,971** | **44.8% → 52.3%** (+8,778 / +16.8%) |
| **Session Page scope — UI + Session Core** | **116,507** | **67,256** | **76,059** | **57.7% → 65.3%** (+8,803 / +13.1%) |
| *— of which ADR-010 `strings.rs` tables (UI)* | *inline* | *3,760* | *3,923* | *6.4% of HEAD Session UI* |
| **Whole crate — UI only (`tui/src` vs `tui-rtwk/src`)** | **230,239** | **107,882** | **119,334** | **46.9% → 51.8%** (+11,452 / +10.6%) |
| **Whole crate — Full port (`src` + `core/src` + `host/src`)** | **230,239** | **201,067** | **213,363** | **87.3% → 92.7%** (+12,296 / +6.1%) |

**Key context from git history (`f6fc5463e` checkpoint):**
The architectural switch itself (`ad69689d3` → `f6fc5463e`, after `c55df7191` deleted `ChatState`/`session/`/`key_actions/` and old composer/transcript nodes) **reduced** Session Page UI from **52,193 → 49,274** (**−2,919 LOC, −5.6%**) and `tui-rtwk/src` from **107,882 → 105,174** (**−2,708 LOC**). Subsequent parity waves (`f6fc5463e` → `ff799fc3c`: `sp-n-find-select`, `sp-n-shortcuts-footer`, `sp-m-composer-styling`, `sp-m-transcript-links-copy`, `sp-m-transcript-reveal`, `sp-m-approvals-urls`, `sp-m-markdown`, `sp-q2-*`) then added **+11,697 LOC** to Session UI (+14,160 to `tui-rtwk/src`), pushing HEAD **above** `ad69689d3`. Against `architecture.md`'s ~25% guide (and earlier 87–88% full-port measurement), the whole port moved **up** from **87.3% → 92.7%**, and Session Page UI+Core sits at **65.3%** (with Composer+popovers UI+Core at **103.9%** and Approvals+questions UI+Core at **120.1%** of the oracle).

**Reproducible command:**
```bash
# Uses the exact Rust comment/test stripper from tools/rtwk-port/loc/loc.py against git blobs.
# Helper written at /tmp/sp_simplicity_all.py (or inline equivalent importing tools/rtwk-port/loc/loc.py):
python3 -I /tmp/sp_simplicity_all.py
# Whole-crate quick check (self-contained, no /tmp script needed):
python3 -I -c '
import importlib.util, subprocess
spec = importlib.util.spec_from_file_location("loc", "tools/rtwk-port/loc/loc.py")
loc = importlib.util.module_from_spec(spec); spec.loader.exec_module(loc)
def count(rev, pref):
    ls = subprocess.check_output(["git","ls-tree","-r",rev,"--","codex-rs/"+pref], text=True).splitlines()
    es = [(l.split()[2], l.split("\t",1)[1][9:]) for l in ls if l.endswith(".rs")]
    p = subprocess.Popen(["git","cat-file","--batch"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    out, _ = p.communicate("".join(b+"\n" for b,_ in es).encode())
    pos = tot = 0
    for _, rel in es:
        nl = out.index(b"\n", pos); sz = int(out[pos:nl].decode().split()[2])
        tot += loc.count_text(out[nl+1:nl+1+sz].decode("utf-8","replace"), rel)[0]
        pos = nl + 1 + sz + 1
    return tot
for lbl, rev, prefs in [("Oracle","HEAD",["tui/src"]),("Old UI","ad69689d3",["tui-rtwk/src"]),("Old ALL","ad69689d3",["tui-rtwk/src","tui-rtwk/core/src","tui-rtwk/host/src"]),("HEAD UI","HEAD",["tui-rtwk/src"]),("HEAD ALL","HEAD",["tui-rtwk/src","tui-rtwk/core/src","tui-rtwk/host/src"])]:
    print(f"{lbl:10}: {sum(count(rev,p) for p in prefs)}")
'
```

---

## 2. State Owners and Central Hubs (Session Page UI Scope)

| Metric | Oracle (`tui`) | Old port (`ad69689d3`) | HEAD (`ff799fc3c`) |
|---|---:|---:|---:|
| `impl State` widgets (rtwk `StatefulWidget` states) | 0 (ratatui) | 55 | **70** |
| Structs with interior mutability (`RefCell`/`Cell`/`Mutex`/`Atomic`) | 25 | 49 | **13** (−73%) |
| Structs holding rtwk notifiers / controllers / `FocusNode` | 0 | 48 | **76** (+58%) |
| Distinct UI state owners (`State` ∪ interior-mut ∪ rtwk-ctrl) | 25 *(126 incl. `&mut self` structs)* | 107 *(131 incl. `&mut self`)* | **129** *(145 incl. `&mut self`)* |
| `RefCell<` fields inside scope structs | 12 | 71 | **14** (−80%) |
| `Cell<` fields inside scope structs | 21 | 44 | **5** (−89%) |
| `ValueNotifier` / `ChangeNotifier` fields inside scope structs | 0 | 13 | **74** (×5.7) |
| Dynamic `TypeId` registries (`ThreadUi::held` / `Finder::held`) | 0 | 2 (12+ hidden types) | **0** (deleted) |
| **Primary central mutable hub (files with `impl T` or `&mut T`/`Cx<_, T>`)** | **`ChatWidget`: 99 files** (93 `impl` + 8 `&mut`) | **`ChatState`: 38 files** (7 `impl` + 37 `&mut Cx`) | **`ChatState`: 0**; **`SessionPageScope`: 2 files** (`session_page.rs`, `action_table.rs`) |
| **Secondary hubs (files mutating)** | `TranscriptView` 24, `App` 24, `ChatComposer` 19, `BottomPane` 9, `TextArea` 9 | `ComposerDraft` 7, `DockState` 3 (`ThreadUi` referenced in 22, `Finder` in 14 via `held<T>`) | `DraftController` 4, `DockState` 1 (`ThreadUi` referenced in 36 as immutable `Rc<ThreadUi>` bundle of typed controllers; `TranscriptModes` 15; `ComposerControllers` 12) |

**Interpretation:** Total distinct state-owner structs went **up** (107 → 129; `State` impls 55 → 70) **for the right architectural reason**: mutable state was broken out of one 38-file `ChatState` hub and two `TypeId` `held<T>` grab-bags into small, local `State` structs and reactive `ValueNotifier`/`ChangeNotifier` controllers (`RefCell` fields −80%, `Cell` fields −89%, notifiers ×5.7). Note, however, that `ThreadUi` is still passed as a shared `Rc<ThreadUi>` bundle into 36 files (up from 22 in `ad69689d3`), and `reading.rs` concentrates controller orchestration for all 7 transcript modes.

**Reproducible command:**
```bash
python3 -I /tmp/sp_simplicity_state.py
python3 -I /tmp/sp_simplicity_verify.py
# Quick hub verification via git grep (self-contained):
git grep -l -E 'impl.*ChatWidget|&mut ChatWidget' codex-rs/tui/src/ | grep -v -E 'tests\.rs|_tests\.rs|_test\.rs|/tests/' | wc -l
git grep -l -E 'impl.*ChatState|&mut (Cx<[^>]*,[[:space:]]*)?ChatState' ad69689d3 -- codex-rs/tui-rtwk/src/ | wc -l
git grep -l 'SessionPageScope' codex-rs/tui-rtwk/src/
```

---

## 3. Coupling Between Top-Level Components

For each of the five top-level components (`composer`, `transcript`, `footer`, `questions`, `side pane`), we resolve every internal `use` statement and inline `crate::`/`super::` path in production code to its owning module and count: (a) **peer components imported** (out of the other 4 peers), (b) **distinct peer modules imported**, and (c) whether it imports the **page hub** (`chatwidget` / `session_page`).

| Component | Oracle (`tui`) — peers (mods) | Old port (`ad69689d3`) — peers (mods) | HEAD (`ff799fc3c`) — peers (mods) | HEAD imported peer modules |
|---|---|---|---|---|
| **composer** | 1 peer (**4** mods) | 2 peers (**3** mods) + `session_page` | 2 peers (**5** mods), **0** `session_page` | `footer`, `composer_sparkle`, `reading`, `transcript`, `transcript::find` |
| **transcript** | 1 peer (**1** mod) + `chatwidget` | 1 peer (**1** mod) + `session_page` | 2 peers (**3** mods), **0** `session_page` | `composer`, `composer::chords`, `side_pane` (`reading.rs:60,2427`) |
| **footer** | 1 peer (**2** mods) | 2 peers (**3** mods) | 2 peers (**9** mods), **0** `session_page` | `composer::{mod,edges,edit_keys,strings,variants}`, `transcript::{mod,follow,footers,pager}` |
| **questions** | 2 peers (**2** mods) | 3 peers (**10** mods) | 3 peers (**9** mods), **0** `session_page` | `composer::{mod,box_,edges,footer,variants}`, `footer::{mod,strings}`, `transcript::{mod,markdown_text}` |
| **side pane** | 2 peers (**3** mods) + `chatwidget` | 1 peer (**1** mod) + `session_page` | **0 peers (0 mods)** + `session_page` *(hosts panes)* | *(none; `Dock` composes `SessionPage`)* |
| **Total peer-module edges** | **12** | **18** | **26** | *(Page-hub imports from non-dock components: 2 → 0)* |

**Interpretation:** Hub coupling dropped to **zero** for `composer`, `transcript`, `footer`, and `questions` (none imports `session_page`), and `side_pane` dropped to **0 peer imports**. However, **peer-to-peer module imports increased (18 → 26)**:
- `footer` rose 3 → 9 because `footer/slot.rs` replaced `session/slot.rs` as the bottom-line multiplexer and directly imports transcript mode footers (`transcript::{follow,footers,pager}`) and composer helpers (`composer::{edges,edit_keys,variants}`).
- `composer` rose 3 → 5 because `composer/box_.rs:82` mounts `reading::ModeKeys` inside the composer's `EditingKeys` stack and inspects `transcript::find`.
- `transcript` rose 1 → 3 because `reading.rs` still imports `side_pane::single` (`reading.rs:60,2427`) and `composer::chords::{Cancel, CancelChord}` (`reading.rs:1813,2641`), and `transcript/footers.rs:29` imports `composer::chords`.
- `questions` (9) embeds `composer::variants::PlainComposer` + `composer::box_` + `transcript::markdown_text` + `footer` styling.

**Reproducible command:**
```bash
python3 -I /tmp/sp_simplicity_coupling.py
# Quick check of cross-component imports in HEAD (self-contained):
git grep -n -E 'pages::session::(composer|transcript|reading|footer|side_pane|session_page)|sheets::approvals::questions' \
  codex-rs/tui-rtwk/src/pages/session/{composer,transcript,footer,side_pane*,reading.rs} \
  codex-rs/tui-rtwk/src/sheets/approvals/questions/ | wc -l
```

---

## 4. Cost of a New Function (Main Metric)

Assumes the underlying domain/core flag or `ActionId` already exists (measuring **UI wiring cost**). Where a real git commit exists, it is cited.

### (a) A new footer indicator — real example: `IDE context` (`/ide`)

| Aspect | Oracle (`tui`) | Old port (`ad69689d3`) | HEAD (`ff799fc3c`) |
|---|---|---|---|
| **Real commit(s)** | Existing wiring across `chatwidget/ide_context.rs` → `bottom_pane/footer.rs` | `f126a0e81` (`doors-r3`: IDE-context indicator); `0f7121be6` (`chunk-status-indicators`: Plan/Goal/Side/Agent/Vim) | `7b5538f99` (`rn-footer`: self-selecting indicators in `AdaptiveRow`) |
| **Files touched** | **7 files**: `chatwidget/ide_context.rs` (7 sync calls), `bottom_pane/mod.rs`, `bottom_pane/chat_composer.rs`, `chat_composer/footer_state.rs`, `chat_composer/passive_hints.rs`, `chat_composer/status_surface.rs`, `bottom_pane/footer.rs` | **3 files** for fact-selected indicator (`footer/indicators.rs`, `footer/mod.rs`, `footer/strings.rs`); **5–7 files** if threaded as a `Footer` prop (as in `0f7121be6`: also `session_page.rs`, `composer/{alone,plain}.rs`, `footer/entries.rs`, `session/slot.rs`) | **3 files** (2 logic + 1 ADR-010 l10n): `footer/indicators.rs`, `footer/mod.rs`, `footer/strings.rs` |
| **Approx. UI lines** | ~45 lines (measured across the 7 files) | ~25 lines in `f126a0e81` (`+8` `indicators.rs`, `+12` `mod.rs`, `+5` `strings.rs`), or ~60 lines with prop threading | **~31 lines** (`footer/indicators.rs:490-517` = 25-line `Ide` widget + `footer/mod.rs:41,69` = 2 lines + `footer/strings.rs` = 4 lines) |
| **Hub / rebuild impact** | Imperative push from `ChatWidget` at every mutation site | Whole `Footer` rebuilds on any indicator change | **0 hub edits**; only `Ide` rebuilds when `ide.enabled` flips (meets `architecture.md` target: *"one component and one subscription"*) |

### (b) A new page shortcut — real examples: `GLOBAL_TOGGLE_RAW_OUTPUT` (simple) & `VOICE_TOGGLE_VOICE_MUTE` / `GLOBAL_CHANGE_HOST` (guarded / leader chord)

| Aspect | Oracle (`tui`) | Old port (`ad69689d3`) | HEAD (`ff799fc3c`) |
|---|---|---|---|
| **Real commit / reference** | `app/input.rs:804-837`, `app_event.rs`, `app/event_dispatch.rs`, `chatwidget.rs:1759` | `key_actions/raw_output.rs` (build.rs macro); guarded/chord keys in `session/{input,msg,frame}.rs` | `25b914739` (`sp-page (a)`), `intents.rs:68`, `chat_keys.rs:115,187-191`, `action_table.rs:128`, `leader.rs:42-57` |
| **Files touched** | **2–4 files** (`app/input.rs` 900-line `if`-chain + `chatwidget.rs` + `app.rs` / `app_event.rs` + `event_dispatch.rs`) | **1 new file** for trivial keymap action (`key_actions/<name>.rs`), **but 4–5 files** for guarded or leader-chord keys (`session/input.rs`, `session/msg.rs`, `session/frame.rs`, `session_page.rs`) | **3 files** (`intents.rs`, `chat_keys.rs`, `action_table.rs`); **+1 file** (`leader.rs`, 1 `SPEC` row) if a leader chord |
| **Approx. UI lines** | ~20–35 lines (measured for `toggle_raw_output` / `open_warnings`) | ~24 lines (trivial `KeyAction` file) / ~40–70 lines (guarded/leader via `ChatMsg` + `ControlChord` cell) | **~8–12 lines** (`intents.rs` 1 line + `chat_keys.rs` 6 lines + `action_table.rs` 1–3 lines with `.enabled(select(...))`; +3 lines in `leader.rs` for chord) |
| **Hub / precedence impact** | Manual position in `app/input.rs` `if`-chain | `build.rs` registry for simple keys; manual `if`-chain + `ChatState` cell for guarded keys | Declarative `Shortcuts` + `Actions` + `.enabled(select(...))`; **0 `SessionPage` edits** |

### (c) A new transcript mode — real example: `Copy` mode (`/copy`), plus minimal-mode plumbing **(judgement)**

| Aspect | Oracle (`tui`) | Old port (`ad69689d3`) | HEAD (`ff799fc3c`) |
|---|---|---|---|
| **Real example (`Copy` mode)** | **~10 files**, ~550–650 lines (`transcript_view/copy_mode.rs` 377 + `chatwidget/copy_picker.rs` 110 + wiring in `transcript_view.rs`, `input.rs`, `footer.rs`, `selection.rs`, `search.rs`, `select_mode.rs`, `turn_details.rs`, `event_dispatch.rs`) | **~11 files**, ~1,100+ lines (`transcript/copy.rs` 956 + `widgets/finder.rs` `held<T>`, `session/{input,reader}.rs`, `transcript_pane.rs`, `transcript/{sheet,find_footer,selection,follow}.rs`, 4 cell files) | **~8 files**, ~740 lines (`transcript/copy.rs` 548, `transcript/modes.rs`, `intents.rs`, `reading.rs` 34 hits / ~140 lines, `transcript/footers.rs`, `transcript/{follow,selection,rows}.rs`) |
| **Minimal new mode (plumbing only, judgement)** | **~5–6 files, ~80–120 lines** across `transcript_view.rs`, `input.rs`, `footer.rs`, `selection.rs`, `chatwidget/` | **~7–8 files, ~140–200 lines** across `widgets/finder.rs`, `session/{input,reader}.rs`, `transcript_pane.rs`, `transcript/{sheet,find_footer}.rs`, new mode module | **~5–6 files, ~100–160 lines** across `transcript/modes.rs`, `intents.rs`, `reading.rs` (both `ModeActions` and `ModeKeys`), `transcript/footers.rs`, new controller file |
| **Hub / policy impact** | Central `TranscriptView` mode branches | Central `ChatState` + `Finder::held<T>` + `session/input.rs` | `ChatState` gone, `copy.rs` shrank 956 → 548 (−43%), **but** `reading.rs` (2,575 LOC) still centralizes all 7 modes' actions and key layers rather than letting a new mode be a single standalone widget/policy |

**Reproducible command:**
```bash
git show --stat f126a0e81 0f7121be6 7b5538f99 25b914739
git grep -n 'ide_context_active\|sync_ide_context' codex-rs/tui/src/
git grep -n 'GLOBAL_TOGGLE_RAW_OUTPUT\|RawOutputIntent' codex-rs/tui-rtwk/src/pages/session/
git grep -c 'CopyStep\|Mode::Copy\|copy::' codex-rs/tui-rtwk/src/pages/session/
```

---

## 5. Remaining Legacy Mechanisms at HEAD (Session Page UI Scope)

| Mechanism | Oracle (`tui`) | Old port (`ad69689d3`) | HEAD (`ff799fc3c`) | Reduction (Old → HEAD) |
|---|---:|---:|---:|---:|
| `add_post_frame_callback` | n/a | 24 hits (9 files) | **0** | **−100%** |
| `local_sender` | n/a | 46 hits (19 files) | **0** | **−100%** |
| `set_on_key_event` | n/a | 13 hits (6 files) | **0** | **−100%** |
| `Rc<RefCell` | 0 *(bare `RefCell<`: 12)* | 25 hits (16 files) *(all `RefCell<`: 75)* | **5 hits (4 files)** *(all `RefCell<`: 15)* | **−80%** |
| `Cell<` | 21 | 49 hits (20 files) | **5 hits (3 files)** | **−90%** |
| `rtwk_core::` | n/a | 27 hits (19 files) | **11 hits (9 files)** | **−59%** |
| Render-tree calls (`rtwk_render::`, `request_viewport`, `RenderObject`, `RenderList`, `ListParentData`, `RenderExcludeSelection`, `selectable_range_in`, `find_render_object`, `visit_children`, `render_object`; excl. public `rtwk::render::` text/canvas utilities like `break_lines`) | n/a | 23 hits (7 files) | **18 hits (7 files)** | **−22%** |

### Every remaining occurrence at HEAD (`codex-rs/tui-rtwk/...`)

- **`add_post_frame_callback`**: none (0).
- **`local_sender`**: none (0).
- **`set_on_key_event`**: none (0).
- **`Rc<RefCell`** (5 hits in 4 files):
  - `src/pages/session/blossom/mod.rs:91` (`renderer: Rc<RefCell<Renderer>>`)
  - `src/pages/session/blossom/mod.rs:223` (`renderer: Rc<RefCell<Renderer>>`)
  - `src/pages/session/transcript/select.rs:302` (`inner: Rc<RefCell<SelectInner>>`)
  - `src/sheets/approvals/questions/mod.rs:99` (`pub struct SavedAnswers(Rc<RefCell<Kept>>)`)
  - `src/widgets/composer_sparkle.rs:91` (`inner: Rc<RefCell<Inner>>`)
- **`Cell<`** (5 hits in 3 files):
  - `src/pages/session/banners.rs:169` (`keys: Cell<KeysSlot>`)
  - `src/pages/session/composer/draft/mod.rs:322` (`defer_shell: Cell<bool>`)
  - `src/pages/session/composer/draft/mod.rs:326` (`rejected: Cell<u64>`)
  - `src/pages/session/composer/draft/mod.rs:329` (`keyed: Cell<Option<Duration>>`)
  - `src/pages/session/composer/edit_keys.rs:514` (`struct FreshKeyGate(Rc<Cell<bool>>)`)
- **`rtwk_core::`** (11 hits in 9 files):
  - `src/pages/session/activity.rs:13` (`unicode::{BidiClass, bidi_class_of}`)
  - `src/pages/session/banners.rs:23` (`style::PenId`)
  - `src/pages/session/blossom/mod.rs:20` (`canvas::Canvas`)
  - `src/pages/session/composer/images.rs:44` (`graphics::GraphicsProtocol`)
  - `src/pages/session/footer/effort.rs:30` (`style::ColorMode`)
  - `src/pages/session/footer/sparkle.rs:31` (`canvas::Canvas`)
  - `src/pages/session/footer/sparkle.rs:32` (`style::{Attrs, ColorMode}`)
  - `src/pages/session/footer/sparkle.rs:33` (`surface::BLANK`)
  - `src/pages/session/footer/status_rows.rs:25` (`style::PenId`)
  - `src/pages/session/status_surfaces.rs:13` (`unicode::grapheme_boundaries`)
  - `src/pages/session/transcript/inline.rs:32` (`graphics::GraphicsCaps`)
- **Render-tree calls** (18 hits in 7 files):
  - `src/pages/session/banners.rs:24` (`use rtwk_render::objects::text::TextPainter`)
  - `src/pages/session/footer/status_rows.rs:26` (`use rtwk_render::objects::text::TextPainter`)
  - `src/pages/session/reading.rs:394` (`cx.request_viewport(...)`)
  - `src/pages/session/reading.rs:412` (`cx.request_viewport(...)`)
  - `src/pages/session/reading.rs:1205` (`cx.request_viewport(...)`)
  - `src/pages/session/transcript/inline.rs:23` (`RenderObject`, `RenderTree`, `LayoutCx`, `PaintCx`, `IntrinsicCx`)
  - `src/pages/session/transcript/inline.rs:405` (`impl RenderObject for RenderMeasureHistoryRow`)
  - `src/pages/session/transcript/rows.rs:23` (`use rtwk_render::HitTestResult`)
  - `src/pages/session/transcript/rows.rs:2209` (`cx.request_viewport(...)`)
  - `src/pages/session/transcript/selection.rs:21` (`RenderExcludeSelection`)
  - `src/pages/session/transcript/selection.rs:32` (`use rtwk_render::HitTestResult`)
  - `src/pages/session/transcript/selection.rs:312` (`cx.request_viewport(...)`)
  - `src/pages/session/transcript/selection.rs:557` (`cx.request_viewport(...)`)
  - `src/pages/session/transcript/selection.rs:576` (`tree.get::<RenderExcludeSelection>(id)`)
  - `src/pages/session/transcript/selection.rs:579` (`text.selectable_range_in(tree, id, x, y)`)
  - `src/widgets/adaptive_row.rs:8` (`RenderObject`)
  - `src/widgets/adaptive_row.rs:78` (`impl RenderObject for RenderAdaptive`)
  - `src/widgets/adaptive_row.rs:311` (`impl RenderObject for RenderAdaptiveRow`)
  *(Note: `HitTestResult::new()` is called inside the `request_viewport` closures at `src/pages/session/transcript/rows.rs:2216` and `src/pages/session/transcript/selection.rs:566`, whose `use rtwk_render::HitTestResult` imports at `:23` and `:32` are counted above under `rtwk_render::`; public `rtwk::render::break_lines` calls in `src/pages/session/cells/exec/display.rs:20,117` and `src/sheets/approvals/questions/measure.rs:6,35` are excluded as text-wrapping helpers, whereas direct `rtwk_render::objects::text::TextPainter` imports are counted.)*

**Reproducible command:**
```bash
python3 -I /tmp/sp_simplicity_legacy.py
# Self-contained git grep over the Session Page UI scope (production lines):
git grep -n -E 'add_post_frame_callback|local_sender|set_on_key_event|Rc<RefCell|Cell<|rtwk_core::|rtwk_render::|request_viewport|impl RenderObject|RenderExcludeSelection|selectable_range_in' \
  codex-rs/tui-rtwk/src/pages/session/ codex-rs/tui-rtwk/src/sheets/approvals/ \
  codex-rs/tui-rtwk/src/features/{side,async_questions}/ \
  codex-rs/tui-rtwk/src/widgets/{directives,status_line,composer_sparkle,adaptive_row,markdown,url_text}*
```

---

## 6. Where the Port Is Still Big (10 Largest Files at HEAD in Scope)

Ranked by production LOC (comments, blanks, and `#[cfg(test)]` excluded) across the Session Page UI scope at `ff799fc3c`:

| # | File (`codex-rs/tui-rtwk/...`) | Prod LOC (was `ad69689d3`) | Classification & Reason |
|---:|---|---:|---|
| 1 | `src/pages/session/reading.rs` | **2,575** (0) | **App infrastructure (replaceable by rtwk composition):** concentrates 7 reading modes (`Find`, `Select`, `Copy`, `Activity`, `Browse`, `Range`, `Detailed`) into one `ModeActions` + `ModeKeys` hub with custom layer/repeat/fallthrough plumbing, `side_pane::single` forwarding, and 3 `request_viewport` calls instead of independent per-mode widgets. |
| 2 | `src/pages/session/transcript/rows.rs` | **2,114** (0) | **rtwk gaps (`G-new-markdown-text`, `G-new-sel-lines`, `G-new-find-room-text`, `G-new-transcript-tab-stops`):** ~1,400 lines re-project every cell kind into plain text (`Reading`) for offscreen `ListView::region_text` (Find/Select/Copy of unmounted items) and link-span hit-testing (`request_viewport` at L2209). |
| 3 | `src/sheets/approvals/questions/mod.rs` | **1,801** (1,273) | **Codex-specific logic + app infrastructure:** implements the inline multi-question editor replacing the composer (per-question draft/Vim/history slots, Markdown body, options list + Other input, validation), mixed with `SavedAnswers(Rc<RefCell>)` and manual `QuestionKeyIntent` routing. |
| 4 | `src/pages/session/transcript/select.rs` | **1,786** (1,077) | **rtwk gaps (`G-new-sel-visual-caret`, `G-new-sel-display-rows`, `G-new-table-selection`, `G-new-sel-reveal`):** builds an app-side Vim visual-mode caret, wrapped-line vertical probing, Markdown table-grid cell selection, and `Rc<RefCell<SelectInner>>` mirror over `SelectionArea`. |
| 5 | `src/pages/session/side_pane.rs` | **1,425** (1,139) | **Codex-specific logic + app infrastructure:** orchestrates dual retained `SessionPage` panes, chooser/document tabs, resize/zoom/hide, and close confirmation, while still retaining custom `claims_key`/`single`/`chords` key coordination instead of workspace-scoped `Shortcuts`/`Actions`. |
| 6 | `src/pages/session/strings.rs` | **1,180** (1,151) | **Codex-specific logic (ADR-010 l10n):** static typed `const` English string tables for byte-for-byte oracle parity; data, not UI infrastructure or an rtwk gap. |
| 7 | `src/pages/session/composer/box_.rs` | **1,054** (0) | **App infrastructure (partly replaceable) + rtwk gap (`G-new-composer-wheel`):** wraps one `TextArea` in an 11-layer `EditingKeys` stack (`Keys::stack`), custom `BurstHost`, `OverflowArrows`, and `TypingNote` framing. |
| 8 | `src/pages/session/composer/draft/mod.rs` | **967** (0; moved from `widgets/composer_draft.rs`) | **Codex-specific logic:** implements atomic paste/image/mention placeholders (now on `TextArea::caret_stops` after `G12` landed), kill ring/yank, `!` shell mode, and startup confirmation over `RefCell`/`Cell` state. |
| 9 | `src/pages/session/composer/popups.rs` | **894** (0) | **Codex-specific logic (app code by decision; historical `G68` record, `G69`/`G70` closed):** implements in-layout `/`-command, `$`-skill, and `@`-mention popups (`SlashController`, `MentionController`, `PopupKeys` over `EditingKeys`) as app code by decision (`rtwk-gaps.md` `G68`, not a gap waiting for rtwk), driving core's `CommandPopup` and `MentionSession`. |
| 10 | `src/pages/session/composer/vim.rs` | **869** (621) | **Codex-specific logic + rtwk gaps (`G-new-undo-group`, `G65`):** drives `core::kit::vim` over `TextEditingController`, keeping app-side transaction-grouped `RefCell<UndoHistory>` snapshots (`G-new-undo-group`) and logical-line motion workarounds (`G65`). |

*(These 10 files alone account for **14,665 prod LOC — 24.1%** of the entire 60,971-LOC Session Page UI scope.)*

**Reproducible command:**
```bash
python3 -I /tmp/sp_simplicity_all.py  # prints Measure 6 ranked top 12
```

---

## Verdict

**Is the Session Page simpler on rtwk?**
**Architecturally yes — measurably cleaner in ownership, reactivity, and local change cost — but in code size and peer coupling, not yet.**

- **Where it genuinely got simpler:**
  - The central mutable hub is gone: `ChatWidget` (99 files in oracle) and `ChatState` (38 files in `ad69689d3`) shrank to `SessionPageScope` (2 files, 0 `ChatMsg`, 0 `held<T>` registries).
  - Imperative escape hatches were nearly eliminated: `add_post_frame_callback` (24 → 0), `local_sender` (46 → 0), `set_on_key_event` (13 → 0), `Rc<RefCell` (25 → 5), `Cell<` (49 → 5), and `RefCell<` fields (71 → 14) were replaced by 74 reactive `ValueNotifier`/`ChangeNotifier` fields and declarative `Shortcuts`/`Actions`/`EditingKeys`.
  - Adding a **footer indicator** now meets `architecture.md`'s target (*one self-selecting widget + one line in `live_modes`*, 0 hub edits), and adding a **guarded or leader page shortcut** dropped from 4–5 files / ~40–70 lines of imperative routing to 3 files / ~8–12 declarative lines.
- **Where it did NOT get simpler (and why):**
  - **Code size moved the wrong way overall:** although the architectural switch itself (`ad69689d3` → `f6fc5463e`) trimmed Session UI by −2,919 LOC (−5.6%), subsequent parity waves (`f6fc5463e` → `ff799fc3c`) added +11,697 LOC. At HEAD, Session Page UI is **60,971 LOC (52.3% of oracle)**, Session UI+Core is **76,059 LOC (65.3% of oracle)**, and the full port is **213,363 LOC (92.7% of oracle)** — up from **87.3%** at `ad69689d3` and far above the ~25% guide in `architecture.md`.
  - **Peer coupling did not drop:** hub imports disappeared, but peer-module edges among the 5 components grew from 18 → 26 (`footer` 3 → 9, `composer` 3 → 5, `transcript` 1 → 3), and a new transcript mode still requires editing 5–6 files because `reading.rs` (2,575 LOC) centralizes all 7 reading modes.

### Three Biggest Remaining Reserves **(LOC savings are judgements)**

1. **Transcript reading hub, offscreen text projection, and custom select caret (`reading.rs` 2,575 + `transcript/rows.rs` 2,114 + `transcript/select.rs` 1,786 = 6,475 LOC; reserve ~3,500–4,500 LOC):**
   Split `reading.rs` into self-contained per-mode widgets (removing `side_pane` and `composer::chords` coupling) and close the rtwk transcript/selection gaps (`G-new-markdown-text`, `G-new-sel-lines`, `G-new-find-room-text`, `G-new-sel-visual-caret`, `G-new-sel-display-rows`, `G-new-table-selection`, `G-new-press-blank`) that force the app to re-project unmounted cells to plain text and re-implement keyboard/table selection and viewport hit-testing.
2. **Composer + popups + Vim layer stack (10,513 LOC UI / 16,423 LOC UI+Core = 103.9% of oracle; reserve ~3,000–4,500 LOC):**
   The composer stack now exceeds the oracle when core `kit/` is included. Collapse redundant layers in `composer/box_.rs` (1,054) and `composer/edit_keys.rs` (615), simplify the app-owned `SlashController`/`MentionController`/`PopupKeys` boilerplate in `composer/popups.rs` (894, kept in app code by `G68` decision rather than waiting on rtwk), and shrink the 2×-oracle Vim stack (`composer/vim.rs` 869 + `core/kit/vim`) once `G-new-undo-group` and `G65` land.
3. **Approvals/questions sheets, per-cell boilerplate, and the Core feature/screen framework (Approvals+questions UI+Core = 9,100 LOC = 120.1% of oracle; `cells/` = 10,851 LOC; `core/src/{features,screens}` ≈ 45k LOC; reserve ~3,000–5,000 LOC in Session scope and the primary lever to move the whole crate from 92.7% toward `architecture.md`'s 50% → 30% path):**
   Decompose `sheets/approvals/questions/mod.rs` (1,801) and eliminate duplicated approval/question state between `core/screens/approvals` and `sheets/approvals/`, consolidate repetitive `cells/` view wrappers, and continue shrinking the `core/src/features/` framework (which sits untouched outside the Session UI refactor and accounts for why whole-crate LOC stays at 92.7%).
