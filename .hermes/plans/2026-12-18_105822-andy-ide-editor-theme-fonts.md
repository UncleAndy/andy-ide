# Цветовые темы и шрифты редактора: план

> **Для Hermes:** исполнять по задачам, TDD, коммит после каждой задачи. Код в `crates/*/tests/**`
> не менять; инлайновые `#[cfg(test)]` — зона `coder`, но ассерты не ослаблять. Перед правками —
> сверить `git status` и не смешивать эту работу с незавершённой подготовкой релиза 0.5.1.
>
> **Состояние на 18.12.2026:** план **выполнен** (см. коммит после задачи 6). Ветка `main`;
> локально впереди `origin/main`: `988f6b7 release(version): the workspace moves to 0.5.1`,
> `4c5d593 docs(plans): ...`, `7f7ed6c feat(ui): wrap all panel top blocks in bubbles` и коммит
> этой доработки. Подготовка 0.5.1 остановлена, release notes и `RELEASE-COMMANDS.md` ещё не
> обновлены.
>
> **Уточнение при реализации:** владелец попросил больше 5 встроенных тем, затем отдельно добавил
> `Borland`, `Cobalt`, `Cobalt2`, `Night Owl`, `Tokyo Night` и `Nord` (`Solarized Dark` уже была).
> Итого 14 именованных схем и `Auto` поверх них: `Dark`, `Light`, `Monokai`, `Dracula`,
> `One Dark`, `Solarized Dark`, `Solarized Light`, `GitHub Dark`, `Borland`, `Cobalt`, `Cobalt2`,
> `Night Owl`, `Tokyo Night`, `Nord`. Тест: 760 passed, 0 failed, 1 ignored в `andy-ide`.

**Цель:** сделать цветовую схему редактора и шрифт редактора отдельными настройками, которые
меняются независимо от темы/палитры остального интерфейса и от глобального масштаба окна, и
сохраняются в `config.toml`.

**Архитектура:** `ide-core` хранит только выбор пользователя (перечисления и размер); `andy-ide`
держит таблицы цветов `EditorPalette` и именованные семейства шрифтов, редактор получает готовую
`EditorPalette` и `FontId` из `ui/editor.rs` и больше не читает `ui.visuals()` и
`TextStyle::Monospace`. Интерфейсные `theme`, `palette` и `font_size` не меняются: редактор
отвязывается от них, но глобальный zoom окна по-прежнему масштабирует всё окно целиком.

**Технологии:** Rust 2024, `egui`/`eframe 0.38.1`, `shadcn-egui = "=0.10.1"`, `epaint_default_fonts
= "=0.38.1"`. Для встроенных моноширинных семейств включить опциональные фичи `shadcn-egui`:
`font-jetbrains-mono`, `font-geist-mono`; текущий шрифт редактора — Hack из
`epaint_default_fonts::HACK_REGULAR`. `ide-core` остаётся без зависимости от `egui`/`eframe`.

## 1. Что уже есть и что именно меняем

Сейчас:

- `crates/ide-core/src/config.rs` знает только общие `theme`, `palette`, `font_size`, `theme`
  описан как «Colour scheme of the interface and of syntax highlighting».
- `crates/andy-ide/src/editor/view.rs` содержит `Palette` с жёстко заданными `DARK`/`LIGHT`,
  `Palette::for_theme(theme)` и `Palette::token(kind)` с ветвлением `self == Palette::LIGHT`.
- `crates/andy-ide/src/ui/editor.rs:51` вызывает `Palette::for_theme(state.config.theme)`;
  фон текста в `editor/view.rs:173-174` рисуется из `ui.visuals().extreme_bg_color`, а
  `view::ui` берёт `TextStyle::Monospace.resolve(ui.style())` (`editor/view.rs:133`).
- В `Settings → Editor` (`ui/settings.rs::editor_section`) только отступы, подсказки, trimming и
  автосохранение.

Меняем:

