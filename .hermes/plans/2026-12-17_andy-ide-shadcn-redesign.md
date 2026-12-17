# Редизайн andy-ide на shadcn-egui: план

> **Для Hermes:** исполнять по задачам, TDD, коммит после каждой задачи. Перед правками — скилл `andy-ide`
> и `references/egui-ui-kits.md` (после задачи 6 дополнить его найденными подводными камнями). Код в
> `crates/*/tests/**` не менять; инлайновые `#[cfg(test)]` — зона `coder`, но ассерты не ослаблять:
> изменившаяся геометрия — повод перемерить и объяснить, а не подогнать проверку.
> Этот план только про внешний слой; апгрейд egui 0.38.1 уже сделан коммитом `e42f00a`.
> Пока ничего из плана не реализовано.

**Цель:** перевести chrome, панели, формы и диалоги `andy-ide` на дизайн-систему `shadcn-egui`
(тёмная и светлая темы, единые токены, компоненты shadcn), сохранив поведение, строки статусов,
доступные имена, `egui_dock` и собственные рендереры редактора/терминала/Markdown.

**Архитектура:** `shadcn-egui 0.10.1` становится источником темы egui (палитра, типографика,
радиусы, стили `Button`/`Input`/`Select`/`Badge`/`Dialog` и т.д.). Наш `ui::theme` превращается в
тонкий мост: собирает `shadcn_egui::Theme` из `Style`/палитр, применяет его **один раз** через
`Theme::apply_with_fonts(ctx, fonts_with_fallback())`, отдаёт палитру для собственной отрисовки и
стилизует `egui_dock`. Собственные виджеты не переписываются на shadcn ради галочки: сложные
списки, дерево, редактор, терминал и Markdown остаются своими, но берут цвета и метрики из токенов.

**Технологии:** Rust 2024, `egui`/`eframe 0.38.1`, `egui_dock 0.23` (vendor-патч остаётся),
`egui_commonmark 0.27`, `shadcn-egui = "=0.10.1"`, `shadcn-egui` без Node.js/pnpm/build.rs:
для потребителя это чистый Rust-крейт.

**Состояние на 17.12.2026:** ветка `main`, `e42f00a build(deps): upgrade egui to 0.38.1` уже
закоммичен; `docs/design/agent-panel-concept.svg|png` лежат неотслеживаемыми. Версия workspace —
`0.4.1`. Решения Andy: **интерфейс должен стать компактнее**, высоту таб-бара не увеличивать;
vendor-патч `egui_dock` остаётся целиком.

**Сделано к 17.12.2026:**

- `7730852 feat(ui): install the shadcn-egui theme` — `shadcn-egui = "=0.10.1"` (плюс
  `epaint_default_fonts = "=0.38.1"` для базового Ubuntu-Light), `Style::mira()`, палитры в
  `ui::theme::{light_palette,dark_palette}`, `Theme::apply_with_fonts`, `sync_mode`; метрики
  десктопа и шкала шрифтов сохранены (`9/13/13/13/18`, `window_margin = 6`, `item_spacing = (8,3)`,
  `interact_size = (40,18)`), чтобы не сдвигать измеренные панели. `Theme::apply` вызывается один
  раз на окно в `App::draw`; покадровые `set_visuals`/`all_styles_mut` убраны.
- `d67be3e style(ui): adopt the agent-panel palette for the shadcn theme` — тёмная палитра с макета
  (`#131923` фон, `#151D2B` бумага, `#1A2231` карточки, `#242E3E` границы, `#7AA2F7` акцент,
  `#DCE7F8` текст, `#8492A8` приглушённый) и выведенная светлая; `dock_style`/`menu_fill`/
  `tab_bar_fill` читают токены.
- `b919537 feat(agent): use compact shadcn buttons in the panel` — кнопки шапки агента
  (`Start`/`Stop`, `Sessions`, `New session`, `Remember`), `Save image` и кнопки формы сохранения
  переведены на `Button` размера `Xs` (`mira`, 20 px).
