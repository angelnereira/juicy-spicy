# Runbook M1 — juicy-spicy

Arranque, parada, puertos, troubleshooting y rollback del daemon `juicy-bridge`,
del servidor MCP y del script E2E. Todas las rutas son relativas a la raíz del repo
salvo indicación contraria.

## 1. Arranque

Prerrequisitos: Rust/Cargo con dependencias ya vendoreadas (se usa `--offline`),
Python 3.10+ (stdlib) y, solo para la UI, Flutter SDK.

```bash
cd /home/angel-nereira/Github-local-angelnereira/juicy-spicy

# 1) Verificación sintáctica del E2E (no arranca nada)
python3 -m py_compile scripts/e2e_m1.py

# 2) E2E completo: arranca el daemon, corre los casos, mata todo al final
python3 scripts/e2e_m1.py --port 8787

# 3) Arranque manual del daemon (para depuración)
cargo run -p juicy-bridge --offline -- --port 8787 --demo

# 4) Servidor MCP (JSON-RPC 2.0 por stdio, una petición por línea)
./target/debug/juicy-mcp
# si no está compilado:
cargo run -p juicy-mcp --offline

# 5) UI
cd apps/juicy_spicy_flutter && flutter pub get && flutter test && flutter run
```

El modo `--demo` usa el WAV de `assets/audio/demo.wav` y evita depender de un
dispositivo de audio real. `--port` permite levantar varias instancias sin
colisión (el script acepta el mismo flag).

## 2. Parada

- **E2E**: el propio script mata daemon y MCP en un `finally`; no hace falta
  intervención manual. Si se interrumpe con `Ctrl+C` mientras corre, el `finally`
  también se ejecuta en condiciones normales.
- **Daemon manual**: `Ctrl+C` en la terminal donde corre `cargo run`.
- **Si quedó huérfano**:

```bash
# Ver quién escucha antes de matar nada
ss -ltnp | grep ':8787' || true
# Solo si el PID confirmado corresponde al daemon juicy-bridge:
kill -TERM <PID>
# Escalada (último recurso):
kill -KILL <PID>
```

- **MCP**: se cierra al cerrar su stdin (EOF) o con `Ctrl+C`. Nunca dejar
  procesos `juicy-mcp` colgados antes de una nueva corrida.

## 3. Puertos y flujo

| Componente | Transporte | Dirección | Formato |
|---|---|---|---|
| `juicy-bridge` | TCP | `127.0.0.1:8787` (configurable) | una línea JSON por mensaje |
| `juicy-mcp` | stdio | stdin/stdout del proceso | una línea JSON-RPC 2.0 por mensaje |
| Flutter | — | proceso local | consume/expone el mismo contrato de estado |

El script correlaciona respuestas por campo `id`; los eventos
`{"event":"state_changed","state":{...}}` se cuentan pero no bloquean.
`stdout` del MCP está reservado al protocolo: cualquier log ahí rompe el E2E.

## 4. Troubleshooting

### 4.1 Puerto ocupado

Síntoma: el script falla en `SETUP/ARRANQUE` con `Address already in use`, o el
daemon muere antes de escuchar.

```bash
ss -ltnp | grep ':8787'
python3 scripts/e2e_m1.py --port 8788      # puerto alternativo
```

No matar un proceso ajeno sin confirmar su PID y procedencia.

### 4.2 `device busy` / error de audio

Síntoma: `stderr del daemon` muestra `Device or resource busy`, `ALSA lib` o
`cannot open audio device`.

- Confirmar que se pasó `--demo` (el E2E lo pasa siempre).
- Cerrar otras apps que tengan el dispositivo (otro DJ, navegador con micrófono).
- Verificar que `assets/audio/demo.wav` existe y es legible:
  `ls -l assets/audio/demo.wav`.
- No eliminar ni regenerar el WAV: forma parte de la evidencia del caso D6.

### 4.3 Daemon caído / no responde

Síntoma: `el daemon terminó con rc=... antes de abrir el puerto` o
`sin respuesta del daemon para id=...`.

1. Leer el bloque `stderr del daemon (tail)` que imprime el script.
2. Reproducir en primer plano:
   `cargo run -p juicy-bridge --offline -- --port 8787 --demo`.
3. Comprobar que los crates `juicy-audio` y `juicy-bridge` existen y están en
   `Cargo.toml` (el commit base `d8f28bd` solo dejó el scaffold; si faltan, el
   trabajo M1 de implementación aún no está integrado).
4. Verificar `cargo test --workspace --offline` antes de repetir el E2E.

### 4.4 MCP sin respuesta / JSON inválido

Síntoma: `MCP no respondió a ...` o `jsonrpc != '2.0'`.

- El MCP lee una petición por línea de **stdin** y escribe **una sola línea JSON**
  en stdout. Comprobar con:
  `printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' | ./target/debug/juicy-mcp`
- Si hay logs mezclados en stdout, es un bug de protocolo: bloquear con evidencia.
- El script prefiere el binario compilado; si está desactualizado, recompilar
  (`cargo build -p juicy-mcp --offline`) o borrar `target/debug/juicy-mcp`.

### 4.5 Fallo de un caso con `ok:false`

Leer el JSON impreso en la línea `evidencia:` del caso. `ok:false` con mensaje
sobre parámetros significa que el daemon no aceptó `deck`/`bpm`/`path` (ver
contrato en `docs/M1-verificacion.md`). No "arreglar" el test relajando
aserciones: se corrige la implementación o se acuerda el alias por escrito.

## 5. Rollback

Punto de restauración: commit `d8f28bd`. Antes de cualquier rollback, **guardar
el estado actual** para no perder evidencia:

```bash
cd /home/angel-nereira/Github-local-angelnereira/juicy-spicy
git status --short
git stash push -u -m "backup-pre-rollback-M1-$(date +%Y%m%d-%H%M%S)"

# Rollback solo de los artefactos M1 de QA (lo que produce este runbook):
git checkout d8f28bd -- scripts docs/M1-verificacion.md docs/runbook-m1.md

# Rollback completo del árbol de trabajo al scaffold (DESTRUCTIVO para cambios no committed):
git checkout d8f28bd -- .
```

Si se quiere conservar el historial en vez de reescribir el árbol:

```bash
git revert --no-commit <commit-del-cambio-M1>
git commit -m "revert: M1"
```

Recuperar el backup si el rollback fue prematuro:

```bash
git stash list
git stash pop stash@{0}
```

**Regla**: después de cualquier rollback, repetir `python3 -m py_compile
scripts/e2e_m1.py` y el E2E completo; un rollback sin verificación no cuenta como
recuperación (ADR-0023: ninguna fusión sin gates).

## 6. Escalado

- Fallo de protocolo/estado → bloquear con evidencia y escalar al arquitecto.
- Hallazgo de secreto en stdout/stderr/logs/diffs → incidente S-1/S-2, escalar a
  seguridad y rotación por humano; no se reporta el valor del secreto.
- Puerto o dispositivo ocupado por proceso ajeno → escalar a operaciones; no
  matar procesos de terceros.