- `EditorTheme`: отдельный выбор схемы редактора (`Auto`, `Dark`, `Light`, `Monokai`,
  `Dracula`, `One Dark`, `Solarized Dark`, `Solarized Light`, `GitHub Dark`).
- `EditorPalette`: все цвета текстовой области, gutter, выделения, поиска, каретки, меток git и
  цветов токенов; фон редактора становится полем палитры, а не `extreme_bg_color`.
- `EditorFont`: отдельное семейство (`Hack`, `JetBrains Mono`, `Geist Mono`) и отдельный размер
  (`editor_font_size`, по умолчанию текущие 13.0 logical points).
- `Settings → Editor`: секции `Colors` и `Font`, живые изменения без перезапуска; конфиг
  сохраняется сразу.

Не делаем в этой доработке:

- не меняем глобальные `theme`/`palette`/`font_size` и их влияние на панели, док, диалоги,
  Markdown и терминал;
- не переписываем рендерер редактора и не трогаем `egui_stack`;
- не делаем редактор цветов по каждому токену в UI (пользовательские JSON-темы — отдельный вопрос
  ниже);
- не меняем `crates/*/tests/**` и не ослабляем существующие проверки геометрии/контраста.

## 2. Слои и файлы

| Слой | Файл | Ответственность |
|---|---|---|
| Конфиг | `crates/ide-core/src/config.rs`, `crates/ide-core/src/lib.rs` | `EditorTheme`, `EditorFont`, `editor_font_size`, константы диапазона, clamp при загрузке, сериализация |
| Палитра | новый `crates/andy-ide/src/editor/theme.rs` (и `pub mod theme;` в `editor/mod.rs`) | `EditorPalette`, `DARK`/`LIGHT`, `palette_of(choice, interface_theme)`, `token(kind)` |
| Шрифты | новый `crates/andy-ide/src/editor/font.rs` (и `pub mod font;` в `editor/mod.rs`) | именованные `FontFamily::Name(...)`, `font_id(EditorFont, f32)`, регистрация семейств в `ui::fonts_with_fallback` |
| Рендер | `crates/andy-ide/src/editor/view.rs` | принимает `EditorPalette` и `FontId`; никаких `ui.visuals()` для цветов редактора |
| Точка сборки | `crates/andy-ide/src/ui/editor.rs` | выбирает палитру и шрифт из `state.config`, передаёт в `view::ui` |
| Настройки | `crates/andy-ide/src/ui/settings.rs` | `Editor theme`, `Editor font`, `Editor font size` |
| Зависимости | `crates/andy-ide/Cargo.toml`, `Cargo.lock` | фичи шрифтов `shadcn-egui` |

Правило границы: цвета **самой текстовой области редактора** (фон, текст, синтаксис, gutter,
выделение, поиск, каретка, git-метки) берутся из `EditorPalette`; рамки/подсказки/контекстные
меню вне текстовой области остаются на общей теме интерфейса. Для completion-подсветки внутри
редактора использовать `palette.selection`, чтобы она не зависела от `ui.visuals()`.

## 3. Задачи

### Задача 1. Конфиг: модель настроек редактора

**Файлы:**
- Изменить: `crates/ide-core/src/config.rs`, `crates/ide-core/src/lib.rs`
- Тесты: инлайновый `#[cfg(test)]` в `config.rs` (или новый модуль тестов внутри `config.rs` —
  не `crates/*/tests/**`)

**Интерфейсы:**
- `pub enum EditorTheme { Auto, Dark, Light }`, `Default = Auto`, `pub fn title(self) -> &'static str`
  (`"Auto (follow interface)"`, `"Dark"`, `"Light"`), `is_default()`.
- `pub enum EditorFont { Hack, JetBrainsMono, GeistMono }`, `Default = Hack`,
  `pub fn title(self) -> &'static str` (`"Hack"`, `"JetBrains Mono"`, `"Geist Mono"`).
