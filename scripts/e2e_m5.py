#!/usr/bin/env python3
"""E2E de la milestone M5 (VU, key detection, playlist .mix local y snapshot).

Solo Python stdlib. Arranca el daemon `juicy-bridge` (JSON por línea sobre TCP)
con `JUICY_DB_PATH=<tmp>/juicy.db` y comprueba, por el mismo puente, los
comportamientos nuevos de M5:

    status         trae `vu` por deck con valores numéricos >= 0
    get_analysis   devuelve el campo `key` (cadena o null) sobre demo.wav
    db_import_mix  importa projects/playlists/juicy-spicy.mix y crea una
                   playlist con 0 tracks (la BD no gana pistas)
    db_stats       refleja la playlist creada (conteo de playlists)
    db_query       sigue funcionando (filtro por título, con demo sembrada)
    set_eq / set_gain   mantienen un snapshot válido (ok:true, 2 decks, VU)
    formatos       SUPPORTED_EXTENSIONS / is_supported se ejercen vía
                   get_analysis y library_scan sobre archivos temporales
                   (.mp3, .m4a, .ogg, .opus, .wav); los no-WAV se crean vacíos:
                   solo se valida el soporte de extensión, NO se decodifica
    stems semánticos   stem_set {deck:1, stem:"voice", gain:0.8,
                   intensity:0.6, on:true} y stems_get devuelve los 4 nombres
                   voice | bass | instruments | percussion
    búsqueda total     db_track_update con lyrics (o extra_json) sobre
                   demo.wav y db_query por palabra de la letra y folder_path

Contrato esperado (formas canónicas; el script acepta alias razonables):

    {"method":"status","params":{}}
    {"method":"get_analysis","params":{"path":"<repo>/assets/audio/demo.wav"}}
    {"method":"db_import_mix","params":{"path":"<repo>/projects/playlists/juicy-spicy.mix"}}
    {"method":"db_stats","params":{}}
    {"method":"db_query","params":{"filters":{"title":"demo"}}}
    {"method":"set_eq","params":{"deck":1,"band":"low","value":0.8}}
    {"method":"set_gain","params":{"deck":1,"gain":0.7}}
    {"method":"get_analysis","params":{"path":"<tmp>/demo.opus"}}  (y .mp3/.m4a/.ogg/.wav)
    {"method":"library_scan","params":{"path":"<tmp>"}}
    {"method":"stem_set","params":{"deck":1,"stem":"voice","gain":0.8,
                                    "intensity":0.6,"on":true}}
    {"method":"stems_get","params":{"deck":1}}
    {"method":"db_track_update","params":{"path":"<repo>/assets/audio/demo.wav",
                                          "changes":{"lyrics":"..."}}}

Cada caso exige `ok:true` Y un efecto observable (VU numérico por deck, campo
`key` presente, playlist con 0 pistas, conteo de playlists, filtro de búsqueda o
snapshot válido tras mutar EQ/gain). Si un método aún no existe, el daemon
responde `{"ok":false,"error":"method desconocido: ..."}`; el caso se marca
**FAIL** y esa respuesta queda visible como evidencia. No se salta ningún caso
(test-first).

Uso:
    python3 scripts/e2e_m5.py [--port 8794] [--daemon-timeout 60]

Salida: `[PASS]`/`[FAIL]` por caso con el JSON recibido como evidencia.
Exit code 0 solo si TODOS los casos pasan. El daemon se mata en `finally`.
El entorno del daemon se aísla con `JUICY_DB_PATH` y `JUICY_CONFIG_DIR`
apuntando a un directorio temporal que se borra al final. No imprime secretos:
solo JSON de estado, rutas de assets y rutas temporales.

La ejecución real la hace el coordinador tras integrar M5; este script fue
escrito por QA y NO fue ejecutado contra el daemon. Ver docs/M5-verificacion.md.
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
DEFAULT_PORT = 8794          # distinto de M1 (8787), M2 (8788), M3 (8790), M4 (8792)
DEFAULT_DAEMON_TIMEOUT = 60.0   # primera compilación de juicy-bridge puede tardar
READ_TIMEOUT = 5.0
EVIDENCE_MAX_CHARS = 1800
HOST = "127.0.0.1"

AUDIO_DIR = REPO_ROOT / "assets" / "audio"
DEMO_WAV = AUDIO_DIR / "demo.wav"
MIX_FILE = REPO_ROOT / "projects" / "playlists" / "juicy-spicy.mix"
MIX_RELATIVE = "projects/playlists/juicy-spicy.mix"
EXPECTED_DECK_IDS = (1, 2)
EQ_BAND = "low"
EQ_VALUE = 0.8
GAIN_VALUE = 0.7
NONEXISTENT_TITLE = "zzz_no_such_title_zzz"
FORMAT_EXTENSIONS = ("mp3", "m4a", "ogg", "opus", "wav")
UNSUPPORTED_EXTENSION = "txt"          # control negativo: debe ser rechazado
SEMANTIC_STEMS = ("voice", "bass", "instruments", "percussion")
STEM_INTENSITY = 0.6
LYRICS_TEXT = "bajo la luna milagroazul cantamos siempre"
LYRICS_NEEDLE = "milagroazul"
FOLDER_NEEDLE = str(AUDIO_DIR)
UNKNOWN_MARKERS = ("desconocido", "unknown method", "not found", "no such method")
MISSING = object()

# Aislamiento: el daemon escribe la BD en JUICY_DB_PATH y los ajustes en
# JUICY_CONFIG_DIR, ambos dentro del directorio temporal que se borra al final.
DB_ENV_VAR = "JUICY_DB_PATH"
CONFIG_ENV_VAR = "JUICY_CONFIG_DIR"


# --------------------------------------------------------------------------- #
# Utilidades de evidencia (mismo estilo que e2e_m1.py … e2e_m4.py)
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
# Cliente JSON-por-línea del daemon (idéntico al de e2e_m1/m2/m3/m4.py)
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


# --------------------------------------------------------------------------- #
# Inspectores genéricos del JSON (toleran alias de nombres de campos)
# --------------------------------------------------------------------------- #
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


def result_of(response: dict[str, Any]) -> Any:
    """`result` directo, o desenvuelto en result/value/data cuando aplica."""
    result = response.get("result")
    if isinstance(result, dict):
        for key in ("result", "value", "data"):
            if len(result) == 1 and key in result and isinstance(result[key], (dict, list)):
                return result[key]
    return result


def lowered_keys(obj: dict[str, Any]) -> dict[str, Any]:
    return {str(key).lower(): value for key, value in obj.items()}


def field_in(obj: Any, names: tuple[str, ...]) -> Any:
    """Primer valor bajo alguna de `names` (alias), o MISSING si no aparece.

    Distingue explícitamente `null` (None, válido para `key`) de campo ausente
    (MISSING, inválido): un `key` ausente no cumple el caso A1.
    """
    wanted = tuple(name.lower() for name in names)
    fallback = MISSING
    for item in iter_dicts(obj):
        for key, value in lowered_keys(item).items():
            if key in wanted:
                if isinstance(value, (dict, list)):
                    if fallback is MISSING:
                        fallback = value
                    continue
                return value
    return fallback


def contains_text(obj: Any, needle: str) -> bool:
    """¿Aparece `needle` (sin distinción de mayúsculas) en claves o valores?"""
    target = needle.lower()
    for _path, key, value in iter_nodes(obj):
        if target in key.lower():
            return True
        if isinstance(value, str) and target in value.lower():
            return True
    return False


def vu_numbers(value: Any) -> list[float]:
    """Niveles numéricos dentro de un campo VU (número, lista u objeto)."""
    if is_number(value):
        return [float(value)]
    if isinstance(value, dict):
        levels: list[float] = []
        for child in value.values():
            levels.extend(vu_numbers(child))
        return levels
    if isinstance(value, list):
        levels: list[float] = []
        for child in value:
            levels.extend(vu_numbers(child))
        return levels
    return []


def deck_vu(deck: Any) -> tuple[list[float], str | None]:
    """(niveles, nombre del campo) para un deck; campo ausente → ([], None)."""
    if not isinstance(deck, dict):
        return [], None
    fields = lowered_keys(deck)
    for name in ("vu", "vu_level", "vu_levels", "level", "meter", "signal_level"):
        if name in fields:
            levels = vu_numbers(fields[name])
            if levels:
                return levels, name
    return [], None


def decks_of(response: dict[str, Any]) -> list[Any]:
    result = result_of(response)
    if not isinstance(result, dict):
        return []
    decks = result.get("decks")
    return decks if isinstance(decks, list) else []


def count_value(obj: Any, word: str) -> float | None:
    """Primer valor numérico bajo una clave que contiene `word` (p. ej. 'playlist')."""
    for item in iter_dicts(obj):
        for key, value in item.items():
            key_l = str(key).lower()
            if (key_l in (word, word + "s", word + "_count")
                    or (word in key_l and ("count" in key_l or "total" in key_l))):
                if is_number(value):
                    return float(value)
    return None


def playlist_zero_units(obj: Any) -> list[dict[str, Any]]:
    """Objetos que parecen playlist y declaran explícitamente 0 pistas."""
    units: list[dict[str, Any]] = []
    for item in iter_dicts(obj):
        fields = lowered_keys(item)
        count_keys = [key for key in ("tracks", "track_count", "count", "num_tracks")
                      if key in fields]
        if not count_keys:
            continue
        text = " ".join(str(value) for value in item.values() if isinstance(value, str))
        looks_playlist = (
            any("playlist" in key for key in fields)
            or "dancehall planet" in text.lower()
            or "juicy-spicy.mix" in text.lower()
        )
        if not looks_playlist:
            continue
        for key in count_keys:
            value = fields[key]
            if value == [] or value == 0 or value == "0":
                units.append(item)
                break
    return units


def numbers_near(obj: Any, target: float, tol: float) -> list[float]:
    return [float(value) for _p, _k, value in iter_nodes(obj)
            if is_number(value) and close(float(value), target, tol)]


def stem_names(obj: Any) -> list[str]:
    """Nombres de stems de `stems_get` (lista de objetos u objeto indexado)."""
    names: list[str] = []
    for item in iter_dicts(obj):
        fields = lowered_keys(item)
        value = field_in(item, ("stem", "name", "stem_name", "id"))
        if isinstance(value, str) and value.strip():
            names.append(value.strip().lower())
    # Forma alternativa: {"stems": {"voice": {...}, "bass": {...}}}
    for item in iter_dicts(obj):
        fields = lowered_keys(item)
        stems = fields.get("stems")
        if isinstance(stems, dict):
            names.extend(str(key).strip().lower() for key in stems)
    seen: list[str] = []
    for name in names:
        if name not in seen:
            seen.append(name)
    return seen


def stem_unit(obj: Any, name: str) -> dict[str, Any] | None:
    """Objeto de un stem concreto, con el nombre como valor o como clave."""
    for item in iter_dicts(obj):
        fields = lowered_keys(item)
        value = field_in(item, ("stem", "name", "stem_name", "id"))
        if isinstance(value, str) and value.strip().lower() == name:
            return item
        stems = fields.get("stems")
        if isinstance(stems, dict) and name in {str(k).lower() for k in stems}:
            return stems.get(name) if isinstance(stems.get(name), dict) else item
    return None


# --------------------------------------------------------------------------- #
# Arranque de procesos (idéntico al de e2e_m1.py … e2e_m4.py)
# --------------------------------------------------------------------------- #
def start_daemon(port: int, logs: TailBuffer, errors: TailBuffer,
                 env: dict[str, str]) -> subprocess.Popen:
    cmd = ["cargo", "run", "-p", "juicy-bridge", "--",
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
# Formas de parámetros aceptadas (alias razonables, test-first sin saltos)
# --------------------------------------------------------------------------- #
ANALYSIS_VARIANTS: list[dict[str, Any]] = [
    {"path": str(DEMO_WAV)},
    {"file": str(DEMO_WAV)},
    {"audio_path": str(DEMO_WAV)},
    {"path": "assets/audio/demo.wav"},
]
MIX_VARIANTS: list[dict[str, Any]] = [
    {"path": str(MIX_FILE)},
    {"file": str(MIX_FILE)},
    {"mix_path": str(MIX_FILE)},
    {"path": MIX_RELATIVE},
    {"playlist_path": str(MIX_FILE)},
]
QUERY_VARIANTS: list[dict[str, Any]] = [
    {"filters": {"title": "demo"}},
    {"title": "demo"},
    {"title_contains": "demo"},
    {"query": "demo"},
]
NO_QUERY_VARIANTS: list[dict[str, Any]] = [
    {"filters": {"title": NONEXISTENT_TITLE}},
    {"title": NONEXISTENT_TITLE},
    {"query": NONEXISTENT_TITLE},
]
EQ_VARIANTS: list[dict[str, Any]] = [
    {"deck": 1, "band": EQ_BAND, "value": EQ_VALUE},
    {"deck": 1, "band": EQ_BAND, "gain": EQ_VALUE},
    {"deck": 1, "eq": EQ_BAND, "value": EQ_VALUE},
]
GAIN_VARIANTS: list[dict[str, Any]] = [
    {"deck": 1, "gain": GAIN_VALUE},
    {"deck": 1, "volume": GAIN_VALUE},
    {"deck": 1, "value": GAIN_VALUE},
]
STEM_SEMANTIC_VARIANTS: list[dict[str, Any]] = [
    {"deck": 1, "stem": "voice", "gain": 0.8, "intensity": STEM_INTENSITY, "on": True},
    {"deck": 1, "stem": "voice", "gain": 0.8, "on": True},
]
LYRICS_UPDATE_VARIANTS: list[dict[str, Any]] = [
    {"path": str(DEMO_WAV), "changes": {"lyrics": LYRICS_TEXT}},
    {"path": str(DEMO_WAV), "changes": {"extra_json": json.dumps({"lyrics": LYRICS_TEXT})}},
    {"path": str(DEMO_WAV), "lyrics": LYRICS_TEXT},
]
SEARCH_LYRICS_VARIANTS: list[dict[str, Any]] = [
    {"filters": {"search": LYRICS_NEEDLE}},
    {"filters": {"lyrics": LYRICS_NEEDLE}},
    {"filters": {"q": LYRICS_NEEDLE}},
]
SEARCH_FOLDER_VARIANTS: list[dict[str, Any]] = [
    {"filters": {"folder_path": FOLDER_NEEDLE}},
    {"filters": {"folder": FOLDER_NEEDLE}},
    {"filters": {"path": FOLDER_NEEDLE}},
    {"filters": {"folder_path": "assets/audio"}},
]


def best_effort_stats(client: JsonLineSocket) -> dict[str, Any]:
    """Conteos base antes de importar; si falla, se documenta como no disponible."""
    try:
        response = client.request("db_stats")
    except Exception as exc:  # noqa: BLE001 - sondeo opcional
        return {"disponible": False, "error": f"{type(exc).__name__}: {exc}"}
    result = result_of(response)
    return {
        "disponible": response.get("ok") is True,
        "respuesta": response,
        "tracks": count_value(result, "track"),
        "playlists": count_value(result, "playlist"),
    }


# --------------------------------------------------------------------------- #
# Casos M5
# --------------------------------------------------------------------------- #
def run_m5_cases(report: Report, client: JsonLineSocket, baseline: dict[str, Any],
                 demo_wav: Path, mix_file: Path, work_dir: Path) -> None:
    cache: dict[str, Any] = {"baseline": baseline}

    def baseline_case() -> tuple[Any, str]:
        response = client.request("status")
        check(response.get("ok") is True, "status no devolvió ok:true", response)
        decks = decks_of(response)
        check(len(decks) == 2,
              f"status devolvió {len(decks)} decks; esperado 2 con --demo", response)
        ids = [deck.get("id") for deck in decks if isinstance(deck, dict)]
        check(all(deck_id in ids for deck_id in EXPECTED_DECK_IDS),
              f"los decks son {ids}; esperado {list(EXPECTED_DECK_IDS)}", response)
        cache["status_inicial"] = response
        evidence = {"respuesta": response, "ids": ids,
                    "db_stats_base": baseline}
        return evidence, f"bridge vivo: 2 decks, ids={ids}"

    def vu_case() -> tuple[Any, str]:
        response = cache.get("status_inicial") or client.request("status")
        check(response.get("ok") is True, "status no devolvió ok:true", response)
        decks = decks_of(response)
        check(len(decks) == 2, f"status devolvió {len(decks)} decks, esperado 2", response)
        per_deck: dict[str, Any] = {}
        for deck in decks:
            deck_id = deck.get("id") if isinstance(deck, dict) else None
            levels, field = deck_vu(deck)
            per_deck[str(deck_id)] = {"campo": field, "niveles": levels}
        evidence = {"respuesta": response, "por_deck": per_deck}
        for deck_id, info in per_deck.items():
            check(info["campo"] is not None,
                  f"el deck {deck_id} no expone campo VU en status", evidence)
            check(any(level >= 0 for level in info["niveles"]),
                  f"el VU del deck {deck_id} no tiene ningún valor >= 0", evidence)
        return evidence, (
            "status expone VU numérico >= 0 en los 2 decks: "
            + ", ".join(f"deck {k}={v['niveles']}" for k, v in per_deck.items())
        )

    def key_case() -> tuple[Any, str]:
        check(demo_wav.is_file(), f"no existe el WAV del demo: {demo_wav}", None)
        command, attempts = request_variants(client, "get_analysis", ANALYSIS_VARIANTS)
        result = result_of(command)
        evidence: dict[str, Any] = {
            "wav": str(demo_wav), "comando": command, "intentos": attempts,
        }
        # Se busca `key` en el resultado; `null` es válido, ausente no.
        key = field_in(result, ("key", "musical_key", "initial_key", "tonality"))
        if key is MISSING:
            key = field_in(command, ("key", "musical_key", "initial_key", "tonality"))
        evidence["key"] = "<ausente>" if key is MISSING else key
        check(key is not MISSING,
              "get_analysis no devolvió el campo key (ni siquiera null)", evidence)
        check(key is None or isinstance(key, str),
              f"get_analysis devolvió key con tipo inesperado: {type(key).__name__}",
              evidence)
        return evidence, f"get_analysis expone key={key!r} (cadena o null) sobre demo.wav"

    def import_mix_case() -> tuple[Any, str]:
        check(mix_file.is_file(), f"no existe el .mix del demo: {mix_file}", None)
        command, attempts = request_variants(client, "db_import_mix", MIX_VARIANTS)
        result = result_of(command)
        evidence: dict[str, Any] = {
            "mix": str(mix_file), "comando": command, "intentos": attempts,
            "db_stats_base": baseline,
        }

        pid = field_in(result, ("playlist_id", "id", "playlist"))
        if pid is MISSING:
            pid = field_in(command, ("playlist_id", "id", "playlist"))
        if pid is not MISSING and not (is_number(pid) or (isinstance(pid, str) and pid.strip())):
            pid = MISSING
        evidence["playlist_id"] = "<ausente>" if pid is MISSING else str(pid)

        # Efecto observable 1: el resultado describe una playlist con 0 pistas.
        zero_units = playlist_zero_units(result)
        if not zero_units:
            zero_units = playlist_zero_units(command)
        evidence["playlists_0"] = zero_units

        # Efecto observable 2: la BD gana una playlist y NO gana pistas.
        after_stats = best_effort_stats(client)
        evidence["db_stats_despues"] = after_stats
        delta_playlists = delta_tracks = None
        if (baseline.get("disponible") and after_stats.get("disponible")
                and is_number(baseline.get("playlists"))
                and is_number(after_stats.get("playlists"))
                and is_number(baseline.get("tracks"))
                and is_number(after_stats.get("tracks"))):
            delta_playlists = after_stats["playlists"] - baseline["playlists"]
            delta_tracks = after_stats["tracks"] - baseline["tracks"]
        evidence["delta_playlists"] = delta_playlists
        evidence["delta_tracks"] = delta_tracks

        check(pid is not MISSING,
              "db_import_mix devolvió ok:true pero sin id de playlist", evidence)
        grew = delta_playlists is not None and delta_playlists >= 1
        no_tracks = delta_tracks is not None and delta_tracks == 0
        if delta_playlists is None:
            # Sin conteos comparables, se exige la descripción de playlist vacía.
            check(bool(zero_units),
                  "db_import_mix no describe una playlist con 0 pistas y no hay "
                  "db_stats comparable", evidence)
        else:
            check(grew, "db_stats no refleja una playlist nueva tras db_import_mix", evidence)
            check(no_tracks,
                  f"db_import_mix añadió {delta_tracks} pistas; el .mix declara 0 tracks",
                  evidence)
        cache["playlist_id"] = pid
        cache["stats_despues_import"] = after_stats
        return evidence, (
            f"db_import_mix creó playlist {pid} desde juicy-spicy.mix "
            f"(0 tracks; delta playlists={delta_playlists}, delta tracks={delta_tracks})"
        )

    def stats_case() -> tuple[Any, str]:
        command, attempts = request_variants(client, "db_stats", [{}])
        result = result_of(command)
        evidence: dict[str, Any] = {
            "comando": command, "intentos": attempts, "stats": result,
            "db_stats_base": baseline,
        }
        check(isinstance(result, dict) and bool(result),
              "db_stats devolvió ok:true pero no un objeto de conteos", evidence)
        playlists = count_value(result, "playlist")
        tracks = count_value(result, "track")
        evidence["playlists"] = playlists
        evidence["tracks"] = tracks
        check(playlists is not None and playlists >= 1,
              "db_stats no informa de al menos 1 playlist tras db_import_mix", evidence)
        if (baseline.get("disponible") and is_number(baseline.get("playlists"))):
            check(playlists >= baseline["playlists"] + 1,
                  "el conteo de playlists no aumentó respecto al estado inicial", evidence)
        return evidence, f"db_stats refleja la playlist: playlists={playlists:g}, tracks={tracks:g}"

    def query_case() -> tuple[Any, str]:
        # Siembra opcional (método M4): permite comprobar que el filtro no es un no-op.
        try:
            seed = client.request("db_import_folder", {"path": str(AUDIO_DIR)})
        except Exception as exc:  # noqa: BLE001 - la siembra es best-effort
            seed = {"ok": False, "error": f"{type(exc).__name__}: {exc}"}
        command, attempts = request_variants(client, "db_query", QUERY_VARIANTS)
        result = result_of(command)
        evidence: dict[str, Any] = {
            "siembra": seed, "filtro": "title=demo", "comando": command,
            "intentos": attempts, "resultado": result,
        }
        check(result is not None,
              "db_query devolvió ok:true sin result", evidence)
        check(isinstance(result, (list, dict)),
              f"db_query devolvió un resultado no estructurado: {type(result).__name__}",
              evidence)

        if seed.get("ok") is True:
            check(contains_text(result, "demo.wav"),
                  "db_query no devuelve demo.wav pese a haber sembrado assets/audio",
                  evidence)
            negative, negative_attempts = request_variants(
                client, "db_query", NO_QUERY_VARIANTS)
            evidence["consulta_inexistente"] = negative
            evidence["intentos_inexistentes"] = negative_attempts
            check(not contains_text(result_of(negative), "demo.wav"),
                  "db_query con un título inexistente devolvió demo.wav "
                  "(el filtro no se aplica)", evidence)
            detail = "db_query filtra por título: 'demo' devuelve demo.wav, el inexistente no"
        else:
            evidence["nota"] = (
                "db_import_folder no disponible: se verifica que db_query responde "
                "ok:true con un resultado estructurado (regresión del método)"
            )
            detail = "db_query sigue funcionando (ok:true, resultado estructurado)"
        return evidence, detail

    def knobs_case() -> tuple[Any, str]:
        eq_command, eq_attempts = request_variants(client, "set_eq", EQ_VARIANTS)
        gain_command, gain_attempts = request_variants(client, "set_gain", GAIN_VARIANTS)
        evidence: dict[str, Any] = {
            "set_eq": eq_command, "intentos_eq": eq_attempts,
            "set_gain": gain_command, "intentos_gain": gain_attempts,
        }
        # El snapshot debe seguir siendo válido tras mutar EQ y ganancia.
        status = client.request("status")
        evidence["status_despues"] = status
        check(status.get("ok") is True,
              "status dejó de devolver ok:true tras set_eq/set_gain", evidence)
        decks = decks_of(status)
        check(len(decks) == 2,
              f"el snapshot tras EQ/gain tiene {len(decks)} decks, esperado 2", evidence)
        ids = [deck.get("id") for deck in decks if isinstance(deck, dict)]
        check(all(deck_id in ids for deck_id in EXPECTED_DECK_IDS),
              f"los decks tras EQ/gain son {ids}", evidence)
        per_deck: dict[str, Any] = {}
        for deck in decks:
            deck_id = deck.get("id") if isinstance(deck, dict) else None
            levels, field = deck_vu(deck)
            per_deck[str(deck_id)] = {"campo": field, "niveles": levels}
        evidence["vu_despues"] = per_deck
        for deck_id, info in per_deck.items():
            check(info["campo"] is not None and any(v >= 0 for v in info["niveles"]),
                  f"el VU del deck {deck_id} desapareció tras set_eq/set_gain", evidence)
        evidence["eq_value_visible"] = bool(numbers_near(status, EQ_VALUE, 0.02))
        evidence["gain_value_visible"] = bool(numbers_near(status, GAIN_VALUE, 0.02))
        return evidence, (
            "set_eq/set_gain ok:true; status sigue válido (2 decks, VU >= 0) "
            f"[eq visible={evidence['eq_value_visible']}, "
            f"gain visible={evidence['gain_value_visible']}]"
        )

    def formats_case() -> tuple[Any, str]:
        # Solo se valida el soporte de sufijo: los archivos no-WAV se crean
        # vacíos y NUNCA se decodifican (get_analysis devuelve metadata_only).
        format_dir = work_dir / "formatos"
        format_dir.mkdir(parents=True, exist_ok=True)
        for extension in FORMAT_EXTENSIONS:
            target = format_dir / f"demo.{extension}"
            if extension == "wav":
                shutil.copyfile(demo_wav, target)
            else:
                target.write_bytes(b"")
        unsupported = format_dir / f"notas.{UNSUPPORTED_EXTENSION}"
        unsupported.write_bytes(b"")

        evidence: dict[str, Any] = {
            "directorio": str(format_dir),
            "nota": ("archivos no-WAV vacíos: solo se valida el sufijo "
                     "(SUPPORTED_EXTENSIONS / is_supported); no se decodifica audio"),
            "por_extension": {},
        }
        for extension in FORMAT_EXTENSIONS:
            path = format_dir / f"demo.{extension}"
            response = client.request("get_analysis", {"path": str(path)})
            evidence["por_extension"][extension] = response
            check(response.get("ok") is True,
                  f"get_analysis rechazó .{extension}: la extensión no parece soportada",
                  evidence)

        # Control negativo: sin él, un daemon que aceptara todo también pasaría.
        rejected = client.request("get_analysis", {"path": str(unsupported)})
        evidence["extension_no_soportada"] = rejected
        check(rejected.get("ok") is False,
              f"get_analysis aceptó .{UNSUPPORTED_EXTENSION} (debería rechazarlo)",
              evidence)

        scan, scan_attempts = request_variants(
            client, "library_scan",
            [{"path": str(format_dir)}, {"folder": str(format_dir)}])
        scan_result = result_of(scan)
        evidence["library_scan"] = scan
        evidence["intentos_scan"] = scan_attempts
        missing = [ext for ext in FORMAT_EXTENSIONS
                   if not contains_text(scan_result, f"demo.{ext}")]
        evidence["faltan_en_scan"] = missing
        check(not missing,
              f"library_scan omitió extensiones soportadas: {missing}", evidence)
        check(not contains_text(scan_result, f"notas.{UNSUPPORTED_EXTENSION}"),
              "library_scan incluyó una extensión no soportada", evidence)
        return evidence, (
            "get_analysis/library_scan aceptan "
            + ", ".join("." + ext for ext in FORMAT_EXTENSIONS)
            + f" y rechazan .{UNSUPPORTED_EXTENSION} (sin decodificar los no-WAV)"
        )

    def semantic_stems_case() -> tuple[Any, str]:
        command, attempts = request_variants(client, "stem_set", STEM_SEMANTIC_VARIANTS)
        readback, read_attempts = request_variants(client, "stems_get", [{"deck": 1}])
        result = result_of(readback)
        evidence: dict[str, Any] = {
            "set": command, "intentos_set": attempts,
            "get": readback, "intentos_get": read_attempts,
            "esperados": list(SEMANTIC_STEMS),
        }
        names = stem_names(result)
        evidence["nombres"] = names
        expected = set(SEMANTIC_STEMS)
        check(expected.issubset(set(names)),
              f"stems_get devolvió {names}; esperados los 4 nombres {list(SEMANTIC_STEMS)}",
              evidence)
        check(len(set(names) & expected) == len(expected),
              f"stems_get no devuelve exactamente los 4 stems semánticos: {names}",
              evidence)
        voice = stem_unit(result, "voice")
        evidence["voice"] = voice
        check(voice is not None, "stems_get no devuelve el stem 'voice'", evidence)
        fields = lowered_keys(voice or {})
        check(is_number(fields.get("gain")) and close(float(fields["gain"]), 0.8, 0.02),
              "el stem 'voice' no conserva gain≈0.8", evidence)
        check(fields.get("on") is True, "el stem 'voice' no conserva on=true", evidence)
        intensity = field_in(readback, ("intensity",))
        evidence["intensity_visible"] = (
            "<ausente>" if intensity is MISSING else intensity
        )
        return evidence, (
            "stems_get devuelve voice|bass|instruments|percussion; "
            f"voice gain=0.8 on=true (intensity={evidence['intensity_visible']})"
        )

    def full_search_case() -> tuple[Any, str]:
        # Dos carpetas: la de A tiene la letra, la de B sirve de control para
        # demostrar que el filtro NO es un no-op.
        dir_a = work_dir / "busqueda_a"
        dir_b = work_dir / "busqueda_b"
        dir_a.mkdir(parents=True, exist_ok=True)
        dir_b.mkdir(parents=True, exist_ok=True)
        path_a = dir_a / "demo.wav"
        path_b = dir_b / "otra.wav"
        shutil.copyfile(demo_wav, path_a)
        shutil.copyfile(demo_wav, path_b)

        evidence: dict[str, Any] = {
            "carpeta_a": str(dir_a), "carpeta_b": str(dir_b),
            "lyrics": LYRICS_TEXT, "palabra": LYRICS_NEEDLE,
        }
        for folder in (dir_a, dir_b):
            seeded = client.request("db_import_folder", {"path": str(folder)})
            evidence[f"siembra_{folder.name}"] = seeded
            check(seeded.get("ok") is True,
                  f"no se pudo sembrar la carpeta {folder}", evidence)

        update_variants: list[dict[str, Any]] = [
            {"path": str(path_a), "changes": {"lyrics": LYRICS_TEXT}},
            {"path": str(path_a),
             "changes": {"extra_json": json.dumps({"lyrics": LYRICS_TEXT})}},
            {"path": str(path_a), "lyrics": LYRICS_TEXT},
        ]
        update, update_attempts = request_variants(client, "db_track_update", update_variants)
        evidence["update"] = update
        evidence["intentos_update"] = update_attempts

        # La letra debe persistir en la fila, no solo aparecer en la respuesta.
        reread, reread_attempts = request_variants(client, "db_query", QUERY_VARIANTS)
        evidence["relectura"] = reread
        evidence["intentos_relectura"] = reread_attempts
        check(contains_text(result_of(reread), LYRICS_NEEDLE),
              f"db_track_update no persistió la letra ({LYRICS_NEEDLE}) en la pista",
              evidence)

        lyrics_hit, lyrics_attempts = request_variants(client, "db_query", [
            {"filters": {"search": LYRICS_NEEDLE}},
            {"filters": {"lyrics": LYRICS_NEEDLE}},
            {"filters": {"q": LYRICS_NEEDLE}},
        ])
        lyrics_result = result_of(lyrics_hit)
        evidence["busqueda_por_letra"] = lyrics_hit
        evidence["intentos_letra"] = lyrics_attempts
        check(contains_text(lyrics_result, str(path_a)),
              f"db_query por la palabra '{LYRICS_NEEDLE}' no devuelve la pista con letra",
              evidence)
        check(not contains_text(lyrics_result, str(path_b)),
              "db_query por letra devolvió también la pista de control (filtro no-op)",
              evidence)

        folder_hit, folder_attempts = request_variants(client, "db_query", [
            {"filters": {"folder_path": str(dir_a)}},
            {"filters": {"folder": str(dir_a)}},
            {"filters": {"folder_path": "busqueda_a"}},
        ])
        folder_result = result_of(folder_hit)
        evidence["busqueda_por_carpeta"] = folder_hit
        evidence["intentos_carpeta"] = folder_attempts
        check(contains_text(folder_result, str(path_a)),
              "db_query por folder_path no devuelve la pista de esa carpeta", evidence)
        check(not contains_text(folder_result, str(path_b)),
              "db_query por folder_path devolvió la carpeta de control (filtro no-op)",
              evidence)

        negative, negative_attempts = request_variants(client, "db_query", [
            {"filters": {"search": NONEXISTENT_TITLE}},
        ])
        evidence["consulta_inexistente"] = negative
        evidence["intentos_inexistentes"] = negative_attempts
        check(not contains_text(result_of(negative), str(path_a)),
              "db_query con un término inexistente devolvió la pista con letra", evidence)
        return evidence, (
            f"db_query encontró la pista por lyrics ('{LYRICS_NEEDLE}') y por "
            "folder_path, excluyendo la carpeta de control"
        )

    report.case("S0 M5: status base (bridge vivo, 2 decks)", baseline_case)
    report.case("V1 M5: status expone VU >= 0 por deck", vu_case)
    report.case("A1 M5: get_analysis devuelve key (cadena o null)", key_case)
    report.case("M1 M5: db_import_mix crea playlist con 0 tracks", import_mix_case)
    report.case("D1 M5: db_stats refleja la playlist importada", stats_case)
    report.case("Q1 M5: db_query sigue funcionando", query_case)
    report.case("K1 M5: set_eq/set_gain mantienen el snapshot válido", knobs_case)
    report.case("F1 M5: formatos soportados (.mp3/.m4a/.ogg/.opus/.wav)", formats_case)
    report.case("S2 M5: stems semánticos voice|bass|instruments|percussion",
                semantic_stems_case)
    report.case("B1 M5: búsqueda total por lyrics y folder_path", full_search_case)
    print(f"       pushes state_changed observados: {len(client.events)} "
          "(informativo; no bloquea)")


# --------------------------------------------------------------------------- #
# Main
# --------------------------------------------------------------------------- #
def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="E2E M5 de juicy-spicy (stdlib)")
    parser.add_argument("--port", type=int, default=DEFAULT_PORT,
                        help=f"puerto TCP del daemon (default: {DEFAULT_PORT})")
    parser.add_argument("--daemon-timeout", type=float, default=DEFAULT_DAEMON_TIMEOUT,
                        help=f"segundos de espera al puerto (default: {DEFAULT_DAEMON_TIMEOUT})")
    parser.add_argument("--demo-path", type=Path, default=DEMO_WAV,
                        help="WAV analizado en A1 (default: assets/audio/demo.wav)")
    parser.add_argument("--mix-path", type=Path, default=MIX_FILE,
                        help="playlist .mix importada en M1 "
                             "(default: projects/playlists/juicy-spicy.mix)")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    demo_wav = args.demo_path.resolve()
    mix_file = args.mix_path.resolve()
    report = Report()

    daemon_logs, daemon_errors = TailBuffer(), TailBuffer()
    clients: list[JsonLineSocket] = []

    # Entorno aislado: BD y ajustes temporales, nunca los del usuario.
    work_dir = Path(tempfile.mkdtemp(prefix="juicy-e2e-m5-"))
    db_path = work_dir / "juicy.db"
    config_dir = work_dir / "config"
    config_dir.mkdir(parents=True, exist_ok=True)
    daemon_env = os.environ.copy()
    daemon_env[DB_ENV_VAR] = str(db_path)
    daemon_env[CONFIG_ENV_VAR] = str(config_dir)
    proc: subprocess.Popen | None = None

    print(f"Repo: {REPO_ROOT}")
    print(f"Daemon: cargo run -p juicy-bridge -- --port {args.port} --demo")
    print(f"BD aislada: {DB_ENV_VAR}={db_path}")
    print(f"Config aislada: {CONFIG_ENV_VAR}={config_dir}")
    print(f"Demo WAV: {demo_wav} (existe={demo_wav.is_file()})")
    print(f"Playlist .mix: {mix_file} (existe={mix_file.is_file()})")
    print("-" * 72)

    try:
        proc = start_daemon(args.port, daemon_logs, daemon_errors, daemon_env)
        wait_for_port(args.port, proc, args.daemon_timeout, daemon_errors)
        client = JsonLineSocket(HOST, args.port)
        clients.append(client)
        baseline = best_effort_stats(client)  # conteos antes de importar el .mix
        run_m5_cases(report, client, baseline, demo_wav, mix_file, work_dir)
    except Exception as exc:  # noqa: BLE001 - fallo de arranque = FAIL global
        report.add_setup_failure(f"{type(exc).__name__}: {exc}")
    finally:
        for active in clients:
            active.close()
        # Garantía: el daemon muere siempre, incluso si un caso lanzó excepción.
        terminate_process(proc)
        shutil.rmtree(work_dir, ignore_errors=True)

    print("-" * 72)
    print(f"stdout del daemon (tail):\n{daemon_logs.tail(10)}")
    print(f"stderr del daemon (tail):\n{daemon_errors.tail(10)}")
    print(f"RESUMEN: {report.summary()}")
    return 0 if report.ok else 1


if __name__ == "__main__":
    sys.exit(main())
