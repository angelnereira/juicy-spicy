# M5 — Verificación (criterios ejecutables)

> **Sello vigente (2026-11-30):** `EV-65eedb4-20261130`, commit `65eedb4`, HEAD limpio,
> en `~/.local/share/juicy-spicy/evidence/20261130-65eedb4/` (`manifest.json`, logs y
> `sha256sums.txt`). Las cifras 153 Rust / 40 Flutter citadas más abajo corresponden al sello
> anterior `EV-ccf4ff4-20261129`; en el vigente son **156 Rust / 44 Flutter**, E2E 46/46 y
> `ui_probe` 5/5. `/tmp/opencode/juicy-verify/` fue limpiado por el entorno: la evidencia ahora
> se guarda en ruta persistente. `get_analysis` **además** expone `waveform`/`waveform_source`
> (64 picos) sin cambiar los campos de A1.

- **Estado**: **EJECUTADO — 10/10 casos PASS, exit 0** (2026-11-30, commit
  `ccf4ff4`, árbol limpio). Sello de evidencia `EV-ccf4ff4-20261129` en
  `/tmp/opencode/juicy-verify/ccf4ff4-20261129/manifest.json` (logs `LF-1..LF-5`,
  `MA-1..MA-5`, `UI-2`, `LG-1`). **K-10 (forma ≠ semántica)**: VU ~0.062 **en
  reposo**, `key='A'` expuesto por el análisis, cinco extensiones validadas sobre
  archivos temporales (vacíos salvo `.wav`) y stems semánticos serializados
  prueban **forma y contrato**, no dinámica de señal (M5-R2), algoritmo de key
  frente a valor fijo (M5-R3) ni decodificación real de Opus (M5-R6).
- **Predecesor**: M4 (`scripts/e2e_m4.py`: BD relacional, stems y tools MCP
  bidireccionales), ejecutado 11/11 en el mismo sello. M1–M3 quedaron registrados
  en `docs/M1-verificacion.md`, `docs/M2-verificacion.md` y (como criterios) en
  `docs/M2-ROADMAP.md`; M4 en `docs/M4-verificacion.md`.
- **Fuente de la verdad**: el JSON recibido por caso, impreso por
  `scripts/e2e_m5.py` como evidencia, y el sello `EV-ccf4ff4-20261129`
  (`/tmp/opencode/juicy-verify/ccf4ff4-20261129/manifest.json`). Sin JSON no hay
  PASS. Ninguna afirmación sin evidencia (K-10).
- **Alcance de QA**: solo `scripts/e2e_m5.py`, este documento y actualizaciones
  de estado/evidencia en `docs/PARIDAD-MIXXX.md`. No se modificó Rust/Dart/Go,
  `Cargo.toml`, `pubspec.yaml`, `README` ni otros scripts/docs.

## Cómo ejecutar

Desde la raíz del repo:

```bash
python3 -m py_compile scripts/e2e_m5.py
python3 scripts/e2e_m5.py --help                 # verifica CLI sin arrancar nada
python3 scripts/e2e_m5.py --port 8794            # ejecución real (la hace el coordinador)
echo "exit=$?"                                   # 0 = todos PASS; 1 = al menos un FAIL
```

El script arranca
`cargo run -p juicy-bridge -- --port <p> --demo` (sin `--offline`: la primera
compilación puede resolver dependencias), espera hasta 60 s a que el puerto
acepte conexiones, ejecuta los diez casos (S0, V1, A1, M1, D1, Q1, K1, F1,
S2, B1) y mata el daemon en un bloque `finally`. Todo el run usa un directorio temporal con
`JUICY_DB_PATH=<tmp>/juicy.db` y `JUICY_CONFIG_DIR=<tmp>/config`, que se borra
al final. Usa solo Python stdlib; no instala dependencias. El puerto por
defecto es **8794** (distinto de 8787/8788/8790/8792) para evitar colisiones;
se cambia con `--port`. Opcionales: `--daemon-timeout`, `--demo-path`,
`--mix-path`.

