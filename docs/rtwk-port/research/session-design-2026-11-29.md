# Session: единый дизайн на существующем rtwk (на утверждение)

Задача tm `app-vs-rtwk-research`, 2026-11-29. Порт на `a354850b0` (claude/tui-rtwk), пин rtwk
`5001d2cd9`, rtwk main `0da9e0dae`. Включает исследование «приложение ↔ rtwk» (бриф
`research-brief-app-vs-rtwk.md`) как раздел 6. Код не менялся. Эталон `codex-rs/tui` здесь служит
только спецификацией поведения.

## 0. Синтез

- Почти всё, чего Session не хватает, **уже есть на пине**. Это `Shortcuts`/`Actions`/`Intent` с
  `is_enabled` (rtwk-framework `focus/shortcuts.rs:43,132,267,1481`), `FocusScope`
  (`focus/widgets.rs:614`), `ListenableBuilder`/`ValueListenableBuilder`
  (`foundation/listenable_builder.rs:131,248`), rtwk-hooks (`use_listenable`, `use_effect`,
  `use_controller`…), `EditingKeys` (rtwk-editing `key_hook.rs`: ключи приложения раньше поля;
  kill ring и история там названы делом приложения, `key_hook.rs:34,73`), `ListView::item_text` +
  `ListView::selection_of` (rtwk-scroll `list_view.rs:791,808`) и `ListController::jump_to_index_rows`
  (`:272`). Порт из этого использует только `ListenableBuilder` в нескольких местах. `Shortcuts`,
  `Actions`, `Intent`, `FocusScope` и hooks в `src/` не встречаются ни разу.
- Свежий main нужен только семье «выделение и копирование». От него нужны `CopySource`
  (rtwk-rich `source_select/mod.rs:52`), `SourceSelectable` (rtwk-widgets
  `gestures/source_selectable.rs:90`) и опции `MarkdownView` для Codex (`markdown/view.rs:963-979`).
  sel-028 (`08ea94373`, ещё не в main) нужен там же и в Find.
- **Новых пробелов rtwk не доказано.** Три места, где существующих средств правда не хватает, уже
  заведены на стороне rtwk: `list-source-anchor`, `lazy-region`, `editing-range-styles` (раздел 7).
- Баги-кандидаты из ревью:
  - **S10-12 подтверждён замером.** Поиск без совпадения на 10k строк занимает 58–165 мс на каждую
    клавишу, на 1k строк 5–16 мс (release). Если хранить свёрнутый регистр, выходит 0,9–4 мс.
  - **S10-13 подтверждён по коду.** `ThreadUiMap` ничего не удаляет, хотя core забывает треды.
  - **S10-02 подтверждён по коду.** Build пишет в ячейки, которые читает обработчик клавиш.
  - **S10-14 хрупок.** В core уже есть `SubmitReceipt::Feature`, и он делает флаг `answered`
    ненужным. Ошибочный ввод не воспроизведён.
- Объём. Порт = 203 945 production-строк, эталон = 234 576: **87 %**, совпадает с
  architecture.md (подсчёт — раздел «Счётчик строк»). Session (`pages/session/**` + `widgets/{finder,
  thread_ui,composer_draft*,directives}` + `core/kit/vim` + core `screens/{chat,composer,transcript}`)
  = 50 532 против 84 840 у эталона (60 %). Дизайн убирает ≈2 800–3 700, добавляет каркас ≈1 200,
  нетто ≈ −1 600…−2 500 (раздел 6). Остальное — семантика Codex.

## 1. Дерево компонентов

Как на Flutter. Каждый узел — виджет со своим `State` или без состояния. Данные домена приходят
сверху (`Provider<ThreadModel>`, `select`), состояние UI лежит в контроллерах `SessionUi` (раздел 2).
Ни один `State` не держит копий чужого состояния.

```text
SessionPage (route Navigator'а; StatelessWidget)
└─ Provider<SessionScope>                 // что видно всем ниже: Hs, keymap, тема
   └─ Workspace (StatefulWidget: раскладка 1–2 панелей, фокус между ними)
      ├─ SessionView(thread=A, active=true)
      └─ SessionView(thread=B, active=false)?        // вторая панель (side), без ввода
SessionView (StatefulWidget; ключ = ThreadId)
└─ Provider<ThreadModel>(thread) + InheritedSessionUi(ui: Rc<SessionUi>)
   └─ FocusScope(node = ui.scope, autofocus = active)
      └─ Shortcuts(SessionShortcuts::of(keymap)) → Actions(SessionActions)   // раздел 4
         └─ Column
            ├─ Expanded(Transcript)              // один retained ListView, раздел 5
            ├─ ModeFooter                        // Find-строка / Select / Copy, по ui.mode
            ├─ BottomPane (LayoutBuilder)        // статус, баннеры, вопросы, очередь
            │  ├─ StatusRows
            │  ├─ Banners
            │  └─ ComposerSlot → Composer | QuestionsEditor | ForkWait | Lock
            └─ Footer                            // подсказки из FocusManagerKeys::active_keys
      └─ DirectiveListener (лист, как сейчас) → SessionActions.on_edge
SheetHost = вложенный Navigator в IntrinsicHeight над BottomPane (ADR-013, без своего стека)
```

Псевдокод build основных узлов (rtwk API пина):