- Гейт после этих коммитов: `cargo fmt --check`, `cargo clippy --workspace --all-targets --offline
  -- -D warnings`, `cargo test --workspace --offline --no-fail-fast -- --skip real_ --skip
  rust_analyzer_answers` — **1040 passed, 0 failed** (один флак `the_wheel_walks_the_scrollback`
  в параллельном прогоне, в одиночку зелёный; повторить на финальном гейте).
- `fc34c88 style(status): give the status bar the shadcn neutral band` — строка состояния больше не
  синяя плашка VS Code: `theme::status_fill`/`status_text` берут `popover`/`foreground`, добавлен тест
  контраста; меню и `dock_style` уже читали токены. Нижняя часть задачи 2 закрыта.
- `f7f4bf4 feat(ui): use compact shadcn buttons in dialogs and panels` — кнопки `prompt` (все
  вопросы закрытия/удаления), `rename`, `folder`, `search`, `tree` (контекстное меню), `git` и
  `settings` переведены на `Button` размера `Xs` (20 px); все 728 тестов бинаря зелёные.
- `dfe371f feat(settings): use compact shadcn buttons in settings` — оставшиеся кнопки настроек
  (`Put back`, `Restart the server`, `Open the log`) на `Button` `Xs`. Тесты бинаря: 727 passed,
  1 failed — известный флак `the_wheel_walks_the_scrollback` (в одиночку зелёный; в полном прогоне
  после него будет 728/728).
- `e93fe59 feat(prompt): show the window prompts as shadcn dialogs` — окна вопросов
  (`ExternalChange`, `CloseTab`, `ForgetProject`, `DeletePath`, `Quit`) переведены с
  `egui::Modal` на `shadcn_egui` `Dialog` (заголовок, close-кнопка, закрытие по backdrop/Esc
  превращается в `CancelPrompt`). Тесты prompt/закрытия окна зелёные.
- `bd58329 feat(folder): show the folder picker as a shadcn dialog` — выбор папки проекта переведён
  на `Dialog`; тесты `opening_a_project` (4/4) зелёные.
- `8c026ea feat(rename): show the rename modal as a shadcn dialog` + `d5c2ffb fix(rename): drop the
  unused reply initializer` — переименование на `Dialog` (включая превью), клиппи чистый.
- `d652f92 feat(agent): use compact shadcn buttons in cards and composer` — `Answer`, отказ,
  `Cancel` и `Send` в панели агента на `Button` `Xs`; `the_agent_panel::` — 92/92.
- **Финальный гейт:** `cargo fmt --check`, `cargo clippy --workspace --all-targets --offline -- -D
  warnings` — чисто; полный детерминированный прогон `cargo test --workspace --offline
  --no-fail-fast -- --skip real_ --skip rust_analyzer_answers` — 1039 passed / 1 flaky
  (`another_agent_from_the_list...` в изоляции зелёный; `the_wheel_walks_the_scrollback` также
  известный флак в параллельном прогоне), перепрогнать на финальном gate.
- **Наблюдение для Task 4:** `shadcn-egui::components::input::Input` в форме сохранения картинки
  (`agent.rs::save_form`) ломает `markdown_images_gui::m15`: `harness.run()` не успокаивается
  из-за бесконечного repaint `scroll_area.rs:1675` (тест падает уже на старте окна). Поле вернули
  на `egui::TextEdit`; прежде чем менять поля на `Input`, проверить этот тест и причину repaint
  (вероятно, Input/TextEntry просит фокус или кадр в scroll area).

---

## 1. Что меняем и что оставляем

Меняем:

- палитру, типографику, радиусы и отступы всего окна (две темы, переключение без перезапуска);
- кнопки, поля ввода, чекбоксы, переключатели, слайдеры, селекты, бейджи, разделители, тултипы,
  простые модальные окна;
- оформление панели агента (шапка, строки транскрипта, факты лимитов, композер, карточки
  ожидания/вопросов/сохранения) по макету `docs/design/agent-panel-concept.svg`;
- оформление меню, строки состояния, вкладок и разделителей `egui_dock`.

Оставляем:

