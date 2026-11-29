# Slice S3: `/status` on rtwk (tm `slice-status`)

Assignment: `core-review-check-2026-11-29.md` §4 plus the human's decision items 3 and 5
(`rename-native-decision-2026-11-29.md`): core holds the domain facts and the IO of the card, the UI
decides every label, row and format. Base `claude/tui-rtwk` d7dedbf47.

## 1. Design (written before the code)

How I would write `/status` from scratch on rtwk: the card is a pure function of the facts at the
moment of the command, drawn by a stateless widget; the only thing that changes after is "the limits
arrived", and that is one fact of the transcript item.

- **Domain (core).** `Item::Status { snapshot: Rc<StatusSnapshot>, request: Option<u64> }`.
  `StatusSnapshot` is raw data: version, model (catalog name and slug), reasoning, provider,
  directory, permission facts, instruction sources, account, thread name and session id, tokens,
  context, limit snapshots with `now` and the UTC offset. ONE function (`app/session.rs`
  `status_snapshot`) reads it from the owners: config facts, account and catalog, the thread's slots,
  `rate_snapshots`. `refreshing` is no stored field: it is `request.is_some()`.
- **Completion.** `/status` asks `ReadRateLimits` with the ticket as before. The answer installs
  into `RateLimitStore` its normal way; the card of ITS `request` is completed by a plain
  `ThreadEv::StatusRefreshed { request, limits }` (one arm in `threads::apply_ev`, replacing the
  `if let ScreenThreadEv::Status(Refreshed)` branch inside the generic `Screen` arm and the
  screen-level event). A stale answer finds no card waiting for its request and changes nothing.
- **UI.** `StatusCell` stays a `StatelessWidget` over `LayoutBuilder` (the width picks the spelling)
  and `Grid` (label track `content`, value track `fr`), `Text`/`Text::rich`, `Column`/`Row`,
  `CustomPaint` only for the limit bar (gap G40), `select::<FeatureStates, ..>` for the thread-usage
  figure and `Interest` for its ask. Nothing is subscribed that the card does not draw.
- **Where the words are decided.** Every label type that lived in core (`RowLabel`, `RowValue`,
  `CreditsText`, `Row`, `Data`, `ApprovalLabel`, `SandboxText`, `PermissionsLabel`, `PlanLabel`,
  `ModelDetail`, `SpendUsed`, `model_details`, `directory_text`, `agents_summary`, `compose.rs`) is
  gone from core. The UI computes the text of a row straight from the data, with the templates of
  `strings.rs` (ADR-010): there is no typed label in between.
