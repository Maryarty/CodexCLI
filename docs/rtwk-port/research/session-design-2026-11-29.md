# Session на существующем rtwk: дизайн v2, исправленный по ревью человека

Задача tm `session-design-v2`, 2026-11-29. Порт на `c5c00b01a` (claude/tui-rtwk), пин rtwk `5001d2cd9`.
v1 этого файла (задача `app-vs-rtwk-research`) получил ревью «5,6/10, условно отклонено»
(`~/.cache/codexcli/reviews/session-design-review-2026-11-29.md`). Критерий —
architecture.md, «Primary architectural objective»: функция готова, когда проходят её oracle-тесты
**и** она заметно проще реализации эталона.

Код приложения не менялся. К документу приложено то, что нужно для проверки его утверждений:

- счётчик строк `tools/rtwk-port/loc/` (`python3 -I tools/rtwk-port/loc/loc.py`). Все цифры
  ниже взяты из него, если рядом не сказано другое;
- 17 исполняемых доказательств на пине в `codex-rs/tui-rtwk/tests/proto/`. Это отдельный крейт со
  своим workspace, он не является тестовым корнем tui-rtwk и в r4 не сливается. Запуск:
  `cd codex-rs/tui-rtwk/tests/proto && ~/.cache/rtwk/acargo test -q`. Все 17 зелёные.

| Пункт ревью | Где ответ |
|---|---|
| 1 не новый монолит | §3 |
| 2 presentation ≠ interaction | §5 |
| 3 undo по транзакциям | §8 |
| 4–5 правила как свойства, `hubs_only_shrink` | §12 |
| 6 инвентаризация API | §9 |
| 7–8 исполняемые доказательства | §6, §7, §8 (P-K, P-T, P-U) |
| 9–10 аудит частей и каркаса core | §10 |
| 11 счётчик | §1, §2 |
| 12 оценки без пересечений | §11 |
| 13 удержание `ThreadUi` | §4 |
| 14 вертикальные срезы | §13 |
| Required proof | §13, сценарии сравнения в каждом срезе |

## 0. Синтез

1. **Механизмы, на которые опирается дизайн, проверены на пине исполняемо.** Это `Shortcuts`/
   `Actions`/`CallbackAction::enabled`, `EditingKeys`, `active_keys`, аккорды и
   `UnmatchedKeys`, Esc и прерывание, переназначение клавиш, один `SelectableList` через все режимы
   и изменения, undo по транзакциям. Две проверки опровергли v1, и дизайн исправлен:
   - **P-K8.** Меню в фокусе закрывается по клавише, которую не берёт, и возвращает `Ignored`.
     Клавиша идёт к **предкам** меню, а композер — его сосед, поэтому клавиша теряется. План v1
     («`Ignored` после `close()`») не работает. Рабочий путь — меню как слой `EditingKeys`
     композера (P-K9).
   - **P-T6.** Если догрузить историю перед окном, `ListView` сохраняет **индекс**, а не элемент
     вверху. Это пробел P1 (`list-source-anchor`). Обход в приложении — `jump_to_index(+n)`.
   - Положительная находка, **P-T7**: смена представления (compact ↔ detailed) с общими ключами
     элементов оставляет вверху тот же элемент. Сохранять позицию через `Keep`/`KeepRow`/`Restore`
     для этого не нужно.
2. **Цифры по счётчику (production, без тестов и комментариев).**
   - Всё приложение: порт 203 023 против 230 239 у эталона, это **88 %**.
   - Session: 50 483 против 83 803, **60 %**.
   - Два вывода v1 оказались ошибками границ, а не свойством кода:
     - Footer — **90 %**, а не 125 %. v1 не отнёс к эталону sparkle и passive hints композера.
     - Transcript — **108 %**, а не 117 %. v1 не отнёс к эталону pager и Markdown-копию.
   - Ревью право по `/rename`: **212 %** (637 против 300). Без общих с эталоном функций подсказки
     имени выходит 505 строк против 112, **×4,5**. Это цена каркаса фич core (§10).
   - Найдено новое:
     - vim — **211 %** (2 729 против 1 295);
     - элементы ячеек — **95 %** (7 460 против 7 853), хотя рендереры сократились до **23 %**
       (rtwk-rich);
     - `/status` — **169 %**.
   - Редактор показывает, что rtwk даёт там, где его берут как есть: 888 строк против 2 540,
     **35 %**.
3. **«Семантика Codex» больше нигде не служит объяснением без доказательства.** Каждая часть в
   §10 получила замер, место, где лежат строки, и вопрос, на который отвечает её срез.
4. **Порядок изменён.** Каркас (SessionActions/SessionScope/SessionUi/InputPolicy) первым не
   строится. Сначала пять вертикальных срезов (§13): `/rename`, Footer, Markdown Cell, Composer,
   Transcript. Каждый — законченная функция максимально нативно на rtwk, и каждый сравнивается
   на одном сценарии в трёх реализациях. Каркас — то, что срезы покажут общим.
5. **25 % — гипотеза, а не обещание.** Измеримое сокращение механиками пина без пересечений
   (§11) — это −1 340…−2 270 строк Session, то есть 60 % → ≈58 %. Остальное расстояние до 25 %
   лежит в частях, которые этот документ не может доказать без срезов:
   - элементы ячеек;
   - vim;
   - каркас фич;
   - тексты несмонтированных элементов (пробел P2);
   - таблицы строк. Таблицы — 3 240 строк Session; это решение ADR-010, а не сложность Codex.

## 1. Метод

**Счётчик** (`tools/rtwk-port/loc/loc.py`, stdlib, `python3 -I`). Правила для обеих сторон
одинаковые (подробно — в docstring и README):

- строка считается, если после удаления комментариев в ней есть код. Лексер Rust понимает строки,
  raw-строки и вложенные `/* */`;
- тестовый код считается отдельно и не отбрасывается. Это файлы в `tests/`, `test_support/`,
  `fixtures/`, `snapshots/`; файлы `tests.rs`, `*_tests.rs`, `*_test.rs`, `test_*`; элементы под
  `#[cfg(test)]` в production-файле;
- функция — набор glob'ов в `features.spec`. Элемент `file.rs::fn_name` — это одна `fn` большого
  файла, так функцию эталона из трёх методов `chatwidget.rs` можно сравнить с файлами порта;
- `--rtwk PATH` добавляет код, который rtwk принял ради порта. Это коммиты пина с темой по
  `rtwk-commits.txt`, без merge, их добавленные строки в `crates/*/src`. На пине **41 коммит,
  ≥3 170 строк**; это нижняя граница.

