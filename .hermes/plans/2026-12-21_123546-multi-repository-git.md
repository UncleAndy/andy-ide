# Multi-repository Git projects implementation plan

> **Для Hermes:** выполнять по задачам, TDD, коммит после каждого логического инкремента. Тесты в
> `crates/*/tests/**` заморожены; новые проверки добавлять в inline `#[cfg(test)]` модули или
> `crates/andy-ide/src/gui_tests.rs`. Push не выполнять без отдельной команды владельца.

**Цель:** добавить в панель `Git` вкладки отдельных репозиториев одного проекта, включая обычные
вложенные repositories, submodule и worktree, с одноразовым initial scan, явным `Rescan`, ручным
добавлением и breadcrumb пути.

**Архитектура:** `ide-git` получает UI-агностичное обнаружение и описание repository roots.
`ide-core::WorkspaceState` хранит сериализуемый список repository descriptors и активный индекс.
`andy-ide::GitState` становится контейнером вкладок с отдельным состоянием существующей Git-панели
на каждую вкладку. `ui/git.rs` добавляет только ряд вкладок, breadcrumb и команды управления;
существующий body `Changes`/`History` работает с active repository state.

**Технологии:** Rust 2024, `gix` через существующий `ide-git`, `serde`/`serde_json`,
`egui`/`egui_kittest 0.38.1`, существующие встроенные andy-ide dialogs. Новые внешние зависимости
не предполагаются.

---

## Зафиксированные решения

1. `Files` и `Editor` не изменяются.
2. Каждый обычный repository, nested repository, submodule и worktree — отдельная Git-вкладка.
3. Под вкладками показывается breadcrumb с путём; для вложенного repository — parent repository.
4. При первом открытии старого workspace без Git-списка выполняется один initial scan.
5. При следующих запусках scan автоматически не повторяется. Повторное обнаружение запускается
   только командой `Rescan repositories`.
6. `Rescan` merge-ит результат с сохранёнными вкладками: сохраняет порядок и state, добавляет
   новые roots, не удаляет вручную добавленные внешние roots и оставляет исчезнувшие roots как
   `Unavailable`.
7. Добавляются `Add repository…`, `Add repository by path…` и `Remove repository from tabs`.
   Drag-and-drop не входит в обязательный первый инкремент.
8. Идентичность вкладки — canonical path рабочего дерева. Для недоступного пути сохраняется
   последний исходный path.
9. Parent и submodule не объединяются: parent видит свою Git-запись submodule, submodule имеет
   собственные changes/history/commit.
10. Каждый worktree — отдельная вкладка, даже если Git object database общая.
11. Background ответы несут repository identity и generation; устаревший ответ не применяется к
    другой активной вкладке.

## Границы реализации

- Не менять поведение `Files`, `Editor` или корень файлового дерева.
- Не создавать общий multi-repository commit/status.
- Не создавать новый файл конфигурации: состояние живёт в `.andy-ide/workspace.json`.
- Не выполнять Git-команды автоматически при scan/rescan, кроме чтения metadata/status/history.
- Не добавлять native `rfd` dialogs: использовать существующий egui dialog/prompt путь.

---

## Этап 1. Зафиксировать текущий baseline

### Задача 1.1: проверить рабочее дерево и текущие gate-команды

**Файлы:** нет.

**Действия:**

1. Выполнить `git status --short --branch` и зафиксировать отсутствие чужих изменений.
2. Запустить `nix develop --command cargo fmt --check`.
3. Запустить `nix develop --command cargo clippy --workspace --all-targets -- -D warnings`.
4. Запустить детерминированный тестовый baseline:
   `nix develop --command cargo test --workspace --offline -- --skip real_ --skip rust_analyzer_answers`.
5. Отдельно запустить существующие Git GUI-тесты:
   `nix develop --command cargo test -p andy-ide --bin andy-ide the_git_panel --offline`.

**Результат:** в плане/журнале реализации должны быть записаны exit code и количество passed/failed;
нельзя принимать зелёный pipeline только по последней строке вывода.

### Задача 1.2: определить реальные `gix` APIs для submodule/worktree

**Файлы:** read-only inspection `crates/ide-git/src/lib.rs`, `Cargo.lock`, исходники текущей версии `gix`.

**Действия:**

1. Найти API чтения submodule entries, `.gitmodules`, worktree config и worktree metadata.
2. Проверить, как `gix::discover` открывает обычный repository, `.git`-file worktree и submodule.
3. Определить ошибки для неинициализированного submodule, удалённого worktree и broken gitdir.
4. Записать выбранные API в комментарий задачи реализации; не добавлять dependency до подтверждения,
   что текущая версия `gix` не предоставляет нужного API.