- `pub const EDITOR_FONT_SIZE_MIN: f32 = 8.0;`
  `pub const EDITOR_FONT_SIZE_MAX: f32 = 32.0;`
  `pub const DEFAULT_EDITOR_FONT_SIZE: f32 = 13.0;`
  (в задаче 0 замерить фактический размер `TextStyle::Monospace`; если это не 13.0 — взять
  измеренное значение как default, чтобы существующий вид не поехал).
- В `Config`:
  `pub editor_theme: EditorTheme`, `pub editor_font: EditorFont`, `pub editor_font_size: f32`.
  Defaults: `Auto`, `Hack`, `DEFAULT_EDITOR_FONT_SIZE`. В `Config::load_or_default` clamp
  `editor_font_size` в `EDITOR_FONT_SIZE_MIN..=EDITOR_FONT_SIZE_MAX`. Для `editor_theme` и
  `editor_font` добавить `#[serde(default, skip_serializing_if = "...::is_default")]`, как у
  `palette`, чтобы значения по умолчанию не засоряли `config.toml`.
- Реэкспорт констант/перечислений в `crates/ide-core/src/lib.rs` рядом с `TABS_HEIGHT_*` и
  `HEADER_HEIGHT_*`.

**Шаги (TDD):**
1. В `config.rs` добавить тест `the_editor_settings_default_to_the_current_look`: defaults;
   `editor_font_size` вне диапазона клампится при `load_or_default`; `Config::save` + повторный
   `load_or_default` сохраняют `Dark`, `JetBrainsMono`, `16.5`.
2. Запустить `cargo test -p ide-core --offline config::tests` — ожидаем FAIL по несуществующим
   полям/вариантам.
3. Реализовать типы, поля, clamp, сериализацию, реэкспорт.
4. Повторить тест — PASS.
5. Коммит: `feat(config): add independent editor theme and font settings`.

### Задача 2. EditorPalette: вынести цвета из view.rs

**Файлы:**
- Создать: `crates/andy-ide/src/editor/theme.rs`
- Изменить: `crates/andy-ide/src/editor/mod.rs`, `crates/andy-ide/src/editor/view.rs`,
  `crates/andy-ide/src/app.rs` (только тест `the_light_theme_keeps_keywords_readable` и импорт)
- Тесты: инлайновый `#[cfg(test)]` в `editor/theme.rs`, существующие тесты `view.rs`

**Интерфейсы:**
- `pub struct EditorPalette { background, foreground, selection, occurrence, search,
  search_current, caret, gutter_bg, gutter_fg, gutter_fg_active, mark_added, mark_modified,
  mark_deleted, keyword, type_, function, variable, constant, string, escape, number, comment,
  doc_comment, attribute, operator, punctuation, error: Color32 }` (точные имена полей — по
  `TokenKind`; `TokenKind::Function | TokenKind::Method` используют общий цвет function).
- `pub const DARK: EditorPalette`, `pub const LIGHT: EditorPalette` — значения перенести
  **буквально** из `editor/view.rs::Palette::{DARK,LIGHT}` и `Palette::token`; `background`:
  `DARK_PAPER` (`#151D2B`) для тёмной и `PAPER` (`#FFFFFF`) для светлой — сверить с текущими
  `ui::theme::palette_of(...).input`, чтобы не было визуального сдвига.
- `pub fn palette_of(choice: EditorTheme, interface: Theme) -> EditorPalette`: `Auto` → `DARK`
  для `Theme::Dark`, `LIGHT` для `Theme::Light`; явный выбор не смотрит на `interface`.
- `impl EditorPalette { pub fn token(self, kind: TokenKind) -> Color32 }` — явный `match` по полям,
  без `self == LIGHT` и без `if` по `foreground`.
- В `view.rs` заменить импорт `Palette` на `use crate::editor::theme::EditorPalette`; удалить старые
  `Palette` и `Palette::for_theme` или оставить тонкий `#[cfg(test)]` алиас только если это нужно
  существующим тестам (лучше обновить тесты и не плодить два источника цветов).

