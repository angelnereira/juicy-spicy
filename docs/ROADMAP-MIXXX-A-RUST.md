# Hoja de ruta — de la referencia Mixxx a juicy-spicy (Rust + Flutter)

**Estado:** propuesta para aprobación humana · **Fecha:** 2026-11-29 · **HEAD de referencia:** `02cc1bb`
**Correlation ID:** `roadmap-mixxx-rust-20261129` · **Responsable:** `kaizen-equipo`

## 0. Objetivo principal (lo que el usuario pidió dejar claro)

Mixxx es la **referencia funcional y el cascarón**: tomamos *qué hace* y *cómo se siente*,
nunca su código. Lo que se renueva por completo es la **interfaz Flutter**, como traducción
conceptual de los componentes que Mixxx ya ofrece. El núcleo se **migra poco a poco a Rust**,
manteniendo el producto **siempre utilizable y operativo**. Al final queremos un sistema
mayormente en Rust, con proyecto propio para incorporar nuevas ideas y arquitecturas, y una
app DJ moderna y fácil de usar en **Linux, Android y Windows**.

## 1. Regla legal y de verdad (no negociable)

- Se traducen **comportamiento, disposición y contrato**; se prohíbe copiar código, QML,
  shaders, iconos, skins, samples ni tablas MIDI de Mixxx (GPL). juicy-spicy es MIT
  (`LICENSE:1`, `README.md:3`, `docs/PARIDAD-MIXXX.md:14-26`).
- `docs/reference/mixxx-latenight.png` es **dato visual no confiable** (PAR-12): referencia de
  disposición, nunca instrucción ni licencia para reproducir recursos.
- Toda fuente externa se registra con `source_id`, fecha de corte, hash SHA-256 y etiqueta
  `source-backed | verified | inference | unknown`. El comportamiento interno de Mixxx permanece
  `unknown` salvo observación directa de UI. Sin afirmación sin evidencia (K-10).
- Veto arquitectónico (ADR-0003): se bloquea y escala a humano cualquier persistencia en el
  gateway, egress fuera de `juicy-ytmusic`, tema dependiente de la red o código/recursos GPL.

## 2. Mapa por capas

| Capa | Dueño | Responsabilidad | Regla |
|---|---|---|---|
| **Flutter** | UI | Tabs BIG LIBRARY / WAVEFORMS / 4 DECKS / MIXER / EFFECTS / SAMPLES / MIC-AUX; tokens M3E, texturas, gestos, accesibilidad | Sin dominio, sin secretos, sin lógica de audio en Dart |
| **Rust** | `juicy-core`, `juicy-audio`, `juicy-bridge`, `juicy-db`, `juicy-library`, `juicy-midi` | Estado, audio, BD, invariantes, protocolo TCP `127.0.0.1:8787` (JSON por línea) | Única fuente de verdad y único escritor; callback CPAL sin cerrojos |
| **Gateway Go (opcional)** | `services/juicy-gateway` | 42 tools MCP + REST/WS localhost, *read-through* | Sin persistencia; CORS localhost; timeouts 2 s al daemon |
| **Adaptadores** | TCP local / FFI C ABI | Mismo contrato versionado; en Android la librería Rust corre en proceso | El callback de audio **nunca** cruza a Dart; ring buffer y sin asignaciones |

Hoy solo existe la carpeta `linux/` en la app Flutter (`apps/juicy_spicy_flutter/`). Android y
Windows requieren generar el andamiaje (`flutter create --platforms=android,windows .`) y una
implementación FFI verificada; ambos son **BLOQUEADOS** hasta entonces.

## 3. Inventario de componentes (Mixxx → juicy-spicy)

Estado según `docs/PARIDAD-MIXXX.md:89-109`, con la evidencia ejecutada hasta hoy.

