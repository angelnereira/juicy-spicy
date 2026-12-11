# juicy-spicy

Producto **nuevo** (no fork de Mixxx; no reutiliza su código GPL; licencia MIT).
App de DJ con núcleo Rust, interfaz Flutter Material 3, audio real, puente local
para la UI, servidor MCP y una integración de metadatos con YouTube Music.

## Estado: M1 + M2 + M3 + M4 + M5 funcionales

**M5:** VU RMS real desde CPAL, detección de key por croma, importación de
playlist local `.mix`, formatos mp3/wav/m4a/ogg/opus/flac/aiff, stems
semánticos (VOZ/BAJO/INSTRUMENTOS/PERCUSIÓN) con ganancia + intensidad + on/off,
knobs analógicos en EQ/filter/gain y búsqueda global por carpeta, metadatos,
etiquetas y letra. Gateway Go con 42 tools MCP. Demucs y el mapping físico del
DDJ-SB2 siguen bloqueados.

## Estado: M1 + M2 + M3 + M4 funcionales

**M4:** base SQLite relacional (`juicy-db`: carpetas, tracks, playlists,
playlist_tracks, stem_state) con importación de carpetas, búsqueda/filtros,
edición de metadatos y tools MCP bidireccionales. Interfaz a pantalla completa
con 2 decks, rack de 4 stems por deck (BASS/LOW/HIGH/AIR, ganancia y mute),
mixer, árbol de carpetas y tabla con Título/Artista/Año/BPM/Key/Duración/Fecha
de adición/Fecha de lanzamiento/Álbum. Los cambios externos vía MCP llegan a la
UI por el evento `db_changed`. Stems por bandas en tiempo real; adaptador
`DemucsSeparator` preparado (demucs no instalado).

**M3:** hotcues, loops, sync/quantize, efectos (filtro real), grabación WAV y
gateway Go con MCP + REST/WebSocket.

## Estado: M1 + M2 funcionales

**M2:** ajustes persistentes (`quantize`, `autoplay`, `vinyl_mode`, host/puerto,
latencia, último proyecto), importador de carpeta local con tags (lofty) y
análisis de energía/BPM para WAV, y pestañas de Ajustes / Biblioteca /
Proyectos en la UI. Base MIDI para DDJ-SB2 en `juicy-midi` (mapping completo
pendiente de verificación física).

Estado del decodificador: MP3/WAV/FLAC/OGG/M4A/AIFF se decodifican con
**symphonia** y Opus con demux propio. El análisis de BPM/energía, key por croma
y los 64 picos del waveform son reales para WAV; para los demás formatos el
análisis es `metadata_only` (clave del tag `InitialKey`, si existe) y no se
decodifica solo para analizar.

## Estado: M1 funcional

- Audio real con **CPAL + hound** (WAV PCM16, bucle, ganancia atómica).
- `AppState` compartido con mutabilidad interior y bus de eventos.
- Puente TCP `127.0.0.1:8787` (JSON por línea) entre Rust y Flutter.
- Servidor MCP stdio que reenvía herramientas al daemon.
- Formato propio: playlists `.mix` y proyecto `.jsmx`.
- YouTube Music: importación de **metadatos** vía YouTube Data API v3.

## Arquitectura

```
crates/
  juicy-core      estado, eventos, contrato de audio, mappings
  juicy-audio     WavData (hound) + CpalBackend
  juicy-bridge    daemon TCP + CLI (--demo)
  juicy-mcp       servidor MCP stdio -> daemon
  juicy-ai        trait AiProvider + MockProvider
  juicy-ytmusic   OAuth Google + sync de playlist (solo metadatos)
  juicy-format    formato .mix / .jsmx
apps/juicy_spicy_flutter   UI Material 3 (Decks / IA / MCP / YT Music)
projects/         juicy-spicy.jsmx + playlists/juicy-spicy.mix
docs/adr          decisiones de arquitectura
assets/logo       logo vectorial (SVG) + PNG
```

## Arranque

```bash
# Instalación local ya realizada:
~/.local/bin/juicy-spicy          # levanta el daemon con --demo si hace falta y abre la app

# Desarrollo:
cd /path/to/juicy-spicy
cargo test --workspace --offline
cargo run -p juicy-bridge --offline -- --port 8787 --demo
cargo run -p juicy-mcp --offline -- --port 8787
cd apps/juicy_spicy_flutter && flutter analyze && flutter test && flutter run
```

El launcher instala la app en `~/.local/share/juicy-spicy/app` y registra
`juicy-spicy.desktop` en el menú. La ventana se conecta sola al daemon.

## MCP (42 herramientas)

Gateway Go con servidor MCP. Las descripciones siguientes documentan las herramientas
expuestas por el servidor.

### Estado y decks
- `juicy.status` — estado del producto (decks, BPM, reproducción y audio).
- `juicy.deck.play` — reproduce el deck indicado (1–2).
- `juicy.deck.pause` — pausa el deck indicado (1–2).
- `juicy.deck.load_track` — carga un archivo de audio local en el deck indicado.
- `juicy.deck.set_bpm` — ajusta el BPM de un deck (60–200).
- `juicy.deck.set_gain` — ajusta la ganancia normalizada de un deck (0..=1).
- `juicy.deck.set_volume` — alias de `set_gain` usado por la UI (0..=1).
- `juicy.deck.set_eq` — ajusta una banda EQ (low, mid o high).
- `juicy.deck.cue` — lleva el cursor del deck al punto de cue.
- `juicy.deck.sync` — sincroniza un deck con el otro.
- `juicy.deck.vu` — devuelve el VU estéreo del deck indicado.

