# Двухпанельный файловый менеджер andy-ide: план порта OmegaCommander

> **Для Hermes:** исполнять по задачам, TDD, коммит после каждой задачи. Код в `crates/*/tests/**`
> не менять; инлайновые `#[cfg(test)]` — зона `coder`, но ассерты не ослаблять. Перед правками —
> `git status` и отдельная ветка/работа; не смешивать с незавершённой подготовкой релиза 0.5.1.
>
> **Состояние на 19.12.2026:** план **не начат**, кода ещё нет. Источник порта — OmegaCommander
> `f806d68` (v0.7.2), MIT © 2026 kaytrance.

**Цель:** встроить в `andy-ide` рабочую панель `Files` с двумя независимыми панелями, навигацией,
выбором, открытием файла в редакторе и базовыми файловыми операциями — портировав ядро и UI из
OmegaCommander, но не его оконную оболочку.

**Архитектура:** новый `crates/ide-files` содержит только листинг, сортировку и файловые операции
(без `egui`/`eframe`). Панель и её состояние живут в `crates/andy-ide/src/ui/files/`; `Tab::Files`
подключается к существующему `egui_stack`, теме `ui::theme` и `AppState`. Состояние панелей
сохраняется в `.andy-ide/files.json` проекта, а не в глобальном `config.toml`. Никакого второго окна,
`eframe::App`, `winit`-цикла или Blade-рендера.

**Технологии:** Rust 2024, `egui`/`eframe 0.38.1`, `egui_stack 0.33.0`, `shadcn-egui = "=0.10.1"`,
`tempfile` в тестах. `crates/ide-files` не зависит от `egui`/`eframe`; `trash` нужен только для
операции удаления в корзину.

---

## 1. Что именно портируем

Источник: `https://github.com/kaytrance/Omega-Commander`, коммит `f806d68` (`chore: release v0.7.2`),
лицензия MIT. Копируем не приложение целиком, а проверенные части:

| OmegaCommander | Куда | Что делаем |
|---|---|---|
| `src/entries.rs` | `crates/ide-files/src/listing.rs` | портируем листинг, сортировку, форматирование; тесты переносим |
| `src/ops.rs` (copy/move/delete/mkdir) | `crates/ide-files/src/ops.rs` | портируем только эти операции и их safety-тесты; архивы/поиск — позже |
| `src/pane.rs` | `crates/andy-ide/src/ui/files/pane.rs` | портируем структуру и отрисовку двух панелей, заменяя тему/шрифты на andy-ide |
| `src/app.rs` (только `panes_ui`, клавиши, transfer/delete-диалоги) | `crates/andy-ide/src/ui/files/mod.rs`, `dialog.rs` | переписываем как панель andy-ide, без `OmegaApp` и его окна |
| `src/config.rs` | `crates/andy-ide/src/ui/files/mod.rs` (`SavedFiles`) | заменяем на `.andy-ide/files.json`; глобальный конфиг не трогаем |
| `src/theme.rs` / `theme/presets.rs` | `crates/andy-ide/src/ui/files/theme.rs` | не портируем pywal; строим `PaneColors` из `ui.visuals()` и `ui::theme` |
| `src/icons.rs` | — | Nerd Font не тащим; на первом шаге без иконочного шрифта |
| `src/launch.rs` | — | файл из панели открывается в редакторе через `Action::OpenFile`; системный opener позже |
| `src/viewer.rs`, `src/quickview.rs`, `src/archive.rs` | — | не входят в первый инкремент; отдельные задачи после базовой панели |

**Почему не берём OmegaCommander как зависимость:** у него нет `lib.rs`, `main.rs` собирает
`eframe::run_native`, а `OmegaApp::new` требует `eframe::CreationContext`; это приложение, не
библиотека. Нам нужны только `entries`/`ops`/`Pane`, поэтому переносим их в свои файлы и сохраняем
MIT notice.

**Границы:** `ide-files` знает только пути, записи каталога и операции. Всё, что знает про `Ui`,
`Color32`, `Context`, `Tab`, `AppState` и диалоги, остаётся в `andy-ide`.

---

## 2. Текущее состояние andy-ide, в которое встраиваемся

