# Proyecto Kaizen — Local-first + MCP/API + estética mantenible

**Coordinador:** `kaizen-equipo` · **Fecha de corte:** 2026-11-29 · **HEAD:** `0d6753b` (árbol limpio)
**Nota de fallback:** este repositorio no contiene `.kaizen/team/TEAM.md`, `COMUNICACION.md`,
`FLUJOS.md`, `EVIDENCIA.md` ni `scripts/kaizen-team`; el presente documento hace las veces de
registro de proyecto. No se lanzó a `kaizen-equipo` ni a `kaizen-installer` (bucle prohibido).

## 1. Objetivo e invariantes

El producto debe ser **local-first**: el núcleo Rust (`juicy-core` + `juicy-bridge` en
`127.0.0.1:8787`) es la única fuente de verdad y único escritor (BD SQLite y settings en disco).
MCP (Rust 7 tools) y API/gateway Go (42 tools + REST/WS) son **adaptadores opcionales y sin
estado**: pueden deshabilitarse sin afectar al motor. La estética debe mejorarse con **tokens
versionados y skins locales**, sin fuentes remotas, sin secretos y sin copiar código/assets GPL
de Mixxx (licencia MIT, inspiración conceptual).

**Único egress permitido:** metadatos de YouTube Data API v3 con OAuth *readonly*
(`crates/juicy-ytmusic/src/lib.rs:25-28`); jamás audio/streams ni acciones con coste sin humano.

## 2. KPI verificables (estado a la fecha)

| ID | KPI | Comando | Criterio de PASS | Estado | Evidencia |
|---|---|---|---|---|---|
| LF-1 | Rust offline | `cargo test --workspace --offline` | 152 tests, 0 fallos, exit 0 | **VERIFICADO** | `sha256sums.txt`, `manifest.json` |
| LF-2 | Flutter offline | `flutter analyze && flutter test` | 0 issues, 36/36 | **VERIFICADO** | salida de sesión sellada |
| LF-3 | Gateway sin red | `go test ./... && go vet ./...` | paquetes OK, vet limpio | **VERIFICADO** | salida de sesión sellada |
| LF-4 | Egress nulo bajo namespace aislado | `scripts/e2e_localfirst.py` (nuevo) | M1–M5 pasan con 0 sockets no-loopback | **BLOQUEADO** | `unshare -n` no disponible; alternativa parcial: `grep` de egress + `--offline` |
| MA-1 | MCP Rust sobre estado real | `python3 scripts/e2e_m1.py --port 8796` | 10/10; `bpm_MCP == bpm_daemon == 132.0` | **VERIFICADO** | `m1.log`, exit 0 |
| MA-2 | MCP Rust degrada sin daemon | `tools/call juicy.status` contra puerto 8798 | `isError:true`, mensaje "no responde", stdout solo JSON-RPC | **VERIFICADO** | salida capturada |
| MA-3 | MCP/API Go + CORS | `go test ./...` + `curl -H Origin` en puerto 18080 | 42 tools; hostil → 403, localhost/[::1] → 200 | **VERIFICADO** | salida capturada |
| MA-4 | Regresión E2E M2–M5 | `e2e_m2/m3/m4/m5.py` en 8788/8790/8792/8794 | 6/6, 9/9, 11/11, 10/10 | **VERIFICADO** | `m2..m5.log`, exit 0 |
| MA-5 | Higiene de puertos | `ss -ltnp \| grep -E :(8787\|...)` | solo 8787 del usuario; temporales liberados | **VERIFICADO** (con aviso) | 8080 ocupado por `juicy-crush` (no nuestro); gateway usa puerto configurable |
| ES-1 | Widgets y keys | `flutter test` + `scripts/ui_probe.py --list-only` | 36/36 y nombre/rol en AT-SPI | **PARCIAL** | probe exit 0, pero faltan `deck-1-play`, `crossfader`, etc. → **PENDIENTE** en accesibilidad |
| ES-2 | Colores/forma centralizados | `grep -RInE 'Color\(0x\|Colors\.\|BorderRadius' lib --include='*.dart' \| grep -v theme.dart` | 0 coincidencias | **VERIFICADO** | salida vacía; `theme.dart:6` es el único seed |
| ES-3 | Accesibilidad AA | contraste ≥4.5:1 texto y ≥3:1 VU en 2 skins | sin medición today | **PENDIENTE** | K-10: sin evidencia no se marca HECHO |
| ES-4 | Skins persistidos + tokens sincronizados | `settings_get.skin_id` tras reinicio; hash `tokens.g.dart`/`tokens.css` | ≥2 skins, id sobrevive, hash igual | **PENDIENTE** | no implementado |

