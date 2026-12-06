# MCP-сервер внутри andy-ide (streamable HTTP): план

> **Для Hermes:** исполнять по задачам, TDD, коммит после каждой задачи. Перед правками — скилл `andy-ide`,
> `references/mcp-server.md`. Этот план заменяет stdio-схему из `2026-12-06_andy-ide-mcp-server.md`:
> отдельный бинарник `ide-mcp` отменяется.

**Цель:** убрать отдельный бинарник `ide-mcp`; MCP-сервер живёт в самом `andy-ide` и отдаёт агенту
состояние терминалов по streamable HTTP MCP через docker-мост.

**Архитектура:** окно поднимает HTTP-сервер (std, без async) на адресе моста `hermes-net`; он принимает
JSON-RPC MCP по `POST /mcp`, а `tools/call` отвечает тем же путём, что и сейчас, — `Terminal::answer_ipc`
в кадре окна. `ide-agents` кладёт в `session/new`/`session/load` спеку `McpServerHttp` с `url` и
заголовком `Authorization`. Крейт `ide-mcp`, статическая сборка и копия бинаря в проект удаляются.

**Технологии:** Rust 2024, std (`TcpListener`, потоки, condvar), serde_json. Async-runtime по-прежнему нет.

**Состояние на 06.12.2026:** задачи 1–5 выполнены (`crates/andy-ide/src/mcp.rs`, спека `http`, `ide-mcp` и
статическая сборка удалены); `cargo fmt --check` и `cargo clippy --workspace --all-targets -D warnings` —
чисто, 19 тестов модуля и 70 тестов `ide-agents` зелёные. Полный прогон: 684/685 в бинаре, единственный
сбой — LSP-тайминг `real_highlight_tests::the_uses_of_a_type_are_found_in_the_file` (в одиночку проходит за
20 тестов модуля — зелёные; полный прогон бинаря 686/686 три раза подряд. **Задача 6 пройдена** в сеансе
Andy: инструменты `ide_terminal_list`/`_active`/`_tail_lines`/`_tail_calls` зарегистрированы и отвечают
живыми данными окна. Живые проверки поймали и закрыли три вещи: порядок запуска (`8675cb9` — сервер
стартовал после `adopt_project`, агент «на дежурстве» получал пустой `mcp_servers`); потерянный wake
(`7709d7c` — кадр запрашивается заново каждую секунду, ожидание 10 с); девшельный `SHELL` без readline
(`b3a5ad4` — `bashInteractive` в девшелле, иначе панель печатает `\[`/`\]` и теряет историю).
Четвёртая находка отменила решение «ответ в кадре окна»: у окна в фоне кадров нет, и оба живых окна
отвечали `the window did not answer in time` на любой вызов. Ответ переехал в поток соединения
(`9d165b4`): `ide-term::ScreenView` — хэндл на парсер сессии, панель публикует `terminals::View` раз в
кадр, поток отвечает из копии; очередь, condvar, wake и таймаут удалены.

---

## 1. Почему сейчас «совсем плохо» (измерено 06.12.2026)

Факты, не впечатления:

1. **Deadlock фрейминга.** Три попытки discovery (08:19, 08:20, 09:34) — `ide-mcp` стартовал и молчал
   (`/opt/data/logs/mcp-stderr.log`: только строка «starting MCP server …»), клиент отменял через 5 с:
   `Failed to connect … CancelledError`. Сервер ждал `Content-Length` (привычка LSP), клиент шлёт голый
   JSON-строкой.
2. **Фикс не доехал до бинаря.** Исправление (коммит `63533b3`, 10:25) есть в исходниках, но
   `.andy-ide/bin/ide-mcp` в проекте — от 09:19: агент спавнит старую копию, а не свежую сборку.
3. **Сокета нет.** Окно запущено без `--project`; `ipc.sock` не существует ни в одном проекте. Даже
   свежий бинарь ответил бы «andy-ide is not running».
4. **Копия может не создаться.** Если окно запущено напрямую из `/nix/store` (не через wrapper),
   `ANDY_IDE_MCP_SERVER` не выставлен, а `ide-mcp` рядом с бинарём нет — `ensure_server_binary` падает,
   сервер не регистрируется вовсе.

Это не случайные баги: так устроена сама stdio-схема (см. §2).

## 2. Ответ на вопрос: зачем отдельный бинарник

Агент в контейнере умеет два способа говорить MCP (ACP `mcp_servers`): **stdio** — клиент спавнит
ребёнка и говорит с ним по stdin/stdout; **http/sse** — клиент коннектится по URL. GUI-процесс хоста
агенту не спавнится (он в контейнере, без дисплея), а второй инстанс `andy-ide` в контейнере терминалов
не имеет. Значит:

- **stdio ⇒ отдельный бинарь неизбежен**, и он не держит состояние терминалов: ходит за ним к IDE по
  Unix-сокету, т.е. это протокольный переходник, а не «сервер терминалов».
- **MCP внутри `andy-ide` ⇒ только HTTP.** Окно само отдаёт состояние, посредника нет.

Hermes это поддерживает (проверено по коду его сборки):

- `acp/schema`: `McpServerHttp` требует `name`, `url`, `headers` (массив `{name, value}`);
- `gateway/session_local_mcp.py:127` (`_configs`): не-stdio спека → `{url, headers}`,
  `connect_timeout=5`, `tool_timeout=30`;
- `tools/mcp_tool_transport.py:608`: `streamable_http_client(url, http_client=…)` — SDK **mcp 2.3.0**;
- клиент 2.3.0 принимает и plain JSON-ответ на POST (`_handle_json_response`), и SSE; без
  `Mcp-Session-Id` GET-стрим не открывается вовсе (`handle_get_stream: if not self.session_id: return`) —
  серверу не нужен SSE и не нужна сессия.

## 3. Что это убирает и чего стоит

Убирает: копию бинаря в проект и её протухание; сокет в каталоге проекта; привязку к открытому проекту
(`cwd` сессии больше не должен совпадать с проектом окна); зависимость от способа запуска окна;
статическую сборку во flake.

Стоит: HTTP-сервер в окне (std, ограниченный объём); адрес хоста в спеке.

**Проверено на живом стенде:** контейнер `hermes-agent` достигает хоста по мосту — временный
HTTP-листенер на `172.18.0.1:18999` ответил из контейнера `200`; `127.0.0.1` контейнера — отказ (как и
ожидалось). NixOS-firewall трафик по мосту не режет. `hermes-net` — bridge, gateway `172.18.0.1`.

## 4. Поток данных

```
агент (контейнер) ──POST /mcp (JSON-RPC), Authorization: Bearer …──▶ HTTP-сервер в окне
                                                                       │ tools/call
                                                                       ▼
                                                     pending-очередь + condvar
                                                                       │ wake (ctx.request_repaint)
                                                                       ▼
                                                     App::draw → Terminal::answer_ipc
```

## 5. Карта изменений

| Файл | Что |
|---|---|
| `crates/andy-ide/src/mcp.rs` (новый) | диспетчер MCP (перенос из `crates/ide-mcp/src/main.rs`) + HTTP-транспорт + pump |
| `crates/andy-ide/src/ipc.rs` | удаляется; pump-механика переезжает в `mcp.rs` |
| `crates/andy-ide/src/state.rs` | `ipc` → `mcp` |
| `crates/andy-ide/src/app.rs` | старт сервера в `adopt_project` (idempotent), watch/pump в `draw` |
| `crates/andy-ide/src/agent.rs` | `AgentState.mcp: Option<String>` (URL); передаётся в `ide_agents` |
| `crates/ide-agents/src/acp.rs` | спека `McpServerHttp`; удалить `ensure_server_binary` |
| `crates/ide-mcp/` | удаляется целиком |
| `Cargo.toml` (workspace) | − `crates/ide-mcp` |
| `flake.nix` | − `ide-mcp-static`, `packages.ide-mcp`, `ANDY_IDE_MCP_SERVER` (wrapper и devshell) |
| `README.md`, `docs/TZ_andy_ide_v0.1.md` | абзац о транспорте |
| `references/mcp-server.md` (скилл) | переписать раздел про транспорт и проверку |

## 6. Задачи

### Задача 1: диспетчер MCP в окне

**Цель:** протокол MCP (initialize/ping/tools) живёт в `andy-ide`; `tools/call` отвечает через `answer_ipc`,
без сокета.

**Файлы:** создать `crates/andy-ide/src/mcp.rs`; `crates/andy-ide/src/main.rs` (объявление модуля).

- [ ] **Шаг 1:** перенести из `crates/ide-mcp/src/main.rs` в `mcp.rs`: `TOOLS`, `tools()`, `handle`,
      `response`, `error_response`, `normalize_terminal_id`. `handle` принимает не `&Path`, а
      `ask: &dyn Fn(&str, Value) -> Result<Value, String>` — вызов IDE по имени метода (`list`/`active`/
      `tail_lines`/`tail_calls`) и аргументам; `call_ide` удаляется.
- [ ] **Шаг 2:** перенести 10 юнит-тестов из `ide-mcp`; «фейковый сокет» заменить фейковым `ask`
      (`json!({"terminals": [...]})` / `Err("…")`); тест wire (newline vs Content-Length) отбросить — он
      про старый транспорт.
- [ ] **Шаг 3:** `mod mcp;` рядом с `mod ipc;` в `main.rs`.
- [ ] **Шаг 4:** `cargo test -p andy-ide --bin andy-ide mcp::` — зелёные.
- [ ] **Шаг 5:** коммит `refactor(andy-ide): MCP dispatcher inside the window`.

### Задача 2: HTTP-транспорт

**Цель:** `McpServer` в окне: `TcpListener`, разбор HTTP/1.1, JSON-RPC MCP, токен.

**Файлы:** `crates/andy-ide/src/mcp.rs` (тесты там же).

- [ ] **Шаг 1:** тесты (сырой `TcpStream` на `127.0.0.1:0`, как в `ipc.rs`):
      `POST /mcp` с `initialize` → `200`, `Content-Type: application/json`, тело — JSON-RPC-ответ;
      `POST` нотификации (`notifications/initialized`) → `202`, пустое тело;
      `GET /mcp` → `405`; чужой путь → `404`; тело не JSON → `400`; тело без `Content-Length` → `411`;
      `tools/call` → ответ из фейкового pump; два вызова — каждый со своим ответом (id).
- [ ] **Шаг 2:** прогнать — красные.
- [ ] **Шаг 3:** реализовать:
  - `pub struct McpServer { addr: SocketAddr, token: String, shared: Arc<Mutex<Shared>>, thread: Option<JoinHandle<()>> }`;
  - `Shared` — как в `ipc.rs`: `pending: VecDeque<Ask>`, `responses: HashMap<u64, Value>`, condvar, wake
    (`Change`); `pump(&Terminal)` — прежний (drain → `answer_ipc` → ответ по id);
  - `start_on(host: IpAddr) -> Result<Self>`: bind `host:0`; поток accept;
    на соединение: строка запроса + заголовки (до пустой строки), проверка `Authorization: Bearer <token>`,
    тело по `Content-Length`; `handle`; ответ `Connection: close` и закрыть (keep-alive не нужен: клиент
    откроет новое соединение);
  - `info(&self) -> McpHttpInfo { url, token }` — `url` = `http://<host>:<port>/mcp`.
- [ ] **Шаг 4:** прогнать — зелёные.
- [ ] **Шаг 5:** коммит `feat(andy-ide): streamable HTTP front for the MCP dispatcher`.

### Задача 3: окно — старт, pump, адрес

**Цель:** сервер живёт с окном, отвечает в кадре; адрес и токен доступны агенту.

**Файлы:** `state.rs`, `app.rs`, `agent.rs`.

- [ ] **Шаг 1:** тесты: headless-кадр (как в существующих тестах окна) — запрос в `pending` → `draw` →
      ответ в `responses`; `Drop` останавливает поток.
- [ ] **Шаг 2:** `state.rs`: `pub mcp: Option<crate::mcp::McpServer>` (вместо `ipc`).
- [ ] **Шаг 3:** `app.rs`: `App::new` стартует `McpServer::start()` и передаёт его в
      `with_config_dir_and_lock`, где сервер привязывается к `state.mcp`/`state.agent.mcp` **до**
      `adopt_project` (иначе агент «на дежурстве» открывает сессию без `mcp_servers`); в `draw` —
      `mcp.watch(ui.ctx())` и `mcp.pump(&self.state.terminal)`.
- [ ] **Шаг 4:** `agent.rs`: `AgentState.mcp: Option<String>` (URL); `work` получает его и передаёт в
      `Session::start_with` (задача 4); без сервера — пустой `mcp_servers`.
- [ ] **Шаг 5:** прогнать тесты окна (`cargo test -p andy-ide --bin andy-ide`).
- [ ] **Шаг 6:** коммит `feat(andy-ide): serve the MCP endpoint from the window`.

### Задача 4: `ide-agents` — спека HTTP

**Цель:** агент получает `McpServerHttp` с URL и токеном; stdio-путь и копия бинаря удаляются.

**Файлы:** `crates/ide-agents/src/acp.rs`.

- [ ] **Шаг 1:** тесты: `mcp_server_spec(&info)` → `type == "http"`, `name == "ide-terminal"`,
      `url`, `headers == [{"name":"Authorization","value":"Bearer <token>"}]`;
      `fresh_conversation(cwd, Some(&info))` и `kept_conversation(cwd, id, Some(&info))` несут спеку;
      `None` → пустой `mcp_servers`.
- [ ] **Шаг 2:** прогнать — красные.
- [ ] **Шаг 3:** реализовать: `pub struct McpHttpInfo { pub url: String, pub token: String }`;
      `pub fn mcp_server_spec(info: &McpHttpInfo) -> Value`; `fresh_conversation`/`kept_conversation`
      получают `Option<&McpHttpInfo>`; `converse` (acp.rs:811) и его вызов (acp.rs:419) — новый параметр;
      удалить `ensure_server_binary` и его тесты; `mcp_servers(cwd)` удалить.
- [ ] **Шаг 4:** `cargo test -p ide-agents` — зелёные.
- [ ] **Шаг 5:** коммит `feat(ide-agents): register the MCP server over streamable HTTP`.

### Задача 5: чистка

**Цель:** ни отдельного крейта, ни статической сборки, ни копии в проекте.

**Файлы:** `crates/ide-mcp/` (удалить), `Cargo.toml`, `flake.nix`, `README.md`,
`docs/TZ_andy_ide_v0.1.md`.

- [ ] **Шаг 1:** удалить `crates/ide-mcp/`; убрать из `[workspace] members`; `cargo check --workspace`
      (Cargo.lock обновится).
- [ ] **Шаг 2:** flake: убрать `ide-mcp-static`, `packages.ide-mcp`, `ANDY_IDE_MCP_SERVER` из `runnable`
      и devshell.
- [ ] **Шаг 3:** ворота: `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`;
      `cargo test --workspace --no-fail-fast` (в фоне); `nix build .#` — собирается.
- [ ] **Шаг 4:** документация: абзац в `README.md` и этап в `docs/TZ_andy_ide_v0.1.md` (транспорт —
      HTTP от окна, без отдельного бинаря); переписать `references/mcp-server.md` в скилле.
- [ ] **Шаг 5:** коммит `refactor: drop the standalone ide-mcp binary`.

### Задача 6: живая проверка

**Цель:** доказать end-to-end с реальным клиентом mcp 2.3.0 в контейнере.

- [ ] **Шаг 1:** `nix run .# -- --project /home/andy/projects/RUST/andy-ide` (через wrapper — обычный
      запуск); открыть терминал; выполнить `echo one`, `echo two`.
- [ ] **Шаг 2:** из контейнера прогнать MCP-сессию по HTTP (url и токен — из спеки в логе агента или из
      `Mcp-Session-Id`-лога окна):

```bash
docker exec hermes-agent /opt/hermes/.venv/bin/python -c "
import asyncio
from mcp import ClientSession
from mcp.client.streamable_http import streamable_http_client
from mcp.shared._httpx_utils import create_mcp_http_client

URL = 'http://172.18.0.1:<port>/mcp'
HEADERS = {'Authorization': 'Bearer <token>'}   # mcp 2.3.0: заголовки — на httpx-клиенте

async def main():
    client = create_mcp_http_client(headers=HEADERS)
    async with streamable_http_client(URL, http_client=client) as (r, w):
        async with ClientSession(r, w) as s:
            res = await asyncio.wait_for(s.initialize(), timeout=8)
            print('INIT OK:', res.protocol_version, res.server_info.name)
            tools = await asyncio.wait_for(s.list_tools(), timeout=8)
            print('TOOLS:', sorted(t.name for t in tools.tools))
            for name, args in [('ide_terminal_list', {}), ('ide_terminal_active', {}),
                               ('ide_terminal_tail_lines', {'lines': 3}),
                               ('ide_terminal_tail_calls', {'calls': 1})]:
                r2 = await asyncio.wait_for(s.call_tool(name, args), timeout=8)
                print(name, '->', (r2.content[0].text if r2.content else '')[:120])
    await client.aclose()

asyncio.run(main())
"
```

- [ ] **Шаг 3:** панель: открыть сессию в проекте, спросить «какие терминалы открыты и что в активном?» —
      агент вызывает инструменты, ответ содержит живые данные (`echo two`).
- [ ] **Шаг 4:** ворота (fmt/clippy/test) — зелёные; коммит.

## 7. Принятые решения (Andy, 06.12.2026)

1. **Адрес хоста** — env `ANDY_IDE_MCP_ADDR`, default `172.18.0.1`; при неудачном bind — скан docker-мостов
   (`getifaddrs`, имена `br-*`/`docker0`) и bind на первый, который сел; лог называет адрес. Ветки
   «bind `0.0.0.0`» нет: такой URL контейнеру негоден, а без токена это ещё и LAN.
2. **Токен не нужен** — заголовков авторизации нет; граница — bind на адрес моста, LAN эндпоинт не видит.
3. **`ide-mcp` удалён сразу** — крейт, статическая сборка во flake и копия бинаря в проект ушли вместе со
   stdio-схемой; откат — git.

Отклонения от первой редакции плана: сервер стартует в `App::new` и привязывается **до** `adopt_project` —
там запускается агент «на дежурстве», и URL нужен ему в момент старта (первая редакция стартовала сервер
после привязки проекта, и живая проверка поймала сессию без инструментов); при неудаче bind сервер не
поднимается и окно пишет предупреждение — вместо bind `0.0.0.0`.

## 8. Риски

- **Firewall/сеть:** мост открыт (проверено); при пересоздании `hermes-net` с другой подсетью env-адрес
  устареет — fallback-скан и bind-failure ветка.
- **`mcp 2.3.0`:** plain JSON принимается, сессия не нужна (проверено по коду SDK); если реальный клиент
  всё же потребует SSE — ответить `text/event-stream` с одним `data:`-событием (несколько строк).
- **Окно отвечает в кадре:** первый вызов на простое окна может таймаутнуть (wake → следующий кадр), как
  и сейчас; `tool_timeout=30` у агента это переживает.
- **Параллельные вызовы:** `Shared` — один `Mutex` + condvar на весь сервер; несколько соединений
  обрабатываются потоками, ответы сопоставляются по id (счётчик уникальный, как `NEXT_ID` в `ide-mcp`).
- **Тесты окна** стартуют сервер на эфемерном порту каждый — так уже было с сокетом; порт `0` исключает
  конфликты.

## 9. Что признано устаревшим в старом плане

- Решение 4 («stdio + Unix-сокет, не HTTP») — отменено (см. §2: HTTP проверен, мост открыт).
- Решение 6 («фрейминг Content-Length, как LSP») — уже было исправлено (`63533b3`), теперь транспорт
  вообще другой.
- Задачи 5, 6, 7, 8 старого плана (сокет, `ide-mcp`, копия бинаря, статическая сборка) — заменены
  задачами 1–5 этого плана.
- Отклонения, принятые при исполнении: старт в `App::serve_mcp` из `main()`, без ветки `0.0.0.0`, без токена.