**Шаги (TDD):**
1. Тесты в `editor/theme.rs`:
   - `an_explicit_editor_theme_is_independent_of_the_interface_theme`: `palette_of(EditorTheme::Dark,
     Theme::Light)` == `DARK`, `palette_of(EditorTheme::Light, Theme::Dark)` == `LIGHT`;
   - `the_automatic_editor_theme_follows_the_interface`: `Auto + Dark` == `DARK`, `Auto + Light` ==
     `LIGHT`;
   - `the_editor_colours_match_the_existing_schemes`: ключевые поля и `token(Keyword)` /
     `token(String)` / `token(Comment)` совпадают с прежними значениями; `DARK.background !=
     LIGHT.background`.
2. Запустить `cargo test -p andy-ide --offline editor::theme -- --nocapture` — FAIL (модуля нет).
3. Реализовать `editor/theme.rs`, перенести значения, обновить `view.rs` и `app.rs`-тест.
4. Запустить `cargo test -p andy-ide --offline editor:: -- --nocapture` — PASS.
5. Коммит: `refactor(editor): move the colour schemes into EditorPalette`.

### Задача 3. EditorFont: независимые семейства и размер

**Файлы:**
- Создать: `crates/andy-ide/src/editor/font.rs`
- Изменить: `crates/andy-ide/src/editor/mod.rs`, `crates/andy-ide/src/ui/mod.rs`
  (`fonts_with_fallback`), `crates/andy-ide/Cargo.toml` (`shadcn-egui` features), `Cargo.lock`
- Тесты: инлайновый `#[cfg(test)]` в `editor/font.rs`

**Интерфейсы:**
- `crates/andy-ide/Cargo.toml`:
  `shadcn-egui = { version = "=0.10.1", features = ["font-jetbrains-mono", "font-geist-mono"] }`.
- В `ui::fonts_with_fallback()` (или в новой `editor::font::install_families(&mut FontDefinitions)`)
  добавить три независимых семейства `FontFamily::Name("editor-hack".into())`,
  `"editor-jetbrains-mono"`, `"editor-geist-mono"`:
  - Hack — `epaint_default_fonts::HACK_REGULAR`;
  - JetBrains Mono / Geist Mono — байты из `shadcn_egui::fonts::files(FontName::JetbrainsMono/
    GeistMono)` (`FontFiles` → `FontSource::Static { regular, .. }`); добавить в `font_data` под
    уникальными ключами `"editor-hack"`, `"editor-jetbrains-mono"`, `"editor-geist-mono"`;
  - в каждое семейство положить выбранный шрифт **первым**, затем `dejavu-sans` и
    `openmoji-black`, как у существующих семейств, чтобы стрелки/эмодзи не стали квадратами.
  - Общий `FontFamily::Monospace` не менять: Markdown code span, терминал и остальные панели
    сохраняют текущий шрифт.
- `pub fn font_family(font: EditorFont) -> egui::FontFamily` — возвращает соответствующее
  `FontFamily::Name(...)`.
- `pub fn font_id(font: EditorFont, size: f32) -> egui::FontId` —
  `FontId::new(size.clamp(EDITOR_FONT_SIZE_MIN, EDITOR_FONT_SIZE_MAX), font_family(font))`.

**Шаги (TDD):**
1. Тест `the_editor_font_is_its_own_named_family`: `font_id(EditorFont::Hack, 13.0)` даёт
   `FontFamily::Name("editor-hack")` и size 13.0; `JetBrainsMono`, `GeistMono` дают свои имена;
   `font_id` клампит размер.
2. Тест `the_font_definitions_carry_all_editor_families`: `fonts_with_fallback().families`
   содержит все три именованных семейства, каждое начинается с нужного ключа, а
   `FontFamily::Monospace` не изменился относительно прежнего набора.
