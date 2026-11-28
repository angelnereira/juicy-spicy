# M1 — Verificación (criterios ejecutables)

- **Estado**: **pendiente de ejecución**. Este documento y `scripts/e2e_m1.py` fueron
  escritos por QA; **QA no ejecutó el script**. La ejecución la hará otro agente /
  el humano, y debe registrar aquí el resultado real (fecha, commit, salida y exit code).
- **Commit base**: `d8f28bd` (`feat: scaffold juicy-spicy (Rust core + Flutter UI + MCP + logo)`).
- **Fuente de la verdad**: el JSON recibido por caso, impreso por `scripts/e2e_m1.py`
  como evidencia. Sin JSON no hay PASS. Ninguna afirmación sin evidencia (K-10).
- **Alcance de QA**: solo `scripts/**` y este documento + `docs/runbook-m1.md`.
  No se modificó código Rust/Dart, `Cargo.toml`, `pubspec.yaml`, `README` ni CI.

## Cómo ejecutar

Desde la raíz del repo:

```bash
python3 -m py_compile scripts/e2e_m1.py
python3 scripts/e2e_m1.py --port 8787          # último argumento: evitar conflictos
echo "exit=$?"                                # 0 = todos PASS; 1 = al menos un FAIL
```

El script arranca `cargo run -p juicy-bridge --offline -- --port <port> --demo`,
espera hasta 30 s a que el puerto acepte conexiones, ejecuta los casos y mata
el daemon y el MCP en un bloque `finally`. Usa solo Python stdlib y no necesita
instalar dependencias. Si el binario compilado `target/debug/juicy-mcp` existe lo
usa; si no, cae a `cargo run -p juicy-mcp --offline`.

## KPI verificables del M1

| # | KPI | Cómo se mide | Criterio de PASS |
|---|---|---|---|
| K1 | **Audio real** | Caso D6: `load_track` con `assets/audio/demo.wav` y `status` posterior | El WAV existe, `load_track` devuelve `ok:true` y el `track` del deck 1 contiene `demo.wav` |
| K2 | **Puente (daemon TCP)** | Casos D1–D5: JSON por línea en `127.0.0.1:<port>` con `id`, `ok`, `result` | `status`/`set_bpm`/`play`/`pause` devuelven `ok:true` y un `status` posterior confirma bpm 132 y `playing` true→false |
| K3 | **MCP sobre estado real — BLOQUEANTE** | Casos M1–M4: `initialize`, `tools/list`, `tools/call` por stdin de `juicy-mcp`; M4 consulta además `status` al daemon por TCP | JSON-RPC 2.0 válido (`id` correlacionado, sin `error`, `isError:false`), herramientas presentes y **`bpm` devuelto por MCP == `bpm` del snapshot del daemon == valor enviado (132.0)**. Si no coinciden: `[FAIL]` y exit code ≠ 0 |
| K4 | **UI** | `flutter analyze` y `flutter test` en `apps/juicy_spicy_flutter` (fuera del script E2E) | 0 errores de analyze y tests en verde; evidencia = salida del comando con commit y fecha |

> **K3 es bloqueante.** Después de imprimir la respuesta de
> `tools/call juicy.deck.set_bpm`, el caso M4 consulta `status` al daemon por TCP
> en el mismo puerto y compara tres valores: el `bpm` devuelto por MCP, el `bpm`
> del snapshot del daemon y el valor enviado (`132.0`). Cualquier discrepancia
> marca el caso `[FAIL]` y el script termina con exit code distinto de 0. M3
> aplica la misma comparación si `juicy.status` expone un `bpm` en su payload; si
> no lo expone, lo indica en el detalle y K3 se cierra con M4. La evidencia de
> ambos casos incluye `{ "mcp": <respuesta JSON-RPC>, "daemon_status": <status TCP> }`.

## Tabla de casos

Comando único para D1–D6 y M1–M4: `python3 scripts/e2e_m1.py --port 8787`.
Cada caso imprime `[PASS]`/`[FAIL]` seguido del JSON recibido.

