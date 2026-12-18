# Внутренние верхние блоки панелей: план

> **Для Hermes:** исполнять по задачам, TDD, коммит после каждой задачи. Код в `crates/*/tests/**`
> не менять; инлайновые `#[cfg(test)]` — зона `coder`, но ассерты не ослаблять.
>
> **Состояние на 18.12.2026:** план составлен и **выполнен**; ветка `main`, поверх локального
> `988f6b7 release(version): the workspace moves to 0.5.1` (подготовка 0.5.1 приостановлена).

**Цель:** привести верхние блоки всех панелей к двум типам — блок информации и действий в
скруглённом «пузыре» и блок внутренних табов в таком же пузыре с явно выделенным активным табом —
и задать одну регулировку высоты на все блоки первого типа и одну на блоки второго.

**Архитектура:** расширить существующий `ui::top_band` (точная высота, пузырь, вертикальное
центрирование, клип при нехватке места) на все панели первого типа; для внутренних табов Editor и
Terminal использовать тот же `top_band` с высотой `inner_tabs_height` и активным
`Button::selectable(...).fill(selection.bg_fill)`; общие настройки высот хранить в `ide-core::Config`.

**Технологии:** Rust 2024, `egui`/`eframe 0.38.1`, `egui_stack 0.33.0`, `shadcn-egui 0.10.1`.

## 1. Типы верхних блоков

| Тип | Панели | Настройка | Поведение |
|---|---|---|---|
| 1. Информация и действия | Projects, Problems, Diff, Git, Agent | `header_height` (`Panel header height`, 13..=64, default 24) | `ui::top_band`: пузырь 6 px, фон `faint_bg_color`, рамка `noninteractive.bg_stroke`; содержимое по центру по вертикали, при высоте меньше содержимого — симметричный клип |
| 2. Внутренние табы | Editor (`tabs::strip`), Terminal (`session_strip`) | `inner_tabs_height` (`Inner tabs height`, 13..=64, default 24) | тот же пузырь и центрирование; активный таб — `strong()` + фон `selection.bg_fill`, неактивные — обычный selectable |

Внешний `tabs_height` (`Tabs height`, 13..=24) по-прежнему управляет полосой табов дока.

## 2. Задачи

1. **Конфиг (`crates/ide-core/src/config.rs`, `lib.rs`)** — заменить два поля
   `agent_header_height`/`git_header_height` на общее `header_height` и добавить
   `inner_tabs_height` с константами `INNER_TABS_HEIGHT_MIN/MAX = 13/64`,
   `DEFAULT_INNER_TABS_HEIGHT = 24`; clamp при `load_or_default`; реэкспорт.
2. **Settings → View (`crates/andy-ide/src/ui/settings.rs`)** — заменить два слайдера на
   `Panel header height` и `Inner tabs height`; значения сохраняются в `config.toml` при изменении.
3. **Блоки типа 1** — обернуть верхние строки в `ui::top_band`:
   - `ui/tree.rs` — `hidden files` + `New`;
   - `ui/problems.rs` — счётчик проблем + статус LSP;
   - `ui/diff.rs` — заголовок diff + note;
   - `ui/git.rs` и `ui/agent.rs` — перевести на общее поле `header_height`;
   - нижние `ui.separator()` после полосы заменить на `ui.add_space(6.0)`, чтобы
     сохранить вертикальный ритм и измеренную геометрию.
4. **Блоки типа 2** — обернуть внутренние табы:
   - `ui/tabs.rs` — `ScrollArea::horizontal().auto_shrink([false, true])` внутри `top_band`,
     активный таб `Button::selectable(here, strong label).fill(selection.bg_fill)`;
   - `ui/terminal.rs` — `Terminal::show(ui, inner_tabs_height)` и `session_strip` в `top_band`,
     активный таб так же выделен; `ui/mod.rs` передаёт высоту из конфига.
5. **Панель History** — убрать `Tab::History` из `Tab::ALL` (меню Panels, Settings → Panels,
   командная палитра); вариант enum оставить для чтения старых workspace, а `complete` удаляет
   History из сохранённой раскладки.
6. **Тесты**:
   - `gui_tests.rs`: высота/центрирование общих заголовков Projects и Problems; высота/центрирование
     блока табов Editor и Terminal для `13/24/48`; настройки `Panel header height` и
     `Inner tabs height` (диапазон, запись в конфиг);
   - `ide-core::config` тест: дефолты, clamp, save/load;
   - `ui::mod` тест: `History` отсутствует в `Tab::ALL`, `of_slug("history") == None`.
7. **Гейт**: `cargo fmt --check`, `cargo clippy --workspace --all-targets --offline -- -D warnings`,
   `cargo test --workspace --offline --no-fail-fast`.

## 3. Проверка результата

- Полный прогон: **753 passed, 0 failed, 1 ignored** в `andy-ide` (плюс наборы остальных крейтов,
  doctests 0), `fmt`/`clippy` чисто, gate lock без ошибок.
- `git diff --check` чистый; старые ключи `agent_header_height`/`git_header_height` больше не
  используются в коде и настройках.
- Commit: см. `git log -1` после выполнения.
