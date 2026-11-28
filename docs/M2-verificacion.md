# M2 — Verificación (criterios ejecutables)

- **Estado**: **pendiente de ejecución**. Este documento y `scripts/e2e_m2.py`
  fueron escritos por QA; **QA no ejecutó el E2E contra el daemon**. La ejecución
  la hará el coordinador tras integrar el código M2, y debe registrar aquí el
  resultado real (fecha, commit, salida y exit code).
- **Predecesor**: M1 (`docs/M1-verificacion.md`, `scripts/e2e_m1.py`: 10/10 PASS).
- **Fuente de la verdad**: el JSON recibido por caso, impreso por
  `scripts/e2e_m2.py` como evidencia. Sin JSON no hay PASS. Ninguna afirmación
  sin evidencia (K-10).
- **Alcance de QA**: solo `scripts/e2e_m2.py` y este documento (+ el roadmap
  `docs/M2-ROADMAP.md`). No se modificó código Rust/Dart, `Cargo.toml`,
  `pubspec.yaml`, `README` ni otros scripts/docs.

## Cómo ejecutar

Desde la raíz del repo:

```bash
python3 -m py_compile scripts/e2e_m2.py
python3 scripts/e2e_m2.py --help                 # verifica CLI sin arrancar nada
python3 scripts/e2e_m2.py --port 8788            # ejecución real (la hace el coordinador)
echo "exit=$?"                                   # 0 = todos PASS; 1 = al menos un FAIL
```

El script arranca
`cargo run -p juicy-bridge --offline -- --port <p> --demo`, espera hasta 30 s a
que el puerto acepte conexiones, ejecuta los seis casos (S1, S2, L1, L2, D1 y
S3) y mata el daemon en un bloque `finally`. El caso S3 para y **reinicia** el
daemon en el mismo puerto. Todo el run usa un directorio de configuración
temporal (ver §Aislamiento de configuración) que se borra al final. Usa solo
Python stdlib; no instala dependencias. El puerto por defecto es **8788**
(distinto del 8787 de M1) para poder correr ambos E2E sin colisión; se puede
cambiar con `--port`. Opciones adicionales: `--daemon-timeout`, `--audio-dir`,
`--demo-path`.

> Verificación ya realizada por QA (sin daemon): `python3 -m py_compile
> scripts/e2e_m2.py` → OK; `python3 scripts/e2e_m2.py --help` → exit 0. El E2E
> completo **no** se ejecutó; queda pendiente para el coordinador.

## Contrato asumido por el script

Transporte idéntico a M1: una línea JSON por mensaje en `127.0.0.1:<port>`.
Request `{"id":"<n>","method":...,"params":{...}}`; respuesta
`{"id":"<n>","ok":true,"result":...}` o `{"id":"<n>","ok":false,"error":"..."}`;
push informativo `{"event":"state_changed","state":...}` (se contabiliza, no
bloquea). El cliente correlaciona por `id`.

| Método | Parámetros enviados | Resultado esperado |
|---|---|---|
| `settings_get` | `{}` | Objeto con los ajustes como pares clave → escalar (`bool`/número/string/`null`). Debe tener al menos un campo. |
| `settings_set` | `{"key":<clave>, "value":<nuevo>, "settings":{<clave>:<nuevo>}}` | `ok:true`. El cambio debe verse en un `settings_get` posterior (snapshot) **o** en el propio `result` de la respuesta. QA elige una clave booleana del `settings_get` previo y la invierte. |
| `library_scan` | `{"path":"<repo>/assets/audio"}` | `ok:true` y una lista de entradas (directa o bajo `tracks`/`files`/`entries`/`items`/`library`). La entrada de `demo.wav` debe ser un objeto con un campo `bpm` (`bpm`/`bpm_estimated`/`estimated_bpm`) cuyo valor sea número **o** `null`, sin `ok:false`. |
| `library_load` | `{"deck":2,"path":<ruta>}` | `ok:true`; un `status` posterior muestra el deck 2 con `track` no nulo que contiene `demo.wav`. Si se pudo fijar un track centinela, `library_load` debe reemplazarlo. |
| `status` | `{}` | `result.decks` lista de 2 decks con ids `{1, 2}`. |

Notas de compatibilidad: el script envía `key`/`value` **y** un mapa `settings`
en `settings_set` para admitir ambas formas; acepta alias de `bpm`, de ruta y de
lista de entradas; y tolera que el resultado de settings venga envuelto en
`settings`/`result`/`values`. Si la implementación usa otros nombres, debe
admitir estos alias o el caso correspondiente fallará con `ok:false` visible.