- `crates/andy-ide/src/ui/mod.rs`: `enum Tab` (сейчас `Projects`, `Editor`, `Problems`, `Terminal`,
  `Git`, `Diff`, `History`, `Agent`), `Tab::ALL` (7), `Viewer::ui`, `Tab::scroll_bars`; `top_band`
  для шапок панелей.
- `crates/andy-ide/src/app.rs`: `PUT_AWAY_AT_START = [Tab::Diff, Tab::History]`, `default_layout`,
  `complete`, `place`, `show_panel`, `hide_panel`, `panels_menu`, `handle_keys` (`KEYS`).
- `crates/andy-ide/src/state.rs`: `AppState`, `open_project` (создаёт `Workspace`), `save_workspace`,
  `restore_terminals`, `open_file`, `editor_asked`, `pending: Vec<Action>`.
- `crates/andy-ide/src/gui_tests.rs`: `Gui::new`, `Gui::reopened`, `Gui::settle`, `click_at`,
  `type_text`; панельные проверки уже умеют открывать/убирать панель через `Panels`.
- `crates/ide-core/src/workspace.rs`: `Workspace::read`/`write` для JSON-файлов проекта.
- `docs`/AGENTS: тесты в `crates/*/tests/**` заморожены; новые проверки — инлайновые.

---

## 3. Принятые решения

1. **`Tab::Files` появляется в `Tab::ALL`**, но входит в `PUT_AWAY_AT_START`, поэтому по умолчанию
   не занимает окно; открывается из `Panels` и из Settings → Panels. Это не меняет привычный вид
   проекта у тех, кто панель не звал.
2. **Место по умолчанию — `Place::Bottom`**, как у Terminal/Git: две панели — инструмент, а не
   документ. Пользователь может перетащить вкладку в центр.
3. **Стартовый каталог — корень проекта в обеих панелях.** Навигация может выйти за его пределы;
   открытие файла идёт через `Action::OpenFile` (абсолютный путь редактор уже понимает).
4. **Первый инкремент:** две панели, навигация, selection/mark, сортировка, скрытые файлы, открытие
   в редакторе, copy/move/delete/mkdir/rename, прогресс и конфликты. **Не входят:** архивы,
   quick view, viewer, find, favorites, open-with, single-pane, SFTP.
5. **Никакого pywal/Nerd Font/глобального `config.toml`.** `PaneColors` выводится из текущей темы;
   строки без иконочного шрифта.
6. **Клавиши с глобальными конфликтами не трогаем на первом шаге.** `Shift+F6` уже занят
   редактором в `KEYS`; F5/F6/F7/F8 вводятся только после отдельной проверки приоритета. В первом
   инкременте copy/move/delete/mkdir доступны кнопками верхней полосы и контекстным меню; локальные
   клавиши — стрелки, Tab, Enter, Backspace, Insert/Space, Home/End, PageUp/PageDown.
7. **Удаление из панели не использует `Prompt::DeletePath`**: пути могут быть вне проекта. У панели
   свой `FilesDialog`, а `Prompt` остаётся для операций над проектом.

---

## 4. Задачи

### Задача 1. Каркас `ide-files` и листинг

**Файлы:**
- Изменить: `Cargo.toml` (workspace members, workspace dependency)
- Создать: `crates/ide-files/Cargo.toml`, `crates/ide-files/src/lib.rs`,
  `crates/ide-files/src/listing.rs`, `crates/ide-files/NOTICE`
- Тесты: инлайновый `#[cfg(test)]` в `listing.rs`; тесты перенести из
  `OmegaCommander/src/entries.rs` (коммит `f806d68`)

**Интерфейсы:**
- `pub enum SortMode { Type, Name, Extension, Size, Modified }` с `ALL`, `label()`, serde.
- `pub struct Entry { name, path, is_dir, is_symlink, is_parent, size: Option<u64>,
  modified: Option<SystemTime>, hidden, readonly, executable }` — поля как в источнике.
- `pub struct Columns { name, size, modified, file_type }` (name всегда true).
- `pub struct ListOptions { show_hidden: bool, sort: SortMode, descending: bool }`.
- `pub fn list_dir(dir: &Path, options: &ListOptions) -> io::Result<Vec<Entry>>`;
  `..` всегда первым, папки перед файлами.