Проверка по `cloc` на трёх файлах совпала точно: `transcript_pane.rs` 2 136,
`interaction.rs` 702+8, `chat_composer.rs` 4 077+6 855. Итоги v1 (234 576 / 203 945) получены
`cloc`'ом по файлам. Счётчик даёт 230 239 / 203 023: −1,8 % у эталона и −0,5 % у порта, процент
тот же (87 → 88).

**Доказательства** (`codex-rs/tui-rtwk/tests/proto/`). В тестах только виджеты rtwk, кода Codex
нет. Каждый тест назван по утверждению, которое проверяет (P-Kn, P-Tn, P-Un). Что пин не умеет,
утверждается как есть и называется по имени пробела. Утверждение о возможности rtwk без теста
помечено в тексте **«не проверено»**.

## 2. Замеры

Checkout `c5c00b01a`. Граница каждой функции — код, который нужен одной функции на каждой стороне.
Почему граница именно такая, объяснено в комментарии над `[feature]` в `features.spec`. Файлы
функции показывает `--files <feature>`.

| Функция | Эталон | Порт | % | Тесты эталон / порт | Граница: что важно |
|---|---|---|---|---|---|
| all | 230 239 | 203 023 | 88 | 260 876 / 184 761 | всё `tui/` против UI + core + host |
| session (граница v1) | 83 803 | 50 483 | 60 | 95 038 / 2 262 | `chatwidget*`+`bottom_pane`+`transcript_view*` |
| transcript | 11 493 | 12 364 | 108 | 12 291 / 475 | эталону добавлены `pager_overlay*`, `markdown_copy*`, `insert_history` |
| cells | 14 064 | 8 908 | 63 | 10 674 / 307 | без `cells/status` (она в status) |
| — cells_renderers | 6 211 | 1 448 | **23** | | `markdown_render*`, `diff_*` ↔ `widgets/markdown*` (rtwk-rich) |
| — cells_items | 7 853 | 7 460 | **95** | | `history_cell`, `exec_cell` ↔ `cells/**` |
| composer | 12 950 | 9 976 | 77 | 18 887 / 961 | без попапов и без sparkle/passive hints (они в footer) |
| — editor | 2 540 | 888 | **35** | | `textarea` без vim ↔ `composer/editing.rs` (поле — `TextArea` rtwk) |
| — vim | 1 295 | 2 729 | **211** | | `textarea/vim*`, `register` ↔ `kit/vim`, `composer/vim`, `composer_draft/vim` |
| — history | 1 519 | 1 182 | 78 | | `chat_composer_history`, `history_search`, `edit_history` ↔ `kit/history`, `composer/search` |
| composer_popups | 1 721 | 3 626 | 211 | | **граница не проверена** |
| footer | 3 584 | 3 242 | **90** | 1 631 / 397 | эталону добавлены `chat_composer/{sparkle,sparkle_field,passive_hints,footer_state}` |
| safety_menus | 319 | 711 | 223 | | порт держит их в `footer/safety*` |
| session_glue | 5 383 | 7 713 | 143 | | `chatwidget.rs`, `input_flow`, `input_queue`, `interaction`, `bottom_pane/{mod,view_stack}` ↔ `session/**`, `session_page`, `key_actions`, `thread_ui`, core `screens/chat*` |
| rename | 300 | 637 | **212** | 0 / 0 | у эталона только функции `/rename` и подсказки; автоимя из `thread_title.rs`, которого нет у порта, не считается |
| status | 1 966 | 3 331 | 169 | 2 891 / 0 | `tui/src/status/**` ↔ core `screens/status*` + `cells/status/**` |
| feature_framework | 2 995 | 3 422 | 114 | | `slash_dispatch`, `app_event*` ↔ core `features/{framework,cx,mod,lifecycle,surface,verb}` |
| unmounted_text | — | 994 | — | — / 269 | тексты элементов для выделения/поиска без монтирования (цена P2) |
| string_tables | — | 14 049 | — | | 67 таблиц `strings.rs` (ADR-010); у эталона строки встроены в код выше |
| — из них Session | — | 3 240 | — | | `pages/session/**/strings.rs` |

Как читать таблицу. Процент порта выше 100 % — не обязательно дефект: строки ADR-010 и
типизированные слои ADR-003 добавляются сознательно. Но такой процент должен быть **объяснён
функцией**, а не сказан словами (§10).

## 3. Дерево и узкие зависимости (пункт 1)

`SessionUi` **владеет** долгоживущими контроллерами треда и аргументом виджетов не служит.
`SessionView` раскладывает его на части. Каждый виджет получает только свою зависимость:

```text
SessionPage (маршрут Navigator'а)
└─ Workspace (раскладка 1–2 панелей и активная панель; Presentation{Solo,Focused,Passive} ниже не уходит)
   └─ SessionView(thread, active)                  // ключ = ThreadId; читает ThreadUiMap, раздаёт части
      └─ Provider<ThreadModel>(thread)            // факты core; потребители берут `select`
         └─ FocusScope(ui.scope) → Shortcuts(session_keys(&keymap)) → Actions(enabled = select(policy))
            └─ Column
               ├─ Transcript { ui: Rc<TranscriptUi> }               // список, режимы, выделение
               ├─ ModeFooter { find: Rc<Finder>, state: ValueListenable<TranscriptState> }
               ├─ BottomPane                                         // свои Provider/select: очередь, вопросы, баннер
               │  └─ ComposerSlot → Composer { ui: Rc<ComposerUi> } | Questions { asking } | …
               └─ Footer { view: FooterView }                        // значение, выбранное в build SessionView
```

- `FooterView` — маленькое значение: `{ draft: ComposerSummary, indicators: IndicatorFacts }`.
  `SessionView` строит его через `select` и `ValueListenableBuilder` над сводкой черновика.
  Подсказки Footer берёт сам из `FocusManagerKeys::active_keys()`, они следуют за `enabled`
  (P-K3). Отдельной таблицы подсказок нет.
- `BottomPane` не получает `SessionUi`. Его дети читают ровно то, что рисуют: `select` по
  `ThreadModel` и контроллер своего слота.
- **Свойство, проверяемое типом, а не grep'ом.** `SessionUi` не `Clone` и не лежит в `Rc`:
  `ThreadUiMap` хранит его по значению и выдаёт `&SessionUi`. Виджет rtwk — это `'static`
  значение, поэтому положить в поле виджета весь `SessionUi` нельзя: компилятор не даст. Части
  (`Rc<TranscriptUi>`, `Rc<ComposerUi>`, `asking`, `banner`) клонируются по отдельности. **Не
  проверено:** проходит ли эта форма через `Provider`/`InheritedWidget` пина без `Rc`. Это
  проверит срез Composer (§13).