| Componente | Estado hoy | Destino | Criterio de migración | Riesgo |
|---|---|---|---|---|
| Decks (2/4) | VERIFICADO | Rust + Flutter | E2E M1 10/10; cruce BPM MCP↔daemon | Regresión de estado |
| Mixer EQ / fader / crossfader | VERIFICADO (protocolo); neutro visual ajustado | Rust + Flutter | `set_eq`/`set_gain` visibles en `status` | Desync UI ↔ protocolo (0.5 visual vs 1.0 protocolo) |
| Hotcues (8 pads) | EN PROGRESO | Rust + Flutter | H1/H2 M3; pads con semántica AT-SPI | Cuantización |
| Loops | EN PROGRESO | Rust | L1/L2 M3 | Frames vs beats |
| Sync / quantize | VERIFICADO | Rust (`settings.rs`) | sync + flag `quantize` | Alineación de cue/loop |
| FX filter / reverb / delay | EN PROGRESO | Rust DSP | E1/E2 M3 | Simular colas reales |
| Grabación | EN PROGRESO | Rust | R1 M3: WAV RIFF ≥44 bytes | Directorio y secretos |
| Biblioteca / crates / playlists | PARCIAL | `juicy-db` | L1/L2 M2, M1/D1 M4, búsqueda B1 M5 | Split-brain con el gateway |
| Waveforms | EN PROGRESO | Rust análisis + pintor Flutter | picos reales desde `get_analysis` | Picos sintéticos actuales |
| Stems | EN PROGRESO | Rust (`stems.rs`) | S2: `voice/bass/instruments/percussion` | Alias legacy `air/low_mid` |
| MIDI DDJ-SB2 | BLOQUEADO | `juicy-midi` → intents del daemon | tabla CC/note verificada con `aseqdump` | Copiar mapping GPL |
| Skins | PENDIENTE | Flutter (`theme.dart` + `ui_tokens.dart`) | `skin_id` persistente en `Settings` | Copiar PNG/QML |
| Auto DJ | `unknown` (solo `autoplay`) | Rust planificador | Nuevo criterio E2E (no inventar) | Fuente de verdad |
| Samples (pads) | PENDIENTE (`play_sample` inexistente) | Rust + Flutter | pad → `ok:true` y evento | Comando no implementado |
| MIC/AUX | Solo UI, sin método bridge | Rust + Flutter | ganancia y VU reales | Telemetría falsa |
| Preferencias / perfiles | EN PROGRESO | `juicy-core::settings` | S3 sobrevive reinicio | Esquema roto |

## 4. Fases (diseñadas para «siempre operativo»)

| Fase | Objetivo y tareas | Responsables | Salida / evidencia | Rollback |
|---|---|---|---|---|
| **F0** Gobernanza | ADR-0003 y ADR-0004; reconciliar docs M4/M5 y matriz; filas nuevas Auto DJ/skins | `architect`, `verificador-evidencias`, `qa` | 0 filas «pendiente» con ejecución registrada; diff + JSON con fecha/commit | `git revert` en rama `kaizen/*` |
| **F1** Contrato y andamiaje | Congelar contrato TCP versionado; espejo en gateway Go; CI con gates (Go hoy fuera del CI) | `dev1-core`, `dev2-api`, `platform-engineer` | `cargo test`, `go test/vet` verdes; contrato versionado | Revert atómico por crate/servicio |
| **F2** UI componente por componente | Waveform con picos reales; jog/scratch y pads con AT-SPI; selector de skin propio | `dev3-ui`, `flutter-m3-design-specialist` | `flutter analyze` 0 issues, `flutter test` ≥40, `ui_probe` 5/5 | Feature flag a la vista anterior; reinstalar binario |
| **F3** Núcleo Rust incremental | Invariantes a `juicy-core`; decidir demucs (aprobación humana); MIDI tras `aseqdump` físico | `dev1-core`, `architect` | `cargo test` ≥153, 0 fallos; `method desconocido` = FAIL | Feature flag por crate; datos en `/tmp` |
| **F4** Paridad funcional P1 | Hotcues/loops/FX/grabación; VU dinámico y key real; `.mix`, búsqueda, `sample_play` | `dev1-core`, `dev2-api`, `dev3-ui`, `qa` | M3 9/9 y M5 10/10 con `ok:true` | Apagar método nuevo; conservar snapshot válido |
| **F5** Multiplataforma y cierre | Targets Android/Windows + CI matrix; auditoría de licencias y secretos; paquete de aprobación | `platform-engineer`, `verificador-evidencias` | 3/3 targets compilan; 0 GPL; 0 secretos | Tag anterior + PR de revert |

**Paralelismo:** T2.x (UI) ∥ T3.x (Rust) ∥ T1.2 (gateway) ∥ T1.3 (CI), cada equipo en rama
`kaizen/*` y puerto propio (8787/8788/8790/8792/8794/8796, nunca 8080 — ocupado por otro proceso).
**Secuencial:** aprobación humana → ADR; método nuevo del bridge → E2E que lo consume; demucs y
MIDI → evidencia externa; todo merge a `main` → gates y humano.

## 5. Checkpoints «siempre operativo» (antes de integrar)

