# Paridad con Mixxx — matriz verificable (M3)

**Objetivo**: acercar `juicy-spicy` al comportamiento y al layout observados de
Mixxx (skin **LateNight**), sin copiar su código. Este documento es una matriz
de estado, **no** un acta de aprobación: ninguna fila se marca VERIFICADO sin un
comando ejecutado y su evidencia.

**Fecha de corte de las fuentes**: 2026-11-29.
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
| PAR-13 | `scripts/e2e_m3.py` (nuevo, M3) | Criterios ejecutables H1/H2 (hotcue), L1/L2 (loop), E1/E2 (efectos), R1 (grabación WAV), A1 (`get_analysis`). Escrito por QA, **no ejecutado**; test-first con `ok:false` visible si el método falta. |
| PAR-14 | `crates/juicy-bridge/src/main.rs:4-9,68-86` | El daemon siempre crea `AppState::with_decks(2)`; `--demo` precarga ambos decks (128/124 BPM). |
| PAR-15 | `apps/juicy_spicy_flutter/lib/features/library/local_library_page.dart:75,202` | UI de biblioteca local con ruta configurable e icono de búsqueda. |
| PAR-16 | `apps/juicy_spicy_flutter/lib/theme.dart:1-15` | Tema Material 3 oscuro con `seed` propio; **no** hay selector de skins. |
| PAR-17 | `docs/M2-verificacion.md:1-9,27-29` | E2E M2 **no ejecutado** por QA; solo `py_compile` y `--help` verificados. |
| PAR-18 | `crates/juicy-core/src/state.rs:93-271` y `crates/juicy-core/src/recording.rs:17` (árbol de trabajo concurrente del agente Rust, observado en lectura 2026-11-29) | El estado M3 ya define `hotcues` (8 pads), `loop` (`start`/`end` en cuadros), `effects` (`{effect,on,value,mode}` por deck) y `recording`; `JUICY_RECORDINGS_DIR` redirige el directorio. **Código en integración, sin ejecución**: no eleva ninguna fila a VERIFICADO. |

