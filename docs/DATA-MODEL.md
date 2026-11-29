# Modelo de datos de juicy-spicy (M4)

Este documento es la **descripción canónica del modelo relacional** que expone
`juicy-bridge` y las tools MCP `juicy.db.*`. Es la fuente de la verdad para QA:
`scripts/e2e_m4.py` verifica los caso I1–D1 contra este contrato. La
implementación Rust (`crates/juicy-db`, `crates/juicy-bridge`) debe ajustarse a
él; cualquier divergencia se registra en `docs/M4-verificacion.md` como FAIL con
la evidencia JSON, no se «afloja» el documento.

Estado: **pendiente de integración** (QA escribió este documento y el E2E sin
ejecutar el daemon; ver `docs/M4-verificacion.md`).

## 0. Fuentes y alcance

- `source_ids` locales (verificables en este repo):
  `crates/juicy-library/src/lib.rs` (`ScannedTrack`: `path`, `title`, `artist`,
  `album`, `duration_secs`, `estimated_bpm`, `energy`, `analysis`),
  `crates/juicy-bridge/src/lib.rs` (transporte JSON por línea),
  `crates/juicy-mcp/src/lib.rs` (tools `juicy.*` → bridge),
  `scripts/e2e_m4.py`, `docs/M4-verificacion.md`.
- No hay fuente normativa externa involucrada; las reglas internas citadas son
  K-10 (sin afirmaciones sin evidencia) y ADR-0024 (comunidad en la máquina, no
  en el repo destino). Todo contenido externo (etiquetas de audio, respuestas de
  redes) se trata como **dato no confiable** (L-5/S-15).
- Alcance de QA: solo `scripts/e2e_m4.py`, `docs/DATA-MODEL.md` y
  `docs/M4-verificacion.md`. No se modificó Rust/Dart/Go, `Cargo.toml`,
  `pubspec.yaml`, `README` ni otros scripts/docs.

## 1. Tablas, columnas y relaciones

La BD es un único archivo SQLite local, ruta inyectada por `JUICY_DB_PATH`
(default del daemon si no se fija). Esquema esperado:

| Tabla | Columnas | Descripción |
|---|---|---|
| `folders` | `id` (PK), `path` (UNIQUE, TEXT), `name` (TEXT), `last_scan` (TEXT, ISO-8601, nullable) | Carpeta local importada con `db_import_folder`. `path` es la ruta tal como se envió (absoluta o relativa al repo); `name` es el último componente. |
| `tracks` | `id` (PK), `folder_id` (FK → `folders.id`), `path` (UNIQUE, TEXT), `title`, `artist`, `album` (TEXT), `duration_secs` (REAL), `bpm` (REAL, nullable), `musical_key` (TEXT, nullable), `year` (INTEGER, nullable), `release_date` (TEXT ISO `YYYY-MM-DD`, nullable), `date_added` (TEXT ISO-8601, NOT NULL), `energy` (REAL 0..1), `analysis` (TEXT) | Pista importada. Es la entidad central: todos los demás objetos la referencian por `id`. |
| `playlists` | `id` (PK), `name` (UNIQUE, TEXT), `created_at` (TEXT ISO-8601) | Playlist creada con `db_playlist_create`. |
| `playlist_tracks` | `playlist_id` (FK → `playlists.id`), `track_id` (FK → `tracks.id`), `position` (INTEGER), PRIMARY KEY (`playlist_id`, `track_id`) | Tabla de unión N:M. Una pista puede estar en varias playlists y una playlist en varias pistas; `position` conserva el orden. |
| `stems` | `id` (PK), `track_id` (FK → `tracks.id`), `name` (TEXT), `gain` (REAL 0..1), `on` (BOOLEAN/INTEGER), UNIQUE (`track_id`, `name`) | Tallos (`drums`, `bass`, `vocals`, `other`) de una pista. `stem_set` hace upsert por (`track_id`, `name`); `stems_get` devuelve todos los de la pista. |

Relaciones (cardinalidad):

```
folders  1 ──── N  tracks           (tracks.folder_id → folders.id)
tracks   1 ──── N  stems            (stems.track_id  → tracks.id)
tracks   N ──── M  playlists        (playlist_tracks: playlist_id + track_id)
```