- Что из v1 остаётся:
  - удалить `Finder::held` (TypeId → `Box<dyn Any>`, `finder.rs:168,236-254`) и заменить
    именованными полями;
  - удалить 4 производных флага `ChatState` (`draft_empty`, `search_rev`, `draft_shell`,
    `draft_vim`; синхронизирует `sync_draft` ×13): производное читается у потребителя;
  - 8 зеркал `ChatState` (`session_page.rs:115-170`) уходят вместе с ручным диспетчером (§6).

## 4. Владение, удержание и удаление `ThreadUi` (пункт 13)

Владение — как в v1 §2. Изменились две строки: «режим истории» разделён на `TranscriptState`
(§5), а черновик и undo описаны в §8.

**Что значит `forget` сегодня.** `ThreadRegistry::forget` (`core/src/threads.rs:1559`) —
**окончательное** удаление: тред архивирован, удалён, откачен или закрыт как side. Вызовы:

- `app/lifecycle.rs:94` — `Lifecycle::Forget`, кроме активного;
- `:514` — rollback;
- `:555` — закрытие side;
- `app/session.rs:777` — removal подтверждён сервером;
- `features/side/saved.rs:162` — архивный saved side.

Вытеснения (выгрузки живого треда из памяти) в core нет. `ThreadUiMap`
(`widgets/thread_ui.rs:848-879`) не удаляет ничего (S10-13).

**Семантика дизайна.**

1. `forget` остаётся окончательным. Если понадобится вытеснение, это отдельное событие
   `Evicted`: UI держит `ThreadUi` дальше, а при новом подключении core отдаёт ту же модель.
   Вытеснение никогда не удаляет `ThreadUi`.
2. `ThreadUi` удаляется только при **всех** условиях сразу:
   - (a) core окончательно забыл тред;
   - (b) ни одна смонтированная панель его не показывает (ключ `SessionView`);
   - (c) нет отложенной операции: форк в процессе, отправка без квитанции (`outgoing` с тикетом),
     подтверждение стартового черновика;
   - (d) черновик пуст, **или** эталон тоже теряет черновик этого вида удаления.

   Если условие не выполнено, запись помечается `orphaned` и удаляется, когда последнее условие
   снимется (размонтирование, квитанция).
3. Неотправленный черновик живого или вытесненного треда не теряется никогда. Для окончательно
   удалённого треда действует условие (d). Эталон при закрытии side-треда отбрасывает его
   `ChatWidget` вместе с композером (`app/side.rs:554-602`, `discard_thread_local_state`).
   **Не проверено**, есть ли oracle-тест на черновик закрытого side-треда. Пока такого теста
   нет, (d) читается консервативно: черновик не пуст — запись остаётся `orphaned` до
   перезапуска.
4. Тесты страницы (свойства, а не вид исходника):
   - `forget` треда с черновиком в смонтированной панели: черновик виден до размонтирования;
   - `forget` несмонтированного треда с пустым черновиком: записи в карте нет;
   - `forget` во время форка: `ThreadUi` жив до ответа форка.

## 5. Transcript: presentation × interaction (пункт 2)

Один `enum Mode` из v1 неверен, ревью право. У эталона это независимые поля
`TranscriptView`: `detailed: bool`, `search`, `select_mode`, `copy_mode`, `selection` (мышь)
(`transcript_view.rs:94-178`). Дизайн:

```rust
struct TranscriptState {
    presentation: Presentation,        // Compact | Detailed (Ctrl+T)
    interaction: Interaction,          // Reading | Selecting{caret} | Copying{target} | BrowsingPrompts
    find: Option<FindState>,           // запрос и фаза Editing | Reading; поверх Reading или Selecting
}
// Выделение мышью — SelectionAreaController списка, оно ортогонально всему выше.
```

Допустимые сочетания и переходы взяты из кода и тестов эталона:

| Переход / сочетание | Эталон делает | Где (код; тест) |
|---|---|---|
| Find в Detailed | разрешено. Find переживает смену представления, поиск перезапускается | `set_presentation` `transcript_view.rs:598-617` (`restart_search`); `search_preserves_both_presentation_positions` (`search_tests.rs:1442`), `find_reveals_hidden_command_output_and_restores_compact_presentation` (`:1370`) |
| Смена представления | сбрасывает `selection`, `select_mode`, `copy_mode`. Каждое представление хранит **свою** позицию (`saved_position` меняется местами), если Find не активен | `transcript_view.rs:602-614`; `following_origin_returns_to_new_output_in_original_presentation` (`bookmark_tests.rs:38`) |
| Find внутри Selecting | разрешено: Select остаётся, `search_origin` запоминает каретку, отмена Find её возвращает | `begin_search` `search.rs:111-125`; `find_accepts_at_the_match_and_cancel_restores_the_saved_selection` (`select_mode_tests.rs:361`), `accepted_find_repeats_into_the_select_cursor` (`:470`) |
| Selecting из Find | каретка встаёт на принятое совпадение. Выход из Select закрывает Find и закрепляет совпадение | `begin_select_mode` `select_mode.rs:117`, `close_search_after_select_mode` `search.rs:409`; `accepted_find_pins_an_expanded_match_before_select_mode_exits` (`select_mode_tests.rs:537`) |
| Copying и Find, Copying и Selecting | исключают друг друга: вход в Find или Select закрывает Copy | `begin_search`, `begin_select_mode` (`copy_mode = None`); `copy_input_guard_is_released_on_all_selector_exits` (`copy_mode_tests.rs:449`) |
| Выделение мышью и Find | выделение ставит Find на паузу, навигация возобновляет тот же запрос | `selection_pauses_find_and_normalized_navigation_resumes_the_same_query` (`search_tests.rs:211`) |
| Esc | закрывает выделение и Find раньше, чем возвращает к последнему | `escape_closes_selection_and_search_before_returning_to_latest` (`activity_tests.rs:65`) |
| BrowsingPrompts | строка навигации по промптам уступает выделению, Find и Copy (`has_active_interaction`) | `transcript_view.rs:619-624`; порт `transcript/browsing.rs:6-9`. Сочетание с Find: **не проверено** |

Что следует для одного списка. Механизм rtwk сохраняет выделение при смене представления (P-T2),
а эталон его сбрасывает: в переходе это одна строка `selection.clear()`. Механизм rtwk держит
вверху тот же элемент (P-T7), а эталон возвращает **сохранённую** позицию другого представления:
она хранится в состоянии приложения и восстанавливается через `jump_to_index_rows`. Прочитать
текущую позицию без render tree нельзя, это P1. Проверено исполняемо: P-T1 держит `Presentation`
и `Interaction` как два измерения и показывает один `Eid` списка через все сочетания.

## 6. Клавиши: фокус, Shortcuts, EditingKeys (пункт 7)

