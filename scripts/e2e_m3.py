#!/usr/bin/env python3
"""E2E de la milestone M3 (juicy-spicy). Solo Python stdlib.

Arranca el daemon `juicy-bridge` (JSON por línea sobre TCP) y comprueba, por el
mismo puente, los métodos nuevos que añade el agente Rust en M3:

    hotcue         guarda y salta a un punto de la pista
    loop / loop_exit   crea y cierra un rango de bucle
    set_effect / clear_effect   activa y limpia el filtro de un deck
    record_start / record_stop  escriben un WAV en JUICY_RECORDINGS_DIR
    get_analysis   responde con el análisis de un archivo/deck

Contrato esperado (formas canónicas; el script acepta alias razonables):

    {"method":"hotcue",       "params":{"deck":1,"index":1,"action":"set",
                                         "position_frames":44100}}
    {"method":"hotcue",       "params":{"deck":1,"index":1,"action":"jump"}}
    {"method":"loop",         "params":{"deck":1,"start":0.5,"end":2.5}}
    {"method":"loop_exit",    "params":{"deck":1}}
    {"method":"set_effect",   "params":{"deck":1,"effect":"filter","on":true}}
    {"method":"clear_effect", "params":{"deck":1,"effect":"filter"}}
    {"method":"record_start", "params":{}}
    {"method":"record_stop",  "params":{}}
    {"method":"get_analysis", "params":{"path":"assets/audio/demo.wav"}}

Cada caso exige `ok:true` Y un efecto observable en `status` (o un archivo WAV
real en disco). Si un método aún no existe, el daemon responde
`{"ok":false,"error":"method desconocido: ..."}`; el caso se marca **FAIL** y
esa respuesta `ok:false` queda visible como evidencia. No se salta ningún caso
(test-first).

Uso:
    python3 scripts/e2e_m3.py [--port 8790] [--daemon-timeout 30]

Salida: `[PASS]`/`[FAIL]` por caso con el JSON recibido como evidencia.
Exit code 0 solo si TODOS los casos pasan. El daemon se mata en `finally`.
El entorno del daemon se aísla con `JUICY_CONFIG_DIR` y `JUICY_RECORDINGS_DIR`
apuntando a directorios temporales que se borran al final. No imprime secretos:
solo JSON de estado, rutas de assets y rutas temporales.

La ejecución real la hace el coordinador tras integrar M3; este script fue
escrito por QA y NO fue ejecutado contra el daemon. Ver docs/PARIDAD-MIXXX.md.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from collections import deque
from pathlib import Path
from typing import Any, Callable, Iterator

# La raíz del repo es el padre de scripts/ (funciona desde cualquier cwd).
REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_PORT = 8790          # distinto de M1 (8787) y M2 (8788)
DEFAULT_DAEMON_TIMEOUT = 30.0
READ_TIMEOUT = 5.0
EVIDENCE_MAX_CHARS = 1800
HOST = "127.0.0.1"

DECK_ID = 1
CURSOR_ALIASES = ("position_frames", "position", "cursor", "playhead_frames")
HOTCUE_INDEX = 1
HOTCUE_POSITION_FRAMES = 44100
LOOP_START_SEC = 0.5
LOOP_END_SEC = 2.5
RECORD_WAIT_SEC = 1.0
UNKNOWN_MARKERS = ("desconocido", "unknown method", "not found", "no such method")
MISSING = object()

# Aislamiento: el backend honra JUICY_CONFIG_DIR (settings.json) y el agente
# Rust escribe las grabaciones en JUICY_RECORDINGS_DIR.
CONFIG_ENV_VAR = "JUICY_CONFIG_DIR"
RECORDINGS_ENV_VAR = "JUICY_RECORDINGS_DIR"


# --------------------------------------------------------------------------- #
# Utilidades de evidencia (mismo estilo que e2e_m1.py / e2e_m2.py)
# --------------------------------------------------------------------------- #
class CaseFailure(AssertionError):
    """Fallo de un caso con el payload recibido adjunto como evidencia."""

    def __init__(self, message: str, evidence: Any = None) -> None:
        super().__init__(message)
        self.evidence = evidence


def check(condition: bool, message: str, evidence: Any = None) -> None:
    if not condition:
        raise CaseFailure(message, evidence)


def fmt_evidence(value: Any) -> str:
    try:
        text = json.dumps(value, ensure_ascii=False, sort_keys=True, default=str)
    except (TypeError, ValueError):
        text = str(value)
    if len(text) > EVIDENCE_MAX_CHARS:
        text = text[:EVIDENCE_MAX_CHARS] + "…"
    return text


def is_number(value: Any) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def close(a: float, b: float, tol: float) -> bool:
    return abs(float(a) - float(b)) <= tol


class TailBuffer:
    """Acumula las últimas líneas de un stream sin bloquear al productor."""

    def __init__(self, maxlen: int = 200) -> None:
        self._lines: deque[str] = deque(maxlen=maxlen)
        self._lock = threading.Lock()

    def append_line(self, line: bytes | str) -> None:
        if isinstance(line, bytes):
            line = line.decode("utf-8", "replace")
        with self._lock:
            self._lines.append(line.rstrip("\r\n"))

    def tail(self, n: int = 15) -> str:
        with self._lock:
            lines = list(self._lines)[-n:]
        return "\n".join(lines) if lines else "(sin salida)"


def pump(stream: Any, buffer: TailBuffer) -> None:
    """Drena un pipe en segundo plano para evitar deadlock por buffer lleno."""
    try:
        for raw in iter(stream.readline, b""):
            buffer.append_line(raw)
    except Exception:  # el pipe se cierra al terminar el proceso
        pass


def terminate_process(proc: subprocess.Popen | None) -> None:
    if proc is None or proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=5)


class Report:
    def __init__(self) -> None:
        self.cases: list[tuple[str, bool, Any, str]] = []

    def case(self, name: str, fn: Callable[[], tuple[Any, str]]) -> None:
        evidence: Any = None
        try:
            evidence, detail = fn()
            status = "PASS"
        except CaseFailure as exc:
            evidence = exc.evidence
            detail = str(exc)
            status = "FAIL"
        except Exception as exc:  # noqa: BLE001 - cualquier fallo cuenta como FAIL
            detail = f"{type(exc).__name__}: {exc}"
            status = "FAIL"
        self.cases.append((name, status == "PASS", evidence, detail))
        print(f"[{status}] {name} — {detail}")
        print(f"       evidencia: {fmt_evidence(evidence)}")

    def add_setup_failure(self, detail: str) -> None:
        self.cases.append(("SETUP/ARRANQUE", False, None, detail))
        print(f"[FAIL] SETUP/ARRANQUE — {detail}")

    @property
    def ok(self) -> bool:
        return bool(self.cases) and all(passed for _, passed, _, _ in self.cases)

    def summary(self) -> str:
        total = len(self.cases)
        passed = sum(1 for _, p, _, _ in self.cases if p)
        return f"{passed}/{total} casos PASS"


# --------------------------------------------------------------------------- #
# Cliente JSON-por-línea del daemon (idéntico al de e2e_m1.py / e2e_m2.py)
# --------------------------------------------------------------------------- #
class JsonLineSocket:
    def __init__(self, host: str, port: int, read_timeout: float = READ_TIMEOUT) -> None:
        self.sock = socket.create_connection((host, port), timeout=read_timeout)
        self.sock.settimeout(read_timeout)
        self._buffer = bytearray()
        self._next_id = 0
        self.events: list[dict[str, Any]] = []

    def close(self) -> None:
        try:
            self.sock.close()
        except OSError:
            pass

    def _send(self, payload: dict[str, Any]) -> None:
        data = json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
        self.sock.sendall((data + "\n").encode("utf-8"))

    def _read_line(self) -> str:
        while True:
            idx = self._buffer.find(b"\n")
            if idx >= 0:
                raw = bytes(self._buffer[:idx])
                del self._buffer[: idx + 1]
                return raw.decode("utf-8", "replace")
            chunk = self.sock.recv(4096)
            if not chunk:
                raise ConnectionError("el daemon cerró la conexión TCP")
            self._buffer.extend(chunk)

    def request(self, method: str, params: dict[str, Any] | None = None,
                timeout: float = READ_TIMEOUT) -> dict[str, Any]:
        """Envía {"id","method","params"} y devuelve la respuesta con ese id."""
        self._next_id += 1
        request_id = str(self._next_id)
        self._send({"id": request_id, "method": method, "params": params or {}})

        deadline = time.monotonic() + timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError(f"sin respuesta del daemon para id={request_id} ({method})")
            self.sock.settimeout(remaining)
            line = self._read_line()
            if not line.strip():
                continue
            try:
                msg = json.loads(line)
            except json.JSONDecodeError as exc:
                raise ValueError(f"línea no JSON del daemon: {line!r}") from exc
            if not isinstance(msg, dict):
                continue
            if msg.get("event") == "state_changed" or "id" not in msg:
                self.events.append(msg)
                continue
            if str(msg.get("id")) == request_id:
                return msg
            self.events.append(msg)


# --------------------------------------------------------------------------- #
# Helpers de contrato M3
# --------------------------------------------------------------------------- #
def request_variants(client: JsonLineSocket, method: str,
                     variants: list[dict[str, Any]]) -> tuple[dict[str, Any], list[Any]]:
    """Prueba formas de parámetros y devuelve la primera respuesta con ok:true.

    Si ninguna funciona, lanza CaseFailure con TODAS las respuestas (incluidos
    los `ok:false`) como evidencia. Un `method desconocido` corta el bucle: es
    la señal de test-first de que el agente Rust aún no añadió el método.
    """
    attempts: list[Any] = []
    for params in variants:
        try:
            response = client.request(method, params)
        except Exception as exc:  # noqa: BLE001
            attempts.append({"params": params,
                             "error": f"{type(exc).__name__}: {exc}"})
            continue
        attempts.append({"params": params, "response": response})
        if response.get("ok") is True:
            return response, attempts
        error = str(response.get("error", "")).lower()
        if any(marker in error for marker in UNKNOWN_MARKERS):
            break
    raise CaseFailure(
        f"{method}: ok:false en todas las variantes probadas "
        "(falta el método o los parámetros no coinciden; ver evidencia)",
        attempts,
    )


def status_snapshot(client: JsonLineSocket) -> dict[str, Any]:
    response = client.request("status")
    check(response.get("ok") is True, "status no devolvió ok:true", response)
    result = response.get("result")
    check(isinstance(result, dict), "status.result no es un objeto JSON", response)
    return response


def find_deck(state: Any, deck_id: int = DECK_ID) -> dict[str, Any]:
    check(isinstance(state, dict), "el estado no es un objeto JSON", state)
    decks = state.get("decks")
    check(isinstance(decks, list) and bool(decks), "result.decks no es una lista no vacía", state)
    for deck in decks:
        if isinstance(deck, dict) and deck.get("id") == deck_id:
            return deck
    check(False, f"no hay deck con id={deck_id} en {fmt_evidence(decks)}", state)
    raise AssertionError("unreachable")


def deck_state(client: JsonLineSocket) -> tuple[dict[str, Any], dict[str, Any]]:
    response = status_snapshot(client)
    return find_deck(response.get("result")), response


def cursor_of(deck: dict[str, Any]) -> Any:
    for key in CURSOR_ALIASES:
        if key in deck and is_number(deck[key]):
            return deck[key]
    return MISSING


def iter_nodes(value: Any, path: str = "$", depth: int = 0) -> Iterator[tuple[str, str, Any]]:
    """Recorre todos los pares clave->valor del JSON (con límite de profundidad)."""
    if depth > 12:
        return
    if isinstance(value, dict):
        for key, child in value.items():
            yield path, str(key), child
            yield from iter_nodes(child, f"{path}.{key}", depth + 1)
    elif isinstance(value, list):
        for index, child in enumerate(value):
            yield path, str(index), child
            yield from iter_nodes(child, f"{path}[{index}]", depth + 1)


def hotcue_positions(obj: Any) -> list[float]:
    """Extrae posiciones numéricas bajo claves/rutas relacionadas con hotcues."""
    values: list[float] = []
    for path, key, value in iter_nodes(obj):
        label = (path + "." + key).lower().replace("_", "").replace("-", "")
        if "hotcue" not in label and "hotcue" not in key.lower().replace("_", ""):
            continue
        if is_number(value):
            values.append(float(value))
        elif isinstance(value, dict):
            for alias in ("position_frames", "position", "pos", "frame", "frames", "at"):
                if alias in value and is_number(value[alias]):
                    values.append(float(value[alias]))
    return values


def loop_nodes(deck: dict[str, Any]) -> list[tuple[str, Any]]:
    nodes: list[tuple[str, Any]] = []
    for path, key, value in iter_nodes(deck):
        label = (path + "." + key).lower().replace("_", "")
        if "loop" in label:
            nodes.append((path, value))
    return nodes


def _range_from(node: Any) -> tuple[float, float] | None:
    """Devuelve (inicio, fin) si el nodo describe un rango de bucle activo."""
    if isinstance(node, dict):
        disabled = any(
            node.get(flag) is False
            for flag in ("active", "enabled", "on", "set")
        )
        if disabled:
            return None
        pairs = (("start", "end"), ("in", "out"),
                 ("start_frames", "end_frames"), ("start_sec", "end_sec"))
        for first, second in pairs:
            if first in node and second in node:
                a, b = node[first], node[second]
                if is_number(a) and is_number(b) and float(b) > float(a):
                    return float(a), float(b)
        return None
    if isinstance(node, list) and len(node) >= 2:
        a, b = node[0], node[1]
        if is_number(a) and is_number(b) and float(b) > float(a):
            return float(a), float(b)
    return None


def active_loops(deck: dict[str, Any]) -> list[tuple[str, float, float]]:
    ranges: list[tuple[str, float, float]] = []
    for path, node in loop_nodes(deck):
        found = _range_from(node)
        if found is not None:
            ranges.append((path, found[0], found[1]))
    return ranges


def effect_nodes(obj: Any) -> list[tuple[str, str, Any]]:
    nodes: list[tuple[str, str, Any]] = []
    for path, key, value in iter_nodes(obj):
        label = key.lower().replace("_", "")
        if "effect" in label or label == "fx" or label.startswith("fx"):
            nodes.append((path, key, value))
    return nodes


def iter_dicts(value: Any, depth: int = 0) -> Iterator[dict[str, Any]]:
    """Todos los objetos JSON del árbol (con límite de profundidad)."""
    if depth > 12:
        return
    if isinstance(value, dict):
        yield value
        for child in value.values():
            yield from iter_dicts(child, depth + 1)
    elif isinstance(value, list):
        for child in value:
            yield from iter_dicts(child, depth + 1)


def _flag(container: dict[str, Any], names: tuple[str, ...]) -> bool | None:
    for name in names:
        if name in container and isinstance(container[name], bool):
            return container[name]
    return None


def filter_is_active(obj: Any) -> bool:
    """`filter` asignado Y encendido en una unidad FX.

    El snapshot real de M3 expone `effects: [{effect:"filter", on:true, ...}]`
    por deck. Hay que mirar la bandera `on` **en la misma unidad**: el nombre
    `filter` puede quedar almacenado después de `clear_effect` con `on:false`
    y eso NO cuenta como activo.
    """
    name_keys = ("effect", "fx", "effect_name", "filter")
    for container in iter_dicts(obj):
        lowered = {str(key).lower(): value for key, value in container.items()}
        names = [lowered[key] for key in name_keys if key in lowered]
        is_filter = any(isinstance(value, str) and value.lower() == "filter"
                        for value in names)
        nested = lowered.get("filter")
        if is_filter:
            state = _flag(lowered, ("on", "enabled", "active"))
            if state is None or state is True:
                return True
            continue
        if isinstance(nested, dict):
            nested_lowered = {str(k).lower(): v for k, v in nested.items()}
            state = _flag(nested_lowered, ("on", "enabled", "active"))
            if state is None or state is True:
                return True
    return False


def wav_files(directory: Path) -> list[Path]:
    return sorted(p for p in directory.rglob("*.wav") if p.is_file())


def wav_is_valid(path: Path) -> bool:
    try:
        size = path.stat().st_size
        with path.open("rb") as handle:
            header = handle.read(12)
        return size >= 44 and header[:4] == b"RIFF" and header[8:12] == b"WAVE"
    except OSError:
        return False


# --------------------------------------------------------------------------- #
# Arranque de procesos (idéntico al de e2e_m1.py / e2e_m2.py)
# --------------------------------------------------------------------------- #
def start_daemon(port: int, logs: TailBuffer, errors: TailBuffer,
                 env: dict[str, str] | None = None) -> subprocess.Popen:
    cmd = ["cargo", "run", "-p", "juicy-bridge", "--offline", "--",
           "--port", str(port), "--demo"]
    proc = subprocess.Popen(
        cmd,
        cwd=str(REPO_ROOT),
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        bufsize=0,
    )
    threading.Thread(target=pump, args=(proc.stdout, logs), daemon=True).start()
    threading.Thread(target=pump, args=(proc.stderr, errors), daemon=True).start()
    return proc


def wait_for_port(port: int, daemon: subprocess.Popen, timeout: float,
                  errors: TailBuffer) -> None:
    deadline = time.monotonic() + timeout
    last_error = "sin conexión"
    while time.monotonic() < deadline:
        if daemon.poll() is not None:
            time.sleep(0.1)
            raise RuntimeError(
                f"el daemon terminó con rc={daemon.returncode} antes de abrir el puerto.\n"
                f"stderr:\n{errors.tail(20)}"
            )
        try:
            with socket.create_connection((HOST, port), timeout=0.5):
                time.sleep(0.05)
                return
        except OSError as exc:
            last_error = str(exc)
            time.sleep(0.2)
    raise TimeoutError(f"el puerto {port} no respondió en {timeout}s ({last_error})")


# --------------------------------------------------------------------------- #
# Casos M3
# --------------------------------------------------------------------------- #
HOTCUE_SET_VARIANTS: list[dict[str, Any]] = [
    {"deck": DECK_ID, "n": HOTCUE_INDEX},
    {"deck": DECK_ID, "n": HOTCUE_INDEX,
     "position_frames": HOTCUE_POSITION_FRAMES},
]

HOTCUE_JUMP_VARIANTS: list[dict[str, Any]] = [
    {"deck": DECK_ID, "n": HOTCUE_INDEX},
]

LOOP_VARIANTS: list[dict[str, Any]] = [
    {"deck": DECK_ID, "beats": 2},
    {"deck": DECK_ID, "beats": 4},
]

LOOP_EXIT_VARIANTS: list[dict[str, Any]] = [
    {"deck": DECK_ID},
]

SET_EFFECT_VARIANTS: list[dict[str, Any]] = [
    {"unit": DECK_ID, "effect": "filter", "on": True, "value": 0.5},
]

CLEAR_EFFECT_VARIANTS: list[dict[str, Any]] = [
    {"unit": DECK_ID},
]


def run_m3_cases(report: Report, client: JsonLineSocket, demo_wav: Path,
                 recordings_dir: Path) -> None:
    cache: dict[str, Any] = {}

    def baseline_case() -> tuple[Any, str]:
        response = status_snapshot(client)
        decks = response["result"].get("decks")
        check(isinstance(decks, list) and len(decks) == 2,
              f"status devuelve {len(decks) if isinstance(decks, list) else decks} decks; esperado 2",
              response)
        ids = [d.get("id") for d in decks if isinstance(d, dict)]
        check(DECK_ID in ids, f"el deck {DECK_ID} no está en status (ids={ids})", response)
        return response, f"bridge vivo: 2 decks, ids={ids}"

    def hotcue_set_case() -> tuple[Any, str]:
        # Coloca el cursor en una posición conocida antes de guardar el pad.
        seek = client.request("set_position", {"deck": DECK_ID,
                                                "frames": HOTCUE_POSITION_FRAMES})
        check(seek.get("ok") is True,
              "set_position previo no devolvió ok:true", seek)
        command, attempts = request_variants(client, "hotcue", HOTCUE_SET_VARIANTS)
        evidence: dict[str, Any] = {"comando": command, "intentos": attempts}
        deck, state = deck_state(client)
        evidence["status"] = state
        positions = hotcue_positions(deck) + hotcue_positions(command.get("result"))
        check(bool(positions),
              "hotcue devolvió ok:true pero no aparece ninguna posición de hotcue "
              "en el deck ni en el result (se esperaba hotcues/hotcue_1)",
              evidence)
        # Preferimos la posición guardada más cercana a la enviada.
        saved = min(positions, key=lambda p: abs(p - HOTCUE_POSITION_FRAMES))
        cache["hotcue_position"] = saved
        check(is_number(saved) and saved >= 0,
              f"posición de hotcue no válida: {saved!r}", evidence)
        return evidence, (
            f"hotcue guardado en deck={DECK_ID} index={HOTCUE_INDEX} "
            f"position_frames={saved:g}"
        )

    def hotcue_jump_case() -> tuple[Any, str]:
        saved = cache.get("hotcue_position", MISSING)
        check(is_number(saved),
              "no hay posición guardada por el caso H1; no se puede verificar el salto",
              None)
        saved = float(saved)
        tolerance = max(2.0, 0.01 * abs(saved))

        cue = client.request("cue", {"deck": DECK_ID})
        check(cue.get("ok") is True, "cue previo no devolvió ok:true", cue)
        # Si el hotcue se guardó en 0, el cue deja el cursor en ese mismo
        # punto: reproducimos un instante para poder distinguir el salto.
        moved = client.request("play", {"deck": DECK_ID})
        check(moved.get("ok") is True, "play previo no devolvió ok:true", moved)
        time.sleep(0.4)
        paused = client.request("pause", {"deck": DECK_ID})
        check(paused.get("ok") is True, "pause previo no devolvió ok:true", paused)
        before_deck, before_state = deck_state(client)
        before = cursor_of(before_deck)
        check(is_number(before),
              "el deck no expone cursor (position_frames|position|cursor|playhead_frames)",
              before_state)
        check(not close(float(before), saved, tolerance),
              f"el cursor ya estaba en la posición guardada ({before!r}≈{saved:g}); "
              "no se puede distinguir un salto real de un no-op", before_state)

        command, attempts = request_variants(client, "hotcue", HOTCUE_JUMP_VARIANTS)
        after_deck, after_state = deck_state(client)
        after = cursor_of(after_deck)
        evidence = {
            "guardado": saved,
            "cue_previo": cue,
            "cursor_antes": before,
            "comando": command,
            "intentos": attempts,
            "cursor_despues": after,
            "status_despues": after_state,
        }
        check(is_number(after),
              "el deck no expone cursor tras hotcue jump", evidence)
        check(close(float(after), saved, tolerance),
              f"hotcue jump llevó el cursor a {after!r}; esperado {saved:g} "
              f"(tolerancia {tolerance:g})", evidence)
        check(not close(float(after), float(before), tolerance),
              f"el cursor no se movió respecto a {before!r}", evidence)
        return evidence, (
            f"hotcue jump: cursor {before!r} -> {after!r} "
            f"(guardado {saved:g}, tolerancia {tolerance:g})"
        )

    def loop_create_case() -> tuple[Any, str]:
        command, attempts = request_variants(client, "loop", LOOP_VARIANTS)
        evidence: dict[str, Any] = {"comando": command, "intentos": attempts}
        deck, state = deck_state(client)
        evidence["status"] = state
        ranges = active_loops(deck)
        check(bool(ranges),
              "loop devolvió ok:true pero status no muestra un rango activo "
              "(start/end, in/out o start_frames/end_frames)",
              evidence)
        cache["loop_range"] = ranges[0]
        return evidence, (
            f"loop activo en deck={DECK_ID}: "
            f"{[(p, a, b) for p, a, b in ranges]}"
        )

    def loop_exit_case() -> tuple[Any, str]:
        check("loop_range" in cache, "no hay rango creado por el caso L1", None)
        command, attempts = request_variants(client, "loop_exit", LOOP_EXIT_VARIANTS)
        deck, state = deck_state(client)
        ranges = active_loops(deck)
        evidence = {
            "rango_antes": cache["loop_range"],
            "comando": command,
            "intentos": attempts,
            "status_despues": state,
            "rangos_despues": ranges,
        }
        check(not ranges,
              f"loop_exit devolvió ok:true pero el rango sigue activo: {ranges}",
              evidence)
        return evidence, "loop_exit cerró el rango activo en el deck"

    def effect_set_case() -> tuple[Any, str]:
        command, attempts = request_variants(client, "set_effect", SET_EFFECT_VARIANTS)
        evidence: dict[str, Any] = {"comando": command, "intentos": attempts}
        deck, state = deck_state(client)
        evidence["status"] = state
        check(filter_is_active(state),
              "set_effect devolvió ok:true pero status no muestra 'filter' activo "
              "en el estado de efectos del deck",
              evidence)
        return evidence, f"set_effect filter activo en deck={DECK_ID}"

    def effect_clear_case() -> tuple[Any, str]:
        command, attempts = request_variants(client, "clear_effect", CLEAR_EFFECT_VARIANTS)
        deck, state = deck_state(client)
        evidence = {
            "comando": command,
            "intentos": attempts,
            "status_despues": state,
            "efectos_despues": effect_nodes(state),
        }
        check(not filter_is_active(state),
              "clear_effect devolvió ok:true pero 'filter' sigue activo en status",
              evidence)
        return evidence, f"clear_effect desactivó filter en deck={DECK_ID}"

    def record_case() -> tuple[Any, str]:
        before = {p.resolve() for p in wav_files(recordings_dir)}
        start, start_attempts = request_variants(client, "record_start",
                                                 [{"format": "wav"}, {}])
        time.sleep(RECORD_WAIT_SEC)
        stop, stop_attempts = request_variants(client, "record_stop", [{}])
        after = wav_files(recordings_dir)
        created = [p for p in after if p.resolve() not in before]
        details = [
            {"path": str(p), "bytes": p.stat().st_size,
             "riff_wave": wav_is_valid(p)}
            for p in created
        ]
        evidence = {
            "entorno": RECORDINGS_ENV_VAR,
            "directorio": str(recordings_dir),
            "record_start": start,
            "intentos_start": start_attempts,
            "record_stop": stop,
            "intentos_stop": stop_attempts,
            "wav_antes": [str(p) for p in sorted(before)],
            "wav_despues": [str(p) for p in after],
            "creados": details,
        }
        check(bool(created),
              "record_start/record_stop devolvieron ok:true pero no crearon "
              f"ningún .wav en {RECORDINGS_ENV_VAR}={recordings_dir}",
              evidence)
        valid = [d for d in details if d["riff_wave"]]
        check(bool(valid),
              "se creó un archivo pero no tiene cabecera RIFF/WAVE válida",
              evidence)
        return evidence, (
            f"grabación WAV creada: {valid[0]['path']} "
            f"({valid[0]['bytes']} bytes, cabecera RIFF/WAVE)"
        )

    def analysis_case() -> tuple[Any, str]:
        variants = [
            {"path": str(demo_wav)},
            {"path": str(demo_wav), "deck": DECK_ID},
            {"deck": DECK_ID},
            {},
        ]
        command, attempts = request_variants(client, "get_analysis", variants)
        evidence = {"comando": command, "intentos": attempts}
        result = command.get("result")
        check(result is not None and result != {} and result != [],
              "get_analysis devolvió ok:true pero con result vacío", evidence)
        keys = sorted({k for _p, k, _v in iter_nodes(result)})
        evidence["claves_resultado"] = keys
        return evidence, (
            f"get_analysis respondió con result "
            f"({type(result).__name__}, claves={keys[:8]})"
        )

    report.case("P0 M3: status base (bridge vivo, 2 decks)", baseline_case)
    report.case("H1 M3: hotcue guarda posición en deck 1", hotcue_set_case)
    report.case("H2 M3: hotcue salta a la posición guardada", hotcue_jump_case)
    report.case("L1 M3: loop crea rango activo en deck 1", loop_create_case)
    report.case("L2 M3: loop_exit cierra el rango", loop_exit_case)
    report.case("E1 M3: set_effect activa filter en deck 1", effect_set_case)
    report.case("E2 M3: clear_effect desactiva filter", effect_clear_case)
    report.case("R1 M3: record_start/stop crean WAV en JUICY_RECORDINGS_DIR",
                record_case)
    report.case("A1 M3: get_analysis responde", analysis_case)
    print(f"       pushes state_changed observados: {len(client.events)} "
          "(informativo; no bloquea)")


# --------------------------------------------------------------------------- #
# Main
# --------------------------------------------------------------------------- #
def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="E2E M3 de juicy-spicy (stdlib)")
    parser.add_argument("--port", type=int, default=DEFAULT_PORT,
                        help=f"puerto TCP del daemon (default: {DEFAULT_PORT})")
    parser.add_argument("--daemon-timeout", type=float, default=DEFAULT_DAEMON_TIMEOUT,
                        help=f"segundos de espera al puerto (default: {DEFAULT_DAEMON_TIMEOUT})")
    parser.add_argument("--demo-path", type=Path,
                        default=REPO_ROOT / "assets" / "audio" / "demo.wav",
                        help="WAV usado para get_analysis "
                             "(default: assets/audio/demo.wav)")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    demo_wav = args.demo_path.resolve()
    report = Report()

    daemon_logs, daemon_errors = TailBuffer(), TailBuffer()
    clients: list[JsonLineSocket] = []

    # Entorno aislado: ni la configuración real ni grabaciones reales del usuario.
    config_dir = Path(tempfile.mkdtemp(prefix="juicy-e2e-m3-config-"))
    recordings_dir = Path(tempfile.mkdtemp(prefix="juicy-e2e-m3-recordings-"))
    daemon_env = os.environ.copy()
    daemon_env[CONFIG_ENV_VAR] = str(config_dir)
    daemon_env[RECORDINGS_ENV_VAR] = str(recordings_dir)
    proc: subprocess.Popen | None = None

    print(f"Repo: {REPO_ROOT}")
    print(f"Daemon: cargo run -p juicy-bridge --offline -- --port {args.port} --demo")
    print(f"Config aislada: {CONFIG_ENV_VAR}={config_dir}")
    print(f"Grabaciones aisladas: {RECORDINGS_ENV_VAR}={recordings_dir}")
    print(f"Demo WAV: {demo_wav} (existe={demo_wav.is_file()})")
    print("-" * 72)

    try:
        proc = start_daemon(args.port, daemon_logs, daemon_errors, daemon_env)
        wait_for_port(args.port, proc, args.daemon_timeout, daemon_errors)
        client = JsonLineSocket(HOST, args.port)
        clients.append(client)
        run_m3_cases(report, client, demo_wav, recordings_dir)
    except Exception as exc:  # noqa: BLE001 - fallo de arranque = FAIL global
        report.add_setup_failure(f"{type(exc).__name__}: {exc}")
    finally:
        for active in clients:
            active.close()
        # Garantía: el daemon muere siempre, incluso si un caso lanzó excepción.
        terminate_process(proc)
        shutil.rmtree(config_dir, ignore_errors=True)
        shutil.rmtree(recordings_dir, ignore_errors=True)

    print("-" * 72)
    print(f"stdout del daemon (tail):\n{daemon_logs.tail(10)}")
    print(f"stderr del daemon (tail):\n{daemon_errors.tail(10)}")
    print(f"RESUMEN: {report.summary()}")
    return 0 if report.ok else 1


if __name__ == "__main__":
    sys.exit(main())