> Verificación estática previa de QA (sin daemon): `python3 -m py_compile
> scripts/e2e_m5.py` → OK, exit 0; `python3 scripts/e2e_m5.py --help` → exit 0,
> `--port` con default 8794. El E2E completo fue ejecutado después por el
> coordinador: **10/10 PASS, exit 0** (registro abajo, sello
> `EV-ccf4ff4-20261129`).

## Transporte y contrato asumido

Transporte idéntico a M1–M4: una línea JSON por mensaje en `127.0.0.1:<port>`.
Request `{"id":"<n>","method":...,"params":{...}}`; respuesta
`{"id":"<n>","ok":true,"result":...}` o `{"id":"<n>","ok":false,"error":"..."}`;
push informativo `{"event":"state_changed","state":...}` (se contabiliza, no
bloquea). El cliente correlaciona por `id`.

| Método bridge | Parámetros enviados (el script prueba alias) | Resultado esperado |
|---|---|---|
| `status` | `{}` | 2 decks con ids `{1, 2}` y un campo VU por deck (número, lista u objeto con niveles), todos `>= 0` |
| `get_analysis` | `{"path":"<repo>/assets/audio/demo.wav"}` (alias `file`, `audio_path`, ruta relativa) | `ok:true`; campo `key` presente como cadena o `null` (ausente = FAIL) |
| `db_import_mix` | `{"path":"<repo>/projects/playlists/juicy-spicy.mix"}` (alias `file`, `mix_path`, ruta relativa) | `ok:true`; id de playlist presente; **0 pistas nuevas** en la BD y playlist con `tracks=[]` en el resultado |
| `db_stats` | `{}` (antes y después de la importación) | `ok:true`; conteo de playlists aumenta en ≥ 1 tras `db_import_mix`, conteo de tracks no cambia |
| `db_query` | `{"filters":{"title":"demo"}}` (alias `title`, `title_contains`, `query`); siembra previa con `db_import_folder` (M4, best-effort) | `ok:true` con resultado estructurado; con siembra, `demo.wav` presente para `'demo'` y ausente para un título inexistente |
| `set_eq` | `{"deck":1,"band":"low","value":0.8}` (alias `gain`, `eq`) | `ok:true` |
| `set_gain` | `{"deck":1,"gain":0.7}` (alias `volume`, `value`) | `ok:true` |
| `get_analysis` (formatos) | `{"path":"<tmp>/formatos/demo.<ext>"}` para `mp3`, `m4a`, `ogg`, `opus`, `wav`; `notas.txt` como control negativo | `ok:true` para las cinco extensiones; `ok:false` para `.txt`; los no-WAV son archivos **vacíos**: solo se valida el sufijo (`SUPPORTED_EXTENSIONS` / `is_supported`), **no se decodifica** |
| `library_scan` | `{"path":"<tmp>/formatos"}` (alias `folder`) | `ok:true`; la lista incluye los cinco `demo.<ext>` y excluye `notas.txt` |
| `stem_set` | `{"deck":1,"stem":"voice","gain":0.8,"intensity":0.6,"on":true}` (variante sin `intensity`) | `ok:true` |
| `stems_get` | `{"deck":1}` | `ok:true`; cuatro stems con nombres `voice`, `bass`, `instruments`, `percussion`; `voice` con `gain≈0.8` y `on=true` |
| `db_track_update` (letra) | `{"path":"<tmp>/busqueda_a/demo.wav","changes":{"lyrics":"…milagroazul…"}}` (alias `extra_json`, campo plano) | `ok:true`; la letra persiste en la fila (relectura con `db_query`) |
| `db_query` (total) | `{"filters":{"search":"milagroazul"}}` / `{"filters":{"lyrics":"milagroazul"}}` / `{"filters":{"folder_path":"<tmp>/busqueda_a"}}` | `ok:true`; devuelve la pista de la carpeta A y **no** la de la carpeta B de control (el filtro no es un no-op) |