```text
FocusScope(SessionView) ── Shortcuts(сессии: Ctrl+T, Ctrl+F, аккорды keymap, Esc→Interrupt) → Actions(enabled из select)
  ├─ Focus(Transcript)  ── Shortcuts(по interaction: Selecting/Copying/Browsing)
  ├─ Focus(ModeFooter: поле запроса Find) ── Shortcuts([Esc→CloseFind])
  └─ Focus(Composer)    ── EditingKeys(меню /presets и попапы, `?` на пустом, ←, vim, kill, история, undo) → TextArea
```

| # | Утверждение | Тест (`tests/proto/tests/keys.rs`) | Итог |
|---|---|---|---|
| P-K1 | поле держит текстовые клавиши (`a?` набирается); клавиши, которые оно оставляет, получает сессия; повторное нажатие работает | `p_k1_the_field_keeps_text_keys_the_session_gets_the_keys_it_leaves` | да |
| P-K2 | `EditingKeys` спрашивает приложение раньше поля: `?` на пустом композере — подсказки, на непустом — символ | `p_k2_editing_keys_take_question_mark_on_an_empty_composer_only` | да |
| P-K3 | выключенный `CallbackAction` (`enabled = running`) пропускает клавишу выше (`KeyBindings` приложения), `active_keys` меняется вместе с ним: `escape leave` / `escape interrupt` | `p_k3_a_disabled_action_passes_its_key_on_and_the_hints_follow` | да |
| P-K4 | Esc сначала закрывает режим в фокусе (Find), потом прерывает. Первая подсказка в Find — `escape close find` | `p_k4_esc_closes_the_focused_mode_before_it_interrupts` | да |
| P-K5 | аккорд `ctrl+x b` ждёт вторую клавишу; чужая вторая клавиша по `UnmatchedKeys::Drop` теряется, по `Replay` доходит до поля | `p_k5_a_chord_waits_for_its_second_key_drop_or_replay` | да |
| P-K6 | аккорд сбрасывается по таймауту (1 с) | `p_k6_a_chord_times_out` | да |
| P-K7 | переназначенная клавиша работает, старая нет (`Shortcuts` пересобирается из keymap в build) | `p_k7_a_rebound_key_works_the_old_one_does_not` | да |
| P-K8 | меню в фокусе, которое закрывается по чужой клавише, теряет её для соседнего композера | `p_k8_a_focused_menu_that_closes_loses_the_key_for_the_composer_beside_it` | **да: v1 ошибался** |
| P-K9 | меню как `EditingKeys` над композером: ↓ двигает курсор меню, чужая клавиша закрывает меню и набирается в поле; закрытое меню не держит состояния | `p_k9_a_menu_as_editing_keys_hands_the_key_it_does_not_take_to_the_composer` | да |

**Не проверено:** автоповтор (`KeyEventKind::Repeat`) и `LeaderKey` (`shortcuts.rs:388`).

Порядок «кто первый» сегодня зашит в `session/input.rs:63-470`: presets, фокус ячейки,
выделение Find, чтение Find… поле. В дизайне этот порядок задаёт **дерево фокуса**, а
`enabled` — политику. Попапы композера и меню `/presets`, как требует P-K8/P-K9, становятся
слоем `EditingKeys`, а не отдельным `Focus`.

## 7. Один retained-список (пункт 8)

Список всегда собирается как `ListView::builder(..).selection_text(texts)` под одним
`SelectionArea`. Тип и ключ не меняются ни в одном режиме. Модель теста: элементы с ключом и
ревизией, `Presentation` × `Interaction`, `ListController`, `SelectionAreaController`. В каждом
тесте проверяется `Eid` элемента `SelectableList` (AR8).

| # | Утверждение | Тест (`transcript.rs`) | Итог |
|---|---|---|---|
| P-T1 | один элемент списка через Reading/Finding/Selecting × Compact/Detailed, стриминг и догрузку | `p_t1_one_list_element_through_every_mode_and_change` | да |
| P-T2 | выделение мышью переживает смену interaction и presentation (эталон при смене presentation его сбрасывает, §5) | `p_t2_a_mouse_selection_survives_a_change_of_interaction_and_presentation` | да |
| P-T3 | клавиатура выделяет через тот же контроллер (`SelectionAreaController::select`), только когда `enabled` режима | `p_t3_the_keyboard_selects_through_the_same_controller_when_its_mode_enables_it` | да, внутри элемента. Между элементами нужен `select_between` (sel-028, не на пине): **не проверено** |
| P-T4 | поиск (`jump_to_index` + `select`) на том же списке | `p_t4_search_jumps_and_selects_on_the_same_list` | да |
| P-T5 | стриминг: `stick_to_end` следует за концом, выделение остаётся | `p_t5_streaming_follows_the_end_and_keeps_a_selection` | да |
| P-T6 | догрузка истории перед окном: выделение остаётся, а вверху оказывается **другой** элемент (индекс сохранён) | `p_t6_history_loaded_before_keeps_the_selection_not_the_item_at_the_top_gap_p1` | **пробел P1**, обход `jump_to_index(top + n)` |
| P-T7 | смена представления держит вверху тот же элемент | `p_t7_a_change_of_presentation_keeps_the_item_at_the_top` | да |

**Не проверено:**

- выделение мышью в Plain через `ItemTexts` совпадает с эталоном по словам и строкам, copy on
  select, правый клик (`copy_on_select_tests.rs`, `right_click_copy_tests.rs`). Это Done-when
  среза Transcript;
- многострочный элемент как один текст выделения после sel-028 — пробел P2 (`lazy-region`);
- производительность `ItemTexts` на 10k элементов (S10-12 мерил поиск, а не выделение).

## 8. Undo по транзакциям (пункт 3; G6 переопределён)

Эвристика v1 §6a («поднять снятый элемент, если вставили тот же label в ту же позицию»)
отклонена. Встречный пример ревью проверен тестом P-U1: удалить `[Image 1]`, набрать
«[Image 1]» руками — payload не возвращается, потому что это текст.

- **Эталон.** «undo records the complete draft before each edit … Undo restores text and
  attachments together» (`chat_composer.rs:42-48`, `chat_composer/edit_history.rs`, 396 строк
  файла).
- **rtwk.** У `TextEditingController` своя история (`text_editing.rs:549-560`: только `undo`,
  `redo`, `can_undo`; API транзакций и полезной нагрузки нет). Для композера она не годится.
- **Дизайн.**
  - История черновика принадлежит приложению (`ComposerUi.draft`). Это стек **снимков** {текст,
    элементы с payload}, по одному на транзакцию.
  - Шаг транзакции задаётся правилами эталона: набор, удаление, вставка элемента, пауза,
    движение каретки.
  - `EditingKeys` перехватывает Ctrl+Z / Ctrl+Shift+Z раньше поля и восстанавливает снимок
    целиком: `controller.set_text` + элементы.
  - Payload возвращает только снимок его транзакции.
