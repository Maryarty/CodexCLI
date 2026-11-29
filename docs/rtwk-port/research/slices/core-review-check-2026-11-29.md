# Ревью Core: проверка по исходникам и план срезов Core+Session

Ведущий архитектурный агент, 2026-11-29. Этап 1 инструкции человека: проверить замечания ревью Core
(`~/.cache/codexcli/reviews/core-review-2026-11-29.md`, писалось по `a354850b0`) на актуальном
`claude/tui-rtwk` `7dcd4e73c`. Решения ревью не принимаются без проверки.

Как считалось:

- код — `tools/rtwk-port/loc/loc.py`;
- счёт типов и хуков — `rg` по `codex-rs/tui-rtwk/core/src`; команды повторимы, они приведены
  у находок;
- пути ниже относительно `codex-rs/tui-rtwk/core/src`, если не сказано другое.

## 0. Синтез

- **Подтверждено 10 из 12 находок, 2 — частично.** Ни одна не опровергнута.
  - Строки, указанные в ревью, сдвинулись на 50–100: например, `finish_apply` теперь
    `app.rs:1890`, а не `:1799`.
  - Существенное уточнение: обязательный каркас фич появился **не ради предмета, а ради флота
    агентов**. `core-slices-research` (2026-11-23,
    `docs/rtwk-port/research/core-slices/report.md`) мерил хабы: 49 % коммитов core касались
    8 файлов-хабов, 23 из 159 слияний дали конфликт (7 из них в хабе core, все — дописывание в
    одном месте). Рекомендованы были фичи-срезы, чтобы агенты не писали в хабы. Это объясняет
    форму каркаса: каждая фича закрыта в своём каталоге, а общие enum генерируются.
  - Отсюда требование к замене: она обязана **сохранить локальность** (своя функция — свой
    каталог, регистрация дописыванием), но без 13 типов и 31 хука.
- **Цена каркаса измерена.**
  - Трейт `Feature` (`features/mod.rs:260`) — 13 ассоциированных типов, 31 метод и 8 констант.
  - В среднем фича наполняет 6 из 13 типов (163 непустых на 27 фич).
  - 5 хуков не реализует ни одна production-фича, ещё 7 — ровно одна.
  - Каждый хук рассылается всем фичам по списку регистрации (`features/mod.rs:877-1010`).
  - `/rename` — 637 строк против 300 у эталона (212 %). Поведение — ≈90 строк, остальное —
    протокол каркаса.
- **Три пересекающиеся оси состояния подтверждены.** `ThreadModel { core: ThreadCore, slots:
  ThreadSlots, features: FeatureThreadParts }` (`threads.rs:1320`). Предметные свойства разговора
  лежат в слоте **экрана** Chat (`screens/chat.rs:553`, 33 поля: `name`, `cwd`, `model`,
  `effort`, `provider`…). Reducer треда обращается к состоянию фичи напрямую
  (`threads.rs:3412`: `model.features.rename.name_updated`).
- **Решение: Core не переписывать целиком.** Порядок такой:
  1. `/rename` без обязательного `Feature`. Его делает codex-porter в `slice-rename`, проверка — §3.
  2. `/status` с границей «предмет в core, форма в UI» (§4).
  3. Footer (`slice-footer`).
  4. Единая архитектура предлагается после трёх замеров (§5), а не до них.

## 1. Находки ревью против `7dcd4e73c`