Compatibilidad: el script envía varias formas de parámetros y acepta alias de
claves y de envoltura del resultado (`result`/`value`/`data`). Un
`method desconocido` corta el bucle de variantes: es la señal de test-first de
que el agente Rust aún no añadió el método. No se salta ningún caso.

## Casos

| ID | Caso | Evidencia esperada | Criterio de pass |
|---|---|---|---|
| S0 | `status`: bridge vivo | `{"id":..,"ok":true,"result":{"decks":[{"id":1,…},{"id":2,…}]},"db_stats_base":…}` | `ok:true`; 2 decks con ids `{1,2}`; se captura `db_stats` base |
| V1 | VU por deck en `status` | `{"respuesta":{…},"por_deck":{"1":{"campo":"vu","niveles":[…]},"2":{…}}}` | campo VU presente en **cada** deck y al menos un valor numérico `>= 0` por deck |
| A1 | `get_analysis` expone `key` | `{"wav":…,"comando":{ok:true,…},"key":"Am" o null}` | campo `key` presente (cadena o `null`); ausente = FAIL |
| M1 | `db_import_mix` crea playlist vacía | `{"mix":…,"comando":{ok:true,…},"playlist_id":P,"playlists_0":[…],"delta_playlists":≥1,"delta_tracks":0}` | `ok:true` + id de playlist + (playlist con 0 pistas **o** playlists +1 y tracks sin cambios en `db_stats`) |
| D1 | `db_stats` refleja la playlist | `{"comando":{ok:true,…},"stats":{…},"playlists":≥1,"db_stats_base":…}` | conteo de playlists ≥ 1 y ≥ base + 1 |
| Q1 | `db_query` sigue funcionando | `{"siembra":{…},"comando":{ok:true,…},"resultado":{…},"consulta_inexistente":{…}}` | `ok:true` con resultado estructurado; si hay siembra, filtro por título positivo/negativo |
| K1 | `set_eq`/`set_gain` y snapshot válido | `{"set_eq":{ok:true,…},"set_gain":{ok:true,…},"status_despues":{ok:true,…},"vu_despues":{…}}` | ambas mutaciones `ok:true`; `status` posterior con 2 decks ids `{1,2}` y VU `>= 0` en ambos |
| F1 | Formatos soportados | `{"directorio":…,"nota":…,"por_extension":{"mp3":{ok:true,…},"m4a":…,"ogg":…,"opus":…,"wav":…},"extension_no_soportada":{ok:false,…},"library_scan":{…},"faltan_en_scan":[]}` | las 5 extensiones pasan `get_analysis`; `.txt` se rechaza; `library_scan` lista las 5 y no la `.txt` |
| S2 | Stems semánticos | `{"set":{ok:true,…},"get":{ok:true,…},"nombres":["voice","bass","instruments","percussion"],"voice":{stem:"voice",gain:0.8,on:true},"intensity_visible":…}` | los 4 nombres semánticos presentes; `voice` conserva `gain≈0.8`/`on=true` |
| B1 | Búsqueda total (letra + carpeta) | `{"siembra_busqueda_a":{ok:true,…},"siembra_busqueda_b":{ok:true,…},"update":{ok:true,…},"relectura":{…milagroazul…},"busqueda_por_letra":{…},"busqueda_por_carpeta":{…}}` | la pista A aparece por palabra de la letra y por `folder_path`; la pista B de control no aparece; término inexistente no devuelve la pista A |

Nota sobre M1: el archivo `projects/playlists/juicy-spicy.mix` declara
`"tracks": []` y `"name": "Dancehall Planet"`. La prueba exige que importar esa
playlist **no** invente pistas: el delta de tracks en `db_stats` debe ser 0.
La siembra opcional de `db_import_folder` para Q1 ocurre **después** de M1, de
modo que no contamina esa comprobación.