**Результат:** не использовать guessed API в последующих задачах.

---

## Этап 2. UI-агностичная модель repository descriptors

### Задача 2.1: добавить `RepositoryKind` и `RepositoryDescriptor`

**Файлы:**

- Modify: `crates/ide-git/src/lib.rs`
- Test: inline `#[cfg(test)]` в `crates/ide-git/src/lib.rs` или новом модуле `discovery.rs`

**Шаги:**

1. Добавить enum для `Repository`, `Submodule`, `Worktree` с derive, нужными для сравнений и
   serde только если serialization действительно принадлежит `ide-git`; предпочтительно держать
   persistence types в `ide-core`, а `ide-git` оставить discovery-only.
2. Добавить descriptor с canonical worktree path, display/relative path, kind и parent identity.
3. Разделить stable identity от display label: имя каталога не использовать как key.
4. Добавить тесты equality/dedup по canonical path и отображения parent relation.

**Проверка:** targeted `cargo test -p ide-git --offline`.

### Задача 2.2: открыть `Repo` по конкретному worktree root

**Файлы:**

- Modify: `crates/ide-git/src/lib.rs`
- Modify: `crates/ide-git/src/ops.rs` только если operation methods требуют нового constructor
- Test: inline tests в `crates/ide-git/src/lib.rs`/`ops.rs`

**Шаги:**

1. Сохранить `Repo::discover` для существующих callers.
2. Добавить явный constructor/open method, который не поднимается к ближайшему parent repository,
   когда descriptor уже определил root.
3. Проверить обычный repository и worktree с tempdir + `git worktree add`.
4. Проверить, что `changes`, `branches`, `log`, `stage`, `commit`, `fetch`/`pull`/`push` получают
   именно выбранный worktree root.

**Проверка:** existing `ide-git` tests плюс новые repository-root tests; не ослаблять assertions.

### Задача 2.3: реализовать discovery обычных и вложенных repositories

**Файлы:**

- Create: `crates/ide-git/src/discovery.rs`
- Modify: `crates/ide-git/src/lib.rs`
- Test: inline tests в `discovery.rs`

**Шаги:**

1. Реализовать scan от project root с явными исключениями `.andy-ide`, `target`, `node_modules`
   и другими тяжёлыми каталогами, подтверждёнными на реальном project tree.
2. Распознавать root с directory `.git`, root с file `.git` и невалидные gitdir cases.
3. Не уходить в чужие каталоги за пределами проекта.
4. Не дублировать root по canonical path.
5. Не терять root при permission/error: возвращать диагностический результат, а не panic.
6. Добавить тесты на root, nested repository, duplicate path, ignored directory и broken `.git`.

**Проверка:** targeted discovery tests и `cargo test -p ide-git --offline`.

### Задача 2.4: добавить submodule discovery

**Файлы:**

- Modify: `crates/ide-git/src/discovery.rs`
- Modify: `crates/ide-git/src/lib.rs` при необходимости
- Test: inline discovery tests

**Шаги:**

1. Создать временный parent repository, bare remote и submodule в тесте через system `git` только
   для fixture setup.
2. Прочитать submodule paths из Git metadata/`.gitmodules` выбранным `gix` API.
3. Создавать отдельный descriptor с `kind = Submodule` и parent identity.
4. Для неинициализированного submodule возвращать descriptor с диагностикой/Unavailable, а не
   silently пропускать его.
5. Проверить, что parent descriptor остаётся в результате рядом с submodule descriptor.

**Проверка:** discovery tests с реальными git repositories; failure должен сообщать path и reason.

### Задача 2.5: добавить worktree discovery

**Файлы:**

- Modify: `crates/ide-git/src/discovery.rs`
- Modify: `crates/ide-git/src/lib.rs` при необходимости
- Test: inline discovery tests

**Шаги:**

1. Создать main repository и два worktree в tempdir.
2. Обнаружить worktree metadata и проверить каждый worktree root как отдельный descriptor.
3. Отделить worktree от main repository по canonical working-tree path.
4. Указать parent/common repository relation в descriptor.
5. Проверить missing worktree directory/metadata: descriptor или diagnostic сохраняется для merge,
   а valid worktrees продолжают находиться.

**Проверка:** targeted worktree tests и full `ide-git` tests.

---

## Этап 3. Persistence в `WorkspaceState`

