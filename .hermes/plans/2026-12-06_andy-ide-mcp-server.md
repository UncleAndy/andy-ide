# MCP-сервер andy-ide: план реализации

> **Состояние на 06.12.2026: заменён планом `2026-12-06_andy-ide-mcp-http.md`.** Диагностика показала:
> три discovery-попытки (08:19, 08:20, 09:34) падали на Content-Length-фрейминге; копия бинаря в проекте
> протухла (09:19 против фикса 10:25); сокета не было (окно без проекта). stdio-схема признана хрупкой для
> агента в docker-контейнере. Решения 4 и 6 и задачи 5–8 устарели; задачи 1–4 и фикс `63533b3` — история
> реализованного.

> **Для Hermes:** исполнять по задачам (subagent-driven-development или вручную), TDD, коммит после каждой задачи. Перед правками — скилл `andy-ide` (правила правок, ворота, подводные камни).

**Цель:** отдельный MCP-сервер `ide-mcp`, дающий агенту (Hermes в панели) четыре инструмента: список открытых терминалов, ID активного терминала, tail содержимого по числу строк, tail по числу введённых команд.

**Архитектура:** три части. (1) `crates/ide-term` — два новых метода `Session` (tail по строкам и по командам), UI-независимые и тестируемые. (2) `crates/andy-ide` — Unix-сокет `<проект>/.andy-ide/ipc.sock` (JSON-lines), запросы отвечает само окно в своём кадре (паттерн git-refresh: drain в `App::draw` + wake через `Change`). (3) новый крейт `crates/ide-mcp` — бинарник MCP-сервера (stdio, фрейминг Content-Length как в LSP, JSON-RPC 2.0, без async-runtime). Регистрация у агента — через уже существующее поле `mcp_servers` в `session/new` и `session/load` ACP-клиента (`crates/ide-agents`): Hermes сам регистрирует переданный сервер и обновляет инструменты агента.

**Технологии:** Rust 2024 (workspace), serde/serde_json, portable-pty + vt100 (уже есть), std-потоки (никакого tokio/rmcp — проект сознательно без async-runtime), Unix-сокеты, flake (nixpkgs 26.05).

---

## Принятые решения

1. **«Вызов» = команда, введённая в терминале** (ответ Andy на вопрос 1): tail по вызовам возвращает содержимое терминала от N-й с конца введённой команды (команда + её вывод). Учёт вводимых строк — в `ide-term`.
2. **Доставка к агенту — через ACP `editor.mcp_servers`** (ответ Andy на вопрос 2): IDE сама регистрирует сервер в `session/new`/`session/load`; бинарник — статическая сборка во flake; связь с IDE — Unix-сокет в `.andy-ide/`.
3. **Почему не «клиентские инструменты ACP» (предложение Andy):** то, что он описал, — это v1-поверхность ACP `terminal/*` (клиент объявляет `clientCapabilities.terminal: true`, агент вызывает `terminal/create`, `terminal/output` и т.д.). Она не покрывает ни одного из четырёх требований: в стандарте нет «списка терминалов», «активного», «tail по строкам/командам» — только create/output/waitForExit/kill/release, и `terminal/output` возвращает весь вывод без параметра хвоста. Кроме того, эта поверхность **удаляется в ACP v2** (RFD «v2 Client Filesystem and Terminal Execution Surface», 2026-11-20 в Preview): v2 убирает `clientCapabilities.fs`/`terminal` и все `terminal/*`-методы, и сам RFD прямо говорит — клиентам, желающим дать агенту специализированные инструменты, следует «expose a special MCP server to the agent». Строить на v1-поверхности — строить на удаляемом механизме. MCP — протокольно санкционированный путь, и это то, что было заказано.
4. **Почему stdio + Unix-сокет, а не HTTP/SSE внутри IDE:** агент живёт в docker-контейнере `hermes-agent` (сеть `hermes-net`, bridge). `127.0.0.1` контейнера — не хост; хост достижим только через gateway сети (сейчас `172.18.0.1`), что хрупко (пересоздание сети меняет адрес) и требует HTTP-сервера в IDE. Unix-сокет в `.andy-ide/` виден из контейнера через mount `/home/andy/projects` — без портов и без конфигурации.
5. **Почему статическая сборка бинарника:** контейнер — Debian 13 (glibc 2.41), без `/nix/store` и без cargo. Бинарник, собранный на NixOS, в нём не запустится (ELF-интерпретатор в /nix/store). Статический (musl/static-glibc) — запустится. Контейнер работает от root — прав на сокет хватит.
6. **Почему свой MCP-сервер, а не крейт `rmcp`:** `rmcp` тянет tokio/axum — против сознательного отказа проекта от async-runtime. MCP stdio использует тот же фрейминг Content-Length, что LSP; готовый код уже есть в `crates/ide-lsp/src/framing.rs` — выносится в общий крейт.
7. **Имена инструментов:** `ide_terminal_list`, `ide_terminal_active`, `ide_terminal_tail_lines`, `ide_terminal_tail_calls` (snake_case, без слэшей — безопаснее для парсера инструментов агента). `ide_terminal_id` в tail-инструментах необязателен: по умолчанию активный терминал.
8. **Имя MCP-сервера — `ide-terminal`** (указание Andy): не `terminal` и не `andy-ide` — у агента своё
   понятие «терминал», путаницы быть не должно. Инструменты получают тот же префикс: `ide_terminal_*`.
   Крейт и бинарник остаются `ide-mcp` — это внутреннее имя реализации, агент его не видит.