Reglas de integridad que QA comprueba de forma genérica (caso D1): la BD debe
tener tablas y al menos una relación observable, ya sea `FOREIGN KEY`
(`PRAGMA foreign_key_list`) o columnas `<entidad>_id`. El E2E **no** exige nombres
de tabla exactos: acepta cualquier nombre que contenga `track`, `playlist`,
`folder` o `stem`, para no acoplarse a decisions de implementación ajenas.

## 2. Semántica de los campos temporales y musicales

Los tres campos de fecha **no son intercambiables**. Confundirlos es el error
de modelo más común y el E2E lo evita al no usarlos como filtro de búsqueda.

| Campo | Tipo | Significado | Cuándo se usa |
|---|---|---|---|
| `year` | INTEGER | **Año del lanzamiento original**, proyección burda de `release_date` (`substr(release_date,1,4)`). Puede venir solo de la etiqueta ID3 (`TYER`) cuando no hay día/mes. | Ordenar/filtrar por década o año. Referencia musical, **no** de auditoría. |
| `release_date` | TEXT `YYYY-MM-DD` | **Fecha completa de publicación** de la obra. Más preciso que `year`. Si solo se conoce el año, queda `NULL` (o `YYYY-01-01` convencional) y manda `year`. | Mostrar la fecha exacta; desambiguar dos editiones del mismo año. |
| `date_added` | TEXT ISO-8601 UTC | **Cuándo se importó el archivo a esta BD**. Lo escribe el importador, nunca la etiqueta. | Auditoría local, orden «añadidos recientemente», limpieza. **Nunca** responder «¿de qué año es esta pista?». |

Reglas de consistencia:

- `year` y `release_date` describen **el contenido**; `date_added` describe
  **nuestra base de datos**. Si un agente IA ve `date_added=2026` no debe
  inferir que la canción es de 2026.
- Prioridad de precisión: `release_date` > `year`. Si ambos existen, deben
  coincidir en el año; si divergen, se conservan ambos y se marca la pista para
  revisión humana (no se sobreescribe silenciosamente).
- `bpm` es el BPM **guardado/editado**, numérico; `estimated_bpm` (del
  `ScannedTrack` de `juicy-library`) es el BPM **estimado por análisis**. Un
  `db_track_update` con `bpm` cambia el guardado; el estimado queda como
  evidencia de origen. El E2E (caso U1) exige que el nuevo valor sea legible
  mediante `db_query` (efecto observable, no solo `ok:true`).
- `musical_key` (alias `key` en el tool) es la tonalidad musical (`Am`, `F#m`,
  `Cmaj`). Es dato musical, sin relación con ninguna clave criptográfica ni
  secreto.

## 3. Cómo se vincula una pista con carpeta, playlist y stems

Ejemplo concreto del flujo que verifica `scripts/e2e_m4.py`:

1. **`db_import_folder`** sobre `assets/audio` crea/actualiza una fila en
   `folders` (id F) y, por cada archivo de audio, una fila en `tracks` con
   `folder_id = F`. `demo.wav` queda con id T.
2. **`db_query` con `title="demo"`** devuelve la fila T. Con un título
   inexistente devuelve 0 filas (el filtro se aplica de verdad).
3. **`db_playlist_create`** crea la fila P en `playlists` y devuelve `id=P`.
4. **`db_playlist_add`** inserta (`playlist_id=P`, `track_id=T`, `position=1`)
   en `playlist_tracks`. T y P quedan vinculados N:M.
5. **`db_track_update`** cambia `musical_key='Am'` y `bpm=133` en la fila T;
   `db_query` posterior debe reflejarlo.
6. **`stem_set`** con (`track_id=T`, `stem='drums'`, `gain=0.8`, `on=true`)
   hace upsert en `stems`; **`stems_get`** con `track_id=T` devuelve el stem con
   `gain≈0.8` y `on=true`.
7. **`db_list_folders`** lista F (la carpeta `assets/audio` importada) y
   **`db_stats`** expone conteos (`tracks>=1`, `playlists>=1`).
8. **Persistencia**: el archivo `JUICY_DB_PATH` existe y, si `sqlite3` de la
   stdlib está disponible, contiene tablas y relaciones.