- `pub fn sort_entries(&mut [Entry], SortMode, bool)`;
  `pub fn format_size(u64) -> String`, `pub fn format_time(SystemTime) -> String`,
  `pub fn filter_matches(&str, &str) -> bool`.

**Шаги (TDD):**
1. Добавить пустой crate и тест `a_listing_keeps_parent_first_and_folders_before_files`; ожидаем
   FAIL, пока нет `listing`.
2. Перенести `entries.rs` с сохранением публичных имён и тестов:
   `natural_ordering`, `sort_type_mode_dirs_first_natural`, `sort_extension_size_modified`,
   `list_dir_basic_and_hidden`, `list_dir_symlinks`, `list_dir_executable_flag`,
   `selection_masks_match_whole_names`, `quick_filter_matching`.
3. Добавить контрольный тест `a_missing_directory_is_an_error_not_a_panic`.
4. `nix develop --command cargo test -p ide-files --offline` — PASS.
5. `NOTICE`: текст MIT и `OmegaCommander © 2026 kaytrance`, commit `f806d68`.
6. Коммит: `feat(files): add the directory listing core`.

**Границы:** никаких `Color32`, `Ui`, `Context` в `ide-files`.

---

### Задача 2. Файловые операции: copy / move / delete / mkdir

**Файлы:**
- Создать: `crates/ide-files/src/ops.rs`
- Изменить: `crates/ide-files/src/lib.rs`, `crates/ide-files/Cargo.toml` (`trash = "5"`)
- Тесты: перенести только нужные тесты из `OmegaCommander/src/ops.rs`

**Интерфейсы:**
- `pub enum ConflictPolicy { Ask, Overwrite, Skip }`;
  `pub enum ConflictChoice { Overwrite, Skip, OverwriteAll, SkipAll, Cancel }`.
- `pub struct Progress { current_file, done_bytes, total_bytes, done_items, total_items }`;
  `pub enum OpMessage { Progress(Progress), Conflict { src, dst, reply: Sender<ConflictChoice> },
  Error { path, msg }, Finished { ok, failed, cancelled } }`.
- `pub struct OpHandle { rx: Receiver<OpMessage>, cancel: Arc<AtomicBool>, kind: OpKind }`
  с `request_cancel()`.
- `pub fn spawn_copy_with(sources: Vec<PathBuf>, target: PathBuf, policy: ConflictPolicy) -> OpHandle`;
  `spawn_move_with(...)`; `spawn_delete(sources, to_trash: bool) -> OpHandle`;
  `pub fn make_dir(parent: &Path, name: &str) -> Result<PathBuf, String>`.
- `OpKind` на этом шаге: `Copy`, `Move`, `Delete { to_trash }`, `MkDir`; `Extract`/`Pack` — позже.

**Шаги (TDD):**
1. Перенести safety-тесты: `copy_dir_into_itself_rejected`, `copy_onto_itself_rejected`,
   `copy_onto_hardlink_rejected`, `copy_symlink_onto_its_target_does_not_destroy_target`,
   `delete_does_not_follow_symlinks`, `copy_cancel_mid_file_leaves_no_partial_file`,
   `copy_conflict_skip_and_overwrite`, `copy_conflict_ask_replies`,
   `spawned_conflict_cancel_flag_unblocks_wait`, `make_dir_nested_and_validation`.
2. Удалить из переносимого кода всё, что тянет `archive`, `find`, `unarc`; оставить только
   copy/move/delete/mkdir.
3. Запустить `cargo test -p ide-files --offline ops::` — PASS, затем `cargo clippy`.
4. Коммит: `feat(files): add safe copy, move, delete and mkdir operations`.

**Критерий:** операции не блокируют UI: работают в `std::thread`, отдают `OpMessage`, поддерживают
`cancel`, не оставляют частичных файлов.

---

### Задача 3. `Tab::Files`, состояние и пустая панель

**Файлы:**
- Изменить: `crates/andy-ide/src/ui/mod.rs` (`pub mod files`, `Tab`, `Tab::ALL`, `title`, `slug`,
  `place`, `scroll_bars`, `Viewer::ui`), `crates/andy-ide/src/app.rs`
  (`PUT_AWAY_AT_START`, `panels_menu` уже строится из `Tab::ALL`), `crates/andy-ide/src/state.rs`
  (`AppState.files`, init, `open_project`, `save_workspace`)