### Aislamiento de configuración (usado por S3)

El backend expone **`JUICY_CONFIG_DIR`** en
`crates/juicy-core/src/settings.rs` (la ruta por defecto es
`~/.config/juicy-spicy/settings.json`). El script aprovecha esa variable:

- Crea un directorio temporal con `tempfile.mkdtemp(prefix="juicy-e2e-m2-")`.
- Pasa `JUICY_CONFIG_DIR=<dir>` a **todos** los arranques del daemon mediante
  `env=` de `subprocess.Popen`; el backend escribe `settings.json` dentro.
- Al terminar, cierra los sockets, para el daemon y borra el directorio con
  `shutil.rmtree(..., ignore_errors=True)`. No se toca la configuración real
  del usuario ni se deja basura.
- **Supuesto documentado**: si una implementación futura cambiara la variable
  de entorno o el nombre de archivo, hay que actualizar las constantes
  `SETTINGS_ENV_VAR` / `SETTINGS_FILE_NAME` de `scripts/e2e_m2.py`. Si el
  backend no expusiera ninguna variable, el único alternativo sería escribir
  directamente `~/.config/juicy-spicy/settings.json`, con respaldo previo del
  archivo; no es el caso hoy.

S3 elige un ajuste **seguro** para el centinela (prefiere `theme_seed`,
`last_project` o `audio_latency_ms`). Excluye explícitamente cualquier clave
con `port`/`host`/`bind`/`addr`/`socket`/`url`, porque cambiar `bridge_port` o
`bridge_host` movería el enlace TCP y haría imposible comprobar el reinicio **en
el mismo puerto**. Guarda el valor original, fija el centinela, verifica, para y
reinicia el daemon, verifica de nuevo, restaura el original y lo vuelve a
verificar. Si un `check` falla antes de la restauración, un bloque `finally`
intenta restaurar igualmente; el directorio temporal siempre se borra.

## Tabla de casos

Comando único: `python3 scripts/e2e_m2.py --port 8788`. Cada caso imprime
`[PASS]`/`[FAIL]` seguido del JSON recibido como evidencia.

| ID | Caso | Petición | Evidencia esperada | Criterio de pass |
|---|---|---|---|---|
| S1 | `settings_get`: campos presentes | `{"method":"settings_get","params":{}}` | `{"id":..,"ok":true,"result":{"autoplay":true,"quantize":false,...}}` | `ok:true`, `result` objeto no vacío, todos los valores escalares; se imprimen las claves reales |
| S2 | `settings_set`: cambio persistido | `{"method":"settings_set","params":{"key":<bool>, "value":<invertido>, ...}}` + `settings_get` posterior | Evidencia `{"enviado":..., "settings_set":{ok:true,...}, "settings_get_despues":{...}}` | El valor nuevo aparece en el `settings_get` posterior (snapshot) **o** en el `result` de `settings_set`; se exige que exista al menos un ajuste booleano para invertir |
| L1 | `library_scan`: `assets/audio` | `{"method":"library_scan","params":{"path":"…/assets/audio"}}` | `ok:true`, lista con una entrada que menciona `demo.wav` y tiene `bpm` numérico o `null` | `demo.wav` encontrado; `bpm` presente y de tipo número o `null`; sin `ok:false` |
| L2 | `library_load`: deck 2 | `load_track` centinela → `{"method":"library_load","params":{"deck":2,"path":…}}` + `status` | Evidencia `{"precondicion":{...}, "library_load":{ok:true,...}, "status_despues":{…deck 2 track demo.wav…}}` | `ok:true`; el deck 2 tiene `track` con `demo.wav`; si se fijó el centinela, fue reemplazado |
| D1 | `status`: sigue con 2 decks | `{"method":"status","params":{}}` | `{"id":..,"ok":true,"result":{"product":"juicy-spicy","decks":[{"id":1,…},{"id":2,…}],…}}` | `len(decks)==2` e `ids=={1,2}` |
| S3 | **Persistencia en disco tras reinicio (bloqueante)** | `settings_get` → `settings_set` centinela → `settings_get` → **parar daemon** → **reiniciar en el mismo `--port` con el mismo `JUICY_CONFIG_DIR`** → `settings_get` → `settings_set` restauración → `settings_get` | Evidencia `{"config":{variable,directorio,archivo},"clave":…,"valor_original":…,"centinela":…,"settings_get_inicial":…,"settings_set_centinela":…,"settings_get_antes_del_reinicio":…,"settings_get_despues_del_reinicio":…,"restauracion":{settings_set,settings_get,valor,ok}}` | El valor del centinela aparece en **ambos** `settings_get` (antes y después del reinicio); el valor original se restaura y se verifica; cualquier fallo → `[FAIL]` y exit 1 |