## Обзор потока данных

```
агент (контейнер) ──MCP stdio──▶ ide-mcp (статический бинарник)
                                      │ Unix-сокет, JSON-lines
                                      ▼
                              <проект>/.andy-ide/ipc.sock
                                      │ listener-поток: запрос → wake окна
                                      ▼
                        App::draw (кадр): drain → Terminal::answer_ipc → ответ
```

Регистрация: `ide-agents` кладёт в `mcp_servers` запроса `session/new`:
```json
{"type":"stdio","name":"ide-terminal",
 "command":"<проект>/.andy-ide/bin/ide-mcp",
 "args":["<проект>/.andy-ide/ipc.sock"],"env":[]}
```
Проверено в Hermes: `acp_adapter/gateway_server.py:274` (`new_session`) → `_register_session_mcp_servers` → `register_mcp_servers`; валидация `McpServerStdio` в `gateway/session_local_mcp.py` (поле `type` по умолчанию `stdio`); pydantic `populate_by_name=True` — принимает и `mcp_servers`, и `mcpServers` (текущий клиент шлёт `mcp_servers` — менять написание не нужно).

## Карта изменений

| Файл | Что |
|---|---|
| `crates/ide-jsonrpc/` (новый) | общий фрейминг Content-Length (вынос из ide-lsp) |
| `crates/ide-lsp/src/lib.rs`, `Cargo.toml` | `framing` → re-export из ide-jsonrpc |
| `crates/ide-term/src/lib.rs` | `tail_lines(n)`, input-метки + `tail_calls(n)` |
| `crates/andy-ide/src/ui/terminal.rs` | стабильные ID панелей, `list/active_id/pane_index/answer_ipc` |
| `crates/andy-ide/src/ipc.rs` (новый) | Unix-сокет, listener-поток, pump |
| `crates/andy-ide/src/state.rs`, `app.rs` | `AppState.ipc`, watch + pump в `App::draw` |
| `crates/ide-mcp/` (новый) | MCP-сервер (stdio, JSON-RPC 2.0) |
| `crates/ide-agents/src/acp.rs` | заполнение `mcp_servers`, копия бинарника в `.andy-ide/bin/` |
| `Cargo.toml` (workspace) | + `crates/ide-jsonrpc`, `crates/ide-mcp` |
| `flake.nix` | `packages.ide-mcp` (static), env в wrapper и devshell |

---

## Изменение подхода (06.12.2026, ревью Task 2)