- `egui_dock 0.23` с нашим vendor-патчем компактных глифов и доступных имён сплиттеров;
- собственный рендерер редактора, терминала, Markdown, дерева проектов, diff и транскрипта агента;
- все строки интерфейса, подписи и accessible names, на которые опираются GUI-тесты;
- `ide-core` и `ide-git` без зависимости от `egui`/`eframe`.

Явно **не** делаем: замену `egui_dock`; переписывание редактора на shadcn-компоненты; добавление
Node.js/pnpm или фронтенд-сборки; смену формата `.andy-ide/workspace.json`.

## 2. Как ложится shadcn-egui

| Место | Компоненты shadcn-egui | Что остаётся своим |
|---|---|---|
| Меню, строка состояния, фон окна | токены `Palette` (`background`, `card`, `popover`, `muted`, `border`, `primary`, `foreground`, `muted_foreground`), `Separator`, `Button` для пунктов-действий | разметка `menu_bar`, `status::bar`, вывод пути/статуса/языка/LSP |
| Вкладки и разделители | `dock_style` из токенов палитры | `egui_dock`, `Viewer`, vendor-патч, close/collapse-глифы |
| Панель агента | `Button` (`default`/`outline`/`ghost`), `Select` или `Button`+`Popover` для агента/модели/режима, `Badge` для статуса/лимитов/ролей, `Textarea`/`Input` для композера, `Tooltip` | транскрипт и Markdown-рендер, список моделей/сессий со своим поиском, карточки ожидания и вопроса |
| Настройки и диалоги | `Dialog` для простых модалок; `Input`, `Checkbox`, `Switch`, `Slider`, `Select`, `Tabs`, `Button`, `Separator`, `ScrollArea` внутри | оболочка `settings.rs` (её размеры, колонка разделов, футер), модалки со сложной геометрией и фокусом |
| Панели Project/Git/Problems/History/Diff/Preview | `Button`, `Input`, `Badge`, `Separator`, `ScrollArea` где API совпадает | список/дерево/таблица, поиск, выделение, контекстные меню |
| Редактор, терминал | палитра и типографика | вся отрисовка, ANSI-цвета терминала, курсор/выделение/gutter |
| Сложные списки | только токены и типографика | кастомные строки и клавиатурная навигация, если `Select`/`Popover` не умеют нужное поведение |

Важно: `shadcn-egui` не заменяет `egui_dock` и не содержит Markdown-рендера; смешивать две
дизайн-системы не будем — все свои элементы читают токены из одного `Theme`.

## 3. Задачи

### Задача 0. Входной гейт (ничего не менять по дизайну)

1. Прочитать `andy-ide` и `references/egui-ui-kits.md`, проверить `git status` и `git log`.
2. Прогнать baseline:
   `nix develop --command cargo fmt --all -- --check`,
   `nix develop --command cargo clippy --workspace --all-targets --offline -- -D warnings`,
   `nix develop --command cargo test --workspace --offline --no-fail-fast`.
3. Если полный прогон красный после `e42f00a` — сначала починить/зафиксировать причину отдельным
   коммитом, не начинать редизайн на красном baseline. Записать результат в план.
4. Решить с Andy открытые вопросы 1–2 (палитра/стиль и шрифты) хотя бы в объёме прототипа.

Проверка: baseline-лог и список упавших тестов (или «всё зелёное») зафиксированы в плане.

### Задача 1. Зависимость и мост темы

Файлы: `Cargo.toml`, `Cargo.lock`, `crates/andy-ide/Cargo.toml`, `crates/andy-ide/src/ui/theme.rs`,
`crates/andy-ide/src/ui/mod.rs`, `crates/andy-ide/src/app.rs`.

1. Добавить `shadcn-egui = "=0.10.1"` (без optional-фич на старте; при выборе JetBrains Mono —
   `features = ["font-jetbrains-mono"]`). Проверить `cargo tree -p andy-ide -i egui`, что версия
   egui одна и Node.js/pnpm в сборке нет.
