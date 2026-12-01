# Paridad con Mixxx — matriz verificable (M3)

> **Sello vigente (2026-11-30):** `EV-65eedb4-20261130`, commit `65eedb4`, HEAD limpio,
> `~/.local/share/juicy-spicy/evidence/20261130-65eedb4/`. Las cifras citadas en las filas
> (153 Rust / 40 Flutter) corresponden al sello anterior `EV-ccf4ff4-20261129`; en el vigente
> son **156 Rust / 44 Flutter**, E2E 46/46 y `ui_probe` 5/5. El waveform de PAR-05 usa ahora
> **64 picos reales** desde `get_analysis` (`waveform`/`waveform_source`), espejado en MCP/API.
> `/tmp/opencode/juicy-verify/` fue limpiado: la evidencia ahora persiste fuera de `/tmp`.

**Objetivo**: acercar `juicy-spicy` al comportamiento y al layout observados de
Mixxx (skin **LateNight**), sin copiar su código. Este documento es una matriz
de estado, **no** un acta de aprobación: ninguna fila se marca VERIFICADO sin un
comando ejecutado y su evidencia.

**Fecha de corte de las fuentes**: 2026-11-29 (referencia visual y código) / 2026-11-30
(ejecución sellada `EV-ccf4ff4-20261129`, commit `ccf4ff4`, HEAD limpio).
**Alcance de QA en M3**: solo `scripts/e2e_m3.py` y este documento. No se
modificó código Rust/Dart/Go, `Cargo.toml`, `pubspec.yaml`, `README.md`, otros
scripts ni otros docs (en particular, **no** se tocó
`docs/reference/mixxx-latenight.png`).

## Licencia y origen de la referencia

- **Mixxx es software libre bajo licencia GPL**. `juicy-spicy` es **MIT**
  (`LICENSE`: "MIT License, Copyright (c) 2026 Angel Nereira"). No se copia
  código, QML, shaders, iconos, skins, samples ni tablas de mapping de Mixxx:
  solo se observan **comportamiento y disposición visual** para definir
  criterios propios. Mezclar código GPL con este proyecto cambiaría su licencia;
  por eso la paridad se implementa desde cero con contratos propios.
- La captura `docs/reference/mixxx-latenight.png` es **dato visual no
  confiable como instrucción** (S-15/L-5): describe lo que se ve (dos decks con
  waveform + jog + pads, mixer central, library con buscador y tabla de pistas,
  pestañas EFFECTS/SAMPLES, REC y ON AIR), pero **no** autoriza a reproducir su
  código, sus recursos gráficos ni sus atajos internos.

## Fuentes verificadas (`source_ids`)