- **State owners.** Core: the snapshot (the item's, immutable) and `request` (the wait). UI: none
  (the card is stateless; the width and the figure are read at build). No new universal mechanism,
  no macro, no `Feature`.
- **Not done on purpose.** `chat::ThreadPart` stays where it is (the snapshot reads its fields);
  `RateLimitStore`, the RPC, the ticket and the epoch are unchanged; `/rename`'s title mechanics are
  not carried (decision item 3).

## 2. What changed

- **Core** (`core/src/screens/status/`): `snapshot.rs` is the facts of one `/status` (`StatusSnapshot`,
  `Permissions`, `Account`, `Reasoning`, `Remote`, `SandboxKind`), `limits.rs` the limit data and the stale
  threshold (`STALE_AFTER_SECS`), `helpers.rs` the instruction sources and the reset moment (`reset_time`: the
  chat's banners read it too). `card.rs` (the typed card with its `label()`/`limit_data()` methods) and
  `compose.rs` (`Inputs`, `ThreadFacts`, `compose`) are gone, with eleven label types (`PermissionsLabel`,
  `ApprovalLabel`, `SandboxText`, `ModelDetail`, `PlanLabel`, `RowLabel`, `RowValue`, `CreditsText`,
  `SpendUsed`, `Row`, `Data`).
- **One reader.** `app/session.rs` `status_snapshot(app, thread, backend, number)` is the only place the card's
  facts are read from their owners (config facts, account, catalog, the thread's slots and name,
  `rate_snapshots`). `refreshing` is no field: the card refreshes while `Item::Status.request` is set.
- **Completion.** The answer of `ReadRateLimits` installs into `RateLimitStore` as before; `finish_status_cells`
  then sends `ThreadEv::StatusRefreshed { request, limits }` to the threads that wait for that request, and
  `threads::apply_ev` finishes the one card of that request (`Transcript::finish_status`). A stale answer (an
  account change ended the wait) finds no card and changes nothing. The branch `if let
  ScreenThreadEv::Status(Refreshed)` inside the generic `Screen` arm and the screen event `Refreshed` are gone.
  Ticket and epoch are untouched.
- **UI** (`cells/status/`): `facts.rs` (model details, account, permissions, directory, instruction files),
  `limits.rs` (the limit rows, credits, stale warning), `cell.rs` (the card: `Grid` of rows, the width picks
  the spelling), `strings.rs` (every template, ADR-010). The text of a row comes straight from the data and the
  string table; there is no typed label between them.
- **Seeds.** `refreshing` is a key of the seeded `status_card` event, not of its `limits`
  (`tools/rtwk-port/status-slice/refreshing.py` moved the two `true` and dropped the 31 `false`).
- **Tests.** The oracle's helper tests that returned typed labels read the rows the card draws now
  (`tests/pages/status_card.rs`, 27 tests, named as the oracle's); `core/tests/status.rs` keeps the facts, the
  request/answer rules (`mod live`, `mod rates`) and the reset moment. The property "core has no label type"
  is `core_has_no_label_type` in `tests/rules/layers.rs` (with `the_label_type_scan_bites`): no type under
  `core/src/screens/status*` is named `*Label`, `*Text`, `*Detail`, `*Row`, `*Line`, `*Caption`, `*Heading`,
  `*Prose` and none has a field `label`, `text`, `caption`, `heading`, `details`, `rows`.

## 3. The comparison

`python3 -I tools/rtwk-port/loc/loc.py --files status` (comments and blanks stripped, same rules on both
sides); "before" is `d7dedbf47` measured with the same script.

| | Original (oracle) | Port before | Slice |
|---|---|---|---|
| production LOC of the boundary, without strings | 1966 (the words are inline) | 2698 | **2462** (core 587 for the card, UI 1174 with `usage.rs`/`bar.rs`, the unchanged billing/rates/warnings 701) |
| strings separately (`strings.rs`) | in the 1966 | 633 | **514** |
| plus outside the boundary (reader, transcript accessors, copy wishes) | -- (in the same widgets) | not counted | **+74** vs before (`session.rs` +63, `threads/status.rs` -13, copy +23, `text.rs` +1) |
| total vs before | | 3331 | 2976 + 74 = 3050, **-281 (-8 %)**; the oracle's boundary is 1966 (port 155 %) |
| boundary types (`pub struct`/`enum` of the card's data files) | -- (one `StatusHistoryCell`, label strings built in place) | 30 (11 of them label types, 2 intermediate: `Inputs`, `ThreadFacts`) | **17**, none a label type |
| places the card's facts are read from the owners | 1 (`StatusHistoryCell::new`, behind three wrapper constructors in `status/card.rs`) | 3 (`status_card` gathers `Inputs`/`ThreadFacts`, `StatusCard::compose` reads them again, the card's methods read the data again to make labels) | **1** (`status_snapshot`) |
| steps, command to cell | not counted (the oracle builds the cell where the command runs) | 6 (`status_command`, `status_card`, `compose`, `Item::Status`, `StatusCell` over `limit_data()`/`label()`, `strings`) | **4** (`status_command`, `status_snapshot`, `Item::Status`, `StatusCell` over `facts`/`limits` and `strings`) |
| steps, answer to cell | not counted (`finish_status_rate_limit_refresh` through a `StatusHistoryHandle` per refreshing card) | 6 (`finish_status_cells`, `ThreadEv::Screen(Status(Refreshed))`, the generic `Screen` arm, the special `if let`, `finish_status`, a no-op arm in `status::apply_thread`) | **3** (`finish_status_cells`, `ThreadEv::StatusRefreshed`, `finish_status`) |
| special reducer branches for `/status` in `threads::apply_ev` | 0 | 1 (inside the `Screen` arm) | **0**; one ordinary arm `ThreadEv::StatusRefreshed` (and `ThreadEv` 33 -> 34, ledgered in `hub_budget.txt` as `grew 1 by compose.rs`) |
| state owners | the cell and a `StatusHistoryHandle` list in `chatwidget` (`refreshing_status_outputs`) | 3 (the item's typed card with the `refreshing` flag inside its limits, `RateLimitStore`, the thread's request) | **2** (the item: immutable snapshot and `request`; `RateLimitStore`) |
| parity | -- | 34 `status` shard tests, `chat_status_1..3`, `usage`, `pane_footer_*` | same: no new red. The 14 non-green tests of those shards are `kit::pending` markers that were there before (G48, S16 pager, 0.172 re-pin: `status::status_snapshot_wraps_halfwidth_kana_in_narrow_terminal`, `status::transcript_overlay_remeasures_status_after_rate_limit_refresh`, `usage::resize_keeps_visible_weekly_selection...`, 11 of `pane_footer_*`); core `status`/`limits`/`copy`/`rename_prompt` 147 pass, `tests/pages/status_card.rs` 27 pass, rules 192 pass |

What the numbers say. The label layer did not disappear, it moved: 544 lines left core (card.rs, compose.rs,
the label half of limits.rs and helpers.rs), 308 arrived in the UI (`facts.rs`, `limits.rs`, the changes in
`cell.rs`), and strings lost 119 (the typed-label-to-template mappings are direct now). What disappeared is the
intermediate type for every row (11 label types), the second and third reading of the data, and the special
branch of the reducer. The slice is not 40 % smaller than the first port, as a rewrite of the layer might
promise: the card's rows carry many conditions (what the oracle's `card.rs` and `rate_limits.rs` decide) and the
port needs the same decisions, now in one place instead of two. It stays 1.5 times the oracle for the same
reason that the oracle writes the string where it decides, which ADR-010 forbids here (514 lines of `Strings`).

## 4. Shared files the slice touched

| file | what | kind |
|---|---|---|
| `core/src/threads.rs` | `Item::Status` carries `snapshot`/`request`; `ThreadEv::StatusRefreshed` and its arm; the special branch removed | every new function of this kind (a card that its own RPC answer completes) would touch it; the hub budget line says so |
| `core/src/app.rs` | the seeded `Ev::Card` arm, `finish_status_cells` sends the new event | one-time migration: both places existed, they changed type |
| `core/src/app/session.rs` | `status_command`, `status_limits`, the one reader `status_snapshot` | one-time migration: the command and its reader were here (`status_card`, `card_limits`) |
| `core/src/threads/status.rs` | transcript accessors over the snapshot (`status_at`, `last_status`, `waiting_status`, `finish_status`) | one-time migration: the item type changed |
| `core/src/features/copy/mod.rs`, `src/features/copy/{mod,picker}.rs` | `Wish::Status`/`Source::Status` carry `Rc<StatusSnapshot>` and `refreshing`; the export reads the view's texts | one-time migration: the copy picker's input type changed (it reads the card the view draws, as before) |
| `src/pages/session/cells/text.rs` | passes `request.is_some()` to the card's text export | one-time migration |
| `tests/rules/layers.rs` | `core_has_no_label_type`, `the_label_type_scan_bites` | one-time: the property is general and holds for every later slice, the scan names the status files only |
| `tests/rules/hub_budget.txt` | `ThreadEv 34 grew 1 by compose.rs` | every new function of this kind would touch it (a new hub variant is a ledger line) |
| `tests/oracle/status.rs` | the `kit::na` reasons point at `tests/pages/status_card.rs` | one-time migration |
| `tests/pages/cells.rs`, `core/tests/{status,model,copy}.rs` | type renames, the `refreshing` flag read from `request` | one-time migration |
| 33 `cells/status/fixtures/*.jsonl` | `limits.refreshing` -> `refreshing` of the event | one-time migration (`tools/rtwk-port/status-slice/refreshing.py`) |
| `tools/rtwk-port/loc/features.spec`, `tools/rtwk-port/README.md` | a comment on the boundary; the script's line | one-time |

## 5. Known debt, outside this task

`StatusSnapshot` still copies facts out of `chat::ThreadPart` (`model`, `provider`, `cwd`, `forked_from`,
`mode`): the same debt as `/rename` left (those belong to the conversation, not the chat screen's slot).
`CardFacts` and `CatalogModel` stayed in `screens/status.rs` as the facts the host feeds (they are inputs of the
reader, not of the card). The command and the reader live in `app/session.rs` with the other session
commands; a slice that owned its command would hold them with its data, but the session commands have no
door for that yet (the same as `/rename`'s `SessionIntent::Rename`).