- Создать: `crates/andy-ide/src/ui/files/mod.rs`
- Тесты: инлайновые в `ui/mod.rs` и `ui/files/mod.rs`

**Интерфейсы:**
- `pub struct Files { panes: [Pane; 2], active: usize, dialog: Option<FilesDialog>, ... }`.
- `pub fn panel(ui: &mut Ui, state: &mut AppState)`.
- `Files::new()`, `Files::follow_root(&Path)`, `Files::save(&Workspace)`,
  `Files::restore(&Workspace, root: &Path)`.
- `Tab::Files` → `title = "Files"`, `slug = "files"`, `place = Place::Bottom`, `shortcut = None`.
- `rotate active pane` через Tab; не начинать с `Pane`-портом, на этом шаге допустим placeholder
  «Files»; задача 4 заменяет placeholder на две панели.

**Шаги (TDD):**
1. Тесты `files_is_one_of_the_panels_in_the_menu`,
   `the_files_panel_is_put_away_on_a_project_that_has_not_said`,
   `the_files_panel_comes_back_to_the_bottom_strip`.
2. Добавить `Tab::Files` в `ALL`, `PUT_AWAY_AT_START`, `Viewer::ui`, `scroll_bars`
   (`[false, true]`: панели прокручивают себя сами).
3. Добавить `AppState.files` и `Files::new`; в `open_project` вызвать `files.follow_root(&canonical)`
   после `Project::open`; в `save_workspace` сохранять `files` (см. задачу 6).
4. `nix develop --command cargo test -p andy-ide --offline -- files` — PASS.
5. Коммит: `feat(files): add the Files panel to the dock`.

---

### Задача 4. Портируем `Pane` и две колонки

**Файлы:**
- Создать: `crates/andy-ide/src/ui/files/pane.rs`, `crates/andy-ide/src/ui/files/theme.rs`
- Изменить: `crates/andy-ide/src/ui/files/mod.rs` (две колонки), `crates/andy-ide/src/ui/mod.rs`
  (при необходимости `pub mod pane`/`theme`)
- Тесты: инлайновые в `pane.rs`; перенести unit-тесты `OmegaCommander/src/pane.rs`

**Интерфейсы:**
- `pub struct Pane { path, entries, cursor, marked: HashSet<PathBuf>, columns, sort, sort_desc,
  show_hidden, error, ... }` — без `archive`, `quickview`, `icons`.
- `pub struct PaneOutput { clicked: bool, activate: bool, settings_changed: bool }`;
  `pub enum EnterResult { Nothing, Navigated, OpenFile(PathBuf) }`.
- `impl Pane { pub fn new(path: PathBuf, columns: Columns, sort: SortMode, sort_desc: bool,
  show_hidden: bool) -> Self; pub fn show(&mut self, ui: &mut Ui, id: &str, active: bool,
  colors: &PaneColors) -> PaneOutput; ... }`.
- `PaneColors` — поля `dir`, `file`, `exec`, `link`, `hidden`, `selected_bg/fg`,
  `cursor_bg/fg`, `marked`, `header`, `header_bg`; строится из `ui.visuals()`/текущей палитры.
- `Pane::show` не читает клавиатуру, не открывает окна и не запускает операции; возвращает
  `PaneOutput`, а `Files` решает, что делать.

**Шаги (TDD):**
1. Перенести `pane.rs`, заменив `theme::PaneColors` на локальный `PaneColors`, `icons::icon_family`
  на отсутствие иконок, `archive`/`quickview` на `None`; сохранить `column_widths`, `header`,
  `rows`, `footer`, `selection`, `enter`, `go_up`, `set_sort`, `set_show_hidden`.
2. Тесты: `lists_sorted_with_parent_first`, `enter_dir_and_go_up_keeps_cursor`,
   `enter_on_file_reports_it`, `marks_and_selection`, `cursor_movement_clamps`,
   `sort_toggle_keeps_cursor_entry`, `hidden_toggle_and_refresh`,
   `refresh_after_dir_removed_goes_to_ancestor`, `marks_dropped_for_deleted_entries`.
3. В `ui/files/mod.rs` нарисовать `ui.columns(2, ...)`; каждая колонка — `Pane::show` с
  `active = i == files.active`; `PaneOutput.clicked` переключает активную.