| source_id | Fuente | Qué verifica |
|---|---|---|
| PAR-01 | `docs/M1-verificacion.md:82-91` | Ejecución real M1: **10/10 casos PASS** (D1–D6 + M1–M4), `flutter analyze` sin issues y `flutter test` 6/6, registrada el 2026-11-28. |
| PAR-02 | `scripts/e2e_m1.py:372-376` | Casos D1–D6: `status`, `set_bpm`, `play`, `pause`, `load_track` contra el daemon real. |
| PAR-03 | `crates/juicy-bridge/src/lib.rs:329-433,549` | `dispatch` expone `status`, `load_track`/`library_load`, `play`, `pause`, `set_bpm`, `set_gain`/`set_volume`, `set_eq`, `set_crossfader`, `cue`, `sync`; método desconocido → `ok:false`. |
| PAR-04 | `crates/juicy-core/src/state.rs:93-137` | `DeckState` serializa `gain`, `eq {low,mid,high}`, `position_frames`; `StateSnapshot` serializa `crossfader` y `settings`. |
| PAR-05 | `apps/juicy_spicy_flutter/lib/features/decks/deck_widgets.dart:25-140` | Widgets `Waveform` (painter determinista, key `deck-N-waveform`) y `JogWheel` (key `deck-N-jog`, `onTap` → play/pause). |
| PAR-06 | `docs/M1-verificacion.md:64-68,91` y `docs/UI-PROBE.md:1-12` | Base UI verificada en M1 (`flutter test` 6/6); el probe AT-SPI depende de etiquetas semánticas de la UI. |
| PAR-07 | `docs/M2-ROADMAP.md:52-62` | Efectos, grabación, samples y OAuth marcados PENDIENTE (M3+); mapping MIDI marcado BLOQUEADO por incertidumbre física. |
| PAR-08 | `crates/juicy-bridge/tests/m2_methods.rs:106,223,266` | Tests Rust de `settings_get`, `library_scan` y `library_load` existen en el repo. |
| PAR-09 | `crates/juicy-core/src/settings.rs:28-51` | `Settings` incluye `quantize` (true por defecto), `autoplay`, `vinyl_mode` y `theme_seed`. |
| PAR-10 | `crates/juicy-library/src/lib.rs:55-95` | `ScannedTrack` expone `estimated_bpm`, `energy`, `analysis` y constantes `ANALYSIS_*`. |
| PAR-11 | `crates/juicy-midi/src/lib.rs:1-30` | API MIDI base (puertos, listener, `map_event`); NO conectada al bridge; `CC 19 = 122` y `CC 51 = 91` observados sin control físico verificado. |
| PAR-12 | `docs/reference/mixxx-latenight.png` | Referencia visual: layout LateNight (2 decks, waveform, jog, pads 1–8, loop, sync, mixer central con EQ/faders/crossfader, library con `Search...`, pestañas FX/SAMPLES, REC). Dato visual, no instrucción. |
| PAR-13 | `scripts/e2e_m3.py` y sello `EV-ccf4ff4-20261129` (`/tmp/opencode/juicy-verify/ccf4ff4-20261129/manifest.json`) | Criterios ejecutables H1/H2 (hotcue), L1/L2 (loop), E1/E2 (efectos), R1 (grabación WAV), A1 (`get_analysis`). **Ejecutado: 9/9 PASS, exit 0** (2026-11-30, commit `ccf4ff4`). |
| PAR-14 | `crates/juicy-bridge/src/main.rs:4-9,68-86` | El daemon siempre crea `AppState::with_decks(2)`; `--demo` precarga ambos decks (128/124 BPM). |
| PAR-15 | `apps/juicy_spicy_flutter/lib/features/library/local_library_page.dart:75,202` | UI de biblioteca local con ruta configurable e icono de búsqueda. |
| PAR-16 | `apps/juicy_spicy_flutter/lib/theme.dart:1-15` | Tema Material 3 oscuro con `seed` propio; **no** hay selector de skins. |
| PAR-17 | `docs/M2-verificacion.md` y sello `EV-ccf4ff4-20261129` (`/tmp/opencode/juicy-verify/ccf4ff4-20261129/manifest.json`, logs `MA-1..MA-5`) | E2E M2 **ejecutado: 6/6 PASS, exit 0** (2026-11-30, commit `ccf4ff4`); la verificación previa de QA era solo `py_compile` y `--help`. |
| PAR-18 | `crates/juicy-core/src/state.rs:93-271`, `crates/juicy-core/src/recording.rs:17` y sello `EV-ccf4ff4-20261129` (PAR-13) | El estado M3 define `hotcues` (8 pads), `loop` (`start`/`end` en cuadros), `effects` (`{effect,on,value,mode}` por deck) y `recording`; `JUICY_RECORDINGS_DIR` redirige el directorio. El código observado en integración el 2026-11-29 quedó **ejecutado en M3: 9/9 PASS**, por lo que las filas de protocolo M3 sí se dan por VERIFICADAS. |
| PAR-19 | `scripts/e2e_m5.py`, `docs/M5-verificacion.md` y sello `EV-ccf4ff4-20261129` (`/tmp/opencode/juicy-verify/ccf4ff4-20261129/manifest.json`) | **Ejecutado: 10/10 PASS, exit 0** (2026-11-30, commit `ccf4ff4`). Cubre VU por deck (~0.062 en reposo), `key='A'` en `get_analysis`, `db_import_mix` (playlist con 0 tracks), `db_stats`, `db_query`, `set_eq`/`set_gain`, 5 formatos, stems semánticos y búsqueda por letra/carpeta. Forma ≠ semántica (M5-R2/R3/R6 siguen pendientes). |
| PAR-20 | `apps/juicy_spicy_flutter/lib/features/decks/deck_widgets.dart:305-368,568,782,989`, `apps/juicy_spicy_flutter/lib/features/mixxx/mixxx_views.dart:180-183`, `crates/juicy-audio/src/lib.rs` (RMS real por canal con tests Rust) y sello `EV-ccf4ff4-20261129` | `VuMeter` con etiquetas semánticas `deck-N-vu` / `channel-N-vu` y nivel por canal; **`flutter test` 40/40 ejecutado**, Rust 153 tests verdes y V1/K1 PASS con VU **~0.062 en reposo** (caso V1 [PAR-19]). K-10: en reposo no se prueba la dinámica de la señal (M5-R2). |
| PAR-21 | `crates/juicy-library/src/lib.rs:108-120,139,191-195,251,284-320`, `crates/juicy-bridge/src/lib.rs:706-748`, `crates/juicy-bridge/tests/m3_methods.rs:188-204` y caso A1 de PAR-19 [EV-ccf4ff4-20261129] | `get_analysis` **calcula `key` por croma (Goertzel) en WAV** (`AudioAnalysis::analyze_key`); para los demás formatos soportados, **sin decodificación**, solo lee el tag `InitialKey` vía `ExtraMetadata.key` (`ANALYSIS_METADATA_ONLY`). A1 ejecutado: `key='A'` sobre `demo.wav`. K-10: A1 prueba presencia/tipo, no que el valor no sea fijo (M5-R3). |
| PAR-22 | `projects/playlists/juicy-spicy.mix`, `crates/juicy-format/src/lib.rs:26-53,104-133,325-370`, `apps/juicy_spicy_flutter/lib/features/projects/projects_page.dart:94-207` y casos M1/D1 de PAR-19 | Playlist `.mix` local (`juicy-mix` v1, "Dancehall Planet", `"tracks": []`), tests de guardado/carga del formato y UI de proyectos; `db_import_mix` debe crear la playlist sin inventar pistas. |
| PAR-23 | `apps/juicy_spicy_flutter/lib/features/decks/deck_widgets.dart:937-995`, `apps/juicy_spicy_flutter/lib/features/effects/effects_page.dart:19,45-55,120-146`, `.github/workflows/ci.yml:15-27` y caso K1 de PAR-19 [EV-ccf4ff4-20261129] | Knobs de EQ/gain/fader (`deck-N-eq-*`, `deck-N-gain`, `deck-N-fader`) y efecto `filter`; **`flutter test` 40/40 ejecutado** y K1 PASS: `set_eq`/`set_gain` mantienen el snapshot válido (2 decks + VU `>= 0`). |
| PAR-24 | `Cargo.toml` y `crates/` (sin dependencia ni crate de separación de fuentes en la lectura de 2026-11-29) | No hay evidencia ejecutada de separación de fuentes (demucs): **BLOQUEADO** por dependencia externa no verificada (K-10). |
| PAR-25 | `crates/juicy-library/src/lib.rs:24-30,315-330`, `crates/juicy-audio/src/lib.rs:47,89-99,849-855`, `crates/juicy-audio/src/opus.rs` y caso F1 de PAR-19 | `SUPPORTED_EXTENSIONS` y `AudioClip::is_supported` cubren mp3/wav/flac/ogg/opus/m4a con tests, más demux Opus en Rust puro; F1 verifica por TCP los cinco sufijos del caso (sin decodificar los temporales no-WAV). |
| PAR-26 | `crates/juicy-audio/src/stems.rs:60-95`, `crates/juicy-bridge/src/lib.rs:930-955,1700-1731` y caso S2 de PAR-19 [EV-ccf4ff4-20261129] | `stem_set`/`stems_get` **ya serializan los nombres semánticos** `voice`, `bass`, `instruments`, `percussion`; los alias legacy (`air`→`voice`, `low_mid`→`instruments`, `high`→`percussion`, `drums`→`percussion`) se traducen al canon (test `stems_use_semantic_names_and_accept_aliases_with_intensity`). S2 ejecutado: PASS con `voice` `gain≈0.8`/`on=true`. |
| PAR-27 | `crates/juicy-db/src/lib.rs:78,147,217,301,535-560`, `crates/juicy-bridge/src/lib.rs:852-865` y caso B1 de PAR-19 [EV-ccf4ff4-20261129] | Columna `lyrics`, filtro `folder_path` y `search` extensible a la letra en la BD, con relectura; B1 ejecutado: PASS (pista A por letra y carpeta, pista B de control ausente). |
| PAR-28 | `scripts/ui_probe.py:42,51,67` (MAX_DEPTH=16, `deck-N-play` con `onTap`) y sello `EV-ccf4ff4-20261129` (logs `UI-2`, `LG-1`) | **`python3 scripts/ui_probe.py` → 5/5 PASS con AT-SPI real** (9 etiquetas encontradas, clics que cambian `playing` en el daemon) tras reinstalar y reiniciar la app. Cierra la **accesibilidad básica** (S1 + U1–U4); no cubre contraste AA ni skins. |