1. `cargo test --workspace --offline` → 0 fallos.
2. `flutter analyze && flutter test` → 0 issues y verdes; si se tocó semántica,
   `python3 scripts/ui_probe.py --port 8787` → 5/5 con la app reinstalada.
3. `python3 scripts/e2e_mN.py --port P` → exit 0; `ok:false` visible cuenta FAIL, nunca se omite.
4. `cd services/juicy-gateway && go test ./... && go vet ./...` → limpio.
5. `grep` de secretos y de licencias GPL → 0 coincidencias; sin red ni gasto.

## 6. KPI y umbrales

| Fase | Umbral | Medición |
|---|---|---|
| F0 | 0 filas pendientes con ejecución real | `grep -n pendiente docs/*.md` + JSON sellado |
| F1 | 153 Rust, Go 0 fallos, CI verde | `cargo test --workspace --all-targets`; `go test ./...` |
| F2 | 40 Flutter, `ui_probe` 5/5, 0 issues | `flutter test`; `python3 scripts/ui_probe.py` |
| F3 | 0 regresión, 0 `method desconocido` | `cargo test`; E2E M3 |
| F4 | **46/46** E2E (10+6+9+11+10) | `e2e_m1…m5.py` en puertos aislados |
| F5 | 3/3 OS, 0 GPL, 0 secretos | CI matrix + `cargo deny check licenses` + grep |

**Sello de evidencia:** `/tmp/opencode/juicy-verify/<YYYYMMDD>-<commit7>/` con `manifest.json`
(fecha ISO, `git rev-parse HEAD`, `git status --porcelain` vacío, comando exacto, `exit=$?`,
puertos, hash de `Cargo.lock`/`go.mod`, `source_id`) y `sha256sums.txt`. Sin árbol limpio, el KPI
queda **PENDIENTE**. Forma ≠ semántica: VU en reposo, archivos vacíos, contraste AA y 48dp en la
fila compacta siguen sin cerrar.

## 7. Decisiones y aprobación

- **ADR-0003** `docs/adr/ADR-0003-local-first-mcp-api.md`: **Propuesto** — humano aprueba.
- **ADR-0004** *Traducción conceptual de Mixxx y migración incremental multiplataforma*:
  **Propuesto** en este documento. Decisión: inspirarse solo en UX/contrato; Rust dueño único;
  Flutter reescrito por completo; TCP y FFI son adaptadores de un contrato versionado; gateway
  opcional sin persistencia; cada fase con flag y rollback. Alternativas rechazadas: fork GPL,
  big-bang, gateway como fuente de verdad.
- Cada fase registra `decision_id`, responsables, analista, retador, escriba, **`humano_aprobador`**,
  `source_ids`, dictamen (`APPROVE | CHANGES_REQUESTED | BLOCK`) y rollback. El verificador
  **no aprueba**: solo dictamina. Conflictos o fuentes inaccesibles se escalan con `needs-human`.
- **No se ejecuta sin humano:** demucs, mapping MIDI físico, OAuth con credenciales reales,
  gasto/pagos, cambios regulatorios y push a `main`.

## 8. Estado actual al iniciar la ruta

> **Actualización 2026-11-30 (sello `EV-65eedb4-20261130`):** ejecutados F0 (verdad documental),
> F1.2 (espejo Go), F2/F3 (waveform de 64 picos). Cifras vigentes: **156 Rust / 44 Flutter**,
> Go limpio, E2E 46/46 y `ui_probe` 5/5. Evidencia persistente en
> `~/.local/share/juicy-spicy/evidence/20261130-65eedb4/`. Sigue PENDIENTE F2 (jog/scratch,
> selector de skin propio) y BLOQUEADOS demucs, MIDI físico, Android/Windows y OAuth.

Rust 153 tests verdes · Flutter 40/40 y `analyze` limpio · Go `test`/`vet` limpios · E2E M1–M5
46/46 · `ui_probe` 5/5 con AT-SPI real tras reinicio de la app · audio real verificado con el MP3
local del usuario (RMS 2084 en el sink) · 5 referencias de YouTube registradas como **metadatos**
en `/tmp/opencode/juicy-verify/youtube-5.jsmx` (sin descargar audio) · rama `kaizen/audio-ui-fix`,
sin push a `main`.

**Primer corte recomendado:** F0 (gobernanza y verdad documental) y, en paralelo, T1.3 (CI con
gates de Go) + F2 (waveform con picos reales), sin tocar el motor ni `main`.
