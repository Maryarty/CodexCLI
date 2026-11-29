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