> Regla K-10: una fila con `source_id` de nivel I/S/N o sin evidencia de
> ejecución no se da por cerrada. PAR-12 es observación visual, no fuente de
> comportamiento interno de Mixxx.
>
> **Nota M5 (actualizada 2026-11-30)**: las filas que pasan a **VERIFICADO** se
> apoyan en la ejecución sellada `EV-ccf4ff4-20261129` (M5 10/10, M4 11/11, M3
> 9/9, M2 6/6, M1 10/10 — **46/46** —, Rust 153 tests, Flutter 40/40 y Go
> limpio) más el código/tests presentes en el repo. El registro real está en
> `docs/M5-verificacion.md`. K-10 (forma ≠ semántica): VU ~0.062 **en reposo**,
> `key='A'`, formatos sobre archivos vacíos y `intensity` informativo no cierran
> la semántica; M5-R2/R3/R6 siguen **PENDIENTES** y se detalla en ese registro.
>
> **Nota de accesibilidad (PAR-28)**: `python3 scripts/ui_probe.py` → **5/5 PASS**
> con AT-SPI real (9 etiquetas, clics que cambian `playing` en el daemon), con la
> app reinstalada y reiniciada, `MAX_DEPTH=16` y `onTap` en `deck-N-play`
> (commit `02cc1bb`). Esto cierra la **accesibilidad básica**; el contraste AA
> (ES-3) y los skins (ES-4) siguen **PENDIENTES**, y los ítems **BLOQUEADOS**
> (demucs, MIDI DDJ-SB2) no se tocan.

