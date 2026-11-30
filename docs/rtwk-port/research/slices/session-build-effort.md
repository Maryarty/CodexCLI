# session-build-effort: build не пишет состояние, один владелец effort-анимации, глиф обычным `Text` (tm `session-build-effort`)

## 1. Design (written before the first edit)

Как бы я написал это с нуля на rtwk (Flutter-способ), а не «как перенести механизм эталона»:

- **Запись в sparkle (§5.1).** `Sparkle` — уже `StatefulWidget` вокруг composer. Входы `know` (флаги команд, команды
  тарифов, режим shell) становятся его полями (`PartialEq`), а `know` вызывают `init_state` и `did_update_widget`
  его `State` — как Flutter пишет «значение, пришедшее от родителя» (`didUpdateWidget`). `tell` в `frame.rs` их
  больше не пишет; `build` страницы собирает вход и ничего не меняет.
- **Правило build (§5.1).** `tests/rules/build_purity.rs`: тело `fn build`/`fn view` в `src/` не вызывает `.set(`,
  `.borrow_mut(`, `.know(`, `.forward(`, `.stop(` и мутаторов контроллеров (`.set_value(`, `.animate_to(`,
  `.jump_to(`, `.set_duration(`). Найденное сегодня в чужих файлах — храповик `build_purity_ratchets.txt` (формат
  `holes_ratchets.txt`: `ratchet <rule> <file> <count>`): число только падает. Своё (effort, sparkle) — исправлено.
- **Один владелец effort-запуска (§5.2/4.4).** `Effort { signal, child }` — `StatefulWidget` над телом нижней
  панели (`overlay::view`). Его `State` владеет одним `AnimationController` (`init_state`, `dispose`) и решает о запуске
  в `did_update_widget(old, w)` чистой функцией `seen(&old.signal, &w.signal)` (то, что делал `Watch`, — функция двух
  значений, состояния у неё нет). Результат отдаёт вниз `Provider::value(Play { tier, run, clock })`
  (`update_should_notify`): `Play` — значение, часы — тот же контроллер.
- **Три потребителя без своих часов и без записи.** `Aura` и `Prompt` — `stateless eq`: `Provider::maybe_of` +
  `AnimatedBuilder` над общим контроллером; кадры — чистые функции `elapsed` (как и были). `StatusLine` остаётся
  `StatefulWidget` только ради `previous` (строка до смены): `did_update_widget(old, w)` берёт `old.spans`, когда
  `w.play.run` стала новой, — как `AnimatedSwitcher`. `StatusTransition` с собственными часами и `on_done` уходит;
  отладочным записям (`effort_transition_*`, `effort_ignition_*`) нужен один маленький `Demo` с часами.
- **Глиф (§5.6).** `tier_prompt` — `Padding(Text::rich([Span::styled(glyph, glyph_style(.., mode)]))`, режим цвета
  читается в `build` как `Provider::<ColorMode>::maybe_of(cx, true)` (так же читает тема, `theme.rs:119`).
  `GlyphPaint`, `CustomPaint` и `CellPainter` глифа удаляются; `entry_prompt` берёт ту же функцию.
- **Фокус/клавиши/ввод** не затронуты: `Aura` по-прежнему всегда оборачивает `child` (`AnimatedBuilder::child`), чтобы
  элемент composer и его фокус не пересоздавались.
- **Почему не `did_change_dependencies`.** rtwk не зовёт его, если состояние и так грязное в этом кадре
  (`tests/provider/select.rs`, «not told either (it builds anyway)»); страница Chat перестраивается почти всегда вместе
  с событием effort. Значение приходит параметром родителя, а `did_update_widget` зовётся при любой смене параметра.

## 2. Result

Tests: rules 194 of 194 pass (2 new); pages `chat_status | footer | effort | composer | sparkle` 260 of 260 pass
(1 new); oracle filter 531 run, 475 pass, 56 red which are the same 56 as on the base (no new reds), 0 n/a, no new
pending, no gap rows. Base `d60822eb6` (branch point `27add5efb`).

### 2.1 §5.1: `build` writes no `sparkle.know`

- `ChatState::tell` (`frame.rs`) no longer calls `w.ui.sparkle.know(..)`; it keeps its other two writes (see §4).
- `Frame::commands()` (new, `frame.rs`) is a pure function of `drawn`/`thread`/`daybreak`: the flags with
  `service_tier_commands_enabled` and the daybreak description, and the tiers. `bottom.rs` passes them to `Sparkle`
  as fields (`flags`, `tiers`, `shell`, all `PartialEq`).
- `Sparkle`'s `State` calls `know(..)` in `init_state` and in `did_update_widget`. Equal widgets are not updated, so
  the write happens exactly when an input changed (it did on every page build before).