3. Запустить тесты — FAIL; включить фичи `shadcn-egui`, добавить байты и семейства; получить PASS.
4. Проверить, что `apply_of`/`shadcn_theme_of` после установки темы не удаляют именованные
   семейства: вызвать `apply_of` в тесте и проверить `ctx.fonts(|f| f.definitions().families)`.
5. Коммит: `feat(editor): give the editor its own font families`.

### Задача 4. Подключить палитру и шрифт к рендеру

**Файлы:**
- Изменить: `crates/andy-ide/src/editor/view.rs`, `crates/andy-ide/src/ui/editor.rs`
- Тесты: существующие `editor/view.rs` тесты, `app.rs` `the_light_theme_keeps_keywords_readable`,
  `gui_tests.rs` (новый тест ниже)

**Шаги (TDD):**
1. Изменить сигнатуру `editor::view::ui`:
   `pub fn ui(ui: &mut Ui, buffer: &mut EditorBuffer, palette: EditorPalette, font: &FontId,
   marks: &[LineMark]) -> bool` (или `font: FontId`, но один точный вариант зафиксировать в коде;
   внутри использовать переданный `FontId` для `glyph_width`/`row_height`/`line_job` и всех
   `text`/`galley`, не вызывать `TextStyle::Monospace.resolve`).
2. В `view.rs` заменить:
   - `ui.painter().rect_filled(rect, ..., ui.visuals().extreme_bg_color)` →
     `palette.background`;
   - `ui.visuals().selection.bg_fill` в completion-строке → `palette.selection` (если это
     визуально выделение редактора);
   - все `Palette::...` → `EditorPalette`/`palette.token`.
3. В `ui/editor.rs`:
   ```rust
   let palette = crate::editor::theme::palette_of(
       state.config.editor_theme,
       state.config.theme,
   );
   let font = crate::editor::font::font_id(
       state.config.editor_font,
       state.config.editor_font_size,
   );
   ```
   и передать `palette, &font` в `view::ui`. Обновить тестовые вызовы `line_job`/`view::ui` в
   `view.rs` на `EditorPalette::DARK`/`font_id(...)`.
4. Запустить `cargo test -p andy-ide --offline editor:: -- --nocapture`; затем существующий
   `app::quick_open_and_theme_tests::the_light_theme_keeps_keywords_readable` — PASS.
5. Коммит: `feat(editor): paint with the configured palette and font`.

### Задача 5. Настройки в Settings → Editor

**Файлы:**
- Изменить: `crates/andy-ide/src/ui/settings.rs`
- Тесты: `crates/andy-ide/src/gui_tests.rs`

**UI:**
- В `editor_section` после существующих секций (или перед ними, как логичнее по макету) добавить:
  - `Colors`: подпись `Editor theme` + `egui::ComboBox::from_id_salt("editor-theme")`,
    значения `EditorTheme::ALL` (добавить константу `ALL: [EditorTheme; 3]`), выбранное значение
    показывать `title()`. Дать combo доступное имя `WidgetInfo::labeled(Role::ComboBox, true,
    "Editor theme")` и `current_text_value`.
  - `Font`: `Editor font` — `ComboBox` по `EditorFont::ALL` с accessible name `Editor font`;
    `Editor font size` — `egui::Slider::new(&mut size, EDITOR_FONT_SIZE_MIN..=EDITOR_FONT_SIZE_MAX)
    .text("Editor font size").suffix(" px").step_by(0.5)`.
  - При изменении: записать в `state.config`, `state.save_config()`, `ctx.request_repaint()`.
    Ничего не вызывать у `theme::apply_of`: тема интерфейса не должна меняться.
- Подсказка у `Editor theme`: `"Auto follows the interface Dark/Light choice; Dark and Light stay
  fixed"`; у шрифта — `"The editor's own monospace family and size; the rest of the window keeps
  the interface scale"`.