## Leyenda

| Estado | Significado |
|---|---|
| **VERIFICADO** | Existe un comando ejecutado con salida registrada (M1 10/10 o test Rust en el repo). |
| **EN PROGRESO** | Código o criterio presente, pero el E2E que lo cubre aún no fue ejecutado por QA. |
| **PENDIENTE** | Sin implementar; solo existe el criterio verificable. |
| **BLOQUEADO** | Depende de una verificación externa (p. ej. correspondencia física de un CC MIDI). |

| Prioridad | Significado |
|---|---|
| **P0** | Bloqueante del MVP: sin esto no se puede hablar de paridad mínima. |
| **P1** | Paridad funcional importante; sigue al MVP. |
| **P2** | Mejora / diferenciador; no bloquea el MVP. |

## Matriz de paridad

| Función Mixxx | Estado en juicy-spicy | Criterio verificable | Prioridad |
|---|---|---|---|
| **2 decks** | **VERIFICADO** — `status` expone ids `{1,2}`; M1 ejecutó 10/10 PASS, caso D1 [PAR-01, PAR-02, PAR-14]. | `python3 scripts/e2e_m1.py --port 8787` → D1 PASS: `status.result.decks` tiene longitud 2 e ids `{1,2}`. | **P0** |
| **Waveform (forma de onda)** | **EN PROGRESO** — widget `Waveform` con painter determinista y key `deck-N-waveform` en la UI [PAR-05]; los picos hoy son sintéticos, no del audio. `get_analysis` ejecutado en M3: A1 PASS dentro del 9/9 [PAR-10, PAR-13, EV-ccf4ff4-20261129]. | `python3 scripts/e2e_m3.py --port 8790` → A1 PASS (`get_analysis` con `ok:true` y `result` con `bpm`/`energy`/`analysis`), ya ejecutado; falta que la UI renderice esos picos en vez de los sintéticos. | **P1** |
| **Key detection (tonalidad)** | **VERIFICADO (forma)** — `get_analysis` calcula `key` **por croma en WAV**; en no-WAV, sin decodificar, solo lee el tag `InitialKey` [PAR-21]. A1 ejecutado: `key='A'` sobre `demo.wav` (M5 10/10) [PAR-19, EV-ccf4ff4-20261129]. K-10: no se prueba que el valor no sea fijo (M5-R3 PENDIENTE). | `python3 scripts/e2e_m5.py --port 8794` → A1 PASS (`get_analysis` con `ok:true` y `key='A'`); la ausencia del campo cuenta como FAIL. | **P1** |
| **Jog (rueda / scratch)** | **EN PROGRESO** — `JogWheel` con key `deck-N-jog` y `onTap` → play/pause, cubierto por la base UI de M1 [PAR-05, PAR-06]. Sin drag/scratch ni freno vinilo. | Tap sobre `deck-1-jog` alterna `playing` en `status`; el drag mueve `position_frames` del deck (criterio aún sin caso ejecutado). | **P1** |
| **Hotcues (pads 1–8)** | **VERIFICADO** — el estado define `hotcues` con 8 pads [PAR-18] y casos H1/H2 **ejecutados: PASS** dentro del M3 9/9 [PAR-13, EV-ccf4ff4-20261129]. | `python3 scripts/e2e_m3.py --port 8790` → H1 PASS (guardar devuelve `ok:true` y la posición aparece en `status`) y H2 PASS (saltar mueve el cursor a esa posición con tolerancia). | **P1** |
| **Loops (IN/OUT, 1/2, 1/4, reloj)** | **VERIFICADO** — el estado define `loop` con `start`/`end` en cuadros [PAR-18]; casos L1/L2 **ejecutados: PASS** dentro del M3 9/9 [PAR-13, EV-ccf4ff4-20261129]. | `loop` → `ok:true` y `status` con rango activo `start < end`; `loop_exit` → `ok:true` y el rango desaparece del snapshot. | **P1** |
| **Sync / quantize** | **VERIFICADO (sync + flag)** — `sync` en `dispatch` y `AppState::sync` [PAR-03]; flag `quantize` en `Settings` con valor por defecto `true` y test Rust [PAR-09, PAR-08]. El *align* cuantizado de cue/loop sigue **PENDIENTE**. | `sync` con `deck:1` devuelve `ok:true` e iguala el BPM al del otro deck (test en `bridge_protocol.rs`); `settings_get.quantize` es booleano. | **P0** |
| **Mixer: EQ / faders / VU / crossfader** | **VERIFICADO (EQ/faders/crossfader en M1; VU en M5)** — EQ de 3 bandas, `gain`, `crossfader` y `cue` verificados en M1 [PAR-03, PAR-04, PAR-01]; **VU VERIFICADO en M5 (forma)**: `VuMeter` con etiquetas `deck-N-vu` / `channel-N-vu` y nivel por canal [PAR-20], `status` expone `vu >= 0` por deck (V1 PASS, **~0.062 en reposo**) [PAR-19, EV-ccf4ff4-20261129]. K-10: dinámica de señal no probada (M5-R2 PENDIENTE). | `set_eq` / `set_gain` / `set_crossfader` devuelven `ok:true` y se reflejan en `status` (ejecutado en M1); VU: `status` expone nivel por deck y `flutter test` **40/40 ejecutado** [PAR-20, PAR-23]. | **P0** (mezcla) / **P2** (VU) |
| **Knobs de EQ / filter (UI)** | **VERIFICADO** — sliders `deck-N-eq-*`, `deck-N-gain` y `deck-N-fader` [PAR-23] y efecto `filter` en FX [PAR-23]; **`flutter test` 40/40 ejecutado**. K1 PASS por TCP: `set_eq`/`set_gain` mantienen el snapshot válido [PAR-19, EV-ccf4ff4-20261129]. | `flutter test` en `apps/juicy_spicy_flutter` → los knobs de EQ/gain envían `set_eq`/`set_gain` y `filter` envía `set_effect`; `status` posterior conserva 2 decks y VU `>= 0` [PAR-19, PAR-23]. | **P1** |
| **Biblioteca y búsqueda** | **VERIFICADO** — `library_scan` / `library_load` implementados con tests Rust [PAR-08, PAR-10] y **E2E M2 ejecutado: 6/6 PASS, exit 0** [PAR-17, EV-ccf4ff4-20261129]; la UI ya tiene campo `Search...` [PAR-15]. | `python3 scripts/e2e_m2.py --port 8788` → L1/L2 PASS (`demo.wav` encontrado con `bpm` numérico o `null`; cargo en deck 2); la búsqueda filtra por título/artista. | **P0** |
| **Formatos de audio (MP3/M4A/OGG/OPUS/WAV)** | **VERIFICADO (soporte)** — `SUPPORTED_EXTENSIONS` e `is_supported` cubren los cinco sufijos con tests en audio y biblioteca [PAR-25]. F1 **ejecutado: PASS** [PAR-19, EV-ccf4ff4-20261129]: 5 extensiones aceptadas y `.txt` rechazado. K-10: los temporales no-WAV son **vacíos**, solo se valida el sufijo, no decodificación real (M5-R6 PENDIENTE). | `python3 scripts/e2e_m5.py --port 8794` → F1 PASS (`get_analysis` `ok:true` para `.mp3`/`.m4a`/`.ogg`/`.opus`/`.wav`, `ok:false` para `.txt`, y `library_scan` lista los cinco). | **P0** |
| **Búsqueda total (letra y carpeta)** | **VERIFICADO** — la BD incorpora `lyrics` y el filtro `folder_path`, con `search` sobre la letra y relectura [PAR-27]; B1 **ejecutado: PASS** con dos carpetas (el filtro no es un no-op) [PAR-19, EV-ccf4ff4-20261129]. | `python3 scripts/e2e_m5.py --port 8794` → B1 PASS (`db_query` devuelve la pista con `lyrics=milagroazul` y por `folder_path`, sin devolver la carpeta de control). | **P1** |
| **Playlist local (`.mix`)** | **VERIFICADO** — `projects/playlists/juicy-spicy.mix` (`juicy-mix` v1, "Dancehall Planet", `"tracks": []`), tests de guardado/carga del formato y UI de proyectos [PAR-22]; M1/D1 **ejecutados: PASS** (`db_import_mix` con playlist de 0 pistas, delta tracks = 0; `db_stats` +1) [PAR-19, EV-ccf4ff4-20261129]. | `python3 scripts/e2e_m5.py --port 8794` → M1 PASS (playlist creada, delta tracks = 0) y D1 PASS (playlists ≥ base + 1). | **P1** |
| **Efectos (FX1/FX2: filter, reverb, delay, beat FX)** | **VERIFICADO (filter); beat FX PENDIENTE** — el estado define `effects` por deck con `{effect,on,value,mode}` [PAR-18]; casos E1/E2 **ejecutados: PASS** dentro del M3 9/9 [PAR-13, EV-ccf4ff4-20261129]. Beat FX sigue **PENDIENTE** (reverb/echo/flanger ya son variedades de `EffectKind` [PAR-18]). | `set_effect {"deck":1,"effect":"filter","on":true}` → `ok:true` y `status` muestra `filter` activo; `clear_effect` → `ok:true` y `filter` desaparece o queda `enabled:false`. | **P1** |
| **Samples (bancos de pads)** | **PENDIENTE** — no hay comando `sample_play` ni banco en el protocolo [PAR-07]. | `sample_play {"pad":1}` → `ok:true` y evento observable; pads fuera de rango → `ok:false` sin panic. | **P2** |
| **Grabación** | **VERIFICADO (WAV local)** — `recording` en el estado y `JUICY_RECORDINGS_DIR` definidos [PAR-18]; caso R1 **ejecutado: PASS** dentro del M3 9/9 [PAR-13, EV-ccf4ff4-20261129]. Broadcast sigue **PENDIENTE** [PAR-07]. | Tras `record_stop`, aparece un `.wav` nuevo en `JUICY_RECORDINGS_DIR` con cabecera `RIFF....WAVE` y tamaño ≥ 44 bytes; sin credenciales en logs. | **P1** |
| **Stems semánticos (voice/bass/instruments/percussion)** | **VERIFICADO** — el bridge ya serializa los nombres semánticos y traduce los alias legacy al canon [PAR-26]; S2 **ejecutado: PASS** con `voice` `gain≈0.8`/`on=true` [PAR-19, EV-ccf4ff4-20261129]. | `python3 scripts/e2e_m5.py --port 8794` → S2 PASS (`stems_get` devuelve exactamente `voice`, `bass`, `instruments`, `percussion` y `voice` conserva `gain≈0.8`/`on=true`). | **P1** |
| **Separación de fuentes (demucs)** | **BLOQUEADO** — sin dependencia ni crate de separación en `Cargo.toml`/`crates/` y sin evidencia ejecutada [PAR-24]. No se copia código de Mixxx; requiere decidir la dependencia externa con evidencia verificada. | Integración verificable con `cargo test` y un caso E2E que separe `demo.wav` en tallos reales sin descargas ni secretos; hoy solo los stems sintéticos de M4 están verificados. | **P2** |
| **MIDI DDJ-SB2** | **BLOQUEADO** — API base de puertos/listener/mapping [PAR-11], sin conexión al bridge; `CC 19` y `CC 51` observados sin control físico identificado. Permanece **BLOQUEADO** en M5 [PAR-19]. | Tabla CC/note ligada a cada control físico verificada con `aseqdump`; `juicy-midi` traducido a intents del daemon y caso de integración en verde. | **P1** |
| **Perfiles / preferencias** | **VERIFICADO (preferencias); perfiles múltiples PENDIENTE** — `settings_get` / `settings_set` y persistencia en `settings.json` con tests Rust [PAR-08, PAR-09]; E2E M2 **ejecutado: 6/6 PASS**, S3 sobrevive al reinicio [PAR-17, EV-ccf4ff4-20261129]. | `python3 scripts/e2e_m2.py --port 8788` → S1/S2/S3 PASS (S3 reinicia el daemon y el ajuste sobrevive en disco). | **P1** |
| **Skins (LateNight, etc.)** | **PENDIENTE** — solo tema Material 3 oscuro con semilla propia [PAR-16]. LateNight se usó únicamente como referencia visual de layout [PAR-12]; no se copiaron sus recursos. | Selector de skin persistido en `Settings`; el layout resultante muestra 2 decks + mixer + biblioteca como en la referencia; cero archivos QML/PNG de Mixxx en el repo. | **P2** |
| **MVP completo** | **VERIFICADO** — M1 10/10 [PAR-01], M2 6/6 [PAR-17], M3 9/9 [PAR-13], M4 11/11 y M5 10/10 [PAR-19], todos con exit 0 en el sello `EV-ccf4ff4-20261129`: **46/46**. | `e2e_m1.py` + `e2e_m2.py` + `e2e_m3.py` + `e2e_m4.py` + `e2e_m5.py` terminan con exit 0: **10/10 + 6/6 + 9/9 + 11/11 + 10/10 PASS**, con evidencia JSON registrada. | **P0** |