Измерено: vt100 0.18.1 `Screen::contents()` читает только видимый экран — `visible_rows()` обрезается
`.take(rows)` (grid.rs:197-205), т.е. не больше высоты экрана. Предписанное в Задачах 2 и 3 тело
(`with_screen_scrolled(0, contents)`) возвращало бы только видимый экран, а не scrollback+экран.
Замена: общий хелпер `Session::full_contents()` — обход scrollback чанками по высоте экрана
(`set_scrollback(offset)` + `contents()`, живой экран последним, верхний неполный чанк через
`rows()`+`take`); `tail_lines` = последние N строк, `tail_calls` = строки от позиции метки.
Известные пределы: перенос строки через границу чанка даёт лишний `\n`; метка старше ёмкости
scrollback клампится к началу. Доказательство: ревью Task 2 (эмпирический зонд vt100).

## Изменение подхода (06.12.2026, живая проверка Task 9)

Измерено: MCP stdio — **newline-delimited JSON** (одна строка = один JSON-RPC-объект), а НЕ
Content-Length-фрейминг LSP. Решение 6 («MCP stdio использует тот же фрейминг Content-Length,
что LSP») неверно: mcp-клиент Hermes (SDK 1.26.0, `mcp/client/stdio.py`) шлёт голый JSON+`\n`
и читает строки. Сервер на Content-Length-фрейминге вставал в deadlock (клиент ждёт ответ,
сервер ждёт заголовок) → discovery падал с CancelledError через 5 с (`connect_timeout`
editor-серверов, `gateway/session_local_mcp.py`). Замена: `ide-mcp` читает/пишет строки
(`read_line`/`writeln`), фрейминг `ide-jsonrpc` остаётся только для LSP. Доказательство:
воспроизведение SDK-пути в контейнере (initialize таймаутил) и тот же путь после фикса
(initialize отвечает). Smoke-тест Задачи 8 проходил именно потому, что сам использовал
неверный фрейминг.

## Задача 1: общий крейт `ide-jsonrpc` (фрейминг)

**Цель:** фрейминг Content-Length становится общим для LSP-клиента и MCP-сервера.

**Файлы:**
- Создать: `crates/ide-jsonrpc/Cargo.toml`, `crates/ide-jsonrpc/src/lib.rs`, `crates/ide-jsonrpc/src/framing.rs`
- Изменить: `Cargo.toml` (workspace members), `crates/ide-lsp/Cargo.toml` (зависимость), `crates/ide-lsp/src/lib.rs` (re-export)

- [ ] **Шаг 1:** перенести `crates/ide-lsp/src/framing.rs` целиком (код + тесты внизу файла) в `crates/ide-jsonrpc/src/framing.rs`; `lib.rs` нового крейта: `pub mod framing;`. Зависимости крейта: `serde_json = "1"` (больше ничего).
- [ ] **Шаг 2:** в `crates/ide-lsp/src/lib.rs` заменить `pub mod framing;` на `pub use ide_jsonrpc::framing;` (публичный API `ide_lsp::framing::write_message/read_message` сохраняется — внешние вызывающие не меняются; проверить `grep -rn "ide_lsp::framing\|use crate::framing" crates/`). Добавить `ide-jsonrpc` в зависимости ide-lsp.
- [ ] **Шаг 3:** добавить оба крейта в `[workspace] members` корневого `Cargo.toml`.
- [ ] **Шаг 4:** прогнать: `cargo test -p ide-jsonrpc` (тесты фрейминга переехали — зелёные) и `cargo test -p ide-lsp` (ничего не сломалось). Ожидание: все тесты фрейминга проходят, ide-lsp зелёный.
- [ ] **Шаг 5:** коммит: `refactor: extract json-rpc framing into ide-jsonrpc`.

## Задача 2: `ide-term` — `Session::tail_lines(n)`

**Цель:** последние N строк содержимого терминала (scrollback + экран).

**Файлы:** `crates/ide-term/src/lib.rs`, тесты `crates/ide-term/tests/tail.rs` (новый).

- [ ] **Шаг 1:** тест (реальный PTY, как в `tests/session.rs`): запустить `Session::spawn` с программой, печатающей известные строки (например `sh -c 'printf "a1\na2\na3\na4\na5\n"'`), дождаться вывода (полис reader-потока, `is_alive`/пауза), затем:
  - `tail_lines(2)` == `"a4\na5"` (с обрезкой хвостовых пробелов, как `contents()`);
  - `tail_lines(100)` == весь вывод (clamp к доступному);
  - вывод длиннее высоты экрана (например 40 строк на 24-строчном экране): `tail_lines(30)` == последние 30 строк (scrollback реально читается);
  - `tail_lines(0)` == пустая строка.