**Шаги (TDD):**
1. Добавить GUI-тест `the_editor_colours_and_font_are_chosen_in_settings`:
   - открыть Settings на `Section::Editor` (как в существующих тестах `settings.open_at`);
   - проверить дефолты `Auto`/`Hack`/`13.0` (через `read(&gui.app().state)`);
   - выбрать `Editor theme` → `Light`, `Editor font` → `JetBrains Mono`, подвинуть
     `Editor font size` (например на 18.0);
   - `gui.settle()`; assert `state.config.editor_theme == EditorTheme::Light`,
     `editor_font == EditorFont::JetBrainsMono`, `editor_font_size == 18.0`;
     `state.config.theme` остался `Theme::Dark`; `config_text` содержит
     `editor_theme = "Light"`, `editor_font = "JetBrainsMono"`, `editor_font_size = 18`;
   - переключить `Editor theme` на `Auto` и вернуть интерфейс `Light` (или отдельный unit-тест
     палитры) — проверить, что редактор следует интерфейсу только в `Auto`.
2. Запустить тест — FAIL; реализовать UI; тест — PASS.
3. Коммит: `feat(settings): add editor colour and font controls`.

### Задача 6. Финальная проверка и документация

**Шаги:**
1. Обновить `CHANGELOG.md` / `docs/release-notes/` **только если владелец подтвердит, что
   доработка входит в 0.5.1** (см. открытый вопрос 4); иначе оставить release-файлы нетронутыми.
2. Проверить `git status` (чистое дерево), затем полный гейт в своём кэше под замком:
   ```bash
   cd /home/andy/projects/RUST/andy-ide
   export CARGO_TARGET_DIR=/home/andy/projects/RUST/andy-ide/.targets/t_editor_look
   bash ~/.hermes/scripts/gate-lock.sh -- nix develop --command cargo fmt --all -- --check
   bash ~/.hermes/scripts/gate-lock.sh -- nix develop --command \
     cargo clippy --workspace --all-targets --offline -- -D warnings
   bash ~/.hermes/scripts/gate-lock.sh -- nix develop --command \
     cargo test --workspace --offline --no-fail-fast
   ```
   Сравнить итоговые counts с `.kanban/BASELINE.md`; новые тесты должны увеличить счёт, ни один
   старый тест не пропущен и не `#[ignore]`. Зафиксировать exit codes и `held, waited Ns`.
3. Коммит документации/финальных правок (если есть); **не push** — публикация и push остаются
   владельцу.

## 4. Проверка

Обязательные проверки после реализации:

- `EditorTheme::Dark` при `config.theme = Light` даёт тёмный фон и тёмные цвета токенов;
  `EditorTheme::Light` при `Theme::Dark` — светлый; `Auto` следует интерфейсу.
- Смена `config.theme` или `config.palette` в Settings меняет панели/меню/диалоги, но не
  меняет явно выбранную `editor_theme`; смена `editor_theme/editor_font/editor_font_size` не
  меняет `ui.visuals()`, `config.palette` и шрифт Markdown/терминала.
- `Editor font size` меняет `FontId`/высоту строки редактора и сохраняется в конфиге; диапазон
  `8.0..=32.0`, значения вне диапазона клампятся при загрузке.
- Все три семейства (`Hack`, `JetBrains Mono`, `Geist Mono`) устанавливаются и переживают
  повторный `theme::apply_of`; стрелки и эмодзи рисуются через DejaVu/OpenMoji fallback.
- GUI-тест настроек проходит; `cargo fmt`, `clippy -D warnings`, полный `cargo test --workspace`.

## 5. Риски и компромиссы

- **Глобальный zoom:** `config.font_size`/`Ctrl +/-` масштабирует всё окно, включая редактор.
  Если редактор должен сохранять физический размер пикселей при смене zoom, понадобится деление
  `editor_font_size` на `ctx.zoom_factor()`; это отдельное решение (вопрос 3).