```rust
// Workspace: решает только раскладку и активную панель. Presentation{Solo,Focused,Passive}
// не уходит ниже: SessionView получает `active: bool`.
fn build(&self, w: &Workspace, cx) -> AnyWidget {
    let ids = select::<Session, _, _>(cx, |s| s.visible_threads());  // 1 или 2
    let active = select::<Session, _, _>(cx, |s| s.active_thread());
    let uis = cx.read::<UiApp>().thread_ui();                         // ThreadUiMap
    let panes = ids.iter().map(|id| SessionView { ui: uis.get(id), active: Some(id) == active.as_ref() }
        .with_key(Key::value(id.clone())));
    LayoutBuilder::new(move |_, c| split(c.max_width, panes)).into()
}

// SessionView: без собственных копий. Флаги политики считаются в build из select и становятся
// конфигурацией Actions (это не запись в состояние).
fn build(&self, w: &SessionView, cx) -> AnyWidget {
    let ui = w.ui.clone();
    let policy = select::<ThreadModel, _, _>(cx, InputPolicy::of);   // running, queued, asking, owned…
    let keymap = watch::<Rc<Keymap>>(cx);
    FocusScope::new(ui.scope.clone(), Shortcuts::new(session_shortcuts(&keymap),
        Actions::new(column![
            Expanded::new(1, Transcript { ui: ui.clone() }),
            ModeFooter { ui: ui.clone() },
            BottomPane { ui: ui.clone() },
            Footer,
        ])
        .action(CallbackAction::new(cx.map(|i: OpenFind| Msg::Find(i))).enabled(true))
        .action(CallbackAction::new(cx.map(Msg::BannerKey)).enabled(!policy.running && !ui.shortcuts.open()))
        .action(CallbackAction::new(cx.map(Msg::EditQueued)).enabled(policy.edit_queued))
        // … одно действие на Intent, enabled = политика
    )).into()
}

// Composer: TextArea + EditingKeys (ключи раньше поля: `?`, `←` на пустом поле, vim, история, kill ring).
fn build(&self, w: &Composer, cx) -> AnyWidget {
    let c = w.ui.composer.controller.clone();
    EditingKeys::new(composer_keys(w.ui.composer.clone()),            // EditingKeys, key_hook.rs
        TextArea::new().controller(c).focus_node(w.ui.composer.node.clone())
            .on_submitted(cx.map(Msg::Submit)))
        .into()
}

// Footer/подсказки: производное от черновика читается у потребителя.
fn build(&self, _: &FooterMode, cx) -> AnyWidget {
    let ui = InheritedSessionUi::of(cx);
    ListenableBuilder::new(ui.composer.listenable(), move |_| {
        footer_line(ui.composer.empty(), ui.composer.shell(), ui.composer.vim_label())
    }).into()
}
```

## 2. Кто чем владеет (раздел ChatState)

Сегодня `ChatState` (`session_page.rs:115-170`) — это 21 поле. Из них 8 — зеркала контроллеров
`ThreadUi` в `Rc<RefCell<…>>` (`composer`, `draft`, `modes`, `selection`, `find`, `keymap`,
`control`, `banner_blocked`). Они нужны только потому, что обработчик клавиш поставлен один раз на
`node` (`session/input.rs:63-…`) и иначе не увидит текущий тред. Ещё 4 поля — производные черновика
(`draft_empty`, `search_rev`, `draft_shell`, `draft_vim`), их 13 раз синхронизирует `sync_draft`.
Ещё 22 контроллера лежат в `Finder::held` (TypeId→Box<dyn Any>, `finder.rs:168,236-254`).

| Состояние | Владелец в дизайне | Тип | Кто читает |
|---|---|---|---|
| Факты треда (очередь, ход, вопросы, имя, ошибки) | core `ThreadModel` (как сейчас, ADR-003) | `Provider<ThreadModel>` | `select` у потребителей |
| Одноразовые сигналы (`submit_seq`, restore, due) | core, читает `DirectiveListener` (как сейчас) | `Edge` → `SessionActions` | одно место |
| Текст, каретка, undo | `ComposerUi.controller` | `TextEditingController` | Composer, Footer через `ListenableBuilder` |
| Элементы черновика, kill ring, история, vim | `ComposerUi.draft` (`ComposerDraft`, как сейчас) | контроллер | Composer, Footer |
| Фокус панели | `SessionUi.scope` | `FocusScopeNode` | Workspace переводит фокус |
| Режим истории (Plain/Find/Select/Copy/Browse/Detailed) | `TranscriptUi.mode` | `ValueNotifier<Mode>` | Shortcuts-слой, ModeFooter, Transcript |
| Прокрутка и чтение (follow, unseen) | `TranscriptUi.follow` (`Follow` + `ListController`, как сейчас) | контроллер | Transcript, «↓ новое» |
| Выделение | `TranscriptUi.selection` (`SelectionAreaController`) | контроллер | Transcript, Copy, Esc |
| Find: запрос, совпадение | `TranscriptUi.find` (`Finder` без `held`) | контроллер | ModeFooter, Transcript |
| Каретка Select | `TranscriptUi.select` (`Select`) | **именованное поле** вместо `held` | то же |
| Copy-режим, `Marks`, `Disclosed`, `Activity`, закладки, inline history | `TranscriptUi.{copy,marks,disclosed,activity,bookmarks,inline}` | именованные поля | Transcript |
| Вопросы: открыт ли редактор, черновики | `SessionUi.asking` (`Asking` без `answered`) | контроллер | ComposerSlot |
| Оверлей подсказок `?`, меню `/presets` | `SessionUi.shortcuts`, `SessionUi.presets` | `ValueNotifier<bool>` | Footer, Actions.enabled |
| Баннер бэкенда (курсор, скрыт) | `SessionUi.banner` (`BannerGate`) | контроллер | Banners |
| Форк в процессе, подтверждение стартового черновика | `SessionViewState` (локально) | поля `State` | только SessionView |
| Sparkle | `ComposerUi.sparkle` — входы через `select` в своём build | контроллер | Composer |

`SessionUi = { scope, composer: ComposerUi, transcript: TranscriptUi, asking, banner, shortcuts,
presets }` — это сегодняшний `ThreadUi` с явными полями. Живёт в `ThreadUiMap` и удаляется, когда
core забывает тред (S10-13).

## 3. Подписки

- **Перерисовка от контроллера** делается через `ListenableBuilder` или `ValueListenableBuilder` у
  потребителя, или `use_listenable` в hook-виджете. Целиком `SessionView` от черновика не
  перестраивается.
- **Реакция с эффектом** (строки попапа упоминаний, `Refresh`, `Redraw`) — это
  `use_effect(deps=[ui ptr], || { add_listener; move || remove_listener })`. Можно и hook-виджет
  `ListenerScope(listenable, on_change)`. Одна обёртка заменяет 24 пары `add_listener`/`remove_listener`
  (`composer/mod.rs:660-686`, transcript `listen*`). Отписка при смене треда происходит сама,
  потому что меняется ключ (`deps`).
- **Модель** читается через `select::<ThreadModel>` в build потребителя: `InputPolicy::of` в
  SessionView, `QueueRows` в BottomPane. `Frame::read` + `tell` (`session/frame.rs:157-179`)
  исчезают.
