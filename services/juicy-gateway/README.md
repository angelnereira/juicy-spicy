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
                                                         a state_changed ──> /ws
```

- `cmd/juicy-mcp-go`: servidor MCP stdio (`initialize`, `tools/list`,
  `tools/call`). Cada herramienta se reenvía al daemon con el mismo contrato
  que el MCP de Rust. Si el daemon no responde, `tools/call` devuelve
  `isError: true` con un mensaje explícito. `stdout` queda reservado al
  protocolo; los avisos van a `stderr`.
- `cmd/juicy-api`: HTTP local y WebSocket. `GET /status` y `POST /command`
  usan una conexión TCP por petición; una conexión separada y permanente
  recibe los pushes `state_changed` y los difunde a los clientes `/ws`
  (el daemon no envía el push al cliente que originó el cambio, por eso se
  necesita esa conexión aparte).
- `internal/bridge`: cliente del protocolo del daemon con timeout de 2 s.
- `internal/mcp`: catálogo de tools, validación y despacho JSON-RPC.
- `internal/api`: endpoints, CORS local y hub WebSocket.
- `internal/ws`: handshake y frames RFC 6455 mínimos, sin dependencias.
- `internal/testutil`: daemon TCP falso para las pruebas (sin red externa).

### Seguridad

CORS solo refleja orígenes `localhost`, `127.0.0.1` o `::1`; cualquier otro
recibe `403` y se conecta solo en `127.0.0.1`. No se registran parámetros,
tokens ni secretos en los logs: el API no imprime cuerpos de petición y el
MCP no imprime argumentos.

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
```

Ejemplo API:

```bash
curl -s http://127.0.0.1:8080/health
curl -s http://127.0.0.1:8080/status
curl -s -X POST http://127.0.0.1:8080/command \
  -H 'Content-Type: application/json' \
  -d '{"method":"set_bpm","params":{"deck":1,"bpm":132}}'
# WebSocket: ws://127.0.0.1:8080/ws -> {"event":"state_changed","state":{...}}
```

## Tools MCP expuestas

Todas traducen a métodos del daemon y reenvían los argumentos tal cual:

| Tool MCP | Método del daemon |
| --- | --- |
| `juicy.status` | `status` |
| `juicy.deck.play` / `juicy.deck.pause` | `play` / `pause` |
| `juicy.deck.load_track` | `load_track` |
| `juicy.deck.set_bpm` | `set_bpm` |
| `juicy.deck.set_gain` / `juicy.deck.set_volume` | `set_gain` / `set_volume` |
| `juicy.deck.set_eq` | `set_eq` |
| `juicy.deck.cue` / `juicy.deck.sync` | `cue` / `sync` |
| `juicy.mixer.set_crossfader` | `set_crossfader` |
| `juicy.hotcue` / `juicy.hotcue.clear` | `hotcue` / `hotcue_clear` |
| `juicy.loop` / `juicy.loop.exit` / `juicy.loop.reloop` | `loop` / `loop_exit` / `reloop` |
| `juicy.effect` / `juicy.effect.clear` | `set_effect` / `clear_effect` |
| `juicy.record.start` / `juicy.record.stop` | `record_start` / `record_stop` |
| `juicy.analysis.get` | `get_analysis` |
| `juicy.library.scan` / `juicy.library.load` | `library_scan` / `library_load` |
| `juicy.project.open` | `project_open` |
| `juicy.youtube.import` | `youtube_import` |
| `juicy.settings.get` / `juicy.settings.set` | `settings_get` / `settings_set` |
| `juicy.ai.complete` | local (mock, sin daemon, igual que el MCP de Rust) |

Los métodos nuevos del daemon se pueden invocar también desde
`POST /command` aunque el daemon que esté corriendo todavía no los implemente:
en ese caso responde `ok:false` con el error del daemon (en MCP, `isError:true`).

## Verificación

```bash
cd services/juicy-gateway
go test ./...
go vet ./...
```