- **Шрифты:** включение `font-jetbrains-mono`/`font-geist-mono` увеличит бинарник и `Cargo.lock`;
  альтернатива — пользовательский путь к `.ttf` (больше кода и обработки ошибок). В первом
  проходе встроенные семейства проще и воспроизводимее.
- **Дефолты:** если `DEFAULT_EDITOR_FONT_SIZE`/`Hack` не совпадут с текущим `TextStyle::Monospace`
  и фактическим шрифтом, поедут все измеренные GUI-тесты редактора; задача 0 обязана снять
  текущие значения до правок.
- **Совместимость конфига:** старые `config.toml` без новых ключей должны грузиться с `Auto`/
  `Hack`/`13.0`; неизвестные ключи сохраняются через `Config::extra` как раньше.
- **Тема и редактор:** не переносить цвета редактора в `ui::theme` и не подмешивать named-палитры
  (`Zinc`, `Blue` и т.д.) в `EditorPalette`: это две независимые системы, связь только через
  `Auto` + `Theme` (Dark/Light).

## 6. Открытые вопросы (ответить одним сообщением, например «1 — а, 2 — а, 3 — по рекомендации»)

1. **Набор цветовых тем редактора.** Варианты: (а) `Auto`, `Dark`, `Light` с текущими цветами —
   рекомендуем; (б) добавить ещё именованные схемы (например, Solarized/Monokai) — дороже по
   подбору контрастов и тестам; (в) редактирование каждого токена/JSON-тем — ещё больше работы.
   **Рекомендация: (а)**, модель `EditorPalette` сразу поддерживает добавление новых тем как
   данных. **Не блокирует старт** (можно добавить темы позже).
2. **Источник шрифтов.** Варианты: (а) встроить `Hack` + `JetBrains Mono` + `Geist Mono` через
   фичи `shadcn-egui` — рекомендуем; (б) выбирать произвольный `.ttf` по пути в конфиге — нужны
   загрузка файла, ошибки и UI выбора; (в) только `Hack` и один дополнительный. **Рекомендация:
   (а)**. **Блокирует старт**, если нужен именно произвольный файл.
3. **Единицы размера шрифта редактора.** Варианты: (а) logical points, как остальные размеры
   egui, глобальный zoom окна всё равно масштабирует всё — просто и предсказуемо, рекомендуем;
   (б) абсолютные пиксели, не зависящие от глобального zoom — нужно компенсировать
   `zoom_factor` и проверить все метрики редактора. **Рекомендация: (а)**. **Не блокирует
   старт**.
4. **Входит ли доработка в 0.5.1.** Сейчас `main` впереди `origin/main` на локальный
   `988f6b7 release(version): the workspace moves to 0.5.1`; подготовка 0.5.1 приостановлена.
   Варианты: (а) включить доработку в 0.5.1 — работать поверх `988f6b7`, затем обновить
   `CHANGELOG.md`, `docs/release-notes/0.5.1.md`, `RELEASE-COMMANDS.md` и прогнать релизный
   гейт; (б) выпустить 0.5.1 как есть, а доработку сделать в отдельной ветке/следующем релизе —
   тогда не трогать paused-коммит и сначала завершить 0.5.1. **Рекомендация: (а)**, так как
   подготовка была прервана именно ради этой доработки. **Блокирует старт** (определяет ветку
   и состав релизных заметок).

## 7. Решения, принятые по умолчанию (если владелец ответит «по рекомендации»)

- `EditorTheme::Auto` по умолчанию; 8 именованных встроенных схем не зависят от `config.theme`.
- `EditorFont::Hack` по умолчанию; три встроенных семейства; глобальный `Monospace` не меняется.
- `editor_font_size` = 13.0 logical points по умолчанию (после замера в задаче 0); диапазон
  8.0–32.0 с зажимом при загрузке.
- Настройки живые, сохраняются сразу в `config.toml`; оформление интерфейса и остальных панелей
  не затрагивается.
