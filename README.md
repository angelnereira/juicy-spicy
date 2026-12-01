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

## MCP (7 herramientas)

`juicy.status`, `juicy.deck.set_bpm`, `juicy.deck.play`,
`juicy.deck.load_track`, `juicy.youtube.import`, `juicy.project.open`,
`juicy.ai.complete`. Protocolo: JSON-RPC por línea en stdin/stdout; ver
`examples/mcp-config.json`.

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