- [ ] **Шаг 2:** прогнать тест — красный (метода нет).
- [ ] **Шаг 3:** реализовать в `Session`:
  ```rust
  /// The last `n` lines of everything the screen keeps (scrollback + screen),
  /// trailing blanks cut, empty trailing lines dropped — the same trim as `contents()`.
  pub fn tail_lines(&self, n: usize) -> String
  ```
  Тело: общий хелпер `fn full_contents(&self) -> String` (обход scrollback чанками по высоте экрана: `set_scrollback(offset)` + `contents()`, живой экран последним, верхний неполный чанк через `rows()`+`take`; см. «Изменение подхода»), затем последние N строк. Обрезку хвостовых пустых строк — в общий `fn trimmed(lines: Vec<&str>) -> String`, использовать и в `contents()`, и здесь.
- [ ] **Шаг 4:** прогнать тест — зелёный.
- [ ] **Шаг 5:** коммит: `feat(ide-term): tail_lines on a session`.

## Задача 3: `ide-term` — input-метки и `Session::tail_calls(n)`

**Цель:** tail от N-й с конца введённой команды (команда + её вывод).

**Файлы:** `crates/ide-term/src/lib.rs`, тесты `crates/ide-term/tests/tail.rs`.

Дизайн: `Session` запоминает **позиции** в scrollback в момент ввода строки (не текст — текст берётся из отрисованного экрана, где команда уже эхоирована шеллом). Метка записывается в `write()` при встрече `\r` или `\n` во входящих байтах: на этот момент эхо ещё не распарсено, `scrollback_len()` указывает на строку приглашения — tail от этой позиции включает приглашение, команду и весь последующий вывод. Кольцевой буфер на 200 меток.

- [ ] **Шаг 1:** тесты (реальный PTY, шелл или `sh -c`):
  - записать `echo one\n`, дождаться вывода, записать `echo two\n`, дождаться вывода;
  - `tail_calls(1)` содержит `echo two` и его вывод, **не** содержит `echo one`;
  - `tail_calls(2)` содержит обе команды;
  - `tail_calls(0)` == пустая строка; `tail_calls(100)` == от самой старой метки;
  - без единого ввода `tail_calls(1)` == пустая строка.
- [ ] **Шаг 2:** прогнать — красный.
- [ ] **Шаг 3:** реализовать:
  - поле `input_marks: Arc<Mutex<VecDeque<usize>>>` (cap `INPUT_MARKS: usize = 200`, pop_front при переполнении);
  - в `write()`: пройти по байтам, на каждый `\r`/`\n` записать `parser.lock().screen().scrollback_len()` (lock уже берётся в `with_screen`-хелперах — здесь отдельный короткий lock);
  - ```rust
    /// The screen contents from the Nth-last line the user entered (the command
    /// and its output), trimmed like `contents()`. Empty when nothing was entered.
    pub fn tail_calls(&self, n: usize) -> String
    ```
    Тело: метки → `marks.len().saturating_sub(n)` → позиция `pos` → `full_contents().lines().skip(pos.clamp(0, total))` → join → общий `trimmed`. (Позиция метки = индекс строки в полном тексте: scrollback-строки [0..total) + живой экран.)
- [ ] **Шаг 4:** прогнать — зелёный.
- [ ] **Шаг 5:** коммит: `feat(ide-term): tail_calls — tail from the Nth-last entered command`.

## Задача 4: `andy-ide` — стабильные ID панелей и `Terminal::answer_ipc`

**Цель:** терминалы получают стабильные ID (сейчас активный — индекс, `ui/terminal.rs:62`), и `Terminal` умеет отвечать на IPC-запросы.

**Файлы:** `crates/andy-ide/src/ui/terminal.rs`, тесты в том же файле (`#[cfg(test)]`).