## KPI verificables del M5

| # | KPI | Cómo se mide | Criterio de PASS |
|---|---|---|---|
| K16 | **VU por deck observable** | Caso V1 (y K1) | `status` expone un valor VU numérico `>= 0` en cada deck, antes y después de mutar EQ/ganancia |
| K17 | **Detección de tonalidad en análisis** | Caso A1 | `get_analysis` sobre `demo.wav` devuelve el campo `key` como cadena o `null`, sin error; un campo ausente no cuenta |
| K18 | **Playlist local importada desde `.mix`** | Casos M1 + D1 | `db_import_mix` sobre `juicy-spicy.mix` crea una playlist con 0 tracks y `db_stats` refleja el incremento |
| K19 | **No regresión de consulta y BD** | Casos Q1 + D1 | `db_query` sigue respondiendo con resultado estructurado y filtrando por título cuando hay pistas sembradas |
| K20 | **Mezcla estable tras knobs** | Caso K1 | `set_eq` y `set_gain` devuelven `ok:true` y el snapshot sigue siendo válido (2 decks + VU) |
| K21 | **Formatos DJ soportados** | Caso F1 | `get_analysis`/`library_scan` aceptan `.mp3`, `.m4a`, `.ogg`, `.opus`, `.wav` y rechazan `.txt`, sin decodificar los archivos temporales no-WAV |
| K22 | **Stems semánticos en 4 bandas** | Caso S2 | `stem_set` con `voice`/`intensity` y `stems_get` devuelve `voice`, `bass`, `instruments`, `percussion` con el estado de `voice` conservado |
| K23 | **Búsqueda total (letra y carpeta)** | Caso B1 | `db_query` encuentra la pista por una palabra de `lyrics` y por `folder_path`, excluyendo la carpeta de control (filtro real, no no-op) |

Relación con la matriz de paridad: K16 sustenta la fila *Mixer (VU)*, K17 la
fila *Key detection*, K18 la fila *Playlist local*, K20 la fila *Knobs de
EQ / filter*, K21 la fila *Formatos de audio*, K22 la fila *Stems semánticos* y
K23 la fila *Búsqueda total* de `docs/PARIDAD-MIXXX.md`. Los pendientes de esa
matriz (*demucs*, *MIDI DDJ-SB2*) **no** son cubiertos por este E2E y permanecen
**BLOQUEADOS**.

Exit code del script: 0 solo si los diez casos pasan; 1 si hay cualquier FAIL
o un fallo de arranque (`SETUP/ARRANQUE`).

## Registro de ejecución (coordinador; sello `EV-ccf4ff4-20261129`)