### Задача 3.1: добавить UI-агностичные persisted types

**Файлы:**

- Modify: `crates/ide-core/src/workspace.rs`
- Modify: `crates/ide-core/src/lib.rs` для re-export, если нужен
- Test: inline tests в `workspace.rs`

**Шаги:**

1. Добавить `WorkspaceGitRepository` с path, kind, parent/path relation и optional display metadata.
2. Добавить `git_repositories: Vec<WorkspaceGitRepository>` и `git_active_repository: Option<usize>`
   с `#[serde(default)]`/`skip_serializing_if`, следуя стилю существующих fields.
3. Не сохранять transient `Repo`, threads, receivers, errors от конкретной текущей операции.
4. Указать в документации type, что internal paths relative to project root, external paths absolute.
5. Добавить round-trip test и test старого JSON без новых fields.
6. Добавить test сохранения unavailable/original path без canonicalization panic.

**Проверка:** `cargo test -p ide-core --offline`.

### Задача 3.2: проверить merge/persistence contract отдельно от UI

**Файлы:**

- Create: `crates/ide-git/src/discovery.rs` helper или отдельный `model.rs` по фактической структуре
- Test: inline tests

**Шаги:**

1. Реализовать чистую функцию merge `saved + discovered`.
2. Match по canonical identity.
3. Сохранять порядок saved entries.
4. Добавлять новые discovered entries после существующих.
5. Оставлять manually added external entries.
6. Помечать исчезнувшие entries unavailable, не удаляя их.
7. Сохранять active identity, а не безусловно старый numeric index.

**Проверка:** tests на add/keep/remove/unavailable/order/active identity.

---

## Этап 4. Многовкладочная модель `GitState`

### Задача 4.1: выделить состояние одного repository

**Файлы:**

- Modify: `crates/andy-ide/src/git.rs`
- Test: inline `#[cfg(test)]` в `crates/andy-ide/src/git.rs`

**Шаги:**

1. Переименовать/выделить текущие fields `changes`, `branches`, `commits`, `diff`, `history`,
   selection, message, remote status и background receivers в `GitRepositoryState`.
2. Сохранить существующее поведение single repository без UI изменений.
3. Добавить методы доступа к active repository state, не разрешающие UI случайно читать inactive state.
4. Перенести snapshot/refresh operations на `GitRepositoryState`.
5. Сохранить текущие background refresh semantics: panel idle не должен запускать status walk каждый frame.

**Проверка:** existing `GitState` unit tests и current Git GUI tests до добавления tabs.

### Задача 4.2: добавить контейнер descriptors и active identity

**Файлы:**

- Modify: `crates/andy-ide/src/git.rs`
- Test: inline tests в `git.rs`

**Шаги:**

1. Добавить список repository entries, active identity/index и initial-scan state.
2. Добавить `follow_project(root, saved_state)` вместо безусловного `Repo::discover(root)`.
3. На проектной смене очищать jobs/receivers/inactive project states.
4. Восстанавливать saved repositories без automatic rescan, кроме workspace без Git fields.
5. Для workspace без списка запускать initial discovery ровно один раз.
6. Запрашивать initial snapshot только active repository либо по существующему panel lifecycle.

**Проверка:** tests на first load, reopen, no-rescan reopen, project switch and empty discovery.

### Задача 4.3: привязать background jobs к identity/generation

**Файлы:**

- Modify: `crates/andy-ide/src/git.rs`
- Test: inline concurrency/state tests

**Шаги:**

1. Добавить generation/token в refresh and network job answers.
2. При switch/rescan/project switch increment generation.
3. Отбрасывать stale snapshot/network answer с прежним identity или generation.
4. Оставлять Fetch/Pull/Push status в repository source state при переключении на другую вкладку.
5. Не допускать отображения результата parent repository в submodule/worktree tab.

**Проверка:** deterministic tests with delayed channels or test hooks; assertions должны проверять
identity, not only displayed string.

### Задача 4.4: сохранить совместимость existing Git operations

**Файлы:**

- Modify: `crates/andy-ide/src/git.rs`
- Modify: callers in `crates/andy-ide/src/ui/git.rs` only as compilation requires
- Test: existing inline tests and GUI tests

**Шаги:**

1. Перенаправить `stage`, `unstage`, `commit`, `switch branch`, `fetch`, `pull`, `push` на active state.
2. Явно проверять active repository before mutating operation.
3. После operation refresh only source repository state.
4. Сохранить существующие error/outcome messages.