- **P-U1** (`undo.rs::p_u1_undo_restores_the_payload_of_its_transaction_never_a_typed_label`)
  проверяет сценарий: вложение, удаление label, ручной набор label, Ctrl+Z ×2. Набор откатился,
  удаление откатилось, вложение вернулось с payload. Логика истории в модели теста — ≈70 строк.
- **G6 в новой формулировке.** «Undo/redo черновика = история снимков приложения по правилам
  `edit_history.rs`». Пробел P3 (`editing-range-styles`) снимает синхронизацию диапазонов
  элементов (`composer_draft.rs:304-343`), но не историю.
- **Решает человек.** Универсальна ли «история значения с полезной нагрузкой» (во Flutter это
  `UndoHistoryController` над произвольным значением). Если да, это строка пробела rtwk с
  примером вне Codex; если нет, история остаётся в приложении. Строку я не заводил: доказательства
  универсальности здесь нет.

## 9. Инвентаризация API rtwk (пункт 6)

Использование в порту проверено grep'ом по `codex-rs/tui-rtwk/src` на `c5c00b01a`: импорт из
`rtwk::focus::{…}`, `::new`, `impl`. Утверждение v1 «FocusScope в `src/` ни разу» было неверным.

| API (пин) | Где в rtwk | Порт использует | Доказательство |
|---|---|---|---|
| `FocusScope` | `focus/widgets.rs:614,661` | **3 файла**: `side_pane.rs:562`, `agents/state.rs:670`, `agents/mod.rs:17` | — |
| `Shortcuts`, `Actions`, `Intent`, `CallbackAction{enabled}` | `focus/shortcuts.rs:43,132,207,234,267,1481` | 0 (ни импорта, ни `::new`, ни `impl Intent`) | P-K1, P-K3, P-K4, P-K7 |
| `UnmatchedKeys` (Drop/Replay), таймаут аккорда | `focus/shortcuts.rs` | 0 | P-K5, P-K6 |
| `LeaderKey` | `focus/shortcuts.rs:388` | 0 | **не проверено** |
| `FocusManagerKeys::active_keys` | `focus/shortcuts.rs` | 0 | P-K3, P-K4 |
| `KeyBindings` | `focus/shortcuts.rs` | 18 файлов | P-K3 |
| `Focus::on_key_event` / `set_on_key_event` | `focus/widgets.rs:206` | 28 файлов, 49 мест | P-K8 (граница этого пути) |
| `EditingKeys` | rtwk-editing `key_hook.rs:151` | 13 файлов | P-K2, P-K9, P-U1 |
| `ListenableBuilder` / `ValueListenableBuilder`, `ValueNotifier` | `foundation/listenable_builder.rs:131,248`, `change_notifier.rs:247` | 32 / 8 / 21 файл | — (используются) |
| hooks (`use_effect`, `use_listenable`, `use_controller`) | rtwk-hooks | 0 | **не проверено** (замена 24 `add_listener` в 13 файлах; срез Footer) |
| `ListView::selection_text`, `ItemTexts` | rtwk-scroll `list_view.rs:841`, `selection_text.rs:56` | 2 файла | P-T1…P-T7 |
| `find_in_items` | `selection_text.rs:173` | 0 | **не проверено** |
| `ListController::jump_to_index[_rows]`, `stick_to_end` | `list_view.rs:216,272` | `jump_to_index_rows` — 1 файл | P-T4, P-T5, P-T6 |
| `SelectionAreaController::select` | rtwk-widgets `gestures/selection.rs:497` | 3 файла | P-T2, P-T3 |
| `ListView::item_text`, `selection_of`, `select_between` | `list_view.rs:791,808`; sel-028 | 0 | **не на пине** (sel-028) |
| `CopySource`, `SourceSelectable` | только rtwk main | — | **не на пине** |

## 10. Независимый аудит частей (пункты 9–10)

Каждый пункт состоит из замера, места, где лежат строки, и вывода: что **доказано**, что —
**гипотеза** среза.

**Cells.** 8 908 против 14 064 (63 %). Сокращение целиком дали рендереры: 1 448 против 6 211
(23 %, rtwk-rich: `MarkdownView`, `DiffView`). Элементы ячеек — 7 460 против 7 853 (95 %), и
файлов у порта 45 против 34. Самые крупные:

- `exec.rs` 690 + `exec/display.rs` 412 против `exec_cell/render.rs` 784;
- `tool_call.rs` 574;
- `strings.rs` 552 (ADR-010);
- `patch.rs` 523.

Что видно из кода: ряды раскладываются вручную (`break_lines` из `rtwk_render::objects` в
`exec`/`exploration`/`tool_call`) вместо `Row`/`Wrap` rtwk. Доказательства, что это нужно
эталону, нет. **Гипотеза:** ячейка как композиция стандартных виджетов rtwk даёт ≤60 % эталона.
Её проверяет срез Markdown Cell.

**Transcript.** 12 364 против 11 493 (108 %).

- `transcript_pane.rs` 2 136, из них сохранение позиции при смене списка —
  `transcript_pane.rs:1717-1749` (`Keep`/`KeepRow`/`Restore`, `anchor`, `restoring`).
- `select.rs` 1 077 против `select_mode` ≈1 297 у эталона.
- `copy.rs` 956 + `markdown_copy.rs` 479 против `markdown_copy*` 633.
- `unmounted_text` 994: тексты MarkdownView и ячеек, выведенные заново из модели для поиска и
  выделения. Это цена пробела P2, а не Codex.

Доказано:

- P-T1/P-T7 показывают, что механизм `Keep*` при одном списке не нужен;
- P-T6 показывает, что для догрузки нужен один обход P1.

**Гипотеза:** ≤80 % эталона на пине, ≤60 % после P2 и sel-028 (срез Transcript).

**Footer.** 3 242 против 3 584 (90 %). Ошибка v1 была в границе (см. §2). По частям:

| Часть | Порт | Эталон |
|---|---|---|
| подсказки и состав строки (`footer/{mod,hints,entries,lead,flash,indicators}` против `footer.rs`+`passive_hints`+`footer_state`+`shortcut_hud`+`footer_hint`) | 1 159 | 1 654 |
| effort (`footer/effort*` против `effort_status_line`+`effort_ignition*`) | 1 037 | 667 |
| sparkle | 550 | 442 |
| status line (`status_line*`) | 192 | 458 |

Доказано: подсказки можно брать из `active_keys` (P-K3). **Гипотеза:** effort и sparkle — анимация
на `CustomPaint`, и разница +500 сидит в кадрах. Это покажет срез Footer.

**Composer.** 9 976 против 12 950 (77 %).

