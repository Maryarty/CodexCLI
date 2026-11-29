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

(Остальные разделы — после реализации.)
