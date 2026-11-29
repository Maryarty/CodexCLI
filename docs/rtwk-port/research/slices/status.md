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