2. В `ui::theme` собрать функцию `shadcn_theme() -> shadcn_egui::Theme`:
   `Theme::new(Style::nova(), light_palette, dark_palette, radius)`; на первом шаге — палитры
   `Palette::light()`/`Palette::dark()` и `Style::nova()` как компактный десктопный вариант
   (vega — запасной). Палитры обеих тем и радиус — константы в одном месте.
3. Добавить `pub fn apply(ctx: &egui::Context, mode: ide_core::Theme)`:
   - `ctx.set_theme(egui::ThemePreference::Dark|Light)` по `mode`;
   - `shadcn_theme().apply_with_fonts(ctx, fonts_with_fallback())` — наша цепочка шрифтов и
     OpenMoji/DejaVu-фолбэки остаются, Inter/шрифты shadcn встают поверх;
   - после темы применить только те метрики, которые shadcn не задаёт и которые нужны десктопу
     (`indent`, ширина скроллбара, `menu_margin`, при необходимости плотность `item_spacing`);
   - **не** вызывать `ctx.set_fonts(...)` после `apply_with_fonts` и не вызывать `apply` каждый кадр.
4. Заменить в `app.rs` блок `if !self.state.fonts_set { set_fonts(...) }` на однократное
   применение темы: в `main.rs` в `run_native`-замыкании на `cc.egui_ctx` до первого прохода и
   запасной путь в `App::draw` для тестового harness (если тема ещё не применена к этому
   `Context`). При смене `config.theme`/палитры — применять заново и просить repaint.
   Убрать покадровые `ctx.set_visuals(...)` и `ctx.all_styles_mut(metrics)`; вместо них —
   `theme::palette()`/`theme::visuals()` для своих виджетов и точечные метрики после apply.
5. Сохранить `theme::visuals`, `menu_fill`, `STATUS`/`STATUS_TEXT`, `dock_style` как адаптеры над
   палитрой shadcn, а не как отдельные таблицы цветов. Добавить unit-тесты моста: тёмная/светлая
   палитра различаются, контраст текста/фона не ниже прежнего порога, фолбэк-шрифты не пропали.

Проверка: `cargo check --workspace --all-targets`, тесты `ui::theme::tests`; GUI-тесты, проверяющие
переключение темы и шрифты, зелёные. Зафиксировать в плане, сколько GUI-тестов поменяло геометрию
из-за метрик.

### Задача 2. Chrome и egui_dock

Файлы: `crates/andy-ide/src/app.rs`, `crates/andy-ide/src/ui/theme.rs`,
`crates/andy-ide/src/ui/status.rs`, `crates/andy-ide/src/ui/hover.rs`,
`vendor/egui_dock` (только при необходимости стилевых правок).

1. Перекрасить фон окна, верхнее меню и нижнюю строку состояния через токены (`background`,
   `border`, `muted`, `foreground`); убрать синюю плашку `STATUS`, если она не выбрана как акцент
   осознанно (решение — в открытых вопросах).
2. Переписать `dock_style` на токены: фон полосы вкладок, активная/неактивная вкладка, hover,
   границы, цвет текста, close/collapse; проверить, что vendor-патч компактных глифов и доступные
   имена сплиттеров сохранены.
3. Меню/тултипы/разделители привести к типографике и радиусам shadcn; поведение и тексты не менять.
4. Прогнать GUI-тесты вкладок, меню панелей, строки состояния, подсказок; если тест меряет пиксели
   из-за новой плотности — перемерить причину и обновить ожидание только там, где оно описывает
   новое намеренное оформление.

Проверка: тесты `the_panels_menu_names_every_panel`, `status_bar`, `the_hint`, dock-тесты зелёные;
на светлой и тёмной теме скриншот окна (если доступен дисплей) без нечитаемого текста.

### Задача 3. Панель агента по макету

Файлы: `crates/andy-ide/src/ui/agent.rs`, `crates/andy-ide/src/ui/markdown.rs` (только цвета/стили
блоков, не логика рендера).

1. Шапка: выбор агента — `Select` (или `Button`+`Popover`, если нужен поиск/группировка), кнопки
   `Start`/`Stop`, `Sessions`, `New session`, `Remember` — на `Button` с вариантами
   `default`/`outline`/`ghost`; сохранить тултипы, доступные имена и текущие строки статуса.