- Редактор rtwk работает: 888 против 2 540 (35 %).
- vim — **211 %** (2 729 против 1 295): `kit/vim/engine.rs` 1 016, `motions.rs` 372,
  `composer/vim.rs` 621, `composer_draft/vim.rs` 420. Эталон держит vim в двух файлах поверх
  своего textarea. Порт разделил его на движок в core, мост к контроллеру и клавиши страницы.
  Доказательства, что это разделение нужно поведению, нет. Это кандидат на упрощение, а не
  семантика.
- `composer/mod.rs` 1 198 и `composer_draft.rs` 1 040 (синхронизация элементов, пробел P3).

**Гипотеза:** ≤60 % эталона, если vim — слой `EditingKeys` над `TextEditingController` и
движок не дублирует буфер (срез Composer).

**/rename.** 637 против 300 (212 %). v1 сравнивал 660 с 270 и получил ×2,4. Ревью право; моё
промежуточное «118 %» неверно: оно включало автоимя эталона, которого у порта нет. По частям:

| Часть | Порт | Эталон |
|---|---|---|
| схема, промпт, разбор подсказки (`title.rs` против пяти функций `thread_title.rs`) | 132 | 188 |
| остальное | 505 | 112 |

Эталонные 112 строк — это `show_rename_prompt` + `ensure_thread_rename_allowed` (53),
`thread_set_name` (34), `on_thread_name_updated` / `display_thread_name` (≈19), блокировка (6).
Портовые 505 — это core `rename/mod.rs` 379 и UI 126. Core `rename/mod.rs` раскладывается так:

- импорты 16;
- типы 121: `Intent`, `ThreadIntent`, `Ctx`, `Wish`, `Interest`, `Note`, `Reply` и `Command`;
- функции поведения 88;
- `impl Feature` 154: 13 ассоциированных типов, из них `Target`, `Fact` и `Event` — `Never<Self>`.

Поведение (`open`/`set`/`blocked`/`suggestion` и отсечка поздней подсказки) занимает ≈90 строк,
то есть столько же, сколько у эталона. **Доказано: ×4,5 — цена каркаса, а не функции.** Макрос
`feature!` спрятал бы ≈150 строк `impl Feature`, но слои, маршрут slash → Intent →
`cx.thread` → `thread_fact` → `thread_intent` и зависимости остались бы. Поэтому макрос
упрощением не является. Срез `/rename` делает функцию нативно: маршрут-диалог с `TextField` и
запрос через один вызов core с одним поколением. **Оценка:** ≈300–350 строк, ≈100 % эталона.

**/status.** 3 331 против 1 966 (169 %).

- `cells/status/strings.rs` 633 (ADR-010); без него 2 698, это 137 %.
- Core `screens/status/**` 1 832 держит карточку как типизированные значения
  (`card`, `compose`, `billing`, `limits`, `rates`, `warnings`, `helpers`).
- UI `cells/status/cell.rs` 610 рисует их.

Форматирование, которое потом только рисуется, лежит в core. По ADR-013 это сомнительно: в
core — только то, что нужно IO. **Гипотеза:** форматирование уходит в UI, и /status без таблиц
строк близок к 100 %. Отдельного среза нет: это следствие решения по срезу `/rename` о том, что
лежит в core.

**Каркас фич core.** 3 422 против 2 995 (`slash_dispatch` + `app_event*`, 114 %). Это
собственный слой порта: регистрация, `cx`, lifecycle, surfaces, verbs. Его цена видна не в нём
самом, а в каждой фиче. У `/rename` это 393 строки сверх поведения; на ≈30 фич оценка
≈5 000–10 000 строк. **Гипотеза для среза `/rename`:** фиче, которой не нужен протокол core
(свои факты, события, цели), каркас не нужен. Ей хватает маршрута UI и вызова core.

**session_glue.** 7 713 против 5 383 (143 %). Крупнейшее:

- core `screens/chat.rs` 1 294, `chat/facts` 669;
- `thread_ui.rs` 622;
- `session/input.rs` 606;
- `actions.rs` 391;
- `chord_guide` 345;
- `session_page.rs` 323;
- `directives` 256.

Сюда приходят §3, §4 и §6. Оценка — в §11.

## 11. Оценки без пересечений (пункт 12)

Группы файлов порта не пересекаются: каждый файл входит ровно в одну. Группы измерены тем же
счётчиком по временному spec; в репозиторий он не входит, глоб'ы перечислены ниже.

- «Измерено» — сегодня.
- «Оценка реализации» — изменение от механик, доказанных тестами §6–§8, на пине или main.
- «Цель» — гипотеза, её проверяет срез.

| Группа (файлы) | Измерено | Оценка реализации | Чем доказано | Цель (гипотеза) |
|---|---|---|---|---|
| keys: `session/input.rs`, `key_actions/**`, `keys.rs` | 911 | −350…−550 | P-K1…K9 | ≈300 |
| page_state: `session/**` без `input.rs`, `session_page.rs`, `mod.rs`, `actions.rs`, `widgets/{thread_ui,directives}.rs` | 4 067 | −800…−1 300 (зеркала, `Frame::tell`, маршрутизация `ChatMsg`; +40 удержания §4) | §3, §4; **не проверено** целиком | ≈2 000 (срезы Footer, Composer) |
| list_modes: `transcript_pane.rs`, `transcript/{follow,pager,browsing,prompt_header,history,inline_history,turn_details,sheet,mod}.rs` | 5 086 | −150…−250 (`Keep`/`KeepRow`/`Restore`/`anchor`) | P-T1, P-T6, P-T7 | ≈3 500 (срез Transcript) |
| unmounted_text | 994 | 0 на пине | — | 0 после P2 |
| find: `widgets/finder.rs`, `transcript/{find,find_footer}.rs` | 1 558 | +30 (свёрнутый кэш, S10-12), −30 (`held`) | P-T4; замер S10-12 из v1 | ≈1 000 после sel-028 |
| select_copy: `transcript/{select*,selection,copy,copy_feedback,markdown_copy,activity_focus}` | 3 577 | −150…−230 (источник копии `copy.rs:521-772` после перепина на main) | **не проверено** (`CopySource` не на пине) | ≈2 500 |
| composer_editing: `composer/editing.rs` | 888 | −40 (под `EditingKeys`) | P-K2 | — |
| composer_draft: `widgets/composer_draft.rs` | 1 040 | +100…+150 (история транзакций, §8) | P-U1 | −150 после P3 |
| **Сумма** | 18 121 | **−1 340…−2 270** | | |

Session с этой оценкой: 50 483 → ≈48 200…49 100, то есть **≈58 %**. До 25 % (≈21 000) остаётся
≈27 000 строк. Они лежат в частях, которых оценка не касается: элементы ячеек (7 460), vim
(2 729), попапы (3 626, граница не проверена), core `screens/{chat,composer,transcript}`, таблицы
строк Session (3 240). Цель каждой из этих частей проверяет её срез (§13), а не этот документ.