> Regla K-10: una fila con `source_id` de nivel I/S/N o sin evidencia de
> ejecución no se da por cerrada. PAR-12 es observación visual, no fuente de
> comportamiento interno de Mixxx.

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
| **Waveform (forma de onda)** | **EN PROGRESO** — widget `Waveform` con painter determinista y key `deck-N-waveform` en la UI [PAR-05]; los picos hoy son sintéticos, no del audio. `get_analysis` entra en M3 [PAR-10, PAR-13]. | `python3 scripts/e2e_m3.py --port 8790` → A1 PASS (`get_analysis` con `ok:true` y `result` con `bpm`/`energy`/`analysis`); la UI debe pasar a renderizar esos picos en vez de los sintéticos. | **P1** |
| **Jog (rueda / scratch)** | **EN PROGRESO** — `JogWheel` con key `deck-N-jog` y `onTap` → play/pause, cubierto por la base UI de M1 [PAR-05, PAR-06]. Sin drag/scratch ni freno vinilo. | Tap sobre `deck-1-jog` alterna `playing` en `status`; el drag mueve `position_frames` del deck (criterio aún sin caso ejecutado). | **P1** |
| **Hotcues (pads 1–8)** | **EN PROGRESO** — el estado ya define `hotcues` con 8 pads [PAR-18] y el método `hotcue` está en integración; casos test-first H1/H2 escritos y **no ejecutados** [PAR-13]. | `python3 scripts/e2e_m3.py --port 8790` → H1 PASS (guardar devuelve `ok:true` y la posición aparece en `status`) y H2 PASS (saltar mueve el cursor a esa posición con tolerancia). | **P1** |
| **Loops (IN/OUT, 1/2, 1/4, reloj)** | **EN PROGRESO** — el estado ya define `loop` con `start`/`end` en cuadros [PAR-18]; métodos `loop` / `loop_exit` en integración, casos L1/L2 escritos y **no ejecutados** [PAR-13]. | `loop` → `ok:true` y `status` con rango activo `start < end`; `loop_exit` → `ok:true` y el rango desaparece del snapshot. | **P1** |
| **Sync / quantize** | **VERIFICADO (sync + flag)** — `sync` en `dispatch` y `AppState::sync` [PAR-03]; flag `quantize` en `Settings` con valor por defecto `true` y test Rust [PAR-09, PAR-08]. El *align* cuantizado de cue/loop sigue **PENDIENTE**. | `sync` con `deck:1` devuelve `ok:true` e iguala el BPM al del otro deck (test en `bridge_protocol.rs`); `settings_get.quantize` es booleano. | **P0** |
| **Mixer: EQ / faders / VU / crossfader** | **EN PROGRESO** — EQ de 3 bandas, `gain`, `crossfader` y `cue` verificados en M1 [PAR-03, PAR-04, PAR-01]; **VU PENDIENTE** (el snapshot no expone nivel de señal). | `set_eq` / `set_gain` / `set_crossfader` devuelven `ok:true` y se reflejan en `status` (ya ejecutado en M1); para VU: `status` debe exponer un nivel por deck y la UI debe medirlo. | **P0** (mezcla) / **P2** (VU) |
| **Biblioteca y búsqueda** | **EN PROGRESO** — `library_scan` / `library_load` implementados con tests Rust [PAR-08, PAR-10] pero E2E M2 sin ejecutar [PAR-17]; la UI ya tiene campo `Search...` [PAR-15]. | `python3 scripts/e2e_m2.py --port 8788` → L1/L2 PASS (`demo.wav` encontrado con `bpm` numérico o `null`; cargo en deck 2); la búsqueda filtra por título/artista. | **P0** |
| **Efectos (FX1/FX2: filter, reverb, delay, beat FX)** | **EN PROGRESO** — el estado ya define `effects` por deck con `{effect,on,value,mode}` [PAR-18]; `set_effect` / `clear_effect` en integración M3, casos E1/E2 escritos y **no ejecutados** [PAR-13]. Beat FX **PENDIENTE** (reverb/echo/flanger ya están como variedades de `EffectKind` [PAR-18]). | `set_effect {"deck":1,"effect":"filter","on":true}` → `ok:true` y `status` muestra `filter` activo; `clear_effect` → `ok:true` y `filter` desaparece o queda `enabled:false`. | **P1** |
| **Samples (bancos de pads)** | **PENDIENTE** — no hay comando `sample_play` ni banco en el protocolo [PAR-07]. | `sample_play {"pad":1}` → `ok:true` y evento observable; pads fuera de rango → `ok:false` sin panic. | **P2** |
| **Grabación** | **EN PROGRESO** — `recording` en el estado y `JUICY_RECORDINGS_DIR` ya definidos [PAR-18]; `record_start` / `record_stop` en integración, caso R1 escrito y **no ejecutado** [PAR-13]. Broadcast sigue **PENDIENTE** [PAR-07]. | Tras `record_stop`, aparece un `.wav` nuevo en `JUICY_RECORDINGS_DIR` con cabecera `RIFF....WAVE` y tamaño ≥ 44 bytes; sin credenciales en logs. | **P1** |
| **MIDI DDJ-SB2** | **BLOQUEADO** — API base de puertos/listener/mapping [PAR-11], sin conexión al bridge; `CC 19` y `CC 51` observados sin control físico identificado. | Tabla CC/note ligada a cada control físico verificada con `aseqdump`; `juicy-midi` traducido a intents del daemon y caso de integración en verde. | **P1** |
| **Perfiles / preferencias** | **EN PROGRESO** — `settings_get` / `settings_set` y persistencia en `settings.json` con tests Rust [PAR-08, PAR-09]; E2E M2 sin ejecutar [PAR-17]. Perfiles múltiples **PENDIENTE**. | `python3 scripts/e2e_m2.py --port 8788` → S1/S2/S3 PASS (S3 reinicia el daemon y el ajuste sobrevive en disco). | **P1** |
| **Skins (LateNight, etc.)** | **PENDIENTE** — solo tema Material 3 oscuro con semilla propia [PAR-16]. LateNight se usó únicamente como referencia visual de layout [PAR-12]; no se copiaron sus recursos. | Selector de skin persistido en `Settings`; el layout resultante muestra 2 decks + mixer + biblioteca como en la referencia; cero archivos QML/PNG de Mixxx en el repo. | **P2** |
| **MVP completo** | **EN PROGRESO** — M1 verificado (10/10 PASS) [PAR-01]; M2 [PAR-17] y M3 [PAR-13] sin ejecutar por QA. | `e2e_m1.py` + `e2e_m2.py` + `e2e_m3.py` terminan con exit 0: **10/10 + 6/6 + 9/9 PASS**, con evidencia JSON registrada. | **P0** |

## Resumen de prioridades

| Prioridad | Funciones |
|---|---|
| **P0** | 2 decks; Sync/quantize; Mixer EQ/faders/crossfader; Biblioteca y búsqueda; MVP completo. (VU queda como P2 dentro de la fila de mixer.) |
| **P1** | Waveform; Jog; Hotcues; Loops; Efectos; Grabación; MIDI DDJ-SB2 (BLOQUEADO); Perfiles/preferencias. |
| **P2** | VU meters; Samples; Skins. |

## Verificación estática realizada por QA (sin daemon)

```bash
cd /home/angel-nereira/Github-local-angelnereira/juicy-spicy
python3 -m py_compile scripts/e2e_m3.py      # → OK, exit 0
python3 scripts/e2e_m3.py --help             # → exit 0, --port default 8790
```

Ejecución pendiente (la hace el coordinador tras integrar el código Rust):

```bash
python3 scripts/e2e_m3.py --port 8790; echo "exit=$?"
# exit 0 = 9/9 PASS; exit 1 = al menos un FAIL (con ok:false visible)
```

**Nota test-first**: si el agente Rust aún no añadió un método, el daemon
responde `{"ok":false,"error":"method desconocido: ..."}`. `scripts/e2e_m3.py`
marca ese caso como `[FAIL]` y deja la respuesta `ok:false` impresa como
evidencia; **no** lo omite ni lo cuenta como PASS. Hasta que esa ejecución
exista, las filas M3 de esta matriz permanecen **EN PROGRESO**.