2. Статус/лимиты/кредиты: строку `ACCOUNT ALLOWANCE` и `Limits: … (w:… m:…) ($…)` оформить
   через `Badge`/`Text` и токены `muted_foreground`, не меняя формат значений и тестовые ожидания.
3. Транскрипт: оставить собственный рендер и Markdown; роли `You`/`Agent`/`Thinking`/`Tool`/`Note`/
   `Notice` получают токены/бейджи, временные метки — `muted_foreground`, карточки результата
   запуска и вложенные картинки — рамки/фон `card`/`border`; проверить переносы, выделение,
   копирование и accessibility существующих строк.
4. Композер и форма сохранения: `Textarea`/`Input` (если API не отдаёт нужный `Response`/фокус —
   стилизованный `TextEdit` с теми же токенами), кнопка отправки — `Button`, подсказка клавиш —
   `muted_foreground`; форма сохранения — `Input`, `Button`, `Dialog` или существующая модалка
   с shadcn-полями; у поля должны остаться accessible name и подпись.
5. Кисти/списки моделей и сессий: активная строка — `accent`/`primary`, hover — токен; если
   `Select` ломает поиск/длинные списки, оставить кастомный список, но на токенах shadcn.
6. Сохранить все существующие ассерты на строки и доступные имена; обновить только визуально-
   геометрические ожидания, которые действительно изменились.

Проверка: все `agent`-тесты и `markdown_images_gui` зелёные; вручную/скриншотом сверить шапку,
транскрипт, композер и лимиты с макетом на 1280 px и на узкой панели.

### Задача 4. Диалоги и настройки

Файлы: `crates/andy-ide/src/ui/{settings,folder,rename,naming,prompt,results,symbols,quick_open,palette}.rs`.

1. Простые модалки (`prompt`, `rename`, `naming`, `folder`, `results`, `symbols`, `palette`,
   `quick_open`) перевести на `shadcn_egui::components::dialog::Dialog` с прежними заголовками,
   ширинами и поведением закрытия; проверить, что `Dialog` не ломает вложенный скролл и фокус.
2. `settings.rs` оставить на собственной оболочке (`room_for`, колонка `Section`, футер), но
   заменить контролы: `Input`, `Checkbox`/`Switch`, `Slider`, `Select`, `Tabs`, `Button`,
   `Separator`, `ScrollArea`. Если `Dialog` сможет воспроизвести размеры/футер без потерь — можно
   перевести и его отдельным коммитом, но не в этой же задаче.
3. Всем полям и кнопкам, которые shadcn рисует без видимой подписи, выставить `WidgetInfo`/
   доступное имя; проверить, что тесты `the_settings`, `the_rename_modal`, `the_quit_prompt`,
   `the_reference_list` и другие не получили «widget(s) lack accessible name».
4. Убедиться, что `Esc`, `Enter`, клик по backdrop и возврат фокуса работают как раньше.

Проверка: GUI-тесты всех перечисленных модалок зелёные; новые тесты — доступные имена полей и
закрытие по Esc.

### Задача 5. Остальные панели и собственные виджеты

Файлы: `crates/andy-ide/src/ui/{tree,git,diff,history,problems,preview,terminal}.rs`,
`crates/andy-ide/src/editor/` (только палитра/стили).

1. `tree`: строки, hover, selection, иконки — из токенов; кнопки/поля панели — shadcn.
2. `git`, `history`, `problems`, `diff`, `preview`: `Button`/`Input`/`Badge`/`Separator`/`ScrollArea`
   где совпадает API; строки списков и таблицы — на `foreground`/`muted_foreground`/`border`;
   семантические цвета diff/ошибок сохранить контрастными в обеих темах.
3. Редактор: фон, gutter, номера строк, текущая строка, выделение, курсор, поиск — из палитры;
   логику не трогать. Терминал: фон/курсор/выделение из палитры, ANSI-палитра `ide-term` остаётся.