- [ ] **Шаг 1:** тесты (реальные сессии, как в существующих `real_*`-тестах; `Terminal::new()` окна не требует):
  - `new_pane` дважды → ID уникальны; `pane_id(0)`/`pane_id(1)` совпадают с выданными;
  - `close_pane(0)` → ID оставшейся панели **не меняется** (стабильность при перенумерации);
  - `active_id()` следует за `active` (включая `close_pane`, когда активный сдвигается);
  - `pane_index(id)` находит панель, `pane_index(несуществующий)` == None;
  - `list()` возвращает `{id, title, alive}` для каждой панели (alive из `session.is_alive()`);
  - `answer_ipc`:
    - `"list"` → `{"terminals": [...]}`;
    - `"active"` → `{"id": <u64>}`; без панелей → `{"id": null}`;
    - `"tail_lines"` c `{"ide_terminal_id": <id>, "lines": 2}` → `{"text": ..., "truncated": bool}`; без `ide_terminal_id` → активный; `lines` вне 1..=2000 → ошибка; неизвестный `ide_terminal_id` → ошибка;
    - `"tail_calls"` аналогично (диапазон 1..=200);
    - неизвестный метод → ошибка.
- [ ] **Шаг 2:** прогнать — красный.
- [ ] **Шаг 3:** реализовать:
  - `Pane` + поле `id: u64`; `Terminal` + `next_id: u64` (счётчик, `new_pane` выдаёт и инкрементит);
  - аксессоры: `pane_id(index) -> Option<u64>`, `active_id() -> Option<u64>`, `pane_index(id) -> Option<usize>`, `list() -> Vec<TerminalInfo>` (`TerminalInfo { id: u64, title: String, alive: bool }`, `#[derive(Serialize)]`);
  - `pub fn answer_ipc(&self, method: &str, params: &serde_json::Value) -> Result<serde_json::Value, String>` — вся логика ответов (методы `list`, `active`, `tail_lines`, `tail_calls`), вызывает `session.tail_lines/tail_calls`; `truncated` = в содержимом было больше строк/меток, чем запрошено.
- [ ] **Шаг 4:** прогнать — зелёный.
- [ ] **Шаг 5:** коммит: `feat(andy-ide): stable terminal ids and ipc answers`.

## Задача 5: `andy-ide` — IPC-сервер (`src/ipc.rs`)

**Цель:** Unix-сокет `<проект>/.andy-ide/ipc.sock`, JSON-lines; запросы отвечает окно в своём кадре.

**Файлы:**
- Создать: `crates/andy-ide/src/ipc.rs`
- Изменить: `crates/andy-ide/src/state.rs` (поле `ipc`), `crates/andy-ide/src/app.rs` (watch + pump), `crates/andy-ide/src/ui/mod.rs` (модуль)

Протокол (одна строка JSON в одну сторону):
```
→ {"id":1,"method":"tail_lines","params":{"ide_terminal_id":"2","lines":50}}
← {"id":1,"result":{...}}   |   ← {"id":1,"error":"..."}
```

- [ ] **Шаг 1:** тесты:
  - чистые: `answer`-логика уже покрыта в Задаче 4 (`answer_ipc`); здесь — транспорт: на tempdir стартовать `IpcServer`, подключиться `UnixStream`, послать строку запроса, вручную вызвать `pump(&terminal)`, прочитать ответ — round-trip;
  - `IpcServer::start` на каталоге со **старым** сокетом (пережиток падения) — стартует (старый файл удаляется);
  - `Drop`/`stop` удаляет файл сокета.
- [ ] **Шаг 2:** прогнать — красный.
- [ ] **Шаг 3:** реализовать `crates/andy-ide/src/ipc.rs`:
  ```rust
  pub struct IpcServer {
      path: PathBuf,
      shared: Arc<Mutex<Shared>>,          // pending: VecDeque<Request>, responses: VecDeque<Response>
      wake: Arc<Mutex<Option<Change>>>,    // Change = Arc<dyn Fn() + Send + Sync> (как в ide-term)
      thread: Option<JoinHandle<()>>,
  }
  pub struct Request  { id: u64, method: String, params: serde_json::Value }
  pub struct Response { id: u64, result: Result<serde_json::Value, String> }
  ```
  - `start(root: &Path) -> Result<Self>`: создать `<root>/.andy-ide/` (если нет), удалить застарелый сокет, bind, listener-поток: accept → `read_line` → распарсить `Request` → push в `pending` → вызвать wake → ждать ответ с этим id (condvar, таймаут 5 с) → записать строку → закрыть соединение.
  - `watch(&self, ctx: &egui::Context)`: как `agent.waker.watch` (app.rs:245) — поток будит окно через `ctx.request_repaint()`.
  - `pump(&mut self, terminal: &Terminal)`: drain `pending`, `terminal.answer_ipc(...)`, push `responses`, notify.
  - `Drop`: удалить файл сокета, остановить поток.