4. Добавить `pane_colors(ui)` и проверить контраст в обеих темах.
5. `cargo test -p andy-ide --offline -- files::pane` — PASS.
6. Коммит: `feat(files): draw two file panes`.

---

### Задача 5. Навигация, открытие в редакторе и клавиши

**Файлы:**
- Изменить: `crates/andy-ide/src/ui/files/mod.rs`, `crates/andy-ide/src/ui/files/pane.rs`
- Тесты: `crates/andy-ide/src/gui_tests.rs` (новые `files_*` тесты)

**Интерфейсы/правила:**
- `Files::handle_keys(ui)` — только когда вкладка `Files` впереди; не использовать
  `raw_input_hook`; читать клавиши через `ui.input_mut(|i| i.consume_key(...))`.
- `Tab` — переключить активную панель; `Up/Down/PageUp/PageDown/Home/End` — курсор;
  `Enter` на папке — `navigate`; на файле — `Action::OpenFile(path)` + `state.editor_asked = true`.
- `Backspace` — `go_up`; `Insert`/`Space` — mark; `Escape` — снять фильтр/выделение.
- Двойной клик по строке = `Enter`; путь вне проекта открывается в редакторе абсолютным путём.
- Глобальные `KEYS` не меняются; `Shift+F6` и F5/F6 пока не используются панелью.
- `Files` не должна перехватывать клавиши, когда открыт текстовый ввод (поиск/диалог).

**Шаги (TDD):**
1. GUI-тесты: `files_double_click_opens_a_file_in_the_editor`,
   `files_enter_on_a_folder_navigates_and_backspace_returns`,
   `files_tab_switches_the_active_pane`, `files_marks_survive_a_navigation`.
2. Реализовать `handle_keys` и обработку `PaneOutput`; `editor_asked` ставить только при открытии
   файла, не при простом показе панели.
3. `cargo test -p andy-ide --offline -- files_` — PASS.
4. Коммит: `feat(files): open files in the editor from the panes`.

---

### Задача 6. Сохранение панелей в проекте

**Файлы:**
- Изменить: `crates/andy-ide/src/ui/files/mod.rs` (`SavedFiles`, `snapshot`, `restore`),
  `crates/andy-ide/src/state.rs` (`save_files`, `restore_files`, `open_project`, `save_workspace`),
  `crates/andy-ide/src/app.rs` (`Drop`/`switch_project` при необходимости)
- Тесты: инлайновые в `ui/files/mod.rs` и `state.rs`

**Формат `files.json`:**
```json
{
  "active": 1,
  "panes": [
    {"path": "/home/andy/project", "sort": "type", "desc": false,
     "columns": {"name": true, "size": true, "modified": true, "file_type": false},
     "show_hidden": false},
    {"path": "/home/andy/other", "sort": "name", "desc": true,
     "columns": {"name": true, "size": true, "modified": false, "file_type": true},
     "show_hidden": true}
  ]
}
```
- `Workspace::write("files.json", &saved)` / `read::<SavedFiles>("files.json")`.
- `restore` проверяет существование каталога; пропавший путь заменяется на корень проекта,
  битый JSON — на две панели от корня, без паники.
- `save_files` вызывается при изменении пути/сортировки/колонок/активной панели и при закрытии;
  `restore_files` — из `open_project` после `restore_terminals`, чтобы смена проекта не оставила
  панели предыдущего.

**Шаги (TDD):**
1. Тесты `the_file_panes_come_back_after_the_project_is_reopened`,
   `a_missing_files_record_starts_at_the_project_root`,
   `a_pane_that_disappeared_falls_back_to_the_project_root`,
   `switching_projects_restores_that_projects_panes`.
2. Реализовать `SavedFiles`, `snapshot`, `restore`, `save_files`, `restore_files`.
3. `cargo test -p andy-ide --offline -- files` — PASS.
4. Коммит: `feat(files): remember the panes with the project`.

---

### Задача 7. Копирование, перемещение, удаление и mkdir

**Файлы:**
- Создать: `crates/andy-ide/src/ui/files/dialog.rs`
- Изменить: `crates/andy-ide/src/ui/files/mod.rs`, `crates/andy-ide/src/ui/files/pane.rs`,
  `crates/andy-ide/src/app.rs` (poll операций в `App::draw` вне зависимости от видимости панели)
