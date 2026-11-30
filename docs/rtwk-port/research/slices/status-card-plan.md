# status-card-plan: the /status card as one plan of the width, three readers

## Design (before the code)

- Widgets, controllers: nothing new. The card stays a `StatelessWidget` over a `LayoutBuilder`
  (`StatusCell`, as now); inside, `Column` / `Padding` / `Grid` (label track `content`, value track
  `fr(1)`, `GridPlacement::span(1, 2)` for a paragraph) / `Text::rich` / `SizedBox`. No rtwk change.
- State owner: none. The card is a function of the snapshot, the held usage figure, the strings and
  the width; `StatusCell` holds no state, `Interest` still asks the feature for the usage.
- One plain function `plan(width, &Facts) -> Plan` (new `status/plan.rs`). It takes every choice the
  width makes once: the indent, rows or paragraphs, the label track's room, the bar or the share
  alone, the reset beside or under. `Plan` is a list of lines: `Blank`, `Text`, `Row { label,
  value lines }`, `Paragraph`.
- Three readers of the plan, each a loop over `lines`, none of them measures: `Plan::widget` (the
  tree), `Plan::texts` (the strings of those `Text`s in the order of the tree, what the transcript
  keeps for an item that is not mounted), `Plan::copy_text` (the plan at `i32::MAX` through core's
  `text_table`, the oracle's `copy_text`).
- The bar is a span of the first value line (core's `text_progress_bar`), as the oracle's is: the
  selection and the copy have it. `bar.rs` (a `CustomPaint`) goes.
- Selection, focus, keys: untouched (`SelectionArea` over the transcript selects the `Text`s).

## Result

- Production LOC (status/): `cell.rs` 656 -> 293, `bar.rs` 53 -> 0, `plan.rs` new 304: 709 -> 597, -112.
  The three layout mirrors (`texts` 61 + `export_text` 75 + `bar::text` 6 + the widget-side
  `sheet`/`tracks`/`labelled`/`flowing`/`value_cell`/`window`/`window_spans`) are one `plan()`
  (`window`, `overflows`, `paragraph` are its helpers) and three loops: `widget` 36, `texts` 17,
  `copy_text` 15.
- Removed: `bar.rs` (`CustomPaint` + `CellPainter` `Bar`, `bar::text`), `sheet`, `tracks`, `labelled`,
  `flowing`, `value_cell`, `window_spans`, `span_text`, the second `Look` literal in each of `texts` and
  `export_text` (now `Look::plain`). Added: `Plan`, `Line`, `Facts`, `plan()`, `Look::plain`.
  No new trait, registry or mechanism; rtwk untouched.
- Behaviour change, deliberate: the limit's bar is a span of its row's `Text`, as the oracle's is
  (`render_limit_progress_bar` is a span of the drawn line). The cells are the same (default pen); a
  selection over the mounted card now has the bar, as `copy_text` of the oracle does. Before, the
  painted bar was in no selection and the first value line began with a space.
- Not fixed (task item 4): a mouse selection of one row copies the label and the value as two lines,
  the oracle the drawn line. It needs `Text::continuation_indent` (rtwk main bb9106c4c), not in the
  pin: a repin question, not a gap.
- Tests, origin: `cells::text_contract::status_and_review_nodes_agree_in_wide_and_flowing_layouts`
  (existing, extended from widths 80, 12 to 80, 44, 30, 12 and asserts the bar is in the texts at 80
  only): the mounted `Text`s equal the plan's texts. Copy text: oracle `copy` shard, same reds as base.
- Checks: rules 192/192; screens `status|copy|cells::` 185/185; pages status/text_contract 61/61;
  oracle `binary(oracle) & (test(status) | test(copy))`: 28 reds, the same 28 as base 27add5efb
  (diff of the FAIL lists is empty); clippy workspace clean.
