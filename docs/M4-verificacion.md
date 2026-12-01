# M4 — Verificación (criterios ejecutables)

> **Sello vigente (2026-11-30):** `EV-65eedb4-20261130`, commit `65eedb4`, HEAD limpio,
> en `~/.local/share/juicy-spicy/evidence/20261130-65eedb4/` (`manifest.json`, logs y
> `sha256sums.txt`). Las cifras 153 Rust / 40 Flutter citadas más abajo corresponden al sello
> anterior `EV-ccf4ff4-20261129`; en el vigente son **156 Rust / 44 Flutter**, E2E 46/46 y
> `ui_probe` 5/5. `/tmp/opencode/juicy-verify/` fue limpiado por el entorno: la evidencia ahora
> se guarda en ruta persistente.

- **Estado**: **EJECUTADO — 11/11 casos PASS, exit 0** (2026-11-30, commit
  `ccf4ff4`, árbol limpio). Sello de evidencia `EV-ccf4ff4-20261129` en
  `/tmp/opencode/juicy-verify/ccf4ff4-20261129/manifest.json` (logs `LF-1..LF-5`,
  `MA-1..MA-5`, `UI-2`, `LG-1`). **K-10 (forma ≠ semántica)**: el E2E verifica
  forma, contrato TCP y persistencia observable; **no** prueba la semántica de
  `year`/`release_date`/`date_added` (M4-R4), las tools MCP `juicy.db.*` por
  JSON-RPC (M4-R2) ni la persistencia tras reiniciar el proceso (M4-R3), que
  siguen pendientes más abajo.
- **Predecesor**: M3 (`scripts/e2e_m3.py`: hotcues, loops, FX, grabación y
  `get_analysis`; gateway Go), ejecutado 9/9 en el mismo sello. M1 (10/10) y M2
  (6/6) quedaron registrados en `docs/M1-verificacion.md` y
  `docs/M2-verificacion.md`.
- **Fuente de la verdad**: el JSON recibido por caso, impreso por
  `scripts/e2e_m4.py` como evidencia, y el sello `EV-ccf4ff4-20261129`
  (`/tmp/opencode/juicy-verify/ccf4ff4-20261129/manifest.json`). Sin JSON no hay
  PASS. Ninguna afirmación sin evidencia (K-10).
- **Alcance de QA**: solo `scripts/e2e_m4.py`, `docs/DATA-MODEL.md` y este
  documento. No se modificó Rust/Dart/Go, `Cargo.toml`, `pubspec.yaml`,
  `README` ni otros scripts/docs.

## Cómo ejecutar

Desde la raíz del repo:

```bash
python3 -m py_compile scripts/e2e_m4.py
python3 scripts/e2e_m4.py --help                 # verifica CLI sin arrancar nada
python3 scripts/e2e_m4.py --port 8792            # ejecución real (la hace el coordinador)
echo "exit=$?"                                   # 0 = todos PASS; 1 = al menos un FAIL
```

El script arranca
`cargo run -p juicy-bridge -- --port <p> --demo` (sin `--offline`: M4 añade el
crate `juicy-db` y puede necesitar resolver dependencias la primera vez), espera
hasta 60 s a que el puerto acepte conexiones, ejecuta los once casos (P0, I1,
Q1, P1, P2, U1, F1, S1, T1, T2, D1) y mata el daemon en un bloque `finally`.
Todo el run usa un directorio temporal con `JUICY_DB_PATH=<tmp>/juicy.db` y
`JUICY_CONFIG_DIR=<tmp>/config`, que se borra al final. Usa solo Python stdlib;
no instala dependencias. El puerto por defecto es **8792** (distinto de 8787/8788/8790)
para poder correr los E2E sin colisión; se cambia con `--port`. Opciones
adicionales: `--daemon-timeout`, `--demo-path`.

