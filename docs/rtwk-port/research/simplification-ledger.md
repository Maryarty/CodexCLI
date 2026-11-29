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
| **итого** | | **−585** | | | удержаний 4 → 2 (M1 сильное, M2 слабое — как В1) | |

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