- [ ] **Шаг 4:** интеграция в окно:
  - `state.rs`: `pub ipc: Option<crate::ipc::IpcServer>` (None до открытия проекта);
  - `app.rs`: в `adopt_project`/`switch_project` — `ipc = Some(IpcServer::start(root)?)` (при смене проекта старый Drop-ится);
  - `App::draw`: рядом с `agent.waker.watch` (строка 245) — `if let Some(ipc) = &self.state.ipc { ipc.watch(ui.ctx()); }`; рядом с `agent.pump()` (строка 312) — `if let Some(ipc) = &mut self.state.ipc { ipc.pump(&self.state.terminal); }`; пока `ipc.pending() > 0` — `request_repaint_after(50 ms)` (паттерн git-refresh, app.rs:363).
- [ ] **Шаг 5:** прогнать тесты модуля + `cargo test -p andy-ide --bin andy-ide` (модульные) — зелёные.
- [ ] **Шаг 6:** коммит: `feat(andy-ide): unix-socket ipc for terminal state`.

## Задача 6: `crates/ide-mcp` — MCP-сервер

**Цель:** бинарник, говорящий MCP по stdio (JSON-RPC 2.0, фрейминг Content-Length), с четырьмя инструментами; к IDE ходит по сокету.

**Файлы:**
- Создать: `crates/ide-mcp/Cargo.toml`, `crates/ide-mcp/src/main.rs`
- Изменить: корневой `Cargo.toml` (member)

Зависимости: `anyhow`, `serde`, `serde_json`, `ide-jsonrpc` (framing). Без async.

- [ ] **Шаг 1:** тесты (в `main.rs`, `#[cfg(test)]`; диспетчер — чистая функция `fn handle(msg: &Value, socket: &Path) -> Value`, тестируется без stdin):
  - `initialize` → `protocolVersion` из запроса, если он `2025-06-18` или `2024-11-05`, иначе `2025-06-18`; `capabilities.tools.listChanged == false`; `serverInfo.name == "ide-terminal"`;
  - `notifications/initialized` → ответа нет (Null);
  - `ping` → `{}`;
  - `tools/list` → ровно 4 инструмента: `ide_terminal_list`, `ide_terminal_active`, `ide_terminal_tail_lines`, `ide_terminal_tail_calls`, с `inputSchema` (у tail-инструментов: `ide_terminal_id` string необязательный, `lines` integer 1..=2000, `calls` integer 1..=200);
  - неизвестный метод → `-32601`;
  - `tools/call` с неизвестным инструментом → `-32602`;
  - `tools/call ide_terminal_list` с **фейковым сокетом** (в тесте: tempdir, поток-сервер принимает, читает строку, пишет канонический ответ `{"id":1,"result":{"terminals":[...]}}`) → `result.content[0].text` содержит ответ;
  - `tools/call` с **отсутствующим** сокетом → `isError: true`, текст содержит «not running».
- [ ] **Шаг 2:** прогнать — красный.
- [ ] **Шаг 3:** реализовать `main.rs`:
  - цикл: `ide_jsonrpc::framing::read_message(stdin)` → `handle` → если ответ не Null — `write_message(stdout)`;
  - `TOOLS: [(&str, &str, Value); 4]` — имена, описания (англ.), схемы;
  - `fn call_ide(socket: &Path, method: &str, params: Value) -> Value`: `UnixStream::connect` (ошибка → `isError: true`, «andy-ide is not running: …»), `set_read_timeout(5 s)`, записать JSON-lines строку, прочитать строку ответа, распарсить; результат оборачивается в `{"content":[{"type":"text","text":<json>}],"isError":false}`;
  - `tools/call` → `call_ide(socket, "list"|"active"|"tail_lines"|"tail_calls", arguments)`; путь сокета — `args[0]` (из `std::env::args`).