| ID | Caso | Comando / petición | Evidencia esperada | Criterio de pass |
|---|---|---|---|---|
| D1 | Puente: estado inicial | `{"id":"1","method":"status","params":{}}` → TCP `127.0.0.1:8787` | `{"id":"1","ok":true,"result":{"product":"juicy-spicy","decks":[{"id":1,"bpm":128.0,"playing":false,"track":null}],"audio":"stopped"}}` | `ok:true`, `decks` no vacío, deck 1 con `bpm == 128.0` (con `--demo`, `playing`/`track` pueden venir ya precargados; no se gatean aquí) |
| D2 | Puente: fijar BPM | `{"id":"2","method":"set_bpm","params":{"deck":1,"bpm":132.0}}` | `{"id":"2","ok":true,"result":{...}}` | `ok:true` |
| D3 | Puente: estado mutado | `{"id":"3","method":"status","params":{}}` (tras D2) | Mismo `status` con deck 1 `bpm == 132.0` | El estado refleja el cambio (132, no 128) |
| D4 | Puente: play | `{"id":"4","method":"play","params":{"deck":1}}` + `status` | `ok:true` y `status` con deck 1 `playing == true` | `playing` pasa de `false` a `true` |
| D5 | Puente: pause | `{"id":"5","method":"pause","params":{"deck":1}}` + `status` | `ok:true` y `status` con deck 1 `playing == false` | `playing` pasa de `true` a `false` |
| D6 | Puente: cargar pista | `{"id":"6","method":"load_track","params":{"deck":1,"path":"/home/angel-nereira/Github-local-angelnereira/juicy-spicy/assets/audio/demo.wav"}}` + `status` | `ok:true` y `status` con deck 1 `track` no nulo que contiene `demo.wav` | La ruta real del WAV queda cargada en el deck 1 |
| M1 | MCP: initialize | `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}` por stdin | `{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"juicy-spicy",...}}}` | `jsonrpc=="2.0"`, `id` correlacionado, sin `error`, `protocolVersion`/`capabilities`/`serverInfo.name` presentes |
| M2 | MCP: tools/list | `{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}` | `result.tools` con nombres `juicy.status` y `juicy.deck.set_bpm` | Ambas herramientas presentes en la lista |
| M3 | MCP: juicy.status (+ cruce con daemon) | `{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.status","arguments":{}}}` + `{"id":"d1","method":"status","params":{}}` por TCP | `result.isError:false`, `text` con JSON de estado y `{"mcp":...,"daemon_status":...}` como evidencia | Payload parseable; si expone `bpm`, debe ser `132.0` e igual al `bpm` del snapshot del daemon (si no lo expone, K3 se cierra con M4) |
| M4 | MCP: juicy.deck.set_bpm (+ cruce bloqueante) | `{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"juicy.deck.set_bpm","arguments":{"deck":1,"bpm":132}}}` + `{"id":"d2","method":"status","params":{}}` por TCP | `result.isError:false`, `text` con `{"deck":1,"bpm":132.0}` y evidencia `{"mcp":...,"daemon_status":{"result":{"decks":[{"id":1,"bpm":132.0,...}]}}}` | `bpm == 132` y `deck == 1` en el payload **y** `bpm_MCP == bpm_daemon == 132.0`; si no coinciden → `[FAIL]` y exit ≠ 0 |
| U1 | UI: análisis estático | `cd apps/juicy_spicy_flutter && flutter analyze` | `No issues found!` | 0 errores / 0 warnings |
| U2 | UI: tests de widget | `cd apps/juicy_spicy_flutter && flutter test` | `All tests passed!` | exit 0 |

U1/U2 **no** los ejecuta `e2e_m1.py`: se registran por separado con su salida
cruda como evidencia. Si no hay SDK Flutter disponible, se marca como
**bloqueado por entorno**, no como PASS.

## Contrato asumido por el script

- Transporte: una línea JSON por mensaje en TCP `127.0.0.1:<port>`.
- Request del cliente: `{"id":"<n>","method":"status"|"load_track"|"play"|"pause"|"set_bpm","params":{...}}`.
- Response: `{"id":"<n>","ok":true,"result":{...}}`; fallo: `ok:false`.
- Push (informativo): `{"event":"state_changed","state":{...}}`. El cliente lo
  ignora al correlacionar por `id` y lo contabiliza en el informe.
- Estado: `{"product":"juicy-spicy","decks":[{"id":1,"bpm":128.0,"playing":false,"track":null}],"audio":"stopped"}`.
- Nombres de parámetros usados por el script: `deck` (entero), `bpm` (número),
  `path` (ruta absoluta al WAV). Si la implementación usa otros nombres, debe
  admitir estos alias o el caso correspondiente fallará con `ok:false` visible.

## Registro de ejecución (completar el agente que ejecute)

| Campo | Valor |
|---|---|
| Fecha / hora | 2026-11-28 ~15:00 (hora local) |
| Commit ejecutado | trabajo sobre `d8f28bd` (M1 sin commitear al ejecutar) |
| Comando exacto | `python3 scripts/e2e_m1.py --port 8787` |
| Resumen del script | **10/10 casos PASS** (D1–D6 + M1–M4) |
| Exit code | 0 (OK) |
| U1 / U2 | `flutter analyze` → *No issues found*; `flutter test` → **6/6 PASS** |
| Evidencia adjunta | salida del script en el registro de la sesión; `audio='running@44100'` y `bpm_MCP == bpm_daemon == 132.0` en M3/M4 |

**Seguridad**: la salida contiene solo JSON de estado y rutas de assets; no se
imprimen credenciales, tokens ni contenido de audio crudo. Si aparece un secreto
en stdout/stderr, se trata como incidente (S-1/S-2) y se escala, no se ignora.
Para parada, puertos y rollback ver `docs/runbook-m1.md`.
