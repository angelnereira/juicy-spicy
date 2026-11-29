# juicy-gateway (Go)

Gateway MCP/API de **juicy-spicy** escrito en Go. Rust (`juicy-bridge`) sigue
siendo el motor de audio/estado; este módulo solo expone interfaces hacia
afuera y traduce las llamadas al daemon por TCP. No depende de paquetes
externos: compila y prueba sin red (`go test ./...`).

## Arquitectura

```
             JSON-RPC 2.0 (stdio, 1 línea/mensaje)
Claude / IDE  ──────────────────────────────────────> juicy-mcp-go
                                                          │
             HTTP 127.0.0.1:8080 + WS /ws                  │ TCP JSON por línea
UI local / Flutter  ─────────────────────────────> juicy-api ──> juicy-bridge (Rust)
                                                     │           127.0.0.1:8787
                                                     └── suscripción persistente
                                                         a state_changed, db_changed y
                                                         vu_changed ──> /ws
```

- `cmd/juicy-mcp-go`: servidor MCP stdio (`initialize`, `tools/list`,
  `tools/call`). Cada herramienta se reenvía al daemon con el mismo contrato
  que el MCP de Rust. Si el daemon no responde, `tools/call` devuelve
  `isError: true` con un mensaje explícito. `stdout` queda reservado al
  protocolo; los avisos van a `stderr`.
- `cmd/juicy-api`: HTTP local y WebSocket. `GET /status` y `POST /command`
  usan una conexión TCP por petición; una conexión separada y permanente
  recibe los pushes `state_changed`, `db_changed` y `vu_changed` y los
  difunde a los clientes `/ws` (el daemon no envía el push al cliente que
  originó el cambio, por eso se necesita esa conexión aparte).
- `internal/bridge`: cliente del protocolo del daemon con timeout de 2 s.
  `ListenEvents` acepta los tres nombres de push; `ListenPushes` conserva la
  interfaz antigua (solo `state_changed`). También proyecta `get_analysis` y
  el VU del `status` para las tools/endpoints de M5.
- `internal/mcp`: catálogo de tools, validación y despacho JSON-RPC.
- `internal/api`: endpoints, CORS local y hub WebSocket.
- `internal/ws`: handshake y frames RFC 6455 mínimos, sin dependencias.
- `internal/testutil`: daemon TCP falso para las pruebas (sin red externa),
  con resultados/errores fijos por método y emisión de pushes arbitrarios.

### Seguridad

CORS solo refleja orígenes `localhost`, `127.0.0.1` o `::1`; cualquier otro
recibe `403` y se conecta solo en `127.0.0.1`. No se registran parámetros,
tokens ni secretos en los logs: el API no imprime cuerpos de petición ni el
contenido de los pushes, y el MCP no imprime argumentos. El servidor HTTP
tiene `ReadHeaderTimeout` (5 s), `ReadTimeout` (15 s), `WriteTimeout` (30 s) e
`IdleTimeout` (60 s); las llamadas al daemon usan un timeout de 2 s. Los
cuerpos de `POST` están limitados a 1 MiB; `filter`, `q` y `path`/`folder` de
las consultas están limitados a 4 KiB.
El gateway no escribe archivos: toda persistencia la hace el daemon por TCP.

## Flags compartidos

| Flag | Por defecto | Uso |
| --- | --- | --- |
| `--bridge-host HOST` | `127.0.0.1` | Host del daemon Rust |
| `--bridge-port PORT` | `8787` | Puerto TCP del daemon |
| `--api-port PORT` | `8080` | Puerto HTTP local (solo `juicy-api`) |
| `-h`, `--help` | — | Muestra la ayuda |

Se admiten las dos formas `--flag valor` y `--flag=valor`.

## Compilación y ejecución

```bash
cd services/juicy-gateway
go build ./...
go run ./cmd/juicy-mcp-go --bridge-host 127.0.0.1 --bridge-port 8787
go run ./cmd/juicy-api --api-port 8080
```

Binarios: `juicy-mcp-go` y `juicy-api` (en `go build ./cmd/...` salen con esos
nombres). Arranque recomendado: primero el daemon Rust
(`cargo run -p juicy-bridge -- --port 8787`) y después el gateway.

Ejemplo MCP (una línea por mensaje en stdin):

```json
{"jsonrpc":"2.0","id":1,"method":"initialize"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.status","arguments":{}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"juicy.db.query","arguments":{"filters":{"artist":"Ada"}}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"juicy.stems.set","arguments":{"deck":1,"stem":"voice","gain":1.2,"intensity":0.6,"on":true}}}
{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"juicy.analysis.key","arguments":{"path":"/music/a.wav"}}}
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"juicy.deck.vu","arguments":{"deck":1}}}
{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"juicy.library.search","arguments":{"query":"Ada","folder_path":"/music","limit":10}}}
{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"juicy.db.import_mix","arguments":{"path":"projects/demo.mix"}}}
```

Ejemplo API:

```bash
curl -s http://127.0.0.1:8080/health
curl -s http://127.0.0.1:8080/status
curl -s -X POST http://127.0.0.1:8080/command \
  -H 'Content-Type: application/json' \
  -d '{"method":"set_bpm","params":{"deck":1,"bpm":132}}'
curl -sG http://127.0.0.1:8080/db/tracks --data-urlencode 'filter={"artist":"Ada"}'
curl -s -X POST http://127.0.0.1:8080/db/import \
  -H 'Content-Type: application/json' -d '{"path":"/music","recursive":true}'
curl -s http://127.0.0.1:8080/db/stats
curl -s 'http://127.0.0.1:8080/stems?deck=1'
curl -sG http://127.0.0.1:8080/library/search --data-urlencode 'q=Ada' --data-urlencode 'folder=/music'
curl -sG http://127.0.0.1:8080/analysis --data-urlencode 'path=/music/a.wav'
curl -s 'http://127.0.0.1:8080/vu?deck=1'
# WebSocket: ws://127.0.0.1:8080/ws
#   {"event":"state_changed","state":{...}}
#   {"event":"db_changed","db":{...}}
#   {"event":"vu_changed","deck":1,"vu":[...]}
```

## Endpoints HTTP

| Endpoint | Reenvío al daemon | Notas |
| --- | --- | --- |
| `GET /health` | — | Estado del proceso, sin consultar al daemon |
| `GET /status` | `status` | Snapshot del daemon |
| `POST /command` | método arbitrario | `{"method":"...","params":{...}}`, cuerpo ≤ 1 MiB |
| `GET /db/tracks?filter=...` | `db_query` | `filter` es un objeto JSON url-codificado; si es texto se envía como `{"search":"..."}`; sin filtro, `{}` |
| `GET /library/search?q=...&folder=...` | `db_query` | `q` requerido → `filters.search`; `folder` opcional → `filters.folder_path`; devuelve `{tracks,count}` |
| `POST /db/import` | `db_import_folder` | JSON con `path` requerido y opciones extra (p. ej. `recursive`) |
| `GET /db/stats` | `db_stats` | Sin parámetros |
| `GET /stems?deck=1\|2` | `stems_get` | `deck` requerido, 1 o 2 |
| `GET /analysis?path=...` | `get_analysis` | `path` requerido; devuelve solo `{key,estimated_bpm,energy}` |
| `GET /vu?deck=1\|2` | `status` | `deck` requerido, 1 o 2; devuelve `{deck,vu:[f32;2]}` (502 si el snapshot no trae `vu`) |
| `GET /ws` | pushes | Reenvía `state_changed`, `db_changed` y `vu_changed` tal cual |

Los errores de transporte o del daemon se devuelven con `502` y un cuerpo
`{"ok":false,"error":"..."}`; los errores de validación, con `400`.

## Tools MCP expuestas (42)

Traducen a métodos del daemon y reenvían los argumentos tal cual, salvo
`juicy.ai.complete` (resuelve en local) y las proyecciones de M5. Cuando el
daemon falla o no responde, `tools/call` devuelve `isError: true`.

| Tool MCP | Método del daemon |
| --- | --- |
| `juicy.status` | `status` |
| `juicy.deck.play` / `juicy.deck.pause` | `play` / `pause` |
| `juicy.deck.load_track` | `load_track` |
| `juicy.deck.set_bpm` | `set_bpm` |
| `juicy.deck.set_gain` / `juicy.deck.set_volume` | `set_gain` / `set_volume` |
| `juicy.deck.set_eq` | `set_eq` |
| `juicy.deck.cue` / `juicy.deck.sync` | `cue` / `sync` |
| `juicy.deck.vu` | `status` (proyecta el VU del deck) |
| `juicy.mixer.set_crossfader` | `set_crossfader` |
| `juicy.hotcue` / `juicy.hotcue.clear` | `hotcue` / `hotcue_clear` |
| `juicy.loop` / `juicy.loop.exit` / `juicy.loop.reloop` | `loop` / `loop_exit` / `reloop` |
| `juicy.effect` / `juicy.effect.clear` | `set_effect` / `clear_effect` |
| `juicy.record.start` / `juicy.record.stop` | `record_start` / `record_stop` |
| `juicy.analysis.get` | `get_analysis` |
| `juicy.analysis.key` | `get_analysis` (proyecta `{key,estimated_bpm,energy}`) |
| `juicy.library.scan` / `juicy.library.load` | `library_scan` / `library_load` |
| `juicy.library.search` | `db_query` (proyecta `{tracks,count}`) |
| `juicy.project.open` | `project_open` |
| `juicy.project.save` | **compuesto**: `project_open` + `settings_set` |
| `juicy.youtube.import` | `youtube_import` |
| `juicy.settings.get` / `juicy.settings.set` | `settings_get` / `settings_set` |
| `juicy.ai.complete` | local (mock, sin daemon, igual que el MCP de Rust) |
| `juicy.db.import_folder` | `db_import_folder` |
| `juicy.db.import_mix` | `db_import_mix` |
| `juicy.db.query` | `db_query` |
| `juicy.db.playlist.create` | `db_playlist_create` |
| `juicy.db.playlist.add` | `db_playlist_add` |
| `juicy.db.track.update` | `db_track_update` |
| `juicy.db.folders` | `db_list_folders` |
| `juicy.db.stats` | `db_stats` |
| `juicy.stems.set` | `stem_set` |
| `juicy.stems.get` | `stems_get` |