- **Одноразовые сигналы**: `DirectiveListener` остаётся (`widgets/directives.rs`). Его обоснование
  проверено: зависимый, который и так перестраивается, не узнаёт об изменении части, выбранной
  `select` (`directives.rs:7-13`). Это свойство фреймворка, оно решается листом-слушателем, пробела
  здесь нет. Edge'и идут в `SessionActions`, а не в `ChatState::update`.

## 4. Фокус и Actions

```text
FocusScope(SessionView) ── Shortcuts(глобальные сессии: Ctrl+T, Ctrl+F, leader [, Ctrl+X b…)
  ├─ Focus(Transcript)  ── Shortcuts(режимные: по ui.mode — Find/Select/Copy/Browse)
  ├─ Focus(ModeFooter: TextField запроса Find)
  └─ Focus(Composer)    ── EditingKeys(пустое поле `?`/`←`, vim, kill, история, вставка)
                          └─ TextArea
```

- Сегодня порядок «кто первый» зашит в `input.rs:63-470`: меню presets, затем фокус ячейки, затем
  клавиши выделения Find, затем чтение Find, затем … поле. В дизайне этот порядок — **фокус**. В
  режиме Select/Copy/Browse фокус на `Focus(Transcript)`, его `Shortcuts` получают клавишу первыми.
  В Plain фокус на поле, и `EditingKeys` берут свои клавиши раньше `TextArea`. Непринятое уходит
  вверх в `Shortcuts` сессии, как во Flutter.
- Режимное меню `/presets` открыто, значит фокус на его `Focus` (сейчас это флаг
  `banner.quick_menu`). Отказ «любая другая клавиша закрывает и уходит в поле» делается как
  `KeyEventResult::Ignored` после `close()`.
- Политика (`banner_blocked`, `control`) — это `CallbackAction::enabled(..)`, посчитанный в build из
  `select` (`shortcuts.rs:234`). Выключенное действие не берёт клавишу, и она идёт дальше
  (`shortcuts.rs:369`). Ячеек, которые пишет build и читает обработчик, больше нет.
- Подсказки футера берутся из `KeyBindings::hints`/`Shortcuts::hints` и
  `FocusManagerKeys::active_keys`, а не из отдельной таблицы.
- Аккорды keymap Codex (переназначаемые действия, `leader`) становятся
  `Shortcuts::new(session_shortcuts(&keymap))`, это сборка из `Keymap` в build. `LeaderKey` есть
  (`shortcuts.rs:397`). Таблица `ActionId → Intent` — семантика Codex и остаётся (`keymap/*`).

## 5. Режимы истории чата на одном retained-списке

- **Сейчас** при входе в Find/Select/Copy `ListView` меняется на `SelectableList`
  (`transcript_pane.rs:2117-2122`, `.selection_text(..)` возвращает другой тип). Элемент
  пересоздаётся, позицию возвращают в post-frame `Msg::Keep/KeepRow/Restore`
  (`transcript_pane.rs:1717-1749`) с `anchor`/`restoring`.
- **Дизайн, фаза 1 (пин).** Список **всегда** собирается как `.selection_text(texts)`. `ItemTexts`
  ленивый: `text(i)` по запросу, `row_text_cache` уже кэширует по ревизии элемента
  (`transcript/row_text.rs:152-230`). Тип виджета не меняется, ключ один, позиция и выделение
  переживают смену режима. `Msg::Keep/KeepRow/Restore`, `texted`, `anchor` и `restoring` уходят.
  Режим — только `TranscriptUi.mode`: от него зависят `Shortcuts` транскрипта, декорации (каретка
  Select, подсветка Find) и ModeFooter. **Проверить до начала:** в Plain мышь выделяет так же, как
  в эталоне (сейчас в Plain выделение идёт по смонтированным ячейкам, а не по `ItemTexts`).
  Проверка — oracle-тесты `transcript_view_*` выделения мышью.
- **Detailed ↔ normal (Ctrl+T) и Browse.** Это разные наборы строк с общими ключами элементов.
  Позицию переносят «первая видимая строка + отступ» → `jump_to_index_rows` (`list_view.rs:272`).
  Первая видимая читается из `RenderList` (`with_render_list`, `transcript_pane.rs:171-187`).
  Публичного чтения окна у `ListController` нет (раздел 7, P1). Это одно зарегистрированное
  исключение до `list-source-anchor`.
- **Фаза 2 (после sel-028).** `selection_text` исчезает. Замена `item_text` — одна строка на элемент
  (`list_selection.rs:68-84`). Многострочным ячейкам нужен `lazy-region` (заведён) или разбиение
  на строки-элементы, а перенос — дело rtwk, поэтому разбиение не берём. До `lazy-region` фаза 1
  остаётся на пине или ветке с sel-028, где `selection_text` ещё есть. Find в фазе 2: поиск по
  своей модели → `jump_to_index` → `select_between(SelectionPoint)`. `RowTexts::point` уже есть
  (`transcript/find.rs`).

## 6. Механика у нас → чем заменяется → сколько строк уходит

Строки — без тестов и комментариев (по частям — `/tmp/avr/loc.py`, расхождение с cloc ≤2 %). «Уходит» — это оценка.