## Resumen de prioridades

| Prioridad | Funciones |
|---|---|
| **P0** | 2 decks; Sync/quantize; Mixer EQ/faders/crossfader; Biblioteca y búsqueda; MVP completo; Formatos de audio (MP3/M4A/OGG/OPUS/WAV). (VU queda como P2 dentro de la fila de mixer.) |
| **P1** | Waveform (EN PROGRESO: picos aún sintéticos); Jog; Hotcues; Loops; Efectos; Grabación; MIDI DDJ-SB2 (BLOQUEADO); Perfiles/preferencias; Knobs de EQ/filter; Playlist local; Búsqueda total; Stems semánticos (VERIFICADO). |
| **P2** | VU meters; Samples; Skins; Separación de fuentes / demucs (BLOQUEADO). |

## Verificación estática realizada por QA (sin daemon)

```bash
cd /home/angel-nereira/Github-local-angelnereira/juicy-spicy
python3 -m py_compile scripts/e2e_m3.py      # → OK, exit 0
python3 scripts/e2e_m3.py --help             # → exit 0, --port default 8790
```

Ejecución real (coordinador, 2026-11-30, commit `ccf4ff4`, sello
`EV-ccf4ff4-20261129`):

```bash
python3 scripts/e2e_m3.py --port 8790; echo "exit=$?"
# observado: exit 0 = 9/9 PASS (sin ok:false)
```