4. Проверить, что иконки/шрифты shadcn не заменили наши символы там, где на них есть тесты
   (например, глифы копирования/закрытия).

Проверка: тесты дерева/терминала/редактора/diff/preview зелёные; пройти по светлой теме и найти
места с жёсткими старыми цветами (`grep` по старым hex в `ui/`).

### Задача 6. Чистка, документация, финальный гейт

1. Удалить из `ui/theme.rs` старые цветовые таблицы, оставшиеся без использования; оставить один
   источник токенов. Проверить, нет ли `set_fonts`/`set_visuals`/`all_styles_mut` в покадровом коде.
2. Дополнить `references/egui-ui-kits.md` (skill `andy-ide`): как устроен мост, почему
   `apply_with_fonts`, почему theme применяется не каждый кадр, какие компоненты используются,
   какие тесты/ассерты чувствительны к плотности и шрифтам, как добавить новую панель в shadcn-стиле.
3. Обновить `docs/design` при необходимости (закоммитить макет или ссылку на него) и release-notes
   следующей версии, если Andy попросит.
4. Финальный гейт:
   - `nix develop --command cargo fmt --all -- --check`
   - `nix develop --command cargo clippy --workspace --all-targets --offline -- -D warnings`
   - `nix develop --command cargo test --workspace --offline --no-fail-fast`
   - `git grep -nE 'node|pnpm|npm|package\.json' Cargo.toml crates/` — ничего не добавилось в сборку.
5. Проверить `git diff` на случайные изменения вне темы и на ослабленные ассерты; коммиты — по
   задачам, `git push` — только по команде Andy.

Проверка: все три команды гейта зелёные; список изменённых файлов и число обновлённых тестов
записаны в план.

## 4. Риски и подводные камни

- **Плотность.** `Theme::apply` переписывает `item_spacing`, `button_padding`, `interact_size`,
  `window_margin`, типографику под shadcn. Наши GUI-тесты жёстко меряют геометрию. Сначала
  сохраняем десктопную плотность точечными метриками после `apply`, затем меняем её осознанно;
  нельзя «починить» падения удалением проверок.
- **Шрифты.** `Theme::apply_with_fonts` нужно передавать нашу цепочку `fonts_with_fallback()`;
  после него нельзя звать `set_fonts`, иначе headings/семейства shadcn отваливаются. Inter и
  JetBrains Mono меняют высоту строк — это отдельное решение (см. вопрос 2).
- **Доступные имена.** `egui_kittest 0.38` падает на виджетах без доступного имени. Обёртки
  shadcn-компонентов обязаны выставлять `WidgetInfo`/label; нельзя отключать проверку глобально.
- **Сложные виджеты.** `Select`/`Popover`/`Dialog` могут не поддержать длинный поиск, вложенный
  скролл или удержание фокуса; тогда сохраняем своё поведение и только оформляем токенами, а не
  ломаем UX ради «чистого shadcn».
- **Вес зависимости.** `shadcn-egui` тянет Inter, Lucide и `skrifa`; сборка/бинарник могут
  подрасти. Замерить `cargo tree`/размер бинаря до и после, не включать лишние `fonts-all`/
  `icons-all`.
- **Контраст светлой темы.** Сейчас светлая тема специально не белая; после перехода на палитру
  shadcn проверить контраст текста, diff-цветов, ошибок и выделения в обеих темах.
- **Две дизайн-системы.** Не смешивать shadcn с прежними «ручными» цветами: любой новый цвет —
  только через токен/палитру; старые константы удаляются в задаче 6.

## 5. Открытые вопросы (решить до/во время прототипа)

1. **Стиль и палитра.** Варианты: (a) `Style::vega()` + нейтральные палитры shadcn (фабричный
   вид, минимум споров); (b) `Style::nova()` + тёмная палитра с макета (`#131923` фон, `#7AA2F7`
   акцент, `#DCE7F8` текст) и выведенная светлая — рекомендую для плотного IDE; (c) прислать код
   пресета из ui.shadcn.com, если есть готовый. Рекомендация: начать с (b), прототип показать
   Andy до задач 3–5. Не блокирует задачи 0–1.