| Механика | У нас (файл:строки, строк) | Сторона | Замена в дизайне | Уходит |
|---|---|---|---|---|
| Ручной диспетчер клавиш | `session/input.rs` 606, `key_actions/*` 238, `keys.rs` 67 | A (пин) | §4: FocusScope + Shortcuts/Actions + EditingKeys | −350…−450 |
| Зеркала ChatState и `tell` | `session_page.rs:115-215`, `frame.rs:157-179`, `bottom.rs:180-189` | A (пин) | §2: `select` в build + `CallbackAction::enabled` | −80 |
| Производное черновика | `sync_draft` ×13, 4 поля | A (пин) | `ListenableBuilder` у Footer/подсказок | −60 |
| Ручные listen/unlisten | 24 `add_listener`, 23 `remove_listener` | A (пин) | `use_effect`/`ListenerScope` | −120 |
| `Finder::held` (сервис-локатор) | `finder.rs:168,236-254` + 22 вызова | C | именованные поля `TranscriptUi` | −30, и уходит `dyn Any` |
| Смена списка по режимам | `transcript_pane.rs:1717-1749` + Keep/KeepRow/Restore/anchor | A (пин) | §5 фаза 1 | −150…−200 |
| Закладки чтения при смене представления | `transcript_pane.rs:195-350` | C + P1 | остаётся, через одно исключение | 0 (−80 после `list-source-anchor`) |
| Обход RenderTree | `with_render_list` (`transcript_pane.rs:171`), `prompt_header.rs:357-364` | P1 | одна функция-исключение; `ListView::list_object` (`list_view.rs:1029`) | −20 |
| Каретка Select по графемам/колонкам | `transcript/select.rs` 1077 | C | остаётся; после sel-028 `SelectionTarget::of` → `select_between` | −30 |
| Хост SelectionArea, правый клик | `transcript/selection.rs` 523, hit test `:515-545` | A/проверить | проверить, отдаёт ли `SelectionAreaController` точку по координате; иначе исключение | 0…−40 |
| Копирование: источник блоков | `copy.rs:521-772` (`normalized`, `sources`, `rendered_blocks`, `take_source`, `literal_blocks`) ≈250 | A (main) | `CopySource` FenceBuilder + `SourceSelectable` + `Span::copy_as` | −150…−200 |
| Копирование: задание, журнал, Copy-режим | `copy.rs` остальное ≈700 | C | остаётся (ADR-013: факт в core, строка в UI) | 0 |
| Markdown-копия | `markdown_copy.rs` 479 | C | остаётся (поведение эталона `markdown_copy.rs`) | 0 |
| Find | `finder.rs` 818, `find.rs` 189, `find_footer.rs` 551 | C | + свёрнутый текст в `RowTextCache` (S10-12); после sel-028 `impl ItemTexts for RowTexts` уходит | −40 / +30 |
| Редактор: kill/yank, история, переназначаемые действия | `composer/editing.rs` 1080 | C (rtwk: «kill ring is the application's», `key_hook.rs:73`) | под `EditingKeys` вместо `node.on_key_event` | −40 |
| Синхронизация элементов | `composer_draft.rs:304-343`, `changed()` `:1352` | C + `editing-range-styles` | остаётся (`change_since` уже от rtwk) | 0 (−150 после пробела) |
| Undo/redo (G6) | контроллер rtwk (`text_editing.rs:538-560`) | A, уже | раздел 6a | 0 |
| Vim | `core/kit/vim` 1463, `composer_draft/vim.rs`, `composer/vim.rs` | C | остаётся | 0 |
| Picker | `widgets/picker/*` 2204 | C в основном | `SelectionController<RowId>` вместо `<usize>`, курсор держится по ключу при фильтре | −40 |
| Мерка истории inline | `transcript/inline_history.rs:232-290` (свой `RenderObject` + офскрин `WidgetTree` в `compute_max_intrinsic_height`) | проверить | если высота неверна из-за intrinsic-размера виджета rtwk, это баг rtwk, а не пробел; тогда обычный `IntrinsicHeight` | −80 |
| `break_lines` из `rtwk_render::objects` | `widgets/measure.rs:8`, `cells/{exec,exploration,tool_call}` | A | путь через фасад `rtwk::render::break_lines` (re-export `rtwk/src/lib.rs:213`) | 0 (импорт) |
| `CustomPaint`/`CellPainter` | blossom, effort, sparkle, usage, status bar, `copy.rs:1291` `Reversed` | A, легально | остаются. `Reversed` заменить стилем выделения `SelectionArea` | −30 |
| Тема, палитра, inset (G54, footer palette, pane inset) | — | A | `ColoredBox`/`Color::DEFAULT`, `TerminalBrightness`, `IntrinsicHeight` | забрать |
| Нижняя панель «с приоритетами» (S10-16) | `session/bottom.rs` 279 | C | `LayoutBuilder` по `max_height`. Во Flutter `PriorityColumn` тоже нет, это не пробел | 0 |

Итого ≈ −1 300…−1 700 прямых строк. Ещё ≈ −1 500…−2 000 даёт развал `session/*` (2968) и
`session_page.rs`: исчезают маршрутизация `ChatMsg`, зеркала и `Frame`. Новый каркас (§9) займёт
≈ +1 200.

### 6a. G6 и G12

- **G6 (undo/redo).** Доделать на текущем API. Undo — это `TextEditingController::undo/redo`
  (`text_editing.rs:549-560`). Шаг применяется как `replace`, `change_since` даёт диапазон. Элемент,
  в который «врезалось» изменение, сейчас теряется (`composer_draft.rs:322-330`). Решение
  приложения: хранить снятые элементы (`(start, label, payload)`) и поднимать их обратно, когда
  следующее изменение вставляет ровно тот же `label` в ту же позицию (undo). Это ≈60 строк в
  `composer_draft.rs`. Когда придёт `editing-range-styles`, заменить на атомарные диапазоны.
- **G12 (выделение по ячейкам таблиц)** в брифе. В `rtwk-gaps.md:109` номер G12 занят строкой
  редактора, номер стоит переименовать. Делать на текущем API, но всё в позициях своей модели
  `(row, offset)` с одной точкой перевода в rtwk (`RowTexts::point`). Тогда переход на sel-028
  меняет одну функцию. Работа ложится в семью F5.

### 6b. Замер каркаса core (коротко)

- `/rename`. Порт: core 511 (`features/rename/mod.rs` 379 + `title.rs` 132) + UI 126 + ≈25 строк
  касаний (`threads.rs` очередь/имя, `commands.rs`) = **≈660**. Эталон: `interaction.rs:552-625`
  (71) + подсказка имени в `app/thread_title.rs` + set/updated ≈ **270**, то есть ×2,4. Из 511
  строк core:
  - поведение ≈340 (`title.rs` повторяет эталон; `open`/`set`/`blocked`/`suggestion` ≈110; три
    счётчика поколений и удержание очереди ≈100);
  - регистрация типов ≈100 (7 enum + 15 ассоциированных типов `impl Feature` + `rpc_list!`);
  - доставка ≈45 (slash→Intent→`cx.thread`→`thread_fact`→`thread_intent`; `on_interest` open/close);
  - преобразования ≈16 (`wire`/`decode`/`note_tone`/`Interest::thread`).
- `/status`. Порт: core 1 832 + UI 2 197 = 4 029, эталон `tui/src/status` 2 107, то есть ×1,9.
  Здесь это в основном поведение, разнесённое на факты (core) и рисование (UI), а не связки.
  Подробно по категориям не разбирал.
- **Вывод.** Связки каркаса — ≈30 % фичи в core, остальное — поведение и полезная отсечка
  устаревших ответов. Убрать без вреда можно макрос `feature!` для 15 ассоциированных типов и
  `Never<Self>` (≈15 строк × ~30 фич) и одно поколение на подсказку вместо трёх в `/rename`.
  Слои, typed events и тикеты RPC не трогаются.

## 7. Доказанные пробелы rtwk

Новых пробелов нет. Каждая «невозможность» ниже уже заведена у rtwk. Для каждой указано, что я
пробовал:

| # | Что нужно | Пробовал | Почему не выходит | Уже заведено |
|---|---|---|---|---|
| P1 | Первая видимая строка `ListView` и отступ в ней без render tree (во Flutter — `ItemPositionsListener` из `scrollable_positioned_list`) | `ListController` (`list_view.rs:239-290`: только `jump_to_index[_rows]`, `ensure_index_visible`); `ScrollNotification` (метрики в строках, не в элементах); `ListView::list_object` (`:1029`, публичный, но отдаёт `RenderList`) | чтения окна списка в элементах нет. Остаётся одна функция-исключение | `list-source-anchor` (якорь по источнику снимает и чтение) |
| P2 | Многострочный элемент как один текст выделения после sel-028 | `ListView::item_text` (`list_view.rs:791`): «an item's text is one line» (`list_selection.rs:82-84`, debug-проверка `:1304`) | ячейка транскрипта — абзацы; дробить на строки значит переносить текст в приложении | `lazy-region` |
| P3 | Атомарные элементы черновика (вставка, упоминание, изображение) | `TextEditingController` + `TextBuffer::change_since` (`text_buffer.rs:666`); `EditingKeys` | контроллер не знает диапазонов: каретку нельзя запретить внутри, undo не восстанавливает полезную нагрузку (§6a — обход) | `editing-range-styles` |

Ревью предлагало и другое, но средства для этого есть: `PriorityColumn` (есть `LayoutBuilder`),
FocusScope/Actions (есть на пине), hooks/ListenableBuilder (есть на пине), «потеря зависимостей при
запланированном rebuild» (это поведение `select`, его решает лист-слушатель, §3).

## 8. S10-01..19 → место в дизайне

| # | Подтверждён кодом | Сторона | В дизайне | Строк |
|---|---|---|---|---|
| 01 | да: `ChatState` из 21 поля, 8 зеркал | наше | §1–2: SessionView + `SessionUi` | −1 500…−2 000 (с 06) |
| 02 | да: `frame.rs:157-179`, `bottom.rs:180-189`, `overlay.rs:28` | наше | §4: `enabled` из `select` | −80 |
| 03 | да: 22 вызова `held` | наше | §2: именованные поля | −30 |
| 04 | да: `sync_draft` ×13 | наше | §3: `ListenableBuilder` | −60 |
| 05 | да | наше | §3: `select` у потребителя | в 01 |
| 06 | да: `input.rs` 606 | наше, rtwk есть на пине | §4 | −350…−450 |
| 07 | да: `transcript_pane.rs:1717-1749` | наше (фаза 1), rtwk (`lazy-region`, фаза 2) | §5 | −150…−200 |
| 08 | да (закладки 195-350) | rtwk `list-source-anchor` | §5, P1 | −80 потом |
| 09 | да: `with_render_list`, `prompt_header.rs:357` | наше + P1 | одно исключение | −20 |
| 10 | да | rtwk `editing-range-styles`; G6 — наше | §6a | 0 / −150 потом |
| 11 | частично: клавиатурные движения — по дизайну rtwk на стороне приложения | наше | Select на позициях `(row, offset)`, перевод в одной точке | −30 |
| 12 | **да, замер**: 10k строк × 0,6–2 КБ без совпадения — 58–165 мс на клавишу (1k: 5–16 мс); с хранимым свёрнутым текстом 0,9–4 мс. Причина — `FoldedText::new` выделяет `String` и `Vec<(usize,Range)>` на каждую строку на каждый запрос (`finder.rs:880-912`) | наше | свёрнутый текст в `RowTextCache` с ревизией элемента; карта байтов — только на найденной строке | +30 |
| 13 | **да**: `ThreadUiMap` без удаления (`thread_ui.rs:848-879`), core забывает (`app.rs:4885`, `threads.forget`) | наше | `follow_core`: `thread_ui.retain(|id| core.threads.contains(id))` | +15 |
| 14 | хрупко: `answered` (`questions.rs:36,183-191`). Ошибочный ввод не воспроизведён (`send_next` не двигает `last_submit`) | наше | ответ через `SubmitReceipt::Feature` (`threads.rs:2714-2730`, уже есть, им пользуется `lifecycle.rs:107`); флаг уходит | −20 |
| 15 | да: `Presentation` в 12 файлах, 26 мест | наше | Workspace решает; SessionView получает `active` | −40 |
| 16 | нет нужды | не делать | `LayoutBuilder` | 0 |
| 17 | да: 24/23 | наше | §3 `use_effect` | −120 |
| 18 | да: `copy.rs:521-772` | rtwk main (`copy-source`) | F5 | −150…−200 |
| 19 | счётчик есть (`/tmp/avr/loc.py`, перенести в `tools/rtwk-port/loc/`) | наше | §11, R-LOC | — |

## 9. Что строит каркас

Один агент (`codex-porter`, Opus) на ветке `session-frame`, на пине. Поведение не меняется:
каждый шаг проходит oracle-шарды `transcript_view_*`, `chatwidget_*`, `bottom_pane_*` без новых
красных.

1. `src/widgets/thread_ui.rs`. `ThreadUi` становится `SessionUi { composer: ComposerUi,
   transcript: TranscriptUi, asking, banner, shortcuts, presets, scope }` с именованными полями.
   `held` пока остаётся как `#[deprecated]` прокладка, чтобы семьи переводили свои вызовы сами.
   Плюс `ThreadUiMap::retain` и вызов в `app/mod.rs::follow_core` (S10-13).
2. `src/pages/session/intents.rs` (новый): `Intent`-типы сессии, по одному на действие keymap
   (`OpenFind`, `BeginSelect`, `Interrupt`, `CyclePermission`, `EditQueued`, `BannerKey(n)` …), и
   `session_shortcuts(&Keymap) -> Shortcuts`.
3. `src/pages/session/view.rs` (новый): `SessionView` + `SessionViewState` (форк, стартовый
   черновик), `InputPolicy::of(&ThreadModel)` и `Actions` с `enabled`. Сюда переезжает
   маршрутизация из `session_page.rs`.
4. `src/pages/session/workspace.rs` (новый, из `side_pane.rs`): раскладка и `active`.
   `Presentation` уходит.
5. `src/widgets/listen.rs` (новый): `ListenerScope(listenable, on_change)` поверх `use_effect`.
6. `session/input.rs` сводится к `EditingKeys` композера (пустое поле `?`/`←`) и к `Shortcuts`
   транскрипта по `mode`. `frame.rs` `tell`, `bottom.rs` `banner_blocked`, зеркала `ChatState`
   удаляются.
7. `session_page.rs`: `SessionPage` = маршрут + `Provider<SessionScope>` + `Workspace`.

Порядок: 1 → 2 → 3 → 6 → 4 → 5 → 7. Шаги 1–3 вместе — один коммит, который компилируется
(старый путь клавиш ещё жив), 6 — переключение. Оценка: 2–3 дня агента.

## 10. Семьи переноса (параллельно, без общих файлов, после каркаса)

| Семья | Файлы-владельцы | Пункты | Ждёт |
|---|---|---|---|
| F1 Composer | `composer/*` (кроме `vim.rs`), `widgets/composer_draft.rs`, `composer_draft/{clipboard,mentions,remote,restricted,search}.rs`, `footer/{hints,lead,entries}.rs` | S10-04, 17 (композер), G6, `EditingKeys` | пин |
| F2 Vim | `composer/vim.rs`, `composer_draft/vim.rs`, `core/kit/vim/*` | перевод на `EditingKeys` | пин |
| F3 Transcript list | `transcript_pane.rs`, `transcript/{follow,pager,browsing,prompt_header,history,inline_history,turn_details}.rs` | S10-07 (фаза 1), 08, 09, inline_history | пин; фаза 2 ждёт sel-028 + `lazy-region` |
| F4 Find | `widgets/finder.rs`, `transcript/{find,find_footer,row_text,item_text}.rs` | S10-12, удаление `held` из `Finder` | пин; фаза 2 (`ItemTexts`) ждёт sel-028 |
| F5 Select/Copy | `transcript/{select,select/*,selection,copy,copy_feedback,markdown_copy,markdown_text,activity_focus}.rs` | S10-11, 18, G12, `SelectionTarget::of` → `select_between` | **перепин на main** (copy-source); sel-028 для `select_between` |
| F6 Bottom & questions | `session/{bottom,slot,questions,send,edges,escape,leave,lock,presets,chord_guide}.rs`, `banners.rs`, `live/*` | S10-14, 16, остатки 02 | пин |
| F7 Picker | `widgets/picker/*` | курсор по ключу | пин |

`inline_history.rs` отдан F3, поэтому `transcript/history.rs` и `inline_history.rs` больше ни у
кого не встречаются. `footer/*` поделён между F1 (подсказки черновика) и каркасом (`hints` из
`active_keys` — шаг 6). Если это пересечение мешает, `footer/hints.rs` остаётся за каркасом, а F1
только читает его.

Перепин. Отдельной задачей поднять пин до main `0da9e0dae` (146 коммитов). Это нужно только F5;
остальные семьи идут на пине. Ветку sel-028 F5 берёт, когда она попадёт в main.

## 11. Rules-тесты дизайна (`--test rules`)

1. `pages_do_not_touch_render_objects`: в `src/**` запрещены `use rtwk_render::`,
   `.render_tree()`, `.render_object_of(`, `impl RenderObject`, `HitTestResult`. Исключения — явный
   список с id пробела:
   - `transcript_pane.rs::with_render_list` (P1);
   - `prompt_header.rs` (P1);
   - `transcript/selection.rs` hit test (проверить, иначе P-новый);
   - `transcript/inline_history.rs` (до проверки).
   `break_lines` и `BoxConstraints` разрешены только через фасад `rtwk::render`. `CustomPaint` и
   `CellPainter` разрешены как публичный виджет.
2. `no_type_registry`: `TypeId` + `dyn Any` в `src/**` запрещены (ловит `Finder::held`).
3. `no_state_writes_in_build`: внутри `fn build`/`fn view` и вызываемых из них `pages/session/**`
   нет `.set(`/`.borrow_mut()`/`.replace(` на `Rc<Cell|RefCell>`-полях `State`. Проверяется
   эвристикой по AST (syn): поле типа `Rc<Cell<_>>` в `State` плюс запись в теле `build`.
4. `no_manual_listen`: `add_listener` вне `widgets/listen.rs` и `rtwk`-контроллеров запрещён.
5. `keys_through_actions`: `set_on_key_event` и `Focus::on_key` в `pages/session/**` запрещены,
   кроме списка (`EditingKeys` композера).
6. `missing_mechanism_is_a_gap`: новый файл или функция из списка п.1 без `// gap: <id>`, у которого
   есть строка в `rtwk-gaps.md` и тест `kit::pending(<id>)`, — ошибка. Это правило портеров
   «недостающая универсальная механика = строка пробела + pending, а не код в приложении».
7. `R-LOC`: `tools/rtwk-port/loc/` (счётчик `/tmp/avr/loc.py`: без тестов и комментариев) считает
   строки по функциям из `refs/codex-registry.csv` и сравнивает с эталоном. Трёхзначный рост
   функции без записи в `loc-budget.csv` — ошибка. `hubs_only_shrink` остаётся.

## Что решает человек

1. Утвердить дерево (§1) и владение (§2). В частности: `SessionUi` с именованными полями вместо
   `ThreadUi::held`.
2. Фаза 1 §5 (всегда `selection_text`) — после проверки мышиного выделения в Plain.
3. Перепин на main только ради F5, или всех сразу.
4. G6 доделать на текущем API (§6a), G12 вести в F5.

## 6c. Четыре вопроса по сложным частям (architecture.md «Primary architectural objective»)

Счётчик один для обеих сторон: production-строки, без `*test*.rs`, `tests/`, `#[cfg(test)]` и
комментариев (раздел «Счётчик строк»). Эталон Session = `chatwidget{.rs,/}` + `bottom_pane/` +
`transcript_view{.rs,/}` = **84 840**. Порт Session = `pages/session/**` + `widgets/{finder,
thread_ui,composer_draft*,directives}` + `core/kit/vim` + core `screens/{chat,composer,transcript}`
= **50 532 (60 %)**. Ориентир 25 % ≈ 21 000. Этот дизайн даёт нетто −1 600…−2 500, то есть ≈57 %:
**одного рефакторинга каркаса для 25 % мало**. Остальной объём сидит в частях ниже.

| Часть | Порт | Эталон | % | (1) композиция rtwk? | (2) универсальна? | (3) почему нет в rtwk / (4) почему столько кода Codex |
|---|---|---|---|---|---|---|
| Transcript (`transcript/` + `transcript_pane.rs`) | 10 760 | `transcript_view` 9 167 | **117 %** | да, большей частью: ListView+SelectionArea+Shortcuts | список с режимами — да; режимы Find/Select/Copy — нет | (4) Восстановление позиции, свой кэш строк-текстов, режимы как отдельные контроллеры с ручным согласованием. После §5 ожидается ≈7 000. Цель ≈3 500 требует сделать Copy-режим, Select-каретку и Find одной политикой над одной моделью позиций, а не тремя |
| Cells (`cells/`) | 9 618 | `history_cell*`+`exec_cell`+`markdown_render`+`diff_render` 11 571 | **83 %** | да: rtwk-rich Markdown/Diff/Code заменяет рендереры | рендер — да (в rtwk есть) | (4) Раз рендереры взяты у rtwk, 83 % — подозрительно много. Отдельный аудит: собственные тексты для поиска (`cells::text`), измерения переноса (`break_lines` ×3), разметка ячеек руками. Это самый крупный рычаг вне каркаса |
| Composer (`composer/` + `composer_draft*` + vim) | 8 527 | `chat_composer`+`textarea` 14 025 | 61 % | поле, undo, переносы — да (TextArea); vim, kill ring, история, вставки — нет | vim — нет (Codex); атомарные элементы — да | (3) атомарные диапазоны: `editing-range-styles` заведён. (4) vim 1 463 — честная семантика. Переназначаемые действия редактора (`editing.rs` 1 080) — keymap Codex, но разбор клавиш дублирует `Shortcuts`. Цель ≈5 000 |
| Footer (`footer/`) | 3 475 | footer/status `bottom_pane` 2 791 | **125 %** | да: Row+Text+LayoutBuilder | нет | (4) Подсказки собраны отдельно от привязок (`hints.rs`), анимации `effort.rs` (CustomPaint). С подсказками из `active_keys` (§4) ожидается ≈2 000 |
| Page/session (`session/` + корень `pages/session/*.rs`) | 11 026 | `chatwidget` (часть) | — | да: FocusScope/Actions/Provider | нет | (4) Монолит ChatState, разнесённый по файлам (нарушение «не прятать монолит по файлам»). §1–4 оставляют ≈4 000 |
| Find (`finder.rs` + find*) | 1 558 | `transcript_view/search.rs` | — | частично: `jump_to_index`+`select_between` | поиск по своей модели — нет | (4) семантика эталона (нет перехода по кругу, догрузка истории) |
| Picker | 2 204 | `list_selection_view` | — | да: ListView+SelectionController+TextField | фильтр с вкладками — частично | (4) вкладки, отключённые строки, сноски — Codex. Цель ≈1 500 |

Вывод. 25 % достижимо только вместе с аудитом Cells и сведением режимов Transcript к политике.
Каркас (§9) — необходимое условие: без него каждая функция снова проходит через ChatState.
Сложность Codex в rtwk не переносится: из перечисленного универсальна только механика P1–P3, и
она уже заведена.

## 12. Контрольное сравнение трёх реализаций

| Метрика | Эталон (codex-tui) | Порт сейчас (`a354850b0`) | rtwk-native после дизайна (оценка) |
|---|---|---|---|
| Production LOC Session | 84 840 | 50 532 (60 %) | ≈48 000 после каркаса; ≈30 000 после аудита Cells и режимов; ориентир 21 000 |
| Владельцы состояния | 1 монолит: `ChatWidget` 170 полей (+`BottomPane`) | `ChatState` 21 поле (8 зеркал) + `ThreadUi` 8 контроллеров + 22 типа в `held` + 47 `impl State` в session + 34 поля `Rc<Cell/RefCell>` | `SessionUi` с ≈12 именованными контроллерами; `State` только у листьев с локальным состоянием; 0 зеркал, 0 `Rc<Cell>`, которые пишет build |
| Связанность | всё через `ChatWidget` | ключи: `input.rs` знает Find, Select, Copy, presets, баннер, vim; build пишет политику для обработчика | ключи знает узел фокуса режима; политика — `enabled` действия; потребитель подписан сам |
| **Новый индикатор в футере** | ≈3 файла (`footer.rs` props, `bottom_pane/mod.rs` setter, вызов в `chatwidget`) — по структуре, не по коммиту | **9 production-файлов** в core и UI (`f126a0e81`, IDE-context: `small_cmds/{mod,seed}`, `chat/facts.rs`, `composer/mod.rs`, `footer/{flash,indicators,mod,strings}`, `session/slot.rs`) | 2: виджет `Indicator` (`select` факта + `Text`) и одна строка в `Footer`; факт в core — только если он от сервера |
| **Новый шорткат** | 2–3: keymap + `handle_key_event` ветка + подсказка | 4–5: `core/keymap/actions.rs`, defaults, `session/input.rs` или `key_actions/*`, `footer/hints.rs`, strings | 2: `Intent` + строка `session_shortcuts`, `Action` у владельца; подсказка из `active_keys` |
| **Новый режим transcript** | ≈4: `transcript_view` mode enum, render, keys, footer | **14 production-файлов** (`88214190f`, browse mode: core `select.rs`, `chat.rs`, `threads.rs`, `input.rs`, `slot.rs`, `transcript_pane.rs`, `browsing.rs`, `find_footer`, `follow`, `history`, `sheet`, strings ×2, `mod.rs`) | 3: значение `Mode`, `Shortcuts` режима на `Focus(Transcript)`, строка `ModeFooter`; список не меняется |
| Производительность | эталон: поиск — 1 элемент за кадр | S10-12: 58–165 мс на клавишу на 10k строк; perf-сценарии S1–S13 (`perf/`) | ≤4 мс на 10k (свёрнутый кэш); S1–S13 не хуже текущих |
| Паритет | эталон | oracle-шарды (`tests/oracle/*`), pty-сценарии | те же шарды без новых красных + pty-сценарии indicator/shortcut/mode |

Как проводить. Ветка каркаса (§9) прогоняет одни и те же три функции-примера в трёх
реализациях. Индикатор — «счётчик фоновых процессов», шорткат — «Ctrl+G: перейти к последнему
сообщению пользователя», режим — «Diff-режим транскрипта: только patch-ячейки». Для каждой:
файлы, строки, владельцы состояния, которых коснулись, и время агента. Для эталона — на копии
ветки, она не мержится. Результат — таблица в `docs/rtwk-port/research/`.

## 13. Архитектурные требования вместо счётных ratchet

`hubs_only_shrink` и подобные заменяются требованиями ниже. У каждого есть форма rules-теста.

| # | Требование | Форма теста (`--test rules`) |
|---|---|---|
| AR1 | Индикатор — это виджет + подписка | Каждый `struct *Indicator` в `footer/` — `StatelessWidget`, внутри `build` только `select`/`watch`, без `ChatMsg`. Тест: syn-обход `footer/**`; нет `impl State` у индикаторов, нет ссылок на `ChatState`/`Frame` |
| AR2 | Шорткат — это binding + Action | В `pages/session/**` нет `set_on_key_event` и `on_key_event` вне `EditingKeys` композера (белый список из одного файла). Каждый `ActionId` keymap сессии отображается в `Intent` (таблица `intents.rs`; тест сверяет с `keymap::actions`) |
| AR3 | Режим transcript — это политика | Ровно один `ListView` в `transcript/**`+`transcript_pane.rs` (syn: одно `ListView::builder`). `Mode` — enum в одном месте. Нет `add_post_frame_callback` для восстановления прокрутки (`Msg::Keep*` запрещены по имени) |
| AR4 | Build без побочных эффектов | syn: в `fn build`/`fn view` и в функциях, вызываемых только из них в `pages/session/**`, нет вызовов `.set(`, `.replace(`, `.borrow_mut()`, `cx.emit(` |
| AR5 | Владение явное и типизированное | Нет `TypeId`/`dyn Any` в `src/**` (кроме `rtwk`-API). Поле `Rc<RefCell<T>>`, где `T` — контроллер `ThreadUi`, в `State` запрещено (зеркала) |
| AR6 | Нет вручную синхронизированного производного | Поля `State`, чьи имена совпадают с методами контроллера (`draft_empty`↔`empty()`, `draft_shell`↔`shell()`), запрещены. Функции `sync_*` в `pages/**` запрещены |
| AR7 | Подписки локальные | `add_listener`/`remove_listener` только в `widgets/listen.rs` и в контроллерах `widgets/**`. В `pages/**` — `ListenableBuilder`, `use_*` или `ListenerScope` |
| AR8 | Личность виджета сохраняется между режимами | Тест страницы: вход и выход из Find/Select/Copy не меняет `Eid` списка (`tester.element_of(find::by_key(transcript_list))` до и после) |
| AR9 | Универсальная механика — вне приложения | `pages_do_not_touch_render_objects` (§11 п.1) с белым списком, у каждого элемента — id пробела, строка в `rtwk-gaps.md` и `kit::pending` |
| AR10 | Монолит не прятать по файлам | Ни один `State` в `pages/**` не имеет `impl` в >2 файлах (syn: сегодня `impl ChatState` в 8 файлах, `ChatState` упомянут в 16 из 18 файлов `session/*`) |
| AR11 | Сложность Codex не уходит в rtwk | Процесс, а не тест: каждая новая строка пробела rtwk содержит пункт «почему универсально» и пример вне Codex. Ревью отклоняет строку без него |
| AR12 | Стоимость функции видна | Отчёт `tools/rtwk-port/loc/` (LOC по функциям реестра и % от эталона). Не ratchet, а таблица для ревью. Порог включается только для частей >100 % эталона (сейчас Transcript, Footer) |

## Счётчик строк

Расхождение «113 % у меня против 87 % в architecture.md» — **моя арифметическая ошибка**, а не
различие счётчиков:

- **Правильный счёт.** `cloc` по файлам без `test` в имени и вне `tests/`, `fixtures/`, минус строки
  встроенных `#[cfg(test)] mod … { }` (`/tmp/avr/cnt.sh`, `/tmp/avr/inl.py`) даёт эталон
  `tui/src` **234 576** и порт **203 945** (src + core/src + host/src), то есть **87 %**. Это
  совпадает с 204k против 235k в architecture.md. Встроенные тестовые модули: у эталона 55 180
  строк, у порта 12 702.
- **Откуда взялось 113 %.** Мой `loc.py` уже исключал файлы `tests.rs` и каталоги `tests/`. Из его
  итога 323 461 я вычел 142 152 строки всех `*test*.rs`, а среди них были и `tests.rs` и `tests/`.
  Часть тестов вычтена дважды, получилось 181k. Гипотеза «расхождение в `*_tests.rs`» верна в том
  смысле, что ошибка сидит в учёте тестовых файлов.
- **Остальные цифры документа не затронуты.** Session и её части считались прямо по нетестовым
  файлам. С `cloc`-счётом они сходятся в пределах 2 %: Session эталона 84 025 против 84 840, Cells
  11 412 против 11 571, `transcript_view` 9 074 против 9 167, composer 13 881 против 14 025, footer
  2 731 против 2 791. В таблице §6c и в §12 стоят `cloc`-значения.
