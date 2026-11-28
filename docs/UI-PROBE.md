# UI Probe — juicy-spicy (AT-SPI real + estado del daemon)

Prueba la app **de verdad**: abre la ventana ya instalada, recorre su árbol de
accesibilidad, pulsa los botones de play/pause mediante AT-SPI y comprueba el
cambio en el snapshot real del daemon `juicy-bridge`. No simula clics con Flutter
ni sustituye al daemon con un fake.

Este documento cubre **solo** dos artefactos nuevos:

- `scripts/ui_probe.py`
- `docs/UI-PROBE.md` (este archivo)

No modifica Rust, Dart, `Cargo.toml`, `pubspec.yaml`, `README.md` ni otros docs.

## 1. Fuentes verificadas (source_ids)

Fecha de corte: **2026-11-28**. Todo lo afirmado aquí se apoya en estas fuentes
revisadas en el repositorio; si el equipo cambia el contrato del daemon,
actualiza esta tabla antes de dar por cerrada una corrida.

| source_id | Fuente | Qué verifica |
|---|---|---|
| SRC-01 | `crates/juicy-bridge/tests/bridge_protocol.rs:50-64` | Protocolo TCP: petición `{"id":"1","method":"status","params":{}}`, respuesta `ok:true` con `result.product="juicy-spicy"` y `result.decks[0].id=1`. |
| SRC-02 | `crates/juicy-bridge/tests/bridge_protocol.rs:86-104` | `play` → `playing=true`, `pause` → `playing=false` en el snapshot. |
| SRC-03 | `crates/juicy-core/src/state.rs:23-35,88-95` | `DeckState` serializa `playing: bool`; el snapshot expone `decks`. |
| SRC-04 | `crates/juicy-bridge/src/main.rs:67-83,113-136` | El daemon siempre expone los decks 1 y 2 (`AppState::with_decks(2)`); con `--demo` ambos arrancan en `playing=true`: por eso el probe normaliza el estado antes de medir. |
| SRC-05 | `README.md:33-48` y `~/.local/bin/juicy-spicy` | El launcher abre la app y levanta el daemon con `--demo` si el puerto 8787 no responde. |
| SRC-06 | `apps/juicy_spicy_flutter/lib/services/bridge.dart:45-49,151-177` | La UI habla con el mismo daemon `127.0.0.1:8787` por JSON por línea; un clic de la UI produce un cambio observable por TCP. |
| SRC-07 | Verificación local `python3 -c "import gi; gi.require_version('Atspi','2.0'); from gi.repository import Atspi"` (2026-11-28) | AT-SPI 2.0 disponible; `Atspi.Accessible.do_action`, `get_n_actions`, `get_action_name` presentes. |
| SRC-08 | `apps/juicy_spicy_flutter/test/widget_test.dart:117-127` y `.../features/decks/deck_page.dart:197-231` | Hoy la UI usa keys de test (`play-1`, `bpm-slider-1`) y texto「Play」, **no** las etiquetas semánticas AT-SPI. Esas etiquetas son contrato nuevo del agente Flutter [SRC-08]. |

> Nota de alcance [SRC-08]: hasta que la UI publique las etiquetas, el probe
> reportará `S1` en FAIL o saldrá con exit 2 (semántica no expuesta). Eso es un
> hallazgo, no un fallo del probe.

## 2. Prerrequisitos

- Python 3.10+ con `gi` y `gir1.2-atspi-2.0` [SRC-07].
- Una sesión gráfica con bus accesible (AT-SPI). El probe usa `Atspi.get_desktop(0)`.
- App abierta: `~/.local/bin/juicy-spicy` [SRC-05].
- Daemon escuchando en `127.0.0.1:8787` (el launcher lo levanta con `--demo`) [SRC-01, SRC-05].
- La app debe publicar las etiquetas semánticas listadas en §4.

## 3. Cómo abrir la app y ejecutar el probe

```bash
cd /home/angel-nereira/Github-local-angelnereira/juicy-spicy

# 0) Verificación sintáctica (no arranca nada, no abre la app)
python3 -m py_compile scripts/ui_probe.py

# 1) Ayuda / flags
python3 scripts/ui_probe.py --help

# 2) Solo diagnóstico: imprime el árbol AT-SPI y qué etiquetas hay (sin clics)
python3 scripts/ui_probe.py --list-only

# 3) Prueba completa: clics AT-SPI + verificación contra el daemon
python3 scripts/ui_probe.py --host 127.0.0.1 --port 8787
```