- Тесты: инлайновые в `dialog.rs`/`mod.rs`, GUI-тесты `files_*`

**Интерфейсы:**
- `FilesDialog { Transfer { kind, sources, target, focus }, MkDir { name, focus },
  Rename { path, name }, Delete { paths }, Conflict { src, dst }, Progress, Message }`.
- `Files::copy_to_other_pane()`, `move_to_other_pane()`, `delete_selected()`,
  `mkdir_in_active()`, `rename_cursor()`.
- Источник — `Pane::selection()` (помеченные или строка под курсором); цель — `panes[1-active].path`.
- `ConflictPolicy::Ask` для существующей цели; диалог показывает `Overwrite/Skip/Overwrite all/
  Skip all/Cancel`; ответ отправляется в `Sender<ConflictChoice>`.
- `Files::poll(ctx)` читает `OpHandle.rx`, обновляет прогресс, при `Conflict` держит диалог,
  при `Finished` обновляет обе панели и ставит курсор на предсказанный путь; пока операция
  идёт, `ctx.request_repaint_after(100 ms)`.
- Удаление спрашивает **своим** `Delete`-диалогом; `Prompt::DeletePath` не используется.
  В первом инкременте удаление постоянное (`to_trash = false`), как у дерева проекта; корзина —
  отдельная настройка после базовой панели.
- Если панель убрана, операция всё равно опрашивается из `App::draw`; диалог конфликта ждёт
  следующего показа панели, но прогресс не теряется.

**Шаги (TDD):**
1. Тесты операций через `AppState`: `files_copy_moves_the_marked_entries_to_the_other_pane`,
   `files_copy_conflict_skip_keeps_the_source`, `files_delete_asks_first`,
   `files_delete_of_a_symlink_does_not_touch_its_target`,
   `files_mkdir_creates_and_selects_the_new_folder`,
   `files_rename_changes_the_name_and_keeps_the_cursor`,
   `a_files_operation_finishes_while_the_panel_is_put_away`.
2. Реализовать `FilesDialog`, `Files::copy_to_other_pane` и т.д.; подключить `ops` из `ide-files`.
3. Проверить `cargo test -p andy-ide --offline -- files` и `cargo clippy`.
4. Коммит: `feat(files): copy, move, delete and create folders from the panes`.

---

### Задача 8. Верхняя полоса, тема, доступность и финальный гейт

**Файлы:**
- Изменить: `crates/andy-ide/src/ui/files/mod.rs`, `crates/andy-ide/src/ui/files/theme.rs`,
  `crates/andy-ide/src/ui/mod.rs` (только `scroll_bars`/тесты), `crates/andy-ide/src/app.rs`
  (если нужна команда `Files` в `KEYS` — только после проверки конфликтов)
- Тесты: `ui/files/mod.rs`, `gui_tests.rs`, `ui/mod.rs`

**Что сделать:**
- `top_band` с `state.config.header_height`, активным путём, кнопками `Refresh`, `New folder`,
  `Copy`, `Move`, `Delete`; кнопки с явными accessible labels, `ButtonSize::Xs`, без Nerd Font.
- `PaneColors`: `dir` — primary, `file` — text, `link` — hyperlink, `hidden` — weak/50 %,
  `selected_bg` — selection, `cursor_bg` — `selection.bg_fill.gamma_multiply(0.35)`, `header_bg` —
  faint; обе темы проходят контраст.
- `scroll_bars` для `Files` — `[false, true]`; колонки не вылезают за ширину; при узкой панели
  скрывать `size`/`modified`/`type` по приоритету.
- Проверить `every_panel_has_a_cross`, `the_dock_adds_no_horizontal_bar_where_the_panel_scrolls_itself`,
  `panels_menu` и сохранение/восстановление раскладки; обновить списки тестов, не ослабляя
  утверждения.
- Клавиши F5/F6/F7/F8 — **не** добавлять в этом плане; для них нужна отдельная задача о приоритете
  над `KEYS` и проверка, что `Shift+F6` редактора не перехватывается.

**Шаги (TDD):**
1. Добавить тесты `the_files_panel_has_a_top_band` (кнопки доступны по именам),
   `the_files_panel_reads_on_both_themes` (контраст иконок/текста),
   `a_file_row_is_one_click_target`, `the_files_panel_does_not_add_a_horizontal_dock_bar`.