> Verificación estática previa de QA (sin daemon): `python3 -m py_compile
> scripts/e2e_m4.py` → OK; `python3 scripts/e2e_m4.py --help` → exit 0. El E2E
> completo fue ejecutado después por el coordinador: **11/11 PASS, exit 0**
> (registro abajo, sello `EV-ccf4ff4-20261129`).

## Transporte y contrato asumido

Transporte idéntico a M1–M3: una línea JSON por mensaje en `127.0.0.1:<port>`.
Request `{"id":"<n>","method":...,"params":{...}}`; respuesta
`{"id":"<n>","ok":true,"result":...}` o `{"id":"<n>","ok":false,"error":"..."}`;
push informativo `{"event":"state_changed","state":...}` (se contabiliza, no
bloquea). El cliente correlaciona por `id`.

| Método bridge | Parámetros enviados (el script prueba alias) | Resultado esperado |
|---|---|---|
| `status` | `{}` | 2 decks con ids `{1, 2}` (daemon con `--demo`) |
| `db_import_folder` | `{"path":"<repo>/assets/audio"}` (alias `folder`, `folder_path`, ruta relativa) | `ok:true`; resultado con un objeto de pista que menciona `demo.wav` |
| `db_query` | `{"title":"demo"}` (alias `title_contains`, `query`, `q`, `filters.title`) | `ok:true`; incluye `demo.wav`. Con `title="zzz_no_such_title_zzz"` **no** lo incluye |
| `db_playlist_create` | `{"name":"E2E M4 playlist"}` (alias `title`) | `ok:true`; id de playlist (`id`/`playlist_id`) presente |
| `db_playlist_add` | `{"playlist_id":P,"track_id":T}` (alias `playlist`/`track`, ruta, nombre) | `ok:true`; asociación P↔T observable en add, `db_stats` o `db_playlist_*` |
| `db_track_update` | `{"track_id":T,"key":"Am","bpm":133}` (alias `id`, `musical_key`) | `ok:true`; relectura con `db_query` muestra `key=Am` y `bpm≈133` |
| `db_list_folders` | `{}` | `ok:true`; lista no vacía que menciona `assets/audio` o `demo.wav` |
| `db_stats` | `{}` | `ok:true`; objeto con conteos `tracks>=1` y `playlists>=1` |
| `stem_set` | `{"track_id":T,"stem":"drums","gain":0.8,"on":true}` (alias `name`, `enabled`, `stem_name`) | `ok:true` |
| `stems_get` | `{"track_id":T}` (alias `id`, `path`) | `ok:true`; stem `drums` con `gain≈0.8` y `on=true` |
| *(stdlib, no bridge)* | `sqlite3.connect("file:<tmp>/juicy.db?mode=ro", uri=True)` | archivo existe con >0 bytes, tablas y FK/columnas `*_id`; si `sqlite3` falta o falla la consulta, se acepta fallback archivo + `db_stats` |

Compatibilidad: el script envía varias formas de parámetros y acepta alias de
claves y de envoltura del resultado (`result`/`value`/`data`/`settings`).
Un `method desconocido` corta el bucle de variantes: es la señal de test-first
de que el agente Rust aún no añadió el método. No se salta ningún caso.

## Casos