- [ ] **Шаг 4:** прогнать — зелёный.
- [ ] **Шаг 5:** коммит: `feat(ide-mcp): mcp server for terminal state`.

## Задача 7: `ide-agents` — регистрация сервера в `session/new` и `session/load`

**Цель:** ACP-клиент сообщает агенту о MCP-сервере; бинарник копируется в место, видимое контейнеру.

**Файлы:** `crates/ide-agents/src/acp.rs` (и/или новый `crates/ide-agents/src/mcp.rs`), тесты.

- [ ] **Шаг 1:** тесты:
  - `mcp_server_spec(cwd)` с `ANDY_IDE_MCP_SERVER` не заданным → `command` = `<cwd>/.andy-ide/bin/ide-mcp` (копия, а не источник — см. Ruling R7), `args[0]` = `<cwd>/.andy-ide/ipc.sock`, `type == "stdio"`, `name == "ide-terminal"`, `env == []`;
  - с заданным `ANDY_IDE_MCP_SERVER` → `command` = этот путь;
  - копия: бинарник-источник (временный файл) → после вызова в `<cwd>/.andy-ide/bin/ide-mcp` лежит копия; повторный вызов не переписывает (mtime/размер совпадают);
  - `fresh_conversation(cwd)` и `kept_conversation(cwd, id)` содержат спецификацию в `mcp_servers`.
- [ ] **Шаг 2:** прогнать — красный.
- [ ] **Шаг 3:** реализовать:
  ```rust
  pub fn mcp_server_spec(cwd: &Path) -> Result<serde_json::Value, anyhow::Error>
  fn ensure_server_binary(cwd: &Path) -> Result<PathBuf>
  ```
  - источник: `ANDY_IDE_MCP_SERVER` (env) → иначе `current_exe().parent()/ide-mcp`;
  - назначение: `<cwd>/.andy-ide/bin/ide-mcp`; копировать, если отсутствует или источник новее (`mtime`/размер);
  - `fresh_conversation`/`kept_conversation` (acp.rs:1460, 1474): `mcp_servers: vec![mcp_server_spec(cwd)?]` (ошибка → пустой список + `tracing::warn`, чтобы сбой копии не ломал открытие сессии);
  - обновить `_meta.note` (acp.rs:1467): окно теперь отдаёт состояние терминалов через MCP-сервер `ide-terminal` (инструменты `ide_terminal_list`, `ide_terminal_active`, `ide_terminal_tail_lines`, `ide_terminal_tail_calls`); про файлы — как было.
- [ ] **Шаг 4:** прогнать — зелёный.
- [ ] **Шаг 5:** коммит: `feat(ide-agents): register andy-ide mcp server with the agent`.

## Задача 8: flake — статическая сборка `ide-mcp`

**Цель:** бинарник, который запустит агент в Debian-контейнере.

**Файлы:** `flake.nix`.

- [ ] **Шаг 1:** добавить (проверено: `pkgsStatic.rustPlatform.buildRustPackage` существует, rustc 1.95.0):
  ```nix
  ide-mcp-static = pkgs.pkgsStatic.rustPlatform.buildRustPackage {
    pname = "ide-mcp";
    version = "0.1.0";
    src = pkgs.lib.cleanSourceWith { src = ./.; filter = <тот же, что у windowed>; };
    cargoLock.lockFile = ./Cargo.lock;
    doCheck = false;
  };
  ```
  `packages.ide-mcp = ide-mcp-static;`
- [ ] **Шаг 2:** в `runnable` (строка 65) перед `exec`:
  ```nix
  export ANDY_IDE_MCP_SERVER="${ide-mcp-static}/bin/ide-mcp"
  ```
- [ ] **Шаг 3:** в devshell `shellHook` — то же через собственный пакет флейка:
  ```nix
  export ANDY_IDE_MCP_SERVER="${self.packages.${system}.ide-mcp}/bin/ide-mcp"
  ```
  (первый `nix develop` соберёт статический пакет; дальше — из кэша).