### Contrato de las tools nuevas (M4)

| Tool | Argumentos requeridos | Resultado |
| --- | --- | --- |
| `juicy.db.import_folder` | `path` (cadena no vacía) | Resultado de `db_import_folder` |
| `juicy.db.query` | `filters` (objeto) | Resultado de `db_query` |
| `juicy.db.playlist.create` | `name` (cadena no vacía) | Acepta opciones extra (p. ej. `description`) |
| `juicy.db.playlist.add` | `playlist`, `track_path` (cadenas no vacías) | Acepta opciones extra (p. ej. `position`) |
| `juicy.db.track.update` | `path`, `changes` (objeto) | Resultado de `db_track_update` |
| `juicy.db.folders` | — | Sin parámetros |
| `juicy.db.stats` | — | Sin parámetros |
| `juicy.stems.set` | `deck` (1-2), `stem` (cadena), `gain` (0..=2), `on` (booleano) | Resultado de `stems_set` |
| `juicy.stems.get` | `deck` (1-2) | Resultado de `stems_get` |
| `juicy.project.save` | `path` (cadena no vacía) | `{"project_open":...,"last_project":path,"settings_set":...}` |

**`juicy.project.save` es una composición de métodos existentes**, no un
método nuevo del daemon: primero llama a `project_open {"path": ...}` y, solo
si tiene éxito, a `settings_set {"key":"last_project","value":path}`. Si
falla cualquiera de los dos, la tool devuelve `isError: true` y no se escribe
`last_project`.

Los métodos del daemon siguen la convención snake_case documentada en
`docs/DATA-MODEL.md` y `docs/M4-verificacion.md` (la parte Rust los añade; el
gateway solo los reenvía). Los nombres públicos de las tools son los que pide
el contrato MCP, y se adaptan así al contrato del daemon:

- `juicy.db.playlist.add {playlist,track_path}` → `db_playlist_add` con
  `playlist` y `path`/`track` (ambos alias admitidos por el daemon).
- `juicy.db.track.update {path,changes}` → `db_track_update` con los campos de
  `changes` aplanados junto a `path` (p. ej. `{"path":...,"key":"Am","bpm":133}`).
- `juicy.stems.set/get {deck,...}` → `stem_set`/`stems_get`. El gateway lee
  `status` para resolver la pista cargada en ese deck y añade su `path` como
  alias; si el deck está vacío o `status` falla, reenvía solo `deck`.
- `juicy.db.folders` → `db_list_folders` (el nombre del tool es el alias corto).

Los métodos nuevos del daemon se pueden invocar también desde
`POST /command` aunque el daemon que esté corriendo todavía no los implemente:
en ese caso responde `ok:false` con el error del daemon (en MCP, `isError:true`).

### Contrato de las tools nuevas (M5)

| Tool | Argumentos | Resultado |
| --- | --- | --- |
| `juicy.analysis.key` | `path` (cadena no vacía) | `{key,estimated_bpm,energy}` de `get_analysis`; campos ausentes → `null` |
| `juicy.deck.vu` | `deck` (1-2) | `{deck,vu:[f32;2]}` leído de `status`; error si no hay `vu` para ese deck |
| `juicy.db.import_mix` | `path` (cadena no vacía) | Resultado de `db_import_mix` |
| `juicy.library.search` | `query` (cadena no vacía); `folder_path` y `limit` opcionales | `{tracks,count}` de `db_query` con `filters:{search:query,folder_path}`; `limit` se envía como parámetro superior |

`juicy.stems.set` acepta además los nombres semánticos
`voice|bass|instruments|percussion` y el campo `intensity`, que se reenvían al
daemon tal cual (sin normalizarlos ni limitar su rango). Las tools de M5 se
corresponden con los endpoints `/analysis`, `/vu` y `/library/search`, que
aplican las mismas validaciones, los mismos límites de longitud y el mismo
CORS localhost que el resto de la API. Los eventos `vu_changed` del daemon se
reenvían por `/ws` sin reconstruirlos, igual que `state_changed` y
`db_changed`.

## Verificación

```bash
cd services/juicy-gateway
go test ./...
go vet ./...
go test -race ./...
```

Las pruebas usan un daemon TCP falso (`internal/testutil`) en `127.0.0.1` con
puerto efímero: comprueban el reenvío de cada tool y endpoint (incluidas las
cuatro tools y tres endpoints nuevos de M5), la composición de `juicy.project.save`,
los errores `isError:true`/`502`, CORS localhost y los pushes
`state_changed`, `db_changed` y `vu_changed` por WebSocket.