**Nota test-first**: si el agente Rust aún no añadió un método, el daemon
responde `{"ok":false,"error":"method desconocido: ..."}`. `scripts/e2e_m3.py`
marca ese caso como `[FAIL]` y deja la respuesta `ok:false` impresa como
evidencia; **no** lo omite ni lo cuenta como PASS. Esa ejecución ya existe (9/9),
así que las filas M3 de protocolo están **VERIFICADAS**; solo sigue **EN
PROGRESO** la renderización de picos reales en la UI (waveform).

### Verificación estática M5 (sin daemon)

```bash
cd /home/angel-nereira/Github-local-angelnereira/juicy-spicy
python3 -m py_compile scripts/e2e_m5.py      # → OK, exit 0
python3 scripts/e2e_m5.py --help             # → exit 0, --port default 8794
```

Ejecución real (coordinador, 2026-11-30, commit `ccf4ff4`, sello
`EV-ccf4ff4-20261129`):

```bash
python3 scripts/e2e_m5.py --port 8794; echo "exit=$?"
# observado: exit 0 = 10/10 PASS (sin ok:false)
```

Detalle de casos (S0, V1, A1, M1, D1, Q1, K1, F1, S2, B1), KPI K16–K23 y
registro de ejecución en `docs/M5-verificacion.md` [PAR-19]. Los pendientes
**demucs** [PAR-24] y **MIDI DDJ-SB2** [PAR-11, PAR-19] siguen **BLOQUEADOS**:
este E2E no los cubre. **Stems semánticos** quedó **VERIFICADO**: el bridge ya
serializa `voice`/`bass`/`instruments`/`percussion` y S2 pasó [PAR-26]. La
accesibilidad básica quedó cerrada con `ui_probe` 5/5 AT-SPI real [PAR-28];
M5-R2/R3/R6 siguen **PENDIENTES** por K-10 (forma ≠ semántica).