## 12. Архитектурные требования как свойства (пункты 4–5)

Требования проверяют **свойство системы** (тест страницы, тип, поведение), а не вид исходника.
Решение по `hubs_only_shrink` (`tests/rules/ui_registry.rs:675`): правило остаётся, пока срезы не
дадут свойства-замены. Затем **каждый срез, который вводит тест-свойство для своего хаба,
удаляет этот хаб из таблицы `HUBS`** в том же коммите. Противоречия нет: счётный ratchet убывает
по мере того, как появляются свойства, и не исчезает раньше них.

| # | Требование | Проверка | Статус |
|---|---|---|---|
| AR1 | ~~Индикатор = StatelessWidget~~ | — | **снято** (ревью) |
| AR2 | Шорткат = binding + Action. Исключения: `EditingKeys` композера и Find, `Focus::on_key_event` диалогов без `Shortcuts` (по списку с причиной) | тест: каждый `ActionId` keymap сессии отображается в `Intent`, нажатие его клавиши доходит до `Action` (таблица против `keymap::actions`) | утверждено с исключениями |
| AR3 | Один retained-список транскрипта | **переписано как AR8:** тест страницы проходит все сочетания §5, стриминг и догрузку и сравнивает `Eid` `SelectableList` (форма P-T1 на настоящей странице) | переписано |
| AR4 | Build без побочных эффектов | свойство: двойной build одного кадра даёт то же дерево и не меняет состояние (тестер: `pump` ×2 без событий, затем сравнить снимки контроллеров и `tree()`). Кеш в `borrow_mut` законен, если результат не зависит от числа build | принцип утверждён, проверка изменена |
| AR5 | Владение явное и типизированное | тип: `SessionUi: !Clone` вне `Rc` (§3); тест: нет `TypeId`/`dyn Any` в `src/**` вне API rtwk | утверждено |
| AR6 | ~~Нет функций `sync_*`~~ | — | **снято** (обходится переименованием) |
| AR7 | Подписки локальные | свойство: тест страницы размонтирует `SessionView` и проверяет, что у контроллеров `ThreadUi` 0 слушателей (счётчик слушателей `ChangeNotifier`; **не проверено**, есть ли он на пине) | принцип утверждён |
| AR8 | Личность списка сохраняется между режимами | тест страницы, как AR3 | утверждено |
| AR9 | Универсальная механика — вне приложения | `pages_do_not_touch_render_objects` со списком исключений; у каждого исключения id пробела, строка `rtwk-gaps.md` и `kit::pending` | утверждено |
| AR10 | ~~≤2 файла на State~~ | — | **снято** |
| AR11 | Сложность Codex не уходит в rtwk | процесс: строка пробела содержит «почему универсально» и пример вне Codex | утверждено |
| AR12 | Цена функции видна | отчёт `tools/rtwk-port/loc/` в каждом срезе: строка функции + сценарий сравнения §13. Не ratchet | утверждено |
| AR13 | Черновик не теряется | тесты §4 п.4 | новое (пункт 13) |

## 13. Вертикальные срезы (пункт 14, Required proof)

Срезы идут вместо «каркас первым». Каждый срез — законченная функция максимально нативно на rtwk
в новом виде, рядом со старым кодом. Старый код удаляется, когда oracle-шард зелёный. Каждый
срез заполняет **одну строку сравнения** на одном и том же сценарии в трёх реализациях:

- эталон;
- порт сейчас;
- rtwk-native.

Метрики строки: production LOC (счётчик), затронутые файлы и модули, владельцы состояния и
механизмы синхронизации, слои (UI / core / host), обходы фреймворка (исключения AR9), время
агента, производительность, паритет (oracle-шард и pty-сценарий). Результат кладётся в
`docs/rtwk-port/research/slices/<slice>.md`. Оптимизировать LOC в ущерб паритету нельзя.
Переносить сложность приложения в rtwk ради метрики тоже нельзя (AR11).

Порядок: самый дешёвый срез первым, дальше по росту риска. После `/rename` и Footer человек решает,
нужен ли общий каркас и какой. Решение принимается по двум строкам сравнения, а не по описанию.

### S1 `/rename` — простота прикладной функции

- **Что доказывает.** Нужен ли фиче каркас core (`impl Feature`, 13 ассоциированных типов,
  7 enum, цепочка slash → Intent → `cx.thread` → `thread_fact` → `thread_intent`), или хватает
  маршрута UI и одного вызова core.
- **Сценарий.**
  1. `/rename` на треде с именем: поле заполнено именем.
  2. Без имени: поле пустое, приходит подсказка.
  3. Пользователь правит, пока подсказка в пути: правка сохраняется.
  4. Enter — имя задано, в футере новое имя.
  5. Сервер отказал — ошибка в чате.
  6. Во время хода: блокировка с сообщением.
  7. Очередь после смены имени уходит.
- **Измерено:** эталон 300, порт 637 (5 файлов, слои core + UI).
- **Оценка:** ≈300–350.
- **Текст задачи tm.**
  - Goal: пользователь переименовывает тред через `/rename` с подсказкой имени.
  - Behaviour: oracle-тесты `chat_commands_2::slash_rename_*` (4),
    `queued_bare_rename_drains_next_input_after_name_update`,
    `cells_1::ui_snapshot_apply_update_with_rename_block`,
    `chat_status_2::renamed_thread_footer_title_snapshot`.
  - rtwk to use: маршрут `Navigator` с `TextField`/`TextEditingController`, `FutureBuilder`
    или контроллер ответа для подсказки, `Shortcuts`/`Actions` для Enter/Esc.
  - Read in the port: `core/src/features/rename/{mod,title}.rs`, `src/features/rename/*`,
    `features/framework.rs`. `title.rs` оставить, остальное написать заново.
  - Done-when: перечисленные тесты зелёные без новых красных в шардах; строка сравнения
    заполнена; `loc.py` rename ≤350; в задаче записано, чем фича обошлась без `impl Feature`
    (или почему не смогла).

### S2 Footer — реактивная композиция

- **Что доказывает.**
  - Индикатор — это виджет, который подписан на свой факт.
  - Подсказки берутся из `active_keys`.
  - Производное черновика читается у потребителя.
  - `ChatState` не нужен.
- **Сценарий.**
  1. Новый индикатор «фоновые процессы: n».
  2. Подсказка Esc меняется между «interrupt» и «leave», когда ход начинается и кончается.
  3. `?` на пустом композере.
  4. Анимация effort на узком терминале (40 колонок).
  5. Сравнение по эталону: v1 §12 насчитал 9 файлов на индикатор в порту (`f126a0e81`) против ≈3
     у эталона.