| # | Находка ревью | Итог | Доказательство на `7dcd4e73c` |
|---|---|---|---|
| 1 | `Feature`: 13 ассоциированных типов, ~15 хуков, `Never<Self>` повсюду | **подтверждено, хуже**: 31 метод + 8 констант | `features/mod.rs:260-560`; использование — §2 |
| 2 | Цепочка `/rename` (Slash → Intent → `AppCx::thread` → `ThreadEv::FeatureIntent` → `thread_fact` → `thread_intent` → `ThreadCx::request` → Command → RPC) | **подтверждено** на базе; в `slice-rename` укорочено, но `feature!` остался (§3) | `features/rename/mod.rs` (379 строк: типы 121, `impl Feature` 154, поведение 88) |
| 3 | Core устроен по экранам: `ScreenStates`/`ThreadSlots` (`screen_list!`) + `FeatureStates` + `ThreadCore` | **подтверждено** | `screens/mod.rs:100,187,193,330`; `features/mod.rs:592,598`; `threads.rs:1320-1333` |
| 4 | Код представления в core: `screens/chat/facts.rs` (`Footer`, `SideFooter`, `model_display_name`, `tier_display_name`, `goal_indicator`), `screens/status*` (`StatusCard`, метки) | **подтверждено частично**. Метки — типизированные enum для l10n (ADR-010), а не строки. Но это решения отображения: что показать, в каком порядке, как назвать | `facts.rs:561,579,673,707,746,766,854`; `status/card.rs:93-290`, `status/limits.rs:125-175` (`RowLabel`, `CreditsText`, `RowValue`, `Row`); `StatusCard::directory_text`/`agents_summary` возвращают `String` (`card.rs:285,290`) |
| 5 | `Wish`/`Interest` лишние для обычных диалогов | **подтверждено**: `Wish` заполняют 11 фич, `Interest` — 7. Для `/rename` `Wish` — это prompt | `features/surface.rs` (145 строк); счёт — §2 |
| 6 | Single writer ≠ монолитный reducer: `app.rs` 5 141, `threads.rs` 4 696 | **подтверждено**: 5 140 / 4 695 строк. `CodexApp` — 33 поля (`app.rs:920-982`), в них реестр сессий, подключения, эпохи, экраны, фичи, wishes, interests, очередь, keymap, IDE, transcript | `wc -l`; `awk` по `struct CodexApp` |
| 7 | Реестр (`features!`) генерирует 11 общих enum + `From` + маршруты | **подтверждено**. Есть и второй макрос `feature!` (`features/mod.rs:91-170`): он заполняет пропущенные типы `Never<Self>`, им пользуется 21 из 27 фич. Сложность спрятана, как ревью и предупреждало | `rg -l '^feature! \{' features` = 21 |
| 8 | Глобальное согласование в `finish_apply` | **подтверждено**: `consent::follow`, `sync_cloud_switch`, `mentions::sync`, `drain_popover_asks`, `features::sync_rate_nudge`, каталоги agents, `safety_retry::tick`, `wake` — после **каждого** события | `app.rs:1890-1906` |
| 9 | Глобальная рассылка хуков и зависимость от порядка регистрации | **подтверждено**. `fault_words` — «первый ответивший» (`features/mod.rs:965-975`), сейчас его реализует одна фича (`rate_limit_prompt/mod.rs:696`): зависимость скрытая, но пока не срабатывает | `features/mod.rs:877-1010` |
| 10 | Предметные данные в слоте экрана: `chat::ThreadPart` | **подтверждено**: 33 поля, из них предмет разговора — `name`, `forked_from`, `cwd`, `path`, `parent_owned`, `ephemeral`, `model`, `effort`, `provider`, `service_tier`, `mode`, `plan` | `screens/chat.rs:553-615` |
| 11 | `TranscriptText`: UI внедряет рендер в core | **подтверждено частично**. Это законная инверсия зависимости (ADR-012: текст ячеек — дело UI, core держит только функцию). Цена — 32 строки. Низкий приоритет: формат `/export` лучше сделать общим чистым сериализатором, но только когда до него дойдёт срез `/export` | `app/transcript_text.rs`; `src/app/export_text.rs:10` |
| 12 | COW `Transcript` (`Rc<Vec>`, `Rc<HashMap>`, `make_mut`) | **подтверждено как риск, не как дефект**. `order: Rc<Vec<ItemKey>>`, `items: Rc<HashMap<..>>`: любой удержанный снимок модели делает `make_mut` копией O(n). Профиля нет; профиль — в задаче `perf-wave2` (поток 1000 delta/с). Структуры до профиля не менять | `threads.rs:300-306` (struct `Transcript`) |
| — | RPC (`Pending<C>`, ticket + backend + epoch + address) | **не трогать** (согласен) | `rpc.rs` |

## 2. Каркас фич в цифрах

Трейт: 13 типов (`State`, `ThreadPart`, `Target`, `Intent`, `ThreadIntent`, `Command`, `Reply`,
`Ctx`, `Note`, `Fact`, `Wish`, `Interest`, `Event`), 31 метод, 8 констант (`NAME`, `SEED`,
`SEED_NOTE`, `OPENS`, `RUNS`, `COMMAND_RULES`, `REFUSAL`, `SETTING`). Фич — 27 (21 через
`feature!`, 6 явным `impl`).

Непустые ассоциированные типы по 27 фичам (не `Never<Self>` и не `()`):

| Тип | Фич | Тип | Фич | Тип | Фич |
|---|---|---|---|---|---|
| Intent | 25 | Note | 20 | Command / Reply | 13 / 13 |
| Ctx | 24 | Wish | 11 | Target | 9 |
| State | 22 | Fact | 8 | Interest | 7 |
| ThreadPart | 4 | ThreadIntent | 4 | Event | 3 |

Хуки по числу фич, которые их реализуют (`rg -l "^\s+fn <hook>\b" features/*/`):