**Проверка:** existing Git panel behavior tests; отдельный test that operation in tab B does not mutate tab A.

---

## Этап 5. Git panel UI

### Задача 5.1: добавить repository tabs и breadcrumb

**Файлы:**

- Modify: `crates/andy-ide/src/ui/git.rs`
- Test: `crates/andy-ide/src/gui_tests.rs`, inline helpers only where appropriate

**Шаги:**

1. Добавить верхний row repository tabs above current branch/Changes/History controls.
2. Use exact accessible labels based on repository display name; add tooltip with full path/type/parent.
3. On tab click call GitState switch by stable identity.
4. Add breadcrumb below tabs, showing project / relative path and parent relation.
5. Keep existing `Changes`, `History`, branch and remote controls unchanged below this header.
6. Add unavailable tab appearance with path/error and no active-repository operations.

**Проверка:** GUI test sees all tabs, clicks nested tab, reads breadcrumb and confirms existing body remains.

### Задача 5.2: add repository commands

**Files:**

- Modify: `crates/andy-ide/src/ui/git.rs`
- Inspect/modify existing dialog implementation in `crates/andy-ide/src/ui/` only if required
- Test: `crates/andy-ide/src/gui_tests.rs`

**Шаги:**

1. Add `Add repository…` using existing in-window folder dialog pattern.
2. Add `Add repository by path…` using existing text prompt/dialog pattern.
3. Validate selected path as repository/worktree/submodule descriptor before adding.
4. Reject non-repository path with visible reason and leave current tabs unchanged.
5. Add `Remove repository from tabs`; removal is explicit and does not touch filesystem.
6. Preserve active identity sensibly after removing active tab.

**Проверка:** GUI test add valid external repository, reject invalid path, remove tab and verify directory remains.

### Задача 5.3: add explicit `Rescan repositories`

**Files:**

- Modify: `crates/andy-ide/src/ui/git.rs`
- Modify: `crates/andy-ide/src/git.rs` if command plumbing is not already present
- Test: `crates/andy-ide/src/gui_tests.rs` and inline GitState tests

**Шаги:**

1. Add visible `Rescan repositories` command in Git panel menu/header.
2. Run discovery in background; display scanning status and request repaint while running.
3. Merge discovered descriptors with saved/manual entries by canonical identity.
4. Show report counts (found/added/unavailable) after completion.
5. Keep existing order and per-tab state.
6. Ensure removed filesystem path remains unavailable until explicit remove.

**Проверка:** GUI fixture adds repository after initial scan, clicks rescan, sees new tab; removes directory,
rescans and sees unavailable tab; manual external tab survives rescan.

### Задача 5.4: keep body behavior unchanged

**Files:**

- Modify: `crates/andy-ide/src/ui/git.rs` only for active-state plumbing
- Test: existing `the_git_panel` GUI tests

**Шаги:**

1. Run current Git panel tests before and after tab header changes.
2. Confirm Changes/History, staging, branch menu, commit field, diff split and remote buttons still
   target the active repository.
3. Confirm no new combined status list is introduced.
4. Confirm `Files`/`Editor` tests remain unchanged and pass.

**Проверка:** no regression in `the_git_panel`; failures must be diagnosed, not filtered away.

---

## Этап 6. Project lifecycle and persistence integration

### Задача 6.1: load saved Git tabs when adopting a project

**Files:**

- Modify: `crates/andy-ide/src/state.rs`
- Modify: `crates/andy-ide/src/app.rs` only if adopt/save lifecycle requires it
- Test: inline tests in `state.rs`/`app.rs`

**Шаги:**

1. Read Git repository fields from the same `WorkspaceState` used by layout/files/editor.
2. Pass root and saved Git state into `GitState` through the existing project adoption path.
3. Save active repository identity and descriptors through existing `save_workspace` path.
4. On project switch, save old project before opening new project and clear old Git jobs.
5. Verify project A's tabs/states never appear in project B.

**Проверка:** state tests and existing project switching tests.

### Задача 6.2: initial-scan decision and old workspace migration

**Files:**

- Modify: `crates/andy-ide/src/state.rs`/`git.rs` as needed
- Test: inline tests and GUI tests

**Шаги:**

1. Define missing Git list vs present empty Git list as different states if required to distinguish
   first scan from a deliberate empty list.
2. Run initial scan only for missing list.
3. Write result atomically through workspace state.
4. Reopen project and prove no second scan occurs without explicit rescan.
5. Preserve old workspace JSON fields and unknown future fields according to current serde behavior.