2. **Шрифты.** (a) оставить текущие шрифты и взять только палитру/компоненты shadcn — минимум
   перемеров геометрии; (b) Inter + JetBrains Mono для всего — современнее, но потребует
   перемерить строки и текстовые метрики; (c) Inter для chrome/панелей, текущий моноширинный для
   редактора/терминала. Рекомендация: (c), а (b) — отдельным решением после скриншотов. Не
   блокирует задачи 0–1, но влияет на объём обновления GUI-тестов.
3. **Строка состояния.** Оставить синюю акцентную полосу как сейчас или сделать нейтральную
   полосу `background`/`muted` с акцентами только на статусах? Рекомендация: нейтральная полоса,
   ближе к shadcn; решение за Andy.
4. **Настройки.** Оболочка `settings.rs` остаётся своей (рекомендую, чтобы не ломать размеры,
   колонку разделов и футер), или её тоже переводим на `Dialog`? Вопрос не блокирует старт.

## 6. Критерии готовности

- `shadcn-egui` подключён и закреплён; в проекте нет Node.js/pnpm/`package.json`/`build.rs`.
- Тема применяется через `apply_with_fonts` один раз и при смене темы; в кадре нет старых
  `set_fonts`/`set_visuals`/`all_styles_mut`; обе темы переключаются без перезапуска.
- Панель агента, chrome, диалоги/настройки и остальные панели используют токены и компоненты
  shadcn; `egui_dock` остался, vendor-патч и доступные имена на месте; редактор/терминал/дерево
  сохранили своё поведение.
- `cargo fmt --check`, `cargo clippy -D warnings` и полный `cargo test --workspace` зелёные;
  ни один ассерт не ослаблен; новые тесты моста темы, доступных имён и переключения темы есть.
- Skill `andy-ide` дополнен реальными подводными камнями, найденными в работе.


## 7. Именованные палитры (добавлено 18a5110)

Помимо режимов `Dark`/`Light` добавлен выбор палитры `ThemePalette::{Agent, Neutral, Zinc, Stone, Blue, Green, Rose, Violet}`: `config.toml: palette = "Blue"` (`Agent` по умолчанию не пишется), переключатель — Settings → View → Palette. `ui::theme::{palette_of, apply_of, visuals_of, dock_style_of}` пересобирают тему при смене палитры; полный детерминированный прогон — 1041 passed / 0 failed.
`ui::theme::{palette_of, apply_of, visuals_of, dock_style_of}` пересобирают тему при смене палитры; полный детерминированный прогон — 1041 passed / 0 failed.


## 8. Панель Fileman (добавлено 17.12.2026)

**Решение:** интегрировать FileMan как ещё один тип панели `egui_dock` — `Tab::Fileman`
(рабочее название вкладки; если Andy захочет «Filemon», меняется только `Tab::title`, slug
остаётся `fileman`). Внешний запуск отдельным процессом не считается интеграцией: нужна общая
тема, док, фокус и раскладка.

**Что лежит в `tmp/fileman/` (каталог gitignored, отдельный репозиторий):**

- Rust, лицензия MIT — совместима с `andy-ide`; код можно переносить с сохранением copyright
  и MIT-текста в `CREDITS`/заголовках файлов.
- `egui 0.34.1`, собственный цикл `winit 0.30.5`, рендер `blade-egui`/`blade-graphics`; это
  другое приложение, а не библиотека-виджет. `src/lib.rs` экспортирует ядро (`app_state`, `core`,
  `workers`, `archive`, `sftp`, `ssh`, темы), а весь UI — бинарные модули `src/ui/*`,
  `src/input.rs` и `src/main.rs` (~6 800 строк: окно, отрисовка, модалки, события).
- Объём ~19 900 строк: `main.rs` 6 796, `app_state.rs` 2 664, `input.rs` 2 101,
  `workers.rs` 2 358, `src/ui/*` ~4 000.
- Готовые части для переноса: две панели, вкладки, локальные файловые операции, загрузка
  каталогов, поиск, SFTP, архивы, preview/editor. Всё это завязано на версию egui 0.34 и
  собственный `AppState`/`ThemeColors`/wake через `winit`; напрямую в `egui 0.38.1` не собрать.