| ID | Caso | Evidencia esperada | Criterio de pass |
|---|---|---|---|
| P0 | `status`: bridge vivo | `{"id":..,"ok":true,"result":{"decks":[{"id":1,…},{"id":2,…}]}}` | 2 decks, ids `{1,2}` |
| I1 | `db_import_folder`: `assets/audio` | `{"carpeta":…,"comando":{ok:true,…},"demo":{…demo.wav…},"track_id":…}` | `ok:true`; aparece `demo.wav` en un objeto de pista; se extrae `track_id` T |
| Q1 | `db_query`: filtro por título | `{"filtro":"title=demo","comando":…,"demo":…,"consulta_inexistente":…}` | `'demo'` devuelve demo.wav; `NONEXISTENT_TITLE` no lo devuelve |
| P1 | `db_playlist_create` | `{"nombre":"E2E M4 playlist","comando":{ok:true,…},"playlist_id":P}` | `ok:true` e id de playlist presente |
| P2 | `db_playlist_add`: vínculo P↔T | `{"track_id":T,"playlist_id":P,"comando":…,"observables":{add,stats,playlist_*}}` | `ok:true`; T o P aparecen en alguna lectura (no solo en la petición) |
| U1 | `db_track_update`: key/bpm | `{"comando":…,"relectura":…,"key_visible":true,"bpm_visible":true}` | `ok:true`; `key=Am` y `bpm≈133` visibles en update/relectura |
| F1 | `db_list_folders` | `{"comando":{ok:true,…},"carpeta":…}` | lista no vacía con `audio`/`demo.wav` |
| S1 | `db_stats` | `{"stats":{…},"tracks":n,"playlists":m}` | conteos numéricos `tracks>=1`, `playlists>=1` |
| T1 | `stem_set`: gain/on | `{"stem":"drums","gain":0.8,"on":true,"comando":{ok:true,…}}` | `ok:true` |
| T2 | `stems_get`: gain/on | `{"stems":…,"unidades":[…],"comando":{ok:true,…}}` | stem `drums` con `gain≈0.8` y flag `on/enabled/active=true` |
| D1 | BD persistida con esquema relacional | `{"archivo":"<tmp>/juicy.db","bytes":n,"tablas":[…],"foreign_keys":{…},"columnas_id":{…},"db_stats":…}` | archivo >0 bytes, `db_stats` ok, y (tablas+relación **o** fallback archivo+stats declarado) |

## KPI verificables del M4

| # | KPI | Cómo se mide | Criterio de PASS |
|---|---|---|---|
| K10 | **Importación y consulta de biblioteca en BD** | Casos I1 + Q1 | `db_import_folder` sobre `assets/audio` halla `demo.wav`; `db_query` filtra por título (presente con `'demo'`, ausente con un título inexistente) |
| K11 | **Playlists relacionales** | Casos P1 + P2 | Se crea playlist con id y se vincula la pista; la asociación P↔T es observable en una lectura posterior |
| K12 | **Edición verificable de metadatos musicales** | Caso U1 | `db_track_update` de `key`/`bpm` y relectura con `db_query` muestra los valores nuevos; `ok:true` sin efecto no basta |
| K13 | **Stems con ganancia y estado** | Casos T1 + T2 | `stem_set` fija `drums` `gain=0.8`/`on=true` y `stems_get` lo devuelve; no aparece un stem duplicado |
| K14 | **Modelo relacional persistido + semántica temporal** | Casos F1 + S1 + D1 y `docs/DATA-MODEL.md` | `db_list_folders` lista la carpeta, `db_stats` da conteos, el archivo `juicy.db` existe con tablas y relaciones; el documento distingue `year` / `release_date` / `date_added` |
| K15 | **No regresión del puente** | Caso P0 | Tras integrar M4, `status` sigue devolviendo 2 decks (ids 1 y 2) y todas las respuestas mantienen `id`/`ok`/`result` |

Nota de alcance: el patrón de uso **bidireccional** de las tools MCP
(leer→inferir→escribir→consolidar) está especificado en `docs/DATA-MODEL.md` §4
y se ejerce sobre TCP en los casos U1/P2/T2 (leer, escribir, releer). Una
verificación adicional a nivel JSON-RPC de herramientas `juicy.db.*` queda como
registro pendiente (abajo) si el coordinador quiere cubrir también el envoltorio
MCP además del puente.

Exit code del script: 0 solo si los once casos pasan; 1 si hay cualquier FAIL o
un fallo de arranque (`SETUP/ARRANQUE`). D1 es bloqueante para la persistencia.

## Registro de ejecución (coordinador; sello `EV-ccf4ff4-20261129`)