**Проверка:** instrument discovery call count in a test; first open count 1, reopen count 0,
explicit rescan count +1.

---

## Этап 7. Full acceptance and cleanup

### Задача 7.1: end-to-end multi-repository fixture tests

**Files:**

- Modify: `crates/andy-ide/src/gui_tests.rs`
- Add helpers only in existing test module or inline test support

**Fixture:**

- parent repository;
- nested standalone repository;
- submodule repository;
- two worktrees;
- external manually added repository;
- changes in different roots with distinct filenames/messages.

**Assertions:**

1. initial scan creates expected separate tabs;
2. parent/submodule/worktree labels and breadcrumb are correct;
3. switching tabs changes only active changes/history/diff;
4. stage/commit operation affects only selected repository;
5. add/remove/path commands behave correctly;
6. rescan adds new root and preserves unavailable/manual entries;
7. reopening restores order and active identity;
8. `Files` and `Editor` behavior is unchanged.

### Задача 7.2: complete gates

Run with exit codes recorded in separate logs:

```text
nix develop --command cargo fmt --check
nix develop --command cargo clippy --workspace --all-targets -- -D warnings
nix develop --command cargo test -p ide-git --offline
nix develop --command cargo test -p ide-core --offline
nix develop --command cargo test -p andy-ide --bin andy-ide the_git_panel --offline
nix develop --command cargo test --workspace --offline -- --skip real_ --skip rust_analyzer_answers
nix develop --command cargo test --workspace --offline --no-fail-fast
```

`real_*` tests run separately according to the repository gate rules; a flaky unrelated test is
reported with its exact name and isolated rerun, never hidden by changing assertions or using `--skip`
in the final full-gate claim.

### Задача 7.3: documentation and final review

**Files:**

- Modify: `docs/superpowers/specs/2026-12-21-multi-repository-git-design.md` only if implementation
  decisions diverged from the approved design.
- Modify: `CHANGELOG.md`/release notes only when the owner requests release documentation.

**Действия:**

1. Update design status with implementation result, deliberate deviations and evidence.
2. Review diff for accidental Files/Editor changes, new dependencies and secrets.
3. Verify `git status --short`, `git diff --check`, and staged paths explicitly.
4. Commit logical implementation increments; do not push.

---

## Вероятные файлы

### Обязательные

- `crates/ide-git/src/lib.rs`
- `crates/ide-git/src/discovery.rs` (new)
- `crates/ide-core/src/workspace.rs`
- `crates/andy-ide/src/git.rs`
- `crates/andy-ide/src/ui/git.rs`
- `crates/andy-ide/src/state.rs`
- `crates/andy-ide/src/app.rs`
- `crates/andy-ide/src/gui_tests.rs`

### Возможные

- `crates/ide-git/src/ops.rs`
- `crates/ide-git/src/log.rs`
- existing dialog file under `crates/andy-ide/src/ui/`
- `Cargo.lock` only if a dependency is proven necessary

Не изменять `crates/*/tests/**`.

## Риски и решения по ним

- **Stale background answer:** identity + generation in every job result; add deterministic delayed-job test.
- **Worktree opened as parent repository:** explicit root open API and a fixture with two worktrees.
- **Submodule silently skipped:** descriptor remains with unavailable diagnostic.
- **Rescan destroys user's order/state:** merge by canonical identity and test state preservation.
- **Scan becomes home-directory crawl:** bounded root scan and explicit ignore rules, measured on
  `SELASBROKEN` before finalizing defaults.
- **Git body regression:** retain existing body functions, pass active state rather than rewrite UI.
- **Project state leakage:** clear jobs/maps on `AppState::open_project`/adoption and test two projects.
- **Unclear active operation:** network receiver belongs to source repository state, not global active tab.

## Open questions

### Block the start

Нет. Владелец согласовал архитектуру: tabs + breadcrumb, отдельные parent/submodule/worktree tabs,
initial scan once, explicit rescan and manual add.

### Can be decided during implementation

1. Точный ignore list и maximum scan depth. Recommendation: exclude `.andy-ide`, `target`,
   `node_modules` and other measured heavy directories; do not scan outside project root.
2. Exact `gix` discovery API for submodule/worktree metadata. Recommendation: use current `gix` first;
   add no dependency until a compile-tested gap is proven.
3. Drag-and-drop. Recommendation: defer until folder/path commands and keyboard/UI tests are stable.
4. Exact Russian/English labels for new commands. Recommendation: follow the existing Git panel language
   and accessible-label conventions after reading current UI strings.