Abrir la app (si no está corriendo):

```bash
~/.local/bin/juicy-spicy
```

El launcher instala/usa el binario en `~/.local/share/juicy-spicy/app` y lanza
`juicy-bridge --port 8787 --demo` si hace falta [SRC-05]. **Si se recompila la
UI, hay que reinstalar/relanzar ese binario antes de correr el probe**: el probe
prueba la ventana abierta, no el código fuente.

Opciones:

| Flag | Default | Uso |
|---|---|---|
| `--host` | `127.0.0.1` | Host del daemon a consultar [SRC-01]. |
| `--port` | `8787` | Puerto TCP del daemon [SRC-01, SRC-05]. |
| `--list-only` | off | Solo imprime árbol + etiquetas; no hace clics ni consulta al daemon. |
| `--settle` | `0.5` | Segundos de espera tras cada clic antes de leer el status. |

## 4. Etiquetas esperadas

El probe busca **por nombre exacto** (`node.get_name() == etiqueta`) dentro del
árbol de la ventana (profundidad ≤ 6) [SRC-07]. Si una etiqueta falta, imprime
nombres «parecidos» para ayudar a corregir el contrato.

Requeridas (su ausencia bloquea; `S1` en FAIL):

- `deck-1-play` → toggle del deck 1
- `deck-2-play` → toggle del deck 2
- `deck-1-bpm` → etiqueta de BPM del deck 1
- `deck-2-bpm` → etiqueta de BPM del deck 2
- `crossfader` → control de crossfader

Informativas (se reportan, no bloquean): `deck-1-track`, `deck-2-track`,
`bridge-status`, `load-demo`.

Los botones de play **deben comportarse como toggle**: un clic pone
`playing=true`, el segundo lo pone `false` [SRC-02]. Si el botón solo envía
`play` (como el `play-1` actual [SRC-08]), el segundo clic no cambiará el
estado y el caso fallará con evidencia: es un defecto del contrato de la UI.

## 5. Qué significa cada caso

| Caso | Acción | Criterio | Evidencia impresa |
|---|---|---|---|
| `S1 semántica: etiquetas requeridas` | `find_node` por nombre exacto | Las 5 etiquetas requeridas están presentes | encontradas / faltantes |
| `U1 deck-1-play: clic -> playing=true` | `do_action(0)` sobre el nodo + `status` TCP [SRC-01, SRC-07] | `result.decks[id=1].playing is True` | nodo AT-SPI, acción, status antes/después |
| `U2 deck-1-play: 2º clic -> playing=false` | segundo `do_action(0)` + `status` [SRC-02] | `playing is False` | ídem |
| `U3 deck-2-play: clic -> playing=true` | ídem para deck 2 | `decks[id=2].playing is True` | ídem |
| `U4 deck-2-play: 2º clic -> playing=false` | ídem para deck 2 | `playing is False` | ídem |

Antes de `U1`/`U3` hay un paso de **precondición** (no es un caso): como
`--demo` arranca los decks 1 y 2 en `playing=true` [SRC-04], el probe lee el
status y, si hace falta, pulsa una vez para dejar el deck en `false`. Así el primer clic
medido siempre puede ir a `true`. Si esa normalización falla, se reporta un
`[FAIL]` explícito con el status recibido.

### Códigos de salida

| Exit | Significado |
|---|---|
| `0` | Todos los casos PASS. |
| `1` | Al menos un caso FAIL (app y daemon accesibles; aserción incumplida). |
| `2` | Precondición rota: AT-SPI ausente, app no abierta, sin etiquetas, daemon caído o respuesta de status inválida. Se imprime `ERROR DE ENTORNO:` y **nunca un traceback**. |

El modo `--list-only` termina con exit 0 tras imprimir el árbol, aunque falten
etiquetas (es diagnóstico, no veredicto).

## 6. Troubleshooting

### 6.1 No aparece la app / `No hay ninguna aplicación con juicy_spicy...`