- The pure `know` signature is kept: `tests/unit/widgets/composer_sparkle.rs` calls it as before.

### 2.2 §5.2/4.4: one launch owner of the effort run (`footer/effort.rs`)

Before: three `Watch` (a `Cell` triple each, called from the three `build`s: `StatusLineState`, `AuraState`,
`PromptState`) decided the run independently, three clocks, `StatusTransition` with a fourth clock and an `on_done`
message back to the line, and `StatusLineState` kept `last`/`play` in `RefCell`s that `build` wrote.

After:
- `Effort { signal, child }` (`StatefulWidget`, over the bottom pane in `overlay::view`) owns the one
  `AnimationController` (`init_state`, `dispose`), the run number and the last look. `did_update_widget(old, w)`
  asks `seen(&old.signal, &w.signal)` (a pure function; the baseline is "the first value" = `init_state` decides
  nothing, and "the thread's first settings" = `known` turning true) and starts (`forward(Some(0.0))`) or stops the
  clock. `build` tells the parts `Provider::value(Play { tier, run, clock })` (`update_should_notify`).
- `Aura`, `Prompt`: `StatelessWidget`, `play_of(cx)` + `AnimatedBuilder` over the shared clock. `Aura` still
  always wraps `child`, so the composer keeps its element and focus.
- `StatusLine`: still stateful, only for `previous` (the line before the change), taken in `did_update_widget` from
  `old.spans` when the run number changes (as `AnimatedSwitcher` takes its old child); when the clock reaches the
  end it draws the wrapped items again (no `on_done` round trip).
- Debug entries: one `Demo(Show)` with its own clock (it replaces `StatusTransition` as used by the entries and the
  old inline `Demo` of the ignition entry); `entry_prompt` calls the same `tier_glyph` as the real prompt.

### 2.3 §5.6: the prompt glyph is a `Text`

`tier_glyph` = `Text::rich([Span::styled(glyph, glyph_style(tier, charge, colors, mode))])`; `mode` is read in
`build` by `Provider::<ColorMode>::maybe_of(cx, true)` (the theme reads it the same way). `GlyphPaint`, its
`CellPainter`, and the `CustomPaint` of the glyph are gone. Cells checked A/B against the base in all four color
modes (probe run on base and on the branch, 2 tiers x 14 frames x 4 modes, fg/bg/modifier of the glyph cell):
identical except the glyph cell's background at the very first frame, which is the band's tint and depends on the
random look (`Look::random` is a `RandomState` pick per run). The new test
`chat_status::the_prompt_glyph_takes_its_accent_in_each_color_mode` fixes the four modes and both tiers.

## 3. Entities and production lines (non-test, `effort.rs` up to `#[cfg(test)]`)

| | before | after |
|---|---|---|
| `impl State for` in `effort.rs` | 5 (StatusTransition, StatusLine, Aura, Prompt, Demo) | 3 (Effort, StatusLine, Demo) |
| `AnimationController::new` | 4 | 2 (the owner, the debug `Demo`) |
| `Cell`/`RefCell` fields | 8 | 0 |
| writers (`.set/.borrow_mut/.forward/.stop/.set_duration`) in the file | 17, in `build` | 3, in `init_state` / `did_update_widget` |
| `Watch`, `StatusTransition` (+State, Msg), `LineMsg`, `GlyphPaint`, `Flight`, `AuraState`, `PromptState`, `StatusLineState.watch/last/play`, `ChargedPrompt` | present | deleted |
| added | | `Effort`, `EffortState`, `Play`, `Run`, `seen`, `play_of`, `color_mode_of`, `elapsed`, `tier_glyph`, `Show`, `Demo`, `Frame::commands` |

Production lines (before -> after): `effort.rs` 1084 -> 1040 (-44), `sparkle.rs` 342 -> 352 (+10: the three
fields and the two calls), `status_rows.rs` 136 -> 139, `frame.rs` 201 -> 207 (`commands()` moved out of `tell`, which
shrank by 6), `bottom.rs` 333 -> 337, `overlay.rs` 160 -> 169 (the owner over the body). Net -12 production lines;
the gain is in what a reader must hold (one owner, no `Cell`/`RefCell`, no writes in `build` in these files), not
in the line count: the doc comment of the owner (13 lines) and `Show`/`Demo` are the lines that stayed.

## 4. The build rule (`tests/rules/build_purity.rs`)