- [ ] **Шаг 4:** проверить: `nix build .#ide-mcp` → `file result/bin/ide-mcp` говорит «statically linked»; smoke-тест в контейнере: `docker cp result/bin/ide-mcp hermes-agent:/tmp/ide-mcp && printf 'Content-Length: 2\r\n\r\n{}' | timeout 5 docker exec -i hermes-agent /tmp/ide-mcp` — процесс стартует и отвечает (или молчит на пустом сообщении, но не падает с «No such file»).
- [ ] **Шаг 5:** коммит: `build(flake): static ide-mcp for the agent container`.

## Задача 9: живая проверка и документация

**Цель:** доказать работу end-to-end и записать статус.

- [ ] **Шаг 1:** собрать и запустить IDE: `nix run .# -- --project <каталог>`; открыть терминал, выполнить `echo one`, `echo two`.
- [ ] **Шаг 2:** из контейнера прогнать MCP-сессию против бинарника в проекте (`<проект>/.andy-ide/bin/ide-mcp`, его скопировала IDE): initialize → tools/list → tools/call `ide_terminal_list` → tools/call `ide_terminal_tail_lines` (активный, 5 строк) → tools/call `ide_terminal_tail_calls` (2). Ответы — живые данные из окна.
- [ ] **Шаг 3:** агент: открыть сессию в панели, спросить «какие терминалы открыты и что в активном?» — агент вызывает инструменты MCP-сервера (проверить, что инструменты появились: в ответе агента или `tools/list` через `scripts/acp_wire.py`).
- [ ] **Шаг 4:** ворота: `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace --no-fail-fast` (в фоне с notify; читать exit-коды и счёт `^test result`, не маркеры). Ожидание: fmt 0, clippy 0, все тесты зелёные.
- [ ] **Шаг 5:** документация: абзац в `README.md` (статусный документ) и новый этап в `docs/TZ_andy_ide_v0.1.md` (решение Andy: «по рекомендации» — ТЗ дополняется).
- [ ] **Шаг 6:** коммит: `docs: mcp server for terminal state`.

---

## Ворота (каждая задача)

- `cargo fmt --check` — 0 изменений.
- `cargo clippy --workspace --all-targets -- -D warnings` — 0 ошибок (читать exit-код, не grep-маркер).
- `cargo test -p <крейт>` — зелёные; полный прогон — в конце, в фоне.
- Правки файлов репозитория — python-скриптом (`nix shell nixpkgs#python3`), не heredoc/`perl -0pi`; после записи: `grep -c $'\r'` и `grep -n $'\x1b'` == 0.
- `git status` до и после правок; стейджить явные пути, не `git add -A`.

## Риски

- **Scrollback-дрейф меток** (известный предел, задокументирован в скилле): при переполнении 2000 строк старые метки уходят, `set_scrollback` клампит — tail_calls вернёт от начала доступного. Не лечим в этой итерации.
- **Статическая сборка** `pkgsStatic` — первый `nix build`/`nix develop` заметно дольше; fallback: `pkgsMusl` или `--target x86_64-unknown-linux-musl`.
- **Версия MCP-протокола**: клиент Hermes (mcp 1.26.0) понимает `2025-06-18` и `2024-11-05`; сервер отвечает версией клиента из этого списка.
- **`windowed`-сборка флейка** теперь включает новые крейты в workspace — `Cargo.lock` изменится (это ожидаемо).
- **Сокет при падении IDE** — застарелый файл удаляется при старте (Задача 5).

## Расширение (потенциал)

Новый инструмент = три точки: запись в `TOOLS` (ide-mcp), ветка в `Terminal::answer_ipc`, метод IPC. Так добавляются, например, запись в терминал (`terminal_write`), состояние проекта, статус агента. Архитектура (сокет + диспетчер) не меняется.

## Открытые вопросы

~~1. **ТЗ**: добавить этап в ТЗ или README-only?~~ **Решено Andy (06.12.2026, «по рекомендации»): ТЗ дополняется новым этапом** (`docs/TZ_andy_ide_v0.1.md`), README — статусный абзац. Вопрос закрыт, ничего не блокирует.