| Число фич | Хуки |
|---|---|
| 0 | `on_interrupted`, `on_settled`, `on_turn_end`, `on_user_message`, `thread_wake_at` |
| 1 | `fault_words`, `on_interrupt`, `on_live_thread_event`, `on_rate_limits_read`, `project_request`, `structured_wanted`, `thread_answered` |
| 2 | `on_resumed`, `structured_done`, `thread_intent`, `thread_opened` |
| 3 | `on_connection`, `on_event`, `project`, `thread_fact` |
| 4–8 | `wake_at` 4, `on_shown` 5, `on_interest` 7, `on_fact` 8 |
| 9–25 | `slash` 9, `answered` 12, `decode`/`effect_done`/`wire` 13, `note_tone` 19, `intent` 25 |

Вывод. Общий интерфейс используется узко: 16 из 31 хука нужны ≤2 фичам. Для этих хуков каркас —
посредник между событием и единственным получателем. Явный вызов из места события
(`ConnectionLost → connection::lost → pending.retire(epoch)`) короче и читается без знания
каркаса. Это гипотеза; её проверяют срезы §3–§4. Хуки с 0 реализаций можно удалить без среза.

## 3. Этап 2: `/rename` (codex-porter, `slice-rename`, `3934ca528`)

Состояние на момент проверки: один коммит и незакоммиченная правка
`core/tests/rename_prompt.rs`. Работа идёт.

| | Эталон | Порт `7dcd4e73c` | `slice-rename` `3934ca528` |
|---|---|---|---|
| production LOC (`loc.py`, граница `rename`) | 300 | 637 | **489** (163 %) |
| core `rename/mod.rs` | — | 379 | 274 |
| UI | — | 126 (3 файла) | 83 (2 файла) |
| `impl Feature` | — | да | **да** (`feature!`, `rename/mod.rs:245`) |

- Срез сократил фичу на 23 %, но **цель этапа 2 — «`/rename` без обязательного Feature»** — пока
  не достигнута. Остаются макрос `feature!` и путь через `AppCx::thread`/`thread_intent`.
- Проверка срезу при сдаче — по критериям ревью Core:
  - (a) нет `impl Feature`;
  - (b) путь «диалог → `RenameThread{id, name}` → reducer треда → `Effect::SetThreadName` → RPC
    с тикетом → результат»;
  - (c) сохранены блокировка очереди, отсечка поздней подсказки, reconnect и имя от сервера
    (`ThreadNameUpdated`);
  - (d) oracle-тесты `chat_commands_2::slash_rename_*`,
    `queued_bare_rename_drains_next_input_after_name_update`, `cells_1::…rename_block`,
    `chat_status_2::renamed_thread_footer_title_snapshot` зелёные;
  - (e) строка сравнения: LOC, типы, файлы, шаги маршрута, владельцы.
- Свой вариант я не пишу, чтобы не дублировать. Если при сдаче `feature!` останется, этап 2 —
  это FIX с одним пунктом: убрать `impl Feature` или доказать, что без него нельзя.

## 4. Этап 3: срез `/status` — граница предмета и формы

### Что сейчас (измерено)

Эталон `tui/src/status/**` — 1 966 строк. Порт — 3 331:

- core `screens/status*` — 1 832;
- UI `cells/status/**` — 1 499, из них `strings.rs` 633.

`/status` — не фича каркаса. Маршрут:

1. `SlashCommand::Status` → `S::Status` (`app/session.rs:242`) → `status_command`
   (`app/session.rs:67`).
2. `status_card` читает **четыре** места: `app.screens.chat.status`, `app.screens.status`,
   `app.session.rate_snapshots`, `thread.screen_slots().{chat,status}`.
3. `ThreadEv::Appended { Item::Status { card } }`.
4. `refresh_rates` → `Command::ReadRateLimits` (тикет).
5. Ответ приходит как `ScreenThreadEv::Status(Refreshed)`. Его отдельно перехватывает reducer треда
   (`threads.rs:3405-3411`: `transcript.finish_status`).
6. UI-ячейка рисует `StatusCard`.

Что в core предмет, а что форма:

- **Предмет** (остаётся в core):
  - `RateLimitStore`, `Limits`/`warnings` (пороги, «следующее чтение устарело»), `RateRead::from_response`;
  - аккаунт и план;
  - свойства разговора (модель, effort, cwd, provider, sandbox, approval) — сейчас в слоте Chat;
  - номер запроса и «refreshing».
- **Форма** (уходит в UI):
  - `RowLabel`, `RowValue`, `CreditsText`, `Row`, `Data`;
  - `ApprovalLabel`, `SandboxText`, `PermissionsLabel`, `PlanLabel`, `ModelDetail`, `model_details`;
  - `StatusCard::directory_text`/`agents_summary`;
  - `compose.rs` (сборка рядов).