| Campo | Valor |
|---|---|
| Estado | **EJECUTADO — 11/11 casos PASS** (P0, I1, Q1, P1, P2, U1, F1, S1, T1, T2, D1) |
| Fecha / hora | **2026-11-30** (sello `EV-ccf4ff4-20261129`, manifest `/tmp/opencode/juicy-verify/ccf4ff4-20261129/manifest.json`) |
| Commit ejecutado | `ccf4ff4` (`ccf4ff4cb7efe820ad2511b448b53a8db97a27e1`), HEAD limpio. `53eefa6` es posterior y solo añade el job de Go al CI. |
| Comando exacto | `python3 scripts/e2e_m4.py --port 8792` |
| Resumen del script | **11/11 PASS** (`RESUMEN: 11/11 casos PASS`) |
| Exit code | **0** |
| `JUICY_DB_PATH` usado | `<tmp>/juicy.db` (temporal, borrado al final) |
| `JUICY_CONFIG_DIR` usado | `<tmp>/config` (temporal, borrado al final) |
| I1 — `track_id` de `demo.wav` | Caso PASS con `demo.wav` observable; el id numérico concreto no consta en el sello consultado (K-10: no se inventa). |
| P1 — `playlist_id` creada | Caso PASS con id de playlist presente; el valor concreto no consta en el sello consultado (K-10: no se inventa). |
| D1 — tablas / FK observadas | Caso PASS con BD persistida; el detalle de tablas/FK no consta en el sello consultado (K-10: no se inventa). |
| Evidencia adjunta | `manifest.json` y logs `LF-1..LF-5`, `MA-1..MA-5`, `UI-2`, `LG-1` en `/tmp/opencode/juicy-verify/ccf4ff4-20261129/` (`source_id` `EV-ccf4ff4-20261129`); salida JSON por caso, sin JSON no hay PASS. |

### Registro de pendientes (trabajo no cubierto por este E2E; M4-R1 ya cerrado)

| ID | Pendiente | Responsable sugerido | Por qué no está en el script |
|---|---|---|---|
| M4-R1 | **CERRADO** — E2E real ejecutado por el coordinador (11/11 PASS, exit 0, 2026-11-30, `EV-ccf4ff4-20261129`); salida registrada arriba | Coordinador (ejecutado) | Ya no aplica: QA validó sintaxis/CLI y el coordinador ejecutó el daemon |
| M4-R2 | Verificar las tools MCP `juicy.db.*` en `tools/list` y `tools/call` (JSON-RPC 2.0), además del bridge TCP | Coordinador / agente MCP | El E2E habla directamente con `juicy-bridge` por TCP, igual que M1–M3 |
| M4-R3 | Comprobar el reinicio del daemon con el mismo `JUICY_DB_PATH` (persistencia tras proceso, no solo archivo en caliente) | Coordinador | D1 verifica el archivo mientras el daemon sigue vivo; el patrón parar/reiniciar ya existe en `e2e_m2.py` caso S3 |
| M4-R4 | Confirmar que `year`, `release_date` y `date_added` se escriben con la semántica de `docs/DATA-MODEL.md` §2 | Agente Rust + QA | `db_track_update` del E2E cubre `key`/`bpm`, no los tres campos temporales |

## Seguridad

La salida contiene solo JSON de estado/metadatos, rutas de assets y rutas
temporales. No se imprimen credenciales, tokens, contenido de audio crudo ni
secretos. El directorio de trabajo es temporal y se elimina al terminar: no se
modifica la BD real del usuario. `JUICY_DB_PATH` es configuración del daemon, no
una tool ni un valor que deba viajar en mensajes. Si aparece un secreto en
stdout/stderr se trata como incidente (S-1/S-2) y se escala, no se ignora. Para
parada, puertos y rollback ver `docs/runbook-m1.md` (aplica al mismo daemon).