- Ejecuta `~/.local/bin/juicy-spicy` y espera a que la ventana aparezca [SRC-05].
- `wmctrl -l | grep -i juicy` para confirmar el título de la ventana.
- Si la app está en otra sesión/escritorio, el probe solo ve su propio
  `Atspi.get_desktop(0)`; abre la ventana en la sesión donde corres el probe.

### 6.2 Semántica desactivada / `ninguna etiqueta semántica esperada`

Síntoma: exit 2 y el árbol muestra nodos con nombres como「Play」「128 BPM」
pero no `deck-1-play` [SRC-08].

- Corre `python3 scripts/ui_probe.py --list-only` y compara la columna de
  nombres con §4. Las etiquetas «parecidas» que imprime el probe indican si es
  un cambio de nombre o una semántica no publicada.
- En Flutter, la semántica AT-SPI requiere que el binding publice nodos
  `Semantics` (por ejemplo con `Semantics(label: ...)` y asegurando el binding
  de semántica). Eso lo implementa el agente Flutter; **el probe no lo arregla**.
- Si el binario es anterior al cambio de Dart, reinstala/relanza la app [SRC-05].

### 6.3 Daemon caído / `daemon no disponible en 127.0.0.1:8787`

- `ss -ltnp | grep ':8787'` para ver si algo escucha.
- `~/.local/bin/juicy-spicy` levanta el daemon con `--demo` si el puerto está
  libre [SRC-05]; alternativamente:
  `cargo run -p juicy-bridge --offline -- --port 8787 --demo` [SRC-01].
- `tail -n 40 ~/.local/share/juicy-spicy/daemon.log` [SRC-05].

### 6.4 Puerto ocupado

- `ss -ltnp | grep ':8787'` y confirma el PID/procedencia antes de actuar.
- Usa `python3 scripts/ui_probe.py --port 8788` **y** arranca el daemon en ese
  mismo puerto (`juicy-bridge --port 8788 --demo`). La UI también debe apuntar
  a ese puerto [SRC-06]. No mates procesos de terceros.

### 6.5 `deck 2 inexistente en el daemon`

Síntoma: `U3`/`U4` en FAIL aunque `deck-2-play` exista en la UI. El daemon
actual publica siempre los decks 1 y 2 [SRC-04]; si `baseline decks=[...]` no
muestra el 2, el binario del daemon es anterior a ese cambio: recompílalo
(`cargo build -p juicy-bridge --offline`) y reinicia el launcher. Un botón sin
deck correspondiente es un defecto de integración UI↔daemon, no del probe.

### 6.6 `no se pudo normalizar ... ¿el botón es toggle?`

El daemon arranca en `playing=true` con `--demo` [SRC-04]. Si el clic no lo
lleva a `false`, el botón no es toggle [SRC-02, SRC-08]: ajusta la UI, no
relajes la aserción del probe.

### 6.7 AT-SPI no disponible

Síntoma: `ERROR DE ENTORNO: AT-SPI 2.0 no disponible...` [SRC-07].

```bash
python3 -c "import gi; gi.require_version('Atspi','2.0'); from gi.repository import Atspi"
```

En Debian/Ubuntu instalar `python3-gi` y `gir1.2-atspi-2.0`; verificar que la
variable `DBUS_SESSION_BUS_ADDRESS` apunte a la sesión gráfica.

## 7. Rollback

Los artefactos son **nuevos**; no tocan código existente. Para deshacer:

```bash
cd /home/angel-nereira/Github-local-angelnereira/juicy-spicy
git status --short                       # revisa primero: otros agentes pueden estar trabajando
rm scripts/ui_probe.py docs/UI-PROBE.md  # solo estos dos archivos
# si ya fueron commiteados en una rama kaizen/*:
git revert --no-commit <commit-del-probe>
```

**No** usar `git checkout .` ni `git reset --hard`: hay cambios concurrentes de
otros agentes en Rust/Dart y se perderían. Tras cualquier rollback, repetir
`python3 -m py_compile scripts/ui_probe.py` (si el script se conserva) y la
verificación correspondiente; ningún cambio se da por cerrado sin gates.

## 8. Reporte de hallazgos

Los `[FAIL]` con evidencia JSON son hallazgos de QA: se reportan por outbox
S-11 con `source_ids` (§1), observación → evidencia → impacto → propuesta →
pregunta. El probe **no** aprueba ni fusiona: solo verifica y reporta.