### Mixer, hotcues, loops y efectos
- `juicy.mixer.set_crossfader` — ajusta el crossfader (0..=1).
- `juicy.hotcue` — dispara o asigna un hotcue del deck.
- `juicy.hotcue.clear` — borra un hotcue del deck.
- `juicy.loop` — activa un bucle en el deck.
- `juicy.loop.exit` — sale del bucle activo del deck.
- `juicy.loop.reloop` — reactiva el último bucle del deck.
- `juicy.effect` — aplica un efecto al deck.
- `juicy.effect.clear` — limpia los efectos del deck.

### Grabación y análisis
- `juicy.record.start` — empieza a grabar la sesión.
- `juicy.record.stop` — detiene la grabación de la sesión.
- `juicy.analysis.get` — devuelve el análisis BPM/energía disponible para una pista.
- `juicy.analysis.key` — devuelve key, BPM estimado, energía y waveform de una pista.

### Biblioteca y base de datos
- `juicy.library.scan` — escanea una carpeta local y devuelve pistas con metadatos y BPM.
- `juicy.library.search` — busca pistas por texto y carpeta.
- `juicy.library.load` — alias de `load_track` para cargar una pista de la biblioteca.
- `juicy.db.import_folder` — importa una carpeta de audio a la base de datos relacional.
- `juicy.db.import_mix` — importa un archivo .mix/.jsmx a la base de datos relacional.
- `juicy.db.query` — consulta pistas de la base de datos aplicando filtros.
- `juicy.db.playlist.create` — crea una playlist en la base de datos.
- `juicy.db.playlist.add` — añade una pista existente a una playlist.
- `juicy.db.track.update` — actualiza los campos de una pista.
- `juicy.db.folders` — lista las carpetas importadas en la base de datos.
- `juicy.db.stats` — devuelve estadísticas de la base de datos.

### Stems, proyectos, YouTube Music, configuración e IA
- `juicy.stems.set` — configura ganancia, intensidad y activación de un stem.
- `juicy.stems.get` — lee el estado de los stems del deck indicado.
- `juicy.project.open` — abre un proyecto .jsmx y sus playlists .mix.
- `juicy.project.save` — guarda el proyecto abierto y recuerda su ruta.
- `juicy.youtube.import` — importa metadatos de una playlist de YouTube Music (sin audio).
- `juicy.settings.get` — lee la configuración persistente del daemon.
- `juicy.settings.set` — escribe la configuración persistente del daemon.
- `juicy.ai.complete` — completa un prompt localmente con el proveedor mock.

El servidor expone operaciones de consulta y operaciones que modifican estado.
Los clientes deben validar los parámetros y solicitar autorización del usuario
antes de ejecutar acciones con efectos sobre reproducción, biblioteca,
configuración o grabación.

Protocolo: JSON-RPC por línea en stdin/stdout; ver `examples/mcp-config.json`.

## Formato propio

- `.mix` — playlist (`format: juicy-mix`, versión 1): nombre, `source_url`,
  `playlist_id` y tracks.
- `.jsmx` — manifiesto del proyecto (`format: juicy-spicy-project`): `entry` y
  lista de `.mix`, con rutas relativas al directorio del proyecto.
- Ejemplo: `projects/juicy-spicy.jsmx` → `projects/playlists/juicy-spicy.mix`
  (Dancehall Planet, `PLVP5zzarzgLw`). Ver `docs/FORMATO-PROYECTO.md`.

```bash
cargo run -p juicy-format --offline -- show projects/juicy-spicy.jsmx
```

## YouTube Music

Solo **metadatos** mediante la API oficial; no se descarga ni extrae audio ni
streams. La reproducción en juicy-spicy usa archivos locales del usuario.

```bash
export YOUTUBE_CLIENT_ID=...      # Google Cloud Console
export YOUTUBE_CLIENT_SECRET=...  # nunca en el repo ni en logs
cargo run -p juicy-ytmusic --offline -- auth
cargo run -p juicy-ytmusic --offline -- sync \
  --url 'https://music.youtube.com/playlist?list=PLVP5zzarzgLw&si=3T29MGOtmv5Khe1Z&drli=1'
```

El token se guarda fuera del repo con permisos 0600. Ver
`docs/YOUTUBE-MUSIC.md`.

## Verificación

- `cargo test --workspace --offline`: **156 pruebas, 0 fallos** (2026-11-30).
- `flutter analyze`: sin issues. `flutter test`: **44/44**.
- `cd services/juicy-gateway && go test ./... && go vet ./...`: limpio.
- E2E M1–M5: **46/46 PASS** (10+6+9+11+10); `python3 scripts/ui_probe.py`: **5/5** con AT-SPI real.
  Evidencia sellada en `~/.local/share/juicy-spicy/evidence/20261130-65eedb4/`.
  Ver `docs/ROADMAP-MIXXX-A-RUST.md` y los `docs/*-verificacion.md`.

## Seguridad

Sin secretos en el repositorio ni en logs. Sin gasto, pagos ni cambios
regulatorios sin aprobación humana. ADR en estado *Propuesto* hasta aprobación
humana. Runbook y rollback en `docs/runbook-m1.md`.

## Licencia

MIT. No se copió código de Mixxx; solo inspiración conceptual del dominio DJ.
