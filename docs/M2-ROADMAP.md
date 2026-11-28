# M2 — Roadmap honesto hacia la paridad con Pioneer DDJ-SB2

**Objetivo**: acercarse a un controlador DDJ-SB2 de 2 canales sin copiar código
de Mixxx (licencia MIT, inspiración conceptual). Este documento separa lo que
**ya está verificado**, lo que **entra en M2** y lo que **queda para M3+**.
Ningún ítem se marca HECHO sin criterio verificable y evidencia.

**Leyenda de estado**

| Estado | Significado |
|---|---|
| **HECHO** | Implementado y verificado en M1 con evidencia reproducible. |
| **EN M2 (pendiente de ejecución)** | En integración; el criterio existe en `scripts/e2e_m2.py`, pero QA no ejecutó el E2E. |
| **PENDIENTE (M3+)** | Sin implementar; criterio escrito, sin evidencia. |
| **BLOQUEADO** | Depende de una verificación externa no completada (p. ej. correspondencia física de un CC MIDI). |

---

## 1. Ya está (base verificada en M1)

| Ítem | Qué existe | Criterio verificable | Evidencia | Estado |
|---|---|---|---|---|
| Audio real | `juicy-audio`: WAV PCM16 con `hound`, bucle y ganancia atómica sobre CPAL | `load_track` con `assets/audio/demo.wav` y `status` posterior; `cargo test --workspace --offline` en verde | `crates/juicy-audio/src/lib.rs`; `docs/M1-verificacion.md` caso D6; README «43 pruebas, 0 fallos» | **HECHO** |
| 2 decks | `AppState::with_decks(2)` en el daemon; `--demo` precarga ambos (deck 1 a 128 BPM, deck 2 a 124 BPM) | `status` devuelve `decks` con ids `{1, 2}` | `crates/juicy-bridge/src/main.rs`; `docs/M1-verificacion.md` caso D1 (y M2 D1) | **HECHO** |
| Mixer (2 canales) | `gain`, EQ de 3 bandas (`low`/`mid`/`high`), `crossfader`, `cue` y `sync` en estado y protocolo | `status.result` incluye `gain`, `eq` y `crossfader`; mutaciones `set_gain`/`set_volume`/`set_eq`/`set_crossfader` devuelven `ok:true` y se reflejan en el snapshot | `crates/juicy-core/src/state.rs`, `crates/juicy-bridge/src/lib.rs` (`dispatch`); tests unitarios de estado | **HECHO** (estado/protocolo; capa UI en verificación) |
| MCP | Servidor stdio JSON-RPC 2.0 con 7 herramientas (`juicy.status`, `deck.set_bpm`, `deck.play`, `deck.load_track`, `youtube.import`, `project.open`, `ai.complete`) | `initialize`, `tools/list` y `tools/call` con `id` correlacionado, sin `error`, `isError:false`; cruce bloqueante `bpm_MCP == bpm_daemon == 132.0` | `crates/juicy-mcp/src/lib.rs`; `docs/M1-verificacion.md` casos M1–M4 | **HECHO** |
| IA | `juicy-ai`: trait `AiProvider` + `MockProvider`; herramienta `juicy.ai.complete` | `tools/call juicy.ai.complete` devuelve texto sin `isError`; sin credenciales ni red | `crates/juicy-ai/src/lib.rs`; `crates/juicy-mcp/src/lib.rs` | **HECHO** (contrato + proveedor mock) |
| YouTube Music | `juicy-ytmusic`: **solo metadatos** vía YouTube Data API v3; herramienta `juicy.youtube.import` | Importar URL de playlist devuelve biblioteca parseable; **no** se descarga audio ni streams | `docs/YOUTUBE-MUSIC.md`; `crates/juicy-ytmusic/`; README §YouTube Music | **HECHO** (metadatos; OAuth real en M3+) |
| Formatos propios | `juicy-format`: playlist `.mix` y manifiesto `.jsmx`; herramienta `juicy.project.open` | `cargo run -p juicy-format --offline -- show projects/juicy-spicy.jsmx` lista el proyecto y sus playlists; `project.open` devuelve resumen | `docs/FORMATO-PROYECTO.md`; `projects/juicy-spicy.jsmx` | **HECHO** |
| UI | Flutter Material 3 con secciones Decks / IA / MCP / YT Music y puente TCP | `flutter analyze` → sin issues; `flutter test` → 6/6 | `apps/juicy_spicy_flutter/`; `docs/M1-verificacion.md` casos U1/U2 | **HECHO** (base M1; M2 amplía ajustes y biblioteca) |

> Estas afirmaciones son sobre M1 y servían de punto de partida. Si un cambio
> de M2 rompe alguno de estos criterios, el caso correspondiente debe marcarse
> FAIL y escalarse; no se da por bueno «porque antes funcionaba».

---

## 2. Entra en M2 (criterios de aceptación)