Эти типы существуют только для того, чтобы перенести решение отображения через границу.

### Дизайн среза

- **Core.** `Item::Status { snapshot: Rc<StatusSnapshot>, request: Option<u64> }`.
  `StatusSnapshot` — только данные на момент команды: свойства разговора, аккаунт, снимки
  лимитов, `now`, `utc_offset`. Их читает **одна** функция из предметных владельцев, а не из
  экранов. Ответ `ReadRateLimits` обновляет `RateLimitStore` своим обычным путём и завершает
  снимок своего `request` (как `finish_status` сегодня). Отдельной ветки `ScreenThreadEv::Status`
  в reducer треда нет. Тикет и эпоха — без изменений.
- **UI.** `StatusCard` — композиция виджетов rtwk: `Column`/`Row`, `Text`, таблица меток через
  `LayoutBuilder` для ширины, `CustomPaint` только для полосы лимита. Метки, деньги, проценты и
  порядок рядов вычисляются в UI из `StatusSnapshot`. Строки по ADR-010 остаются в `strings.rs`
  и считаются отдельно (ревью v2, п. 8).
- **Чего не делаю:**
  - не переношу домен `chat::ThreadPart` → `Conversation` целиком. Снимок читает его поля
    там, где они лежат; перенос — решение §5;
  - не трогаю `RateLimitStore` и RPC.

### Сравнение (заполнит срез)

| Метрика | Эталон | Порт сейчас | Срез (цель, гипотеза) |
|---|---|---|---|
| production LOC (без `strings.rs`) | 1 966 | 2 698 | ≤1 900 |
| `strings.rs` | — | 633 | ≈600 (ADR-010, отдельно) |
| Типы на границе core/UI | — | 14 типов меток + `StatusCard` | 1 (`StatusSnapshot`) |
| Места, откуда читается карточка | — | 4 | 1 функция |
| Шаги маршрута команда → ячейка | 3 (`chatwidget` → `new_status_output` → cell) | 6 | 4 |
| Особые ветки в reducer треда | — | 1 (`threads.rs:3405`) | 0 |
| Паритет | — | шард `status` (34 теста), `chat_status_*` | те же, без новых красных |

Done-when для `/status`:

- шарды `status`, `chat_status_1..3` и `usage` без новых красных;
- строка сравнения заполнена;
- core не содержит ни одного типа метки;
- rules и fmt зелёные.

## 5. Единая архитектура Core+Session — что будет предложено после срезов

Это не каркас, а **предмет проверки** для трёх срезов. Утверждается после замеров (этап 5).

1. **Core = небольшой предметный слой.** Владельцы:
   - сессия и подключения (эпохи, `Pending`);
   - разговор (метаданные, транскрипт, ход, очередь и отложенные операции);
   - аккаунт (лимиты, план);
   - модели и каталог;
   - разрешения;
   - агенты;
   - рабочая папка.

   Один writer делегирует владельцам: `match action { Conversation(id, a) => conversation::reduce(..),
   Account(a) => account::reduce(..), .. }`. Эффекты типизированы, RPC идёт через тикеты.
   Host — это IO. Single writer, reducer, корреляция RPC, эпохи и изоляция IO сохраняются без
   изменений.
2. **Команда = функция своего владельца плюс ветка ответа.** `Feature` не обязателен. Фича с
   настоящим собственным состоянием и протоколом (approvals, side conversations, thread usage по
   требованию) — это модуль-владелец со своим полем состояния, а не реализация общего трейта.
   Хуки заменяются явными вызовами из места события.
3. **Граница core/UI.** Core отдаёт данные, UI решает форму: метки, деньги, порядок, цвет. Типов
   «меток» в core нет. Диалог, открытый пользователем, — это маршрут rtwk (`Navigator`), ответ core
   приходит как результат; `Wish` для него не нужен. `Interest` остаётся там, где есть подписка
   на сервер.
4. **Session UI** — по дизайну v2 и ревью v2:
   - узкие зависимости;
   - Footer подписан на свои факты напрямую;
   - один retained-список;
   - черновик хранится отдельно от одноразовых ресурсов `ThreadUi`.
5. **Локальность для флота сохраняется.** Своя функция — свой каталог, регистрация дописыванием
   в один список. Это исходная причина каркаса (§0), и замена не должна её потерять. Её проверка —
   число общих файлов, которые затрагивает срез (строка сравнения).

Решения для человека будут сформулированы по трём строкам сравнения. До этого новых общих
абстракций нет.