The body of `fn build` and `fn view` in `src/` (a closure inside it is the body's too, a `#[cfg(test)] mod` is
out) calls none of `.set(`, `.borrow_mut(`, `.know(`, `.forward(`, `.stop(`, `.set_value(`, `.animate_to(`,
`.jump_to(`, `.set_duration(`. By the method's name, not its type. `the_build_scan_bites` shows each writer is
counted and that handlers, strings, comments, test modules and declarations are not. The files that still violate
are in `tests/rules/build_purity_ratchets.txt` (`holes_ratchets.txt` format: the count only goes down), 39 calls in
15 files, each file with its kind and reason:

- **handler** (a closure written in `build` that runs later: a focus event, a paste, a scroll notification, a key):
  `terminal_effects.rs` 1, `feedback/note.rs` (paste) , `settings/setup.rs` 1, `transcript/selection.rs` 1,
  `transcript/sheet.rs` 1, `sheets/pets/mod.rs` (scroll), `widgets/session_list.rs` 1. Not writes of the build; they
  stay until the closure is a method of the `State`.
- **layout** (the closure of a `LayoutBuilder`/`ListenableBuilder`): `feedback/note.rs` 2 (page and extent),
  `bedrock.rs` 1 (marked row), `sheets/pets/mod.rs` 1 (more below).
- **memo** (a real write while building: a cell the key handler reads, or a cache): `features/prompt.rs` 1,
  `session/banners.rs` 1, `cells/citation.rs` 1, `composer/alone.rs` 3, `transcript_pane.rs` 17, `sheets/presenter.rs`
  2, `widgets/picker/mod.rs` 3. Not fixed here: each file belongs to another slice (the pane, the picker, the
  presenter), and several are the pattern R7 names (derived values computed, not synchronized). The ratchet is what
  makes them visible and keeps the number from growing.

Not seen by a scan by name (a method called from `build`): `ChatState::tell` (`frame.rs`: the keymap cell and the
control's cell, read by the key handler between builds) and `Sparkle::verdict` (`sparkle.rs`: `offer`, `settle`,
`stop_visible` and the timers). **Both are gone (r2-build-purity, 2026-11-30):** the keymap is told by the page's
`did_change_dependencies`, the control's chord by the leaf `ControlChord` (`frame.rs`, a `StatefulWidget` that sets its
cell in `init_state`/`did_update_widget`), the sparkle's verdict by `SparkleState::judge` (`init_state`,
`did_change_dependencies`, `did_update_widget` on changed inputs, and the tick). The scan stays a diagnostic; the
guarantee is `tests/pages/build_repeat.rs` (rebuild every element with no input and no time; frame, host, model and
controllers must not move).

## 5. Tests and their origin

- `effort.rs` unit tests `a_baseline_a_repeat_and_a_lowering_do_not_replay` -> `a_repeat_and_a_lowering_do_not_replay` and
  `a_restored_thread_and_reduced_motion_start_nothing`: same oracle cases (`chat_composer_effort_tests.rs`
  `effort_composer_baseline_repeat_and_lowering_do_not_replay`, `..._restored_baseline_and_reduced_motion_do_not_start`),
  rewritten from `Watch::observe(&signal)` calls to `seen(&old, &new)`. The baseline case ("the first value seen")
  is no longer a case of the function: it is `init_state`, which decides nothing (the pages test
  `a_baseline_a_lowering_and_reduced_motion_play_nothing` covers it end to end).
- `tests/pages/chat_status.rs`: the four existing effort tests are untouched and pass; added
  `the_prompt_glyph_takes_its_accent_in_each_color_mode` (new here, §5.6; also checks that the status line's
  transition and the glyph are one run).
- `tests/rules/build_purity.rs`: new (`build_writes_nothing_beyond_the_ratchet`, `the_build_scan_bites`).
- `tests/unit/widgets/composer_sparkle.rs`: untouched.

## 6. Checks

- `acargo clippy --workspace --all-targets -- -D warnings`: clean (rerun for `-p codex-tui-rtwk` after the last test).
- `--test rules`: 194 of 194 pass (R15 caught a helper named `wrapped`; it is `items` now).
- `--test pages -E 'chat_status | footer | effort | composer | sparkle'`: 260 of 260 pass.
- Oracle `binary(oracle) & (footer | effort | sparkle | composer | status_line) | guards::`: 531 run, 475 pass,
  56 fail; the same 56 fail on the base before any edit (`/tmp/baseline_fail.txt`: `PENDING[...]` gaps such as
  `pane_footer_2::footer_snapshots`); `comm` of the two sorted lists is empty both ways: no new reds. All 21 oracle
  tests of the `effort` filter, among them `pane_footer_1::effort_transition_*` and `pane_footer_2::effort_ignition_*`,
  pass.
- `tools/rtwk-port/fmt-all.sh`: applied.