| Campo | Valor |
|---|---|
| Estado | **EJECUTADO — 10/10 casos PASS** (S0, V1, A1, M1, D1, Q1, K1, F1, S2, B1) |
| Fecha / hora | **2026-11-30** (sello `EV-ccf4ff4-20261129`, manifest `/tmp/opencode/juicy-verify/ccf4ff4-20261129/manifest.json`) |
| Commit ejecutado | `ccf4ff4` (`ccf4ff4cb7efe820ad2511b448b53a8db97a27e1`), HEAD limpio. `53eefa6` es posterior y solo añade el job de Go al CI. |
| Comando exacto | `python3 scripts/e2e_m5.py --port 8794` |
| Resumen del script | **10/10 PASS** (`RESUMEN: 10/10 casos PASS`) |
| Exit code | **0** |
| `JUICY_DB_PATH` usado | `<tmp>/juicy.db` (temporal, borrado al final) |
| `JUICY_CONFIG_DIR` usado | `<tmp>/config` (temporal, borrado al final) |
| V1 — niveles VU observados | **~0.062 en reposo** (valor numérico no nulo y `>= 0` por deck; V1 y K1 PASS). Dinámica de señal no probada → M5-R2. |
| A1 — `key` devuelto | **`"A"`** (cadena presente en `get_analysis` sobre `demo.wav`). No se prueba que sea detectado frente a fijo → M5-R3. |
| M1 — `playlist_id` / delta tracks | Caso PASS: playlist creada con id, **delta tracks = 0**; el id concreto no consta en el sello consultado (K-10: no se inventa). |
| D1 — playlists antes/después | Caso PASS: playlists ≥ base + 1; los conteos concretos no constan en el sello consultado (K-10: no se inventan). |
| F1 — extensiones aceptadas / rechazadas | **5 aceptadas** (`.mp3`, `.m4a`, `.ogg`, `.opus`, `.wav`), `.txt` rechazado, `library_scan` lista las cinco. Archivos no-WAV vacíos: no se decodifica → M5-R6. |
| S2 — nombres de stems | **`voice`, `bass`, `instruments`, `percussion`** (semánticos, serializados por el bridge), `voice` con `gain≈0.8`/`on=true`. |
| B1 — coincidencias por letra/carpeta | Pista A devuelta por la palabra de letra `milagroazul` y por `folder_path`; pista B de control ausente. |
| Evidencia adjunta | `manifest.json` y logs `LF-1..LF-5`, `MA-1..MA-5`, `UI-2`, `LG-1` en `/tmp/opencode/juicy-verify/ccf4ff4-20261129/` (`source_id` `EV-ccf4ff4-20261129`); salida JSON por caso, sin JSON no hay PASS. |

### Registro de pendientes (trabajo no cubierto por este E2E; M5-R1 ya cerrado)

| ID | Pendiente | Responsable sugerido | Por qué no está en el script |
|---|---|---|---|
| M5-R1 | **CERRADO** — E2E real ejecutado por el coordinador (10/10 PASS, exit 0, 2026-11-30, `EV-ccf4ff4-20261129`); salida registrada arriba | Coordinador (ejecutado) | Ya no aplica: QA validó sintaxis/CLI y el coordinador ejecutó el daemon |
| M5-R2 | **PENDIENTE** — verificar el valor VU con audio realmente reproduciéndose (no solo `>= 0` en reposo; observado ~0.062 en reposo) | Agente Rust + QA | El caso V1 comprueba forma y rango, no la dinámica de la señal |
| M5-R3 | **PENDIENTE** — confirmar que `key` es una tonalidad calculada/detectada y no un valor fijo (A1 observó `"A"`) | Agente Rust + QA | A1 comprueba tipo y presencia, no el algoritmo de detección |
| M5-R4 | **CERRADO** — `flutter test` **40/40 ejecutado** en el sello `EV-ccf4ff4-20261129`; los widget tests de knobs EQ/gain/filter están incluidos [PAR-23] | Agente Dart + Coordinador (ejecutado) | Ya no aplica: la UI se probó con Flutter además del E2E TCP |
| M5-R5 | Resolver los ítems BLOQUEADOS: separación de fuentes (demucs) y mapping físico DDJ-SB2 | Coordinador | Dependen de una dependencia externa y de un control MIDI físico, respectivamente |
| M5-R6 | **PENDIENTE** — decodificar audio real en `.opus` (y confirmar `intensity` reflejado en el estado del stem) | Agente Rust + QA | F1 usa archivos vacíos: valida soporte de extensión, no decodificación; S2 registra `intensity` como evidencia informativa |

## Seguridad

La salida contiene solo JSON de estado/metadatos, rutas de assets y rutas
temporales. No se imprimen credenciales, tokens, contenido de audio crudo ni
secretos. El directorio de trabajo es temporal y se elimina al terminar: no se
modifica la BD real del usuario. `JUICY_DB_PATH` es configuración del daemon, no
una tool ni un valor que deba viajar en mensajes. Si aparece un secreto en
stdout/stderr se trata como incidente (S-1/S-2) y se escala, no se ignora. Para
parada, puertos y rollback ver `docs/runbook-m1.md` (aplica al mismo daemon).