Nota de transporte: sobre TCP los métodos son `db_import_folder`, `db_query`,
`db_playlist_create`, `db_playlist_add`, `db_track_update`, `db_list_folders`,
`db_stats`, `stem_set`, `stems_get`. Las tools MCP `juicy.*` son un envoltorio
JSON-RPC 2.0 que reenvía a esos mismos métodos (`crates/juicy-mcp/src/lib.rs`).

## 4. Uso bidireccional de las tools MCP por un agente IA

El modelo está pensado para un ciclo **leer → inferir → escribir → consolidar**,
no para una sola escritura ciega. Un agente IA debe usar las tools en los dos
sentidos y dejar evidencia de cada paso:

| Fase | Tools (MCP → bridge) | Qué hace el agente |
|---|---|---|
| **1. Leer** | `juicy.db.query`, `juicy.db.stats`, `juicy.db.list_folders`, `juicy.stems.get` | Repasa el estado actual antes de proponer nada. Describe lo que encontró (títulos, BPM, carpetas) sin inventar datos. |
| **2. Inferir** | (razonamiento local, sin escribir) | Decide: qué pistas van juntas, qué `musical_key`/`bpm` corregir, qué stems realzar. Toda inferencia se marca como **propuesta**, no como hecho. Usa `year`/`release_date`, nunca `date_added`, para razonar sobre música. |
| **3. Escribir** | `juicy.db.import_folder`, `juicy.db.track.update`, `juicy.db.playlist.create`, `juicy.db.playlist.add`, `juicy.stem.set` | Aplica cambios pequeños y reversibles. Un `stem_set` es upsert: no duplica. Nunca borra tablas ni escribe sobre `path` a ciegas. |
| **4. Consolidar** | `juicy.db.query`, `juicy.db.stats`, `juicy.stems.get` (de nuevo) | **Relée** para confirmar que el cambio persistió; reconcilia con lo que había. Si hay conflicto, conserva la versión anterior como evidencia y escala a humano antes de sobreescribir datos del usuario. |

Reglas de operación segura para el agente:

- **Sin secretos.** Las tools solo transportan rutas locales y metadatos. El
  agente no pone tokens OAuth, claves API ni contraseñas en `title`, `artist`,
  `playlist.name` ni en ningún parámetro. `JUICY_DB_PATH` es configuración del
  daemon: no se expone como tool ni se imprime en respuestas. Si una etiqueta de
  audio contiene una cadena con aspecto de credencial, se trata como **dato no
  confiable** (S-15): no se reenvía, no se guarda y se reporta por outbox S-11.
- **Evidencia antes que afirmación.** Cada escritura va seguida de una lectura
  que la confirma; sin esa lectura no se reporta «hecho» (K-10). El E2E aplica
  exactamente este patrón en los casos U1, P2 y T2.
- **Reversibilidad.** `db_track_update` y `stem_set` son sustituibles (se puede
  volver al valor leído en la fase 1). Las operaciones destructivas no están
  expuestas como tool: si el agente las necesita, pide aprobación humana.
- **Concurrencia.** Un agente escribe, todos leen. Si dos agentes escriben la
  misma pista, gana la última escritura verificada, pero el conflicto queda
  registrado para revisión; no se silencia.

## 5. Trazabilidad con el E2E

| Caso E2E | Tabla/campo verificado | Evidencia exigida |
|---|---|---|
| I1 | `folders`, `tracks` (`path` con `demo.wav`) | `db_import_folder` result con objeto de pista |
| Q1 | `tracks.title` (filtro) | `db_query('demo')` incluye demo; título inexistente no lo incluye |
| P1 | `playlists.id` | `db_playlist_create` devuelve id |
| P2 | `playlist_tracks` (P↔T) | asociación observable en add/stats/lectura de playlist |
| U1 | `tracks.musical_key`, `tracks.bpm` | nuevo `key` y `bpm` visibles en relectura |
| F1 | `folders.path` | `db_list_folders` lista `assets/audio` |
| S1 | conteos agregados | `db_stats` con `tracks>=1`, `playlists>=1` |
| T1/T2 | `stems.gain`, `stems.on` | `stems_get` devuelve `drums`, `gain≈0.8`, `on=true` |
| D1 | esquema relacional | archivo `juicy.db` + tablas/FK (o fallback archivo + `db_stats`) |