2. Реализовать верхнюю полосу и `PaneColors`; поправить узкие ширины.
3. Полный гейт:
   ```sh
   cd /home/andy/projects/RUST/andy-ide
   nix develop --command cargo fmt --check
   nix develop --command cargo clippy --workspace --all-targets --offline -- -D warnings
   nix develop --command cargo test -p ide-files --offline
   nix develop --command cargo test -p andy-ide --offline -- files
   nix develop --command cargo test --workspace --offline --no-fail-fast
   ```
   Если полный прогон ловит известный `real_*` флейк, повторить только его последовательно; не
   ослаблять проверки и не добавлять `--skip`.
4. Коммит: `feat(files): finish the panel chrome and checks`.

---

## 5. Что остаётся на потом

Не входит в этот план; каждый пункт — отдельный инкремент после базовой панели:

- **Архивы** (`archive.rs`, `spawn_extract`/`spawn_pack`): zip/tar/tar.gz/tar.bz2 + `unarc-rs`;
  отдельные диалоги и safety-тесты.
- **Quick view** (`quickview.rs`) и **viewer** (`viewer.rs`): изображения/текст/hex/подсветка;
  возможно, использовать существующий `ui::preview` вместо второго viewer.
- **Find** по имени/содержимому и **favorites**; **open-with**/системный opener; **single-pane**.
- **F5/F6/F7/F8** и другие глобальные клавиши — после решения о приоритете с `KEYS`.
- **Nerd Font / Lucide иконки** — если понадобятся после визуальной проверки.

---

## 6. Критерии готовности

- `Files` есть в `Panels`, по умолчанию убрана, возвращается в нижнюю полосу; проект без панели
  выглядит как раньше.
- Две панели листают каталоги, переключаются Tab, сортируют, показывают скрытые, помечают строки,
  открывают файл в редакторе двойным кликом/Enter.
- Copy/move/delete/mkdir/rename работают через `ide-files`, показывают прогресс/конфликт,
  не оставляют частичных файлов и не следуют по симлинкам при удалении.
- Пути, сортировка, колонки и активная панель восстанавливаются из `.andy-ide/files.json` при
  повторном открытии проекта; битый/отсутствующий файл не ломает окно.
- `ide-files` не зависит от `egui`/`eframe`; в `andy-ide` нет второго event loop/Blade.
- `cargo fmt`, `clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` и
  `ide-files` зелёные (с оговоркой о документированном `real_*` флейке).

---

## 7. Риски и открытые вопросы

1. **`pane.rs` — 64 KB и завязан на `app.rs`.** Портируем структуру и отрисовку, но не
   `handle_main_keys`, не `OmegaApp` и не его конфиг; риск — пропустить скрытую зависимость от
   `icons`/`archive`. Смягчение: сначала `cargo check` после копирования, затем тесты `pane.rs`.
2. **Операции вне проекта.** `ops` работает с абсолютными путями; `delete` не должен принимать
   project-relative `Prompt::DeletePath`. Смягчение: собственный `FilesDialog` и safety-тесты.
3. **Глобальные клавиши.** `Shift+F6` уже занят редактором; F5/F6/F7/F8 не вводим без проверки
   приоритета. Смягчение: кнопки и контекстное меню в первом инкременте.
4. **Молодой upstream.** OmegaCommander 0.7.2, код и тесты придётся аудировать; фиксируем коммит
   `f806d68` и сохраняем MIT notice. Не обновляем upstream автоматически.
5. **Производительность больших каталогов.** `list_dir` синхронный; при первом шаге это
   допустимо для проекта, но для `/` или огромного каталога нужен фоновой листинг. Это отдельная
   задача после MVP.
6. ~~Где должна открываться панель?~~ Принято: `Place::Bottom`, по умолчанию убрана; пользователь
   может перетащить.
7. ~~С чего начинать панели?~~ Принято: корень проекта; навигация наружу разрешена.
8. ~~Тащить ли весь OmegaCommander?~~ Принято: только `entries`, `ops` (copy/move/delete/mkdir),
   `Pane`; остальное — позже.
9. ~~Корзина или постоянное удаление?~~ В первом инкременте постоянное удаление с явным
   подтверждением; корзина — отдельная настройка позже.
