# Накопительный отчёт упрощения Core+Session

План: `core-session-simplification-plan-2026-11-29.md`. Строка добавляется после каждого влитого шага. Цифры
проверены архитектором на точном merge HEAD.

Метрики (человек, 2026-11-29):
- production LOC: `git diff --numstat` по не-тестовым файлам `codex-rs/tui-rtwk`, комментарии включены;
- дополнительная инфраструктура функции: сколько мест пишет новая функция. Общий вход ADR-003
  (Handler → emit → Intent → AppEv → apply_intent) сюда не входит и не сокращается.

| шаг | merge | production | тесты | инфраструктура функции | механизмы | ADR |
|---|---|---|---|---|---|---|
| 1. пилот /rename | eaf25ecc7 (ff) | +186 / −170 = **+16** | 3 port-теста удалены, 1 oracle-тест исправлен под эталон | двери /rename 9 → 8 | удержаний очереди 4 → 3 (M3 `naming.prompts` удалён) | ADR-003 |
| 2. очередь | d60822eb6 | +331 / −932 = **−601** | +166 / −252 = −86 | сильный диалог 19 → 14 мест (`modal.rs` 10 → 5); слабый 0 | удержаний 3 → 2 (M0 фазы model picker удалены; `ModalReceipt` удалён) | ADR-003, ADR-002 |
| 3. раунд 1 | e71813034 (octopus) | typed /model +1/−3 = **−2**; /status +345/−457 = **−112**; build/effort +390/−398 = **−8** (агент заявил −12; по метрике отчёта −8) | +276 / −3 (новый oracle-тест typed /model, chat_status, правило build_purity + ratchet 39 вызовов) | — | записей состояния в effort.rs 17 → 3, все вне build; `bar.rs` удалён (один план карточки /status) | ADR-002, ADR-003 |
| 4. раунд 2 | 2af311fc7 (ff на проверенный кандидат) | R1 /ps −43; R2 пять команд −101; R3 мёртвые хуки −507 (без встроенных `#[cfg(test)]` −343); ThreadCx −134 (≈ −85); R4 screens/ −359; R5 host feeds −2; build purity +66; всего +582/−1662 = **−1080** (без встроенных тестов ≈ −868) | +505 / −207 (10 тестов повторного build, тесты очереди /ps /mcp /diff /daemon /feedback /sandbox) | /ps 15 → 6 мест; методов `Feature` 31 → 25; `ThreadCx` удалён | `screen_list!` −3 каталога; `host_feed_list!` удалён; паритет очереди: 4 команды больше не стоят | ADR-012, ADR-003 |
| **итого** | | **−1787** (без встроенных тестов ≈ −1575) | | | удержаний 4 → 2 | |

## Шаг 2: решения и покрытие

- `ModalKind` сохраняется: это стадия запроса данными, до выдачи seq (человек: типы ради формального
  сокращения не объединять).
- Сильные виды по эталону: Copy, Preset, Permissions, Model. Слабые: StatusLine, Apps, Rename.
- **Решение без аналога в эталоне** (человек, 2026-11-29). Model picker из очереди закрывается, когда его
  тред уходит с экрана. В другой тред ничего не применяется, очередь идёт дальше в своём треде. Тест:
  `oracle::chat_commands_2::queued_model_picker_does_not_apply_to_a_newly_resumed_thread`.
- Покрытие трёх удалённых core-тестов (сверено архитектором):
  - `a_status_line_modal_cannot_save_ids_from_other_settings` — отмена/сохранение и выпуск очереди:
    `oracle::chat_commands_2::status_line_editor_releases_queued_input_after_save_or_cancel` (enter/esc,
    из очереди и набранный, число записей конфига). Проверку «id чужих настроек» (`StatusLineChoice::new`)
    придумал порт, и удалена она вместе с типом: редактор предлагает только известные поля.
  - `a_queued_bare_rename_holds_the_queue_until_its_dialog_closes` — эталон:
    `oracle::chat_commands_2::queued_bare_rename_drains_next_input_after_name_update`. «Hold завершается
    один раз» — общее свойство M1, оно покрыто `core/tests/queue.rs::only_the_matching_picker_close_releases_the_queue_in_each_event_order` (повторный `ModalFinished` первого и второго picker ничего не выпускает).
  - `a_rename_dialog_left_open_by_a_thread_switch_still_releases_its_queue` — `pages::rename_queue`.
- Остаётся: `parity-typed-model-hold` — набранный `/model` должен держать очередь (эталон
  `slash_dispatch.rs:377`).

## Раунд 1: проверка merge HEAD e71813034 (архитектор, 2026-11-30)

rules 194/194, core 2209/2209, port 2353/2353, полный oracle 2347/2748 против базы 27add5efb 2346/2747:
набор красных совпадает (401), новый тест `typed_model_picker_holds_the_queue_until_cancel_or_the_settings_acknowledgement` зелёный.
Сканер `build_purity` — диагностика, не гарантия (решение человека 2026-11-30): не видит `Chat::tell`,
`Sparkle::verdict`; поведенческие тесты повторного build — задача `r2-build-purity`.

## Раунд 2: проверка (архитектор, 2026-11-30)

Кандидат `codex/r2-candidate` = все ветки раунда; claude/tui-rtwk перемотан на него (тот же коммит).
rules 194, core 2200, port 2368, полный oracle 2347/2748 = база, clippy `-D warnings` чист.
- Удалённые core-тесты — пробы удалённых хуков (wake, user_message, settled, порядок хуков, start_said);
  требований эталона среди них нет.
- R4: превью выключенного питомца — «Terminal pets disabled» сразу, как эталон `chatwidget/pets.rs:298`
  (исправление паритета внутри рефакторинга — нарушение правила разделения, отмечено).
- R4: порт-тест `every_screen_opening_command_names_its_target` исправлен архитектором (7a35183b7).
- build purity: +66 production — цена переноса записей из build; `session_page.rs` уложен в бюджет хабов
  урезанием комментариев (слабое место). Не покрыты: таймер `ChordGuide::build`, `bottom.rs:180`.