**Целевая архитектура:**

- `crates/ide-fileman` — новый UI-agnostic крейт с файловой моделью и операциями (локальные ФС,
  workers, конфиг, при необходимости SFTP/архивы); без `egui`, `eframe`, `winit`, `blade`.
  `ide-core` и `ide-git` по-прежнему не зависят от UI.
- `crates/andy-ide/src/ui/fileman/` — панель `FilemanPanel` с единственным входом
  `fn ui(&mut self, ui: &mut egui::Ui)`: рисует внутри переданного `Ui`, без `CentralPanel`,
  `winit` и собственного цикла кадров. Двухпанельный браузер, вкладки, локальные операции и
  диалоги — по компонентам shadcn и токенам `ui::theme`; разрушительные операции идут через
  существующий `Prompt`/`Dialog`.
- `Tab::Fileman` в `ui/mod.rs` (`ALL`, `title`, `slug`, `place`, `Viewer::ui`, `scroll_bars`),
  `app.rs` (`default_layout`/`complete`, меню Panels, палитра команд, workspace).
- Фоновая загрузка будит окно через `ui.ctx().request_repaint()` (или общий `Waker`), а не
  `EventLoopProxy`; клавиатура и фокус Fileman ограничиваются прямоугольником панели и не
  перехватывают шорткаты редактора/терминала.
- `fileman::ThemeColors` заменяется токенами `ui::theme` (палитра, поверхности, `muted`,
  `border`, `destructive`); собственные темы Fileman в окно не переносятся.

**Задачи:**

1. Аудит и подготовка: скопировать лицензию/copyright Fileman в проект, зафиксировать
   источник (коммит `tmp/fileman`), разметить переиспользуемые модули ядра и UI; решить, какие
   части (SFTP/архивы/preview/editor) входят в первую версию.
2. `crates/ide-fileman`: перенести ядро и локальные файловые операции под Rust 2024; убрать
   `blade-*`, `winit`, `egui-winit`, `egui 0.34`; заменить wake на callback/канал;
   юнит-тесты на копирование/перемещение/удаление/переименование и листинг.
3. UI-порт: перенести `src/ui` и нужные части `main.rs`/`input.rs` в `FilemanPanel` под
   `egui 0.38.1`; заменить `CentralPanel`/корневой `App` на `ui(&mut self, ui: &mut egui::Ui)`;
   проверить API 0.34→0.38, доступные имена (kittest), фокус и шорткаты.
4. Встроить панель: `Tab::Fileman`, `default_layout`/`complete`, `Viewer::ui`, меню Panels,
   палитра, `Tab::place`, скролл-бары, сериализация workspace; панель по умолчанию скрыта
   (в `PUT_AWAY_AT_START` или вне стартовой раскладки), чтобы не менять стартовый экран.
5. Первый срез: локальный двухпанельный менеджер (навигация, вкладки, selection,
   copy/move/delete/rename, mkdir); диалоги подтверждения — существующие shadcn-`Dialog`/`Prompt`;
   drag-and-drop и открытие файла в редакторе/терминале связать с `state`.
6. Второй срез (по необходимости): SFTP, архивы, поиск, preview; встроенный редактор Fileman не
   дублировать — открывать файл в редакторе `andy-ide`, если Andy не попросит иное.
7. Проверка: unit-тесты ядра + GUI-тесты панели через `egui_kittest` (открытие, навигация,
   операции, доступные имена, отсутствие перехвата клавиш); полный детерминированный прогон;
   `fmt`/`clippy -D warnings`; дополнить skill `andy-ide` разделом о Fileman.

**Риски:** версия egui и большой `main.rs` (порт UI — основная работа, а не подключение
зависимости); конфликт клавиш/фокуса с редактором и терминалом; фоновые потоки и wake без
`winit`; дублирование редактора/preview; рост размера бинаря; необходимость не менять
`crates/*/tests/**` и не ослаблять существующие ассерты.