**Puerta de decisión (K-10):** un KPI solo pasa a VERIFICADO si coexisten log con exit 0,
criterio PASS literal, commit + fecha + hash, HEAD limpio y salida sin secretos. Forma no implica
semántica: el VU en reposo y los formatos con archivos vacíos siguen siendo **PENDIENTES** de
verificación dinámica (`docs/M5-verificacion.md:144-148`).

## 3. Escuadra y tareas asignadas

| ID | Tarea | Responsable | Dependencias | Checkpoint | Estado |
|---|---|---|---|---|---|
| T1 | Contrato local-first, límites MCP/API, veto arquitectónico y ADR-0003 | `architect` | — | ADR propuesto con criterios pass/fail | **ENTREGADO** |
| T2 | Protocolo de KPI, manifiesto y sello de evidencia | `verificador-evidencias` | T1 | `manifest.json` + `sha256sums.txt` | **ENTREGADO** |
| T3 | Sistema de diseño M3E offline-first (tokens, skins, accesibilidad) | `flutter-m3-design-specialist` | T1 | Propuesta con cortes A–D | **ENTREGADO** |
| T4 | Corte A: tokens → `ThemeData` (sin colores literales en widgets) | `dev3-ui` + `qa` | T3, aprobación humana | ES-2 en verde, 36/36, rollback = revertir commit | PENDIENTE |
| T5 | Corte B: escala de espaciado y densidad | `dev3-ui` + `qa` | T4 | layout 1332×819 en verde, keys estables | PENDIENTE |
| T6 | Corte C: `skin_id` aditivo en `Settings` + selector + allowlist de bridge | `dev1-core` + `dev3-ui` + `dev2-api` | T4 | `settings_get.skin_id` persiste tras reinicio | PENDIENTE |
| T7 | Corte D: segunda skin, roles VU y test de contraste AA | `flutter-m3-design-specialist` + `qa` | T6 | ES-3/ES-4 en verde | PENDIENTE |
| T8 | Añadir gateway Go a `.github/workflows/ci.yml` | `platform-engineer` | — | `go test ./... && go vet ./...` en CI | PENDIENTE |
| T9 | EOF-real: `scripts/e2e_localfirst.py` con namespace de red | `platform-engineer` + `verificador-evidencias` | entorno con `unshare -n` | LF-4 VERIFICADO o BLOQUEADO documentado | BLOQUEADO |
| T10 | Etiquetas semánticas AT-SPI que faltan | `dev3-ui` + `qa` | T5 | `ui_probe.py` sin "faltan" | PENDIENTE |

**Límites humanos (no ejecutar sin aprobación):** separación real con demucs, mapping físico
DDJ-SB2 (`aseqdump`), OAuth con credenciales reales, cambio de identidad de marca y cualquier
acción con gasto/pago/cambio regulatorio. Quedan **BLOQUEADOS/PENDIENTES** en
`docs/PARIDAD-MIXXX.md`.

## 4. Evidencia sellada

- Directorio: `/tmp/opencode/juicy-verify/20261129-0d6753b/`
- `manifest.json`: fecha ISO, `git rev-parse HEAD`, `git status --porcelain` vacío, comandos y
  exits, hashes de `Cargo.lock` y `go.mod`, puertos usados y liberados.
- `sha256sums.txt`: SHA-256 de los cinco logs E2E y de los archivos de bloqueo.
- `source_id`: `EV-0d6753b-20261129`.
- Sin secretos en logs (`grep` nulo). 8787 intacto; 8788/8790/8792/8794/8796 liberados.

Esto corrige los dos defectos detectados en la auditoría previa: evidencia que no persistía en el
repo y ejecuciones sobre código "sin commitear".

## 5. Decisión trazable

**ADR-0003 — Arquitectura local-first con adaptadores MCP/API opcionales**
**Estado: PROPUESTO — requiere aprobación humana** (igual que ADR-0001 y ADR-0002).

- **Decisión:** Rust es fuente de verdad y único escritor; MCP y REST/WS son adaptadores
  *read-through* sin persistencia y deshabilitables; allowlist de egress deny-by-default; CORS
  localhost; timeouts 2 s al daemon y 5/15/30/60 s HTTP; cero secretos en logs.
- **Consecuencias:** funciona offline y la superficie de red es auditable; coste: dos catálogos
  MCP (7 Rust / 42 Go) que deben pasar el mismo contrato.
- **Alternativas descartadas:** gateway con BD propia (*split-brain*), transporte remoto/TLS por
  defecto, tema con fuentes/assets remotos.
- **Veto arquitectónico:** se bloquea y escala a humano cualquier cambio que persista en el
  gateway, amplíe egress fuera de `juicy-ytmusic` o haga depender el tema de la red.

**Rollback:** cada corte es un commit revertible; `skin_id` es aditivo con `#[serde(default)]`
y el tema tiene un default determinista con caché local, así que la UI renderiza aunque el daemon
no esté disponible. Sin cambios en `main` sin aprobación.