- **Измерено:** эталон 3 584, порт 3 242.
- **Цель (гипотеза):** ≤2 500, индикатор — 2 файла.
- **Текст задачи tm.**
  - Goal: пользователь видит под композером подсказки, индикаторы, effort и sparkle, как в
    эталоне.
  - Behaviour: `pane_footer_1`, `pane_footer_2`, `footer_tests` эталона в
    `transcript_view_*`.
  - rtwk to use: `FocusManagerKeys::active_keys`, `ValueListenableBuilder`, `select`,
    `LayoutBuilder`, `CustomPaint` только для кадров анимации.
  - Read in the port: `pages/session/footer/**`, `widgets/{status_line,composer_sparkle}.rs`,
    `session/slot.rs`.
  - Done-when: шарды зелёные; строка сравнения заполнена; новый индикатор добавлен в 2 файла;
    `hubs_only_shrink` для футера заменён тестом-свойством AR4.

### S3 Markdown Cell — готовый rich rendering

- **Что доказывает.** Ячейка агента — это `MarkdownView` rtwk без ручной раскладки рядов. Текст
  для поиска и копии берётся из того же источника, что и рисунок. Это ответ на «элементы ячеек
  95 %».
- **Сценарий.**
  1. Стрим сообщения агента с кодом, таблицей, ссылкой и цитатой.
  2. Копия как Markdown.
  3. Find находит слово в таблице.
  4. Перенос на 40 колонках.
- **Измерено:** `cells_items` 7 853 против 7 460 (для сообщения агента граница ячейки уточняется
  в задаче).
- **Цель (гипотеза):** ≤60 % эталона на ячейку.
- **Текст задачи tm.**
  - Goal: пользователь читает, ищет и копирует ответ агента в транскрипте.
  - Behaviour: `markdown_streaming_1..5`, `cells_*` для сообщения агента,
    `markdown_copy_tests`/`markdown_element_copy_tests`.
  - rtwk to use: `MarkdownView` (rtwk-rich), `SelectionArea`, `ItemTexts` от текста вида.
  - Read in the port: `cells/{markdown,citation,agent*}.rs`, `widgets/markdown*`,
    `transcript/{markdown_text,item_text}.rs`.
  - Done-when: шарды зелёные; строка сравнения; пробел P2 назван там, где текст несмонтированной
    ячейки всё ещё выводится заново.

### S4 Composer — готовый редактор

- **Что доказывает.** Композер — это `TextArea` + `EditingKeys`. История черновика — снимки
  транзакций (P-U1). vim — слой клавиш над контроллером, без второго буфера. Меню и попапы —
  слой `EditingKeys` (P-K9).
- **Сценарий.**
  1. Вставка изображения, набор, удаление и Ctrl+Z: payload вернулся.
  2. Ctrl+R — поиск по истории.
  3. vim: `dw`, `u`, `.`.
  4. Попап `/`: ↓, Enter, чужая клавиша закрывает его и набирается.
  5. Двойной Enter.
  6. Вставка 10 КБ.
- **Измерено:** эталон 12 950, порт 9 976; vim 1 295 против 2 729.
- **Цель (гипотеза):** ≤60 % эталона, vim ≤100 %.
- **Текст задачи tm.**
  - Goal: пользователь пишет, правит, отменяет и отправляет сообщение, в том числе с vim.
  - Behaviour: `composer_1..4`, `textarea`, `composer_popups`.
  - rtwk to use: `TextArea`, `TextEditingController`, `EditingKeys`,
    `ValueListenableBuilder`.
  - Read in the port: `pages/session/composer/**`, `widgets/composer_draft*`, `core/kit/{vim,history,paste*}`.
  - Done-when: шарды зелёные; строка сравнения; G6 закрыт по §8.

### S5 Transcript — виртуализация, позиция, выделение

- **Что доказывает.** Один retained-список со `TranscriptState` §5 на настоящей странице (AR3/AR8).
  Позиция каждого представления хранится, а P1 стоит одним исключением. Поиск идёт по
  `ItemTexts` со свёрнутым кэшем (S10-12).
- **Сценарий.** Транскрипт из 10 000 элементов. На нём выполняются:
  - Find без совпадения (время на клавишу);
  - Find → Select → Esc;
  - Ctrl+T туда и обратно (каждое представление возвращает свою позицию);
  - догрузка страницы истории (элемент вверху остаётся);
  - стриминг при прокрутке вверх;
  - выделение мышью и правый клик.
- **Измерено:** эталон 11 493, порт 12 364.
- **Цель (гипотеза):** ≤80 % на пине, ≤60 % после P2 + sel-028.
- **Текст задачи tm.**
  - Goal: пользователь читает, ищет, выделяет и копирует историю чата в обоих представлениях.
  - Behaviour: `transcript_view_1..5`, `pager`.
  - rtwk to use: `ListView::selection_text`, `SelectionArea`/`SelectionAreaController`,
    `ListController::{jump_to_index,jump_to_index_rows}`, `Shortcuts` по interaction.
  - Read in the port: `transcript_pane.rs`, `transcript/**`, `widgets/finder.rs`.
  - Done-when: шарды зелёные; AR8 на странице; строка сравнения; поиск ≤4 мс на клавишу на 10k
    строк (release).

## 14. S10-01..19 (сверка с v1)

v1 §8 сохраняется, но с поправками:

- S10-01/05/06 больше не оцениваются вместе. Есть группы keys и page_state (§11).
- S10-07 → §5/§7.
- S10-10 → §8.
- S10-13 → §4.
- S10-19 → `tools/rtwk-port/loc/` сделан.

Остальные пункты — как в v1. Отклонённое из v1:

- §6a G6 по совпадению label;
- AR1, AR6, AR10;
- «семантика Codex» для Footer, `/rename`, Composer и Cells;
- порядок «каркас первым» (§9 v1);
- перекрывающаяся оценка −1 600…−2 500 «плюс развал session/*».

## Что решает человек

1. **Порядок срезов.** Предложено: `/rename` → Footer, затем решение о каркасе по двум строкам
   сравнения, затем Markdown Cell → Composer → Transcript.
2. **Каркас фич core.** Если S1 сделает `/rename` без `impl Feature` при паритете, разрешить ли
   такой путь для фич без собственного протокола core. Это снимает ×4,5 на каждой такой фиче.
3. **История черновика** (§8). Остаётся в приложении, или заводится кандидат в пробел rtwk
   («история значения с полезной нагрузкой»; нужен пример вне Codex).
4. **Удержание `ThreadUi`** (§4). Условие (d) для окончательно удалённого треда с непустым
   черновиком: держать `orphaned` до перезапуска или следовать эталону.
5. **Таблицы строк** (ADR-010, 14 049 строк, из них Session 3 240). Считать ли их в цели 25 %,
   или вести отдельно.