| Ítem | Alcance | Criterio verificable | Evidencia / KPI | Estado |
|---|---|---|---|---|
| Preferencias (`settings_get` / `settings_set`) | Ajustes como pares clave → escalar; lectura y escritura con persistencia en el snapshot o en la respuesta | `settings_get` devuelve campos; al invertir un ajuste booleano, el valor nuevo aparece en un `settings_get` posterior **o** en el `result` de `settings_set` | `scripts/e2e_m2.py` S1/S2; `docs/M2-verificacion.md` K5 | **EN M2 (pendiente de ejecución)** |
| Biblioteca local (`library_scan`) | Escaneo de `assets/audio`; encontrar `demo.wav` y devolver `bpm` estimado o `null`, sin error | `ok:true`, entrada con `demo.wav`, campo `bpm` numérico o `null`; sin `ok:false` | `scripts/e2e_m2.py` L1; K6; crate de soporte `crates/juicy-library/` | **EN M2 (pendiente de ejecución)** |
| Carga desde biblioteca (`library_load`) | Cargar una pista escaneada en el deck 2 | `ok:true` y `status` con el deck 2 en `track` con `demo.wav`; se fija un centinela para probar que hubo reemplazo real | `scripts/e2e_m2.py` L2; K7 | **EN M2 (pendiente de ejecución)** |
| No regresión de decks | Tras todas las mutaciones, `status` sigue exponiendo los dos decks | `len(decks)==2` e `ids=={1,2}` | `scripts/e2e_m2.py` D1; K8 | **EN M2 (pendiente de ejecución)** |
| Informe reproducible | Un solo comando con PASS/FAIL y exit code | `python3 -m py_compile scripts/e2e_m2.py` → OK; `--help` → exit 0; E2E → exit 0 solo si 5/5 PASS | `docs/M2-verificacion.md` | **EN M2 (verificación estática ya hecha; E2E pendiente)** |

---

## 3. Queda para M3+ (con criterio verificable)

| Ítem | Qué falta para parecerse al DDJ-SB2 | Criterio verificable | Estado |
|---|---|---|---|
| Efectos | Reverb, delay, filter y beat FX por canal (loops incluidos) | Comando `set_fx` por deck con `ok:true`; el snapshot expone el estado de FX; caso E2E que enciende y apaga un FX y lo confirma en `status` | **PENDIENTE (M3+)** |
| Grabación / broadcast | Grabar la mezcla a archivo y emitir stream | `record_start`/`record_stop` producen un archivo reproducible; criterio de broadcast definido **sin** guardar credenciales en el repo ni en logs | **PENDIENTE (M3+)** |
| Key detection | Tonálidad / compatibilidad Camelot por pista | `library_scan` devuelve campo `key` (o `null`) para `demo.wav`; caso E2E que comprueba tipo y ausencia de error | **PENDIENTE (M3+)** |
| Modo vinilo | Vinyl brake/speed y drag sobre el jog | Ajuste `vinyl_mode` en `settings_get`/`settings_set`; intent MIDI documentado; test que verifica el cambio de modo y su reversión | **PENDIENTE (M3+)** |
| Samples | Bancos de pads y disparo de samples | Comando `sample_play` con `pad` válido, `ok:true` y evento emitido; test de límites de pad | **PENDIENTE (M3+)** |
| Mapping MIDI completo | Correspondencia verificada de todos los CC/notas del DDJ-SB2 a intents propios | Tabla de mapping con cada CC/note ligado a un control físico comprobado con `aseqdump`; `juicy-midi` conectado al bridge; caso E2E o test de integración | **BLOQUEADO** — `crates/juicy-midi/src/lib.rs` documenta que se observaron `CC 19 = 122` y `CC 51 = 91` pero **no se pudo verificar** qué control físico corresponde a cada uno; el mapping por defecto es conservador y sustituible. Requiere verificación física antes de ampliarlo. |
| Empaquetado `.deb` / Flatpak | Instalación distribuible además del launcher actual (`~/.local/bin/juicy-spicy` + `.desktop`) | `dpkg-deb`/`flatpak-builder` producen un paquete instalable en entorno limpio; el launcher abre la app y conecta con el daemon | **PENDIENTE (M3+)** |
| OAuth real de YouTube | Flujo Google OAuth completo en lugar de variables de entorno manuales | Consentimiento → token guardado fuera del repo con permisos 0600, renovación automática y **cero secretos** en stdout/stderr/diffs; prueba de integración con token simulado | **PENDIENTE (M3+)** — hay hooks en `juicy-ytmusic` y `docs/YOUTUBE-MUSIC.md`, pero hoy se configura con `YOUTUBE_CLIENT_ID`/`YOUTUBE_CLIENT_SECRET` manuales |

---

## 4. Cómo se cierra un ítem

1. El criterio verificable se convierte en caso de `scripts/e2e_m1.py` o
   `scripts/e2e_m2.py` (o en test Rust/Flutter si no aplica al protocolo).
2. El caso imprime evidencia JSON y el script termina con exit 0.
3. Se registra fecha, commit y salida cruda en `docs/M1-verificacion.md` o
   `docs/M2-verificacion.md`.
4. Recién entonces el estado del ítem cambia a **HECHO**. Sin evidencia, se
   mantiene **PENDIENTE** o **BLOQUEADO**, aunque el código parezca completo.

**Seguridad transversal**: sin secretos en repo, logs ni salida de agentes; sin
gasto, pagos ni cambios regulatorios sin aprobación humana; no se reutiliza
código GPL de Mixxx. La IA y el MCP son apoyo, nunca sustituyen la verificación
humana de los casos bloqueantes.