## 6. Siguiente paso

Someter a aprobación humana: (a) ADR-0003 y (b) ejecución de T4–T8. Hasta entonces, el proyecto
queda con evidencia verificada y decisiones **PROPUESTAS**, sin cambios de código.

---

## 7. Cierre del incidente «no reproduce sonido» y mejora de UI (2026-11-29)

El usuario aprobó implementar correcciones mínimas y añadió: audio **real**, 5 canciones de
YouTube como prueba, knobs del mixer centrados, y más texturas/animaciones/gestos/accesibilidad.

**Diagnóstico (evidencia objetiva):** hardware `sof-hda-dsp`, sink por defecto `Speaker` al 54%
sin mute, `aplay` funciona, `demo.wav` con RMS 2300. Captura del monitor del sink con `pw-record`
durante la reproducción del daemon: **RMS 1846 / pico 9963**. Con el MP3 real del usuario
(`~/Downloads/No Crezcas Más.mp3`): `load_track ok:true`, VU `[0.186, 0.167]`, posición avanzando
y captura del sink **RMS 2084 / pico 9218**. El pipeline de audio **sí emite sonido**; lo que
fallaba era la telemetría que lo hacía parecer apagado.

**Correcciones aplicadas** (rama `kaizen/audio-ui-fix`, sin commit ni push):

| Ítem | Cambio | Evidencia |
|---|---|---|
| VU congelado al pausar | `CpalBackend::stop()` publica RMS=0 (`juicy-audio/src/lib.rs:544`) | test nuevo + daemon reconstruido: VU `0.0616 → 0.0` |
| `position_frames` estático | `sync_vu` sincroniza el cursor real sin emitir eventos redundantes (`juicy-bridge/src/lib.rs:1092`) | daemon reconstruido: posición `10055 → 53332` |
| UI: tokens/texturas/animaciones/gestos/accesibilidad | `lib/ui_tokens.dart` (nuevo), `theme.dart`, `analog_knob.dart`, `deck_widgets.dart`, `deck_page.dart`, `mixxx_views.dart`, `widget_test.dart` | `flutter analyze` sin issues; **`flutter test` 40/40**; ES-2 = 0 literales de color/fuera de tema |
| Knobs neutros | MIC/AUX y crossfader parten de `JuicyMetrics.neutral = 0.5`; doble toque/teclado vuelven al centro | tests «mixer y crossfader arrancan neutros» y «centro exacto» |

**Audio real / YouTube:** se buscaron 5 referencias en YouTube con `yt-dlp` en modo
`--flat-playlist` (solo metadatos, **sin descargar audio**) y se serializaron en
`/tmp/opencode/juicy-verify/youtube-5.mix` + `youtube-5.jsmx`, validados con
`juicy-format show` (5 pistas). La reproducción se verificó con el MP3 local del usuario, no con
audio de YouTube: el producto no descarga streams y no se introdujeron archivos con copyright en
el repo.

**Regresión tras los cambios:** `cargo test --workspace --offline` 153 pasan; E2E M1 10/10,
M2 6/6, M3 9/9, M4 11/11, M5 10/10 (logs `-fix.log`). Sin secretos en logs; puertos liberados.

**Queda PENDIENTE / con aviso (K-10):**
- AT-SPI real: **RESUELTO**. Se recompiló el bundle, se reiniciaron app y daemon con el mismo
  entorno gráfico y se corrigió el probe (`MAX_DEPTH` 6 → 16 y `onTap` en `deck-N-play`).
  `python3 scripts/ui_probe.py` → **5/5 PASS**: 9 etiquetas encontradas y clics AT-SPI que
  cambian `playing` en el daemon (commit `02cc1bb`). Respaldo de la app anterior en
  `/tmp/opencode/juicy-verify/app-backup-20261129-192023`.
- Contraste AA y apariencia de texturas/animaciones: no medibles con `flutter test` (sin golden
  files); no se añadieron colores nuevos, se heredan del `ColorScheme` M3.
- 48dp en hotcues de la fila compacta: se intentó y revirtió porque rompía el layout 1332×819;
  los controles de la vista completa sí usan 48dp.
- **Matiz del neutro:** el protocolo define `gain`/`eq` en `0..=1` con valor neutro `1.0`
  (`state.rs:387,443,459`), mientras el knob usa escala normalizada `0..=1` con centro `0.5`.
  El centro visual es correcto y **no se envía ningún valor nuevo al bridge**; si se mueve un knob,
  el valor enviado es el normalizado. Igualar «centro visual = ganancia 1.0» requiere decidir un
  mapa bipolar (0 dB) y ampliar el rango del protocolo: **PENDIENTE de decisión humana**, no se
  hizo en este corte.
- Siguen BLOQUEADOS: demucs, mapping físico DDJ-SB2, OAuth real con credenciales.