`library_load` usa la ruta devuelta por `library_scan` si es un archivo
existente; si no, cae a `assets/audio/demo.wav`. Como `--demo` precarga el deck 2
con `demo.wav`, el caso fija primero un track centinela para distinguir un
`library_load` real de un no-op; si el centinela no se puede fijar, el caso
afloja el criterio a «track presente» y lo indica en el detalle.

## KPI verificables del M2

| # | KPI | Cómo se mide | Criterio de PASS |
|---|---|---|---|
| K5 | **Preferencias persistentes** | Casos S1 + S2 | `settings_get` devuelve campos y un cambio booleano se observa en el snapshot o en la respuesta; sin secreto en los valores |
| K6 | **Biblioteca local** | Caso L1 | `library_scan` sobre `assets/audio` halla `demo.wav` y devuelve `bpm` numérico o `null` sin error |
| K7 | **Carga desde biblioteca** | Caso L2 | `library_load` en el deck 2 deja un `track` con `demo.wav` (y reemplaza el centinela si se fijó) |
| K8 | **No regresión de decks** | Caso D1 | `status` sigue devolviendo exactamente 2 decks (ids 1 y 2) tras todas las mutaciones |
| K9 | **Persistencia en disco — BLOQUEANTE** | Caso S3: centinela → parar/reiniciar daemon en el mismo puerto con `JUICY_CONFIG_DIR` aislado → `settings_get` | El centinela se lee en el `settings_get` anterior **y** en el posterior al reinicio; se restaura el valor original y se verifica; evidencia con ambos `settings_get`; si falla → `[FAIL]` y exit 1 |

Exit code del script: 0 solo si S1, S2, L1, L2, D1 y S3 pasan; 1 si hay cualquier
FAIL o un fallo de arranque (`SETUP/ARRANQUE`). S3 es bloqueante: un fallo de
persistencia en disco no se deja pasar como «informativo».

## Registro de ejecución (completar el agente que ejecute)

| Campo | Valor |
|---|---|
| Estado | **Ejecutado — 6/6 PASS** |
| Fecha / hora | 2026-11-28 ~15:45 (hora local) |
| Commit ejecutado | sobre `dbc084b` (M2 sin commitear al ejecutar) |
| Comando exacto | `python3 scripts/e2e_m2.py --port 8788` |
| Resumen del script | **6/6 casos PASS** (S1, S2, L1, L2, D1, S3) |
| Exit code | 0 |
| Config usada | `JUICY_CONFIG_DIR=/tmp/juicy-e2e-m2-30g2sqs5` (temporal, borrado al final) |
| S3 — antes del reinicio | `theme_seed = qa-e2e-m2-s3-1795899013-theme_seed` |
| S3 — después del reinicio | mismo valor (sobrevivió al reinicio del daemon) |
| S3 — restauración | `restauracion.ok = true`, `theme_seed = null` restaurado |
| Evidencia adjunta | salida del script en el registro de la sesión (JSON por caso) |

Nota: E2E M1 se repitió con el puerto 8787 libre: **10/10 PASS**. La primera
ejecución dio 9/10 porque el daemon de la app instalada ocupaba el puerto y
el script reutilizó su estado (bpm 132); no fue un defecto del producto.

## Seguridad

La salida contiene solo JSON de estado/settings y rutas de assets; no se
imprimen credenciales, tokens, contenido de audio crudo ni secretos de OAuth.
El directorio de configuración de S3 es temporal y se elimina al terminar: no
se modifica ni se copia la configuración real del usuario, y el centinela
usado es un valor de prueba inofensivo (`qa-e2e-m2-s3-*`, o `987` para latencia).
Si aparece un secreto en stdout/stderr, se trata como incidente (S-1/S-2) y se
escala, no se ignora. Para parada, puertos y rollback ver
`docs/runbook-m1.md` (aplica al mismo daemon).
