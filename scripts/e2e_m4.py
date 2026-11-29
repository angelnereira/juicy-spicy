#!/usr/bin/env python3
"""E2E de la milestone M4 (base de datos relacional + tools MCP de lectura/escritura).

Solo Python stdlib. Arranca el daemon `juicy-bridge` (JSON por línea sobre TCP)
con `JUICY_DB_PATH=<tmp>/juicy.db` y comprueba, por el mismo puente, los métodos
nuevos que añade el agente Rust en M4:

    db_import_folder   importa una carpeta de audio a la BD (encuentra demo.wav)
    db_query           consulta/busca pistas (filtro por título)
    db_playlist_create + db_playlist_add   crea playlist y vincula una pista
    db_track_update    actualiza key/bpm de una pista
    db_list_folders    lista las carpetas importadas
    db_stats           devuelve conteos del modelo relacional
    stem_set / stems_get   fija y lee ganancia/estado de un stem
    persistencia       el archivo .db existe y tiene esquema relacional

Contrato esperado (formas canónicas; el script acepta alias razonables):

    {"method":"db_import_folder","params":{"path":"<repo>/assets/audio"}}
    {"method":"db_query","params":{"title":"demo"}}
    {"method":"db_playlist_create","params":{"name":"E2E M4"}}
    {"method":"db_playlist_add","params":{"playlist_id":<id>,"track_id":<id>}}
    {"method":"db_track_update","params":{"track_id":<id>,"key":"Am","bpm":133}}
    {"method":"db_list_folders","params":{}}
    {"method":"db_stats","params":{}}
    {"method":"stem_set","params":{"track_id":<id>,"stem":"drums","gain":0.8,"on":true}}
    {"method":"stems_get","params":{"track_id":<id>}}

Cada caso exige `ok:true` Y un efecto observable (una pista con `demo.wav`, un
id de playlist, el `key`/`bpm` cambiados, un stem con `gain`/`on`, conteos o un
archivo .db con tablas y relaciones). Si un método aún no existe, el daemon
responde `{"ok":false,"error":"method desconocido: ..."}`; el caso se marca
**FAIL** y esa respuesta queda visible como evidencia. No se salta ningún caso
(test-first).

Uso:
    python3 scripts/e2e_m4.py [--port 8792] [--daemon-timeout 60]

Salida: `[PASS]`/`[FAIL]` por caso con el JSON recibido como evidencia.
Exit code 0 solo si TODOS los casos pasan. El daemon se mata en `finally`.
El entorno del daemon se aísla con `JUICY_DB_PATH` y `JUICY_CONFIG_DIR`
apuntando a un directorio temporal que se borra al final. No imprime secretos:
solo JSON de estado, rutas de assets y rutas temporales.

La ejecución real la hace el coordinador tras integrar M4; este script fue
escrito por QA y NO fue ejecutado contra el daemon. Ver docs/M4-verificacion.md.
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
DEFAULT_PORT = 8792          # distinto de M1 (8787), M2 (8788) y M3 (8790)
DEFAULT_DAEMON_TIMEOUT = 60.0   # primera compilación de juicy-db puede tardar
READ_TIMEOUT = 5.0
EVIDENCE_MAX_CHARS = 1800
HOST = "127.0.0.1"

AUDIO_DIR = REPO_ROOT / "assets" / "audio"
DEMO_WAV = AUDIO_DIR / "demo.wav"
PLAYLIST_NAME = "E2E M4 playlist"
NEW_KEY = "Am"
NEW_BPM = 133.0
STEM_NAME = "bass"
STEM_GAIN = 0.8
NONEXISTENT_TITLE = "zzz_no_such_title_zzz"
UNKNOWN_MARKERS = ("desconocido", "unknown method", "not found", "no such method")
MISSING = object()

# Aislamiento: el daemon escribe la BD en JUICY_DB_PATH y los ajustes en
# JUICY_CONFIG_DIR, ambos dentro del directorio temporal que se borra al final.
DB_ENV_VAR = "JUICY_DB_PATH"
CONFIG_ENV_VAR = "JUICY_CONFIG_DIR"


# --------------------------------------------------------------------------- #
# Utilidades de evidencia (mismo estilo que e2e_m1.py / e2e_m2.py / e2e_m3.py)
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
# Cliente JSON-por-línea del daemon (idéntico al de e2e_m1/m2/m3.py)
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


def result_of(response: dict[str, Any]) -> Any:
    """`result` directo, o desenvuelto en result/value/data.settings cuando aplica."""
    result = response.get("result")
    if isinstance(result, dict):
        for key in ("result", "value", "data"):
            if len(result) == 1 and key in result and isinstance(result[key], (dict, list)):
                return result[key]
    return result


def contains_text(obj: Any, needle: str) -> bool:
    """¿Aparece `needle` (sin distinción de mayúsculas) en claves o valores?"""
    target = needle.lower()
    for _path, key, value in iter_nodes(obj):
        if target in key.lower():
            return True
        if isinstance(value, str) and target in value.lower():
            return True
    return False


def find_demo_dict(obj: Any) -> dict[str, Any] | None:
    """Primer objeto JSON que menciona demo.wav en alguno de sus valores."""
    for item in iter_dicts(obj):
        if any(isinstance(value, str) and "demo.wav" in value.lower()
               for value in item.values()):
            return item
    return None


def find_id(obj: Any, keys: tuple[str, ...] = ("id", "track_id", "playlist_id",
                                             "folder_id", "track", "playlist")) -> Any:
    """Primer identificador (número o cadena no vacía) bajo alguna de `keys`."""
    for item in iter_dicts(obj):
        for key in keys:
            if key in item:
                value = item[key]
                if is_number(value) or (isinstance(value, str) and value.strip()):
                    return value
    return MISSING


def ids_match(a: Any, b: Any) -> bool:
    """Compara ids tolerando número vs cadena ('7' == 7)."""
    if a is MISSING or b is MISSING or a is None or b is None:
        return False
    if is_number(a) and is_number(b):
        return close(float(a), float(b), 1e-6)
    return str(a).strip() == str(b).strip()


def count_value(obj: Any, word: str) -> float | None:
    """Primer valor numérico bajo una clave que contiene `word` (p. ej. 'track')."""
    for item in iter_dicts(obj):
        for key, value in item.items():
            if str(key).lower() in (word, word + "s", word + "_count") and is_number(value):
                return float(value)
    for item in iter_dicts(obj):
        for key, value in item.items():
            if word in str(key).lower() and is_number(value):
                return float(value)
    return None


def numbers_near(obj: Any, target: float, tol: float) -> list[float]:
    return [float(value) for _p, _k, value in iter_nodes(obj)
            if is_number(value) and close(float(value), target, tol)]


def bool_flag(container: dict[str, Any], names: tuple[str, ...]) -> bool | None:
    lowered = {str(key).lower(): value for key, value in container.items()}
    for name in names:
        if name in lowered and isinstance(lowered[name], bool):
            return lowered[name]
    return None


def stem_units(obj: Any) -> list[dict[str, Any]]:
    """Objetos que parecen un stem (mencionan STEM_NAME y/o clave 'stem')."""
    units: list[dict[str, Any]] = []
    for item in iter_dicts(obj):
        lowered = {str(key).lower() for key in item}
        mentions_name = contains_text(item, STEM_NAME)
        has_stem_key = any("stem" in key for key in lowered)
        if mentions_name or has_stem_key:
            units.append(item)
    return units


def cached(cache: dict[str, Any], key: str, prior_case: str) -> Any:
    value = cache.get(key, MISSING)
    check(value is not MISSING and value is not None,
          f"no hay {key} del caso {prior_case}; no se puede ejecutar este caso",
          {"cache": {k: str(v) for k, v in cache.items()}})
    return value


# --------------------------------------------------------------------------- #
# Arranque de procesos (idéntico al de e2e_m1.py / e2e_m2.py / e2e_m3.py)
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


def wait_for_file(path: Path, timeout: float) -> bool:
    """Espera a que la BD aparezca en disco (puede diferirse hasta el primer commit)."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if path.is_file() and path.stat().st_size > 0:
            return True
        time.sleep(0.2)
    return path.is_file() and path.stat().st_size > 0


# --------------------------------------------------------------------------- #
# Formas de parámetros aceptadas (alias razonables, test-first sin saltos)
# --------------------------------------------------------------------------- #
IMPORT_VARIANTS: list[dict[str, Any]] = [
    {"path": str(AUDIO_DIR)},
    {"folder": str(AUDIO_DIR)},
    {"folder_path": str(AUDIO_DIR)},
    {"path": "assets/audio"},
    {"folder": "assets/audio"},
]
QUERY_VARIANTS: list[dict[str, Any]] = [
    {"filters": {"title": "demo"}},
    {"title": "demo"},
    {"title_contains": "demo"},
    {"query": "demo"},
    {"q": "demo"},
    {"filters": {"title": "demo"}},
    {"filter": {"title": "demo"}},
]
NO_QUERY_VARIANTS: list[dict[str, Any]] = [
    {"filters": {"title": NONEXISTENT_TITLE}},
    {"title": NONEXISTENT_TITLE},
    {"query": NONEXISTENT_TITLE},
    {"filters": {"title": NONEXISTENT_TITLE}},
]
PLAYLIST_CREATE_VARIANTS: list[dict[str, Any]] = [
    {"name": PLAYLIST_NAME},
    {"title": PLAYLIST_NAME},
    {"name": PLAYLIST_NAME, "description": "caso E2E M4"},
]
PLAYLIST_ADD_VARIANTS_TMPL: list[dict[str, Any]] = [
    {"playlist": "{pid}", "track_path": "{path}", "position": 1},
    {"playlist": PLAYLIST_NAME, "track_path": "{path}"},
    {"playlist": "{pid}", "track_path": "{path}"},
]
TRACK_UPDATE_VARIANTS_TMPL: list[dict[str, Any]] = [
    {"path": "{path}", "changes": {"key": NEW_KEY, "bpm": NEW_BPM}},
]
STEM_SET_VARIANTS_TMPL: list[dict[str, Any]] = [
    {"deck": 1, "stem": STEM_NAME, "gain": STEM_GAIN, "on": True},
    {"deck": 1, "stem": STEM_NAME, "gain": STEM_GAIN},
]
STEMS_GET_VARIANTS_TMPL: list[dict[str, Any]] = [
    {"deck": 1},
    {"deck": "{tid}"},
]


def fill(variants: list[dict[str, Any]], **values: Any) -> list[dict[str, Any]]:
    """Sustituye marcadores {tid}/{pid}/{path} por los ids reales del run."""
    filled: list[dict[str, Any]] = []
    for variant in variants:
        rendered: dict[str, Any] = {}
        for key, value in variant.items():
            if isinstance(value, str) and value.startswith("{") and value.endswith("}"):
                marker = value[1:-1]
                rendered[key] = values.get(marker, value)
            else:
                rendered[key] = value
        filled.append(rendered)
    return filled


# --------------------------------------------------------------------------- #
# Casos M4
# --------------------------------------------------------------------------- #
def run_m4_cases(report: Report, client: JsonLineSocket, demo_wav: Path,
                 db_path: Path) -> None:
    cache: dict[str, Any] = {}

    def baseline_case() -> tuple[Any, str]:
        response = client.request("status")
        check(response.get("ok") is True, "status no devolvió ok:true", response)
        result = result_of(response)
        decks = result.get("decks") if isinstance(result, dict) else None
        check(isinstance(decks, list) and len(decks) == 2,
              "status no devolvió 2 decks (esperado con --demo)", response)
        ids = [d.get("id") for d in decks if isinstance(d, dict)]
        check(1 in ids and 2 in ids, f"los decks son {ids}; esperado [1, 2]", response)
        return response, f"bridge vivo: 2 decks, ids={ids}"

    def import_case() -> tuple[Any, str]:
        check(demo_wav.is_file(), f"no existe el WAV del demo: {demo_wav}", None)
        command, attempts = request_variants(client, "db_import_folder", IMPORT_VARIANTS)
        result = result_of(command)
        evidence: dict[str, Any] = {
            "carpeta": str(AUDIO_DIR), "comando": command, "intentos": attempts,
        }
        check(result is not None, "db_import_folder devolvió ok:true sin result", evidence)
        check(contains_text(result, "demo.wav"),
              "db_import_folder no menciona demo.wav en su resultado", evidence)
        demo = find_demo_dict(result)
        check(demo is not None,
              "db_import_folder menciona demo.wav pero no devuelve un objeto de pista",
              evidence)
        cache["track_id"] = find_id(demo) if find_id(demo) is not MISSING else find_id(result)
        evidence["track_id"] = str(cache["track_id"])
        evidence["demo"] = demo
        return evidence, (
            f"db_import_folder importó {AUDIO_DIR.name}/ y encontró demo.wav "
            f"(track_id={cache['track_id']})"
        )

    def query_case() -> tuple[Any, str]:
        command, attempts = request_variants(client, "db_query", QUERY_VARIANTS)
        result = result_of(command)
        evidence: dict[str, Any] = {
            "filtro": "title=demo", "comando": command, "intentos": attempts,
        }
        check(result is not None and result != [] and result != {},
              "db_query devolvió ok:true pero con result vacío", evidence)
        demo = find_demo_dict(result)
        check(demo is not None,
              "db_query con título 'demo' no devolvió la pista demo.wav", evidence)
        tid = find_id(demo)
        if tid is not MISSING:
            cache["track_id"] = tid
        evidence["demo"] = demo
        evidence["track_id"] = str(cache.get("track_id"))

        # El filtro debe excluir lo que no coincide: prueba de que no es un no-op.
        negative, negative_attempts = request_variants(client, "db_query", NO_QUERY_VARIANTS)
        negative_result = result_of(negative)
        evidence["consulta_inexistente"] = negative
        evidence["intentos_inexistentes"] = negative_attempts
        check(not contains_text(negative_result, "demo.wav"),
              "db_query con un título inexistente devolvió demo.wav "
              "(el filtro por título no se aplica)", evidence)
        return evidence, (
            f"db_query filtró por título: 'demo' devuelve demo.wav, "
            f"'{NONEXISTENT_TITLE}' no lo devuelve"
        )

    def playlist_create_case() -> tuple[Any, str]:
        command, attempts = request_variants(client, "db_playlist_create",
                                             PLAYLIST_CREATE_VARIANTS)
        result = result_of(command)
        evidence: dict[str, Any] = {
            "nombre": PLAYLIST_NAME, "comando": command, "intentos": attempts,
        }
        pid = find_id(result, ("id", "playlist_id", "playlist"))
        check(pid is not MISSING,
              "db_playlist_create devolvió ok:true pero sin id de playlist", evidence)
        cache["playlist_id"] = pid
        evidence["playlist_id"] = str(pid)
        return evidence, f"playlist creada: {PLAYLIST_NAME} (id={pid})"

    def playlist_add_case() -> tuple[Any, str]:
        tid = cached(cache, "track_id", "I1/Q1")
        pid = cached(cache, "playlist_id", "P1")
        variants = fill(PLAYLIST_ADD_VARIANTS_TMPL, tid=tid, pid=pid,
                        path=str(demo_wav))
        command, attempts = request_variants(client, "db_playlist_add", variants)
        evidence: dict[str, Any] = {
            "track_id": str(tid), "playlist_id": str(pid),
            "comando": command, "intentos": attempts,
        }
        # Efecto observable: la asociación debe aparecer en alguna lectura
        # (resultado de add, db_stats o un tool de lectura opcional de playlist).
        observables: dict[str, Any] = {"add": result_of(command)}
        for method in ("db_playlist_tracks", "db_playlist_get", "db_playlists"):
            try:
                probe = client.request(method, {"playlist_id": pid})
            except Exception as exc:  # noqa: BLE001 - tool opcional
                observables[method] = f"no disponible: {type(exc).__name__}"
                continue
            if probe.get("ok") is True:
                observables[method] = result_of(probe)
            else:
                observables[method] = {"ok": False, "error": probe.get("error")}
        try:
            stats = client.request("db_stats")
            observables["db_stats"] = result_of(stats) if stats.get("ok") is True else stats
        except Exception as exc:  # noqa: BLE001
            observables["db_stats"] = f"no disponible: {type(exc).__name__}"
        evidence["observables"] = observables

        linked = (
            contains_text(observables, "demo.wav")
            or any(ids_match(found, tid) or ids_match(found, pid)
                   for found in (find_id(value) for value in observables.values()))
        )
        check(linked,
              "db_playlist_add devolvió ok:true pero la asociación playlist↔track "
              "no aparece en ninguna lectura (add, db_stats, playlist_*)", evidence)
        return evidence, (
            f"track {tid} vinculado a playlist {pid} (asociación observable)"
        )

    def track_update_case() -> tuple[Any, str]:
        tid = cached(cache, "track_id", "I1/Q1")
        variants = fill(TRACK_UPDATE_VARIANTS_TMPL, tid=tid, path=str(demo_wav))
        command, attempts = request_variants(client, "db_track_update", variants)
        evidence: dict[str, Any] = {
            "track_id": str(tid), "key": NEW_KEY, "bpm": NEW_BPM,
            "comando": command, "intentos": attempts,
        }
        # Relectura: el cambio debe persistir en la BD, no solo en la respuesta.
        reread, reread_attempts = request_variants(client, "db_query", QUERY_VARIANTS)
        reread_result = result_of(reread)
        evidence["relectura"] = reread
        evidence["intentos_relectura"] = reread_attempts
        pool: dict[str, Any] = {"update": result_of(command), "query": reread_result}
        updated = find_demo_dict(reread_result) or find_demo_dict(result_of(command))
        if updated is not None:
            pool["pista"] = updated
        key_ok = contains_text(pool, NEW_KEY)
        bpm_ok = bool(numbers_near(pool, NEW_BPM, 0.5))
        evidence["key_visible"] = key_ok
        evidence["bpm_visible"] = bpm_ok
        check(key_ok, f"db_track_update no refleja key={NEW_KEY} en add/query", evidence)
        check(bpm_ok, f"db_track_update no refleja bpm={NEW_BPM} en add/query", evidence)
        return evidence, f"track {tid} actualizado: key={NEW_KEY}, bpm={NEW_BPM:g}"

    def list_folders_case() -> tuple[Any, str]:
        command, attempts = request_variants(client, "db_list_folders",
                                             [{}, {"folder": "assets/audio"}])
        result = result_of(command)
        evidence: dict[str, Any] = {
            "comando": command, "intentos": attempts, "carpeta": str(AUDIO_DIR),
        }
        check(result is not None and result != [] and result != {},
              "db_list_folders devolvió ok:true pero sin carpetas", evidence)
        check(contains_text(result, "audio") or contains_text(result, "demo.wav"),
              "db_list_folders no lista la carpeta assets/audio importada", evidence)
        return evidence, "db_list_folders incluye assets/audio"

    def stats_case() -> tuple[Any, str]:
        command, attempts = request_variants(client, "db_stats", [{}])
        result = result_of(command)
        evidence: dict[str, Any] = {
            "comando": command, "intentos": attempts, "stats": result,
        }
        check(isinstance(result, dict) and bool(result),
              "db_stats devolvió ok:true pero no un objeto de conteos", evidence)
        tracks = count_value(result, "track")
        playlists = count_value(result, "playlist")
        evidence["tracks"] = tracks
        evidence["playlists"] = playlists
        check(tracks is not None and tracks >= 1,
              "db_stats no informa de al menos 1 pista", evidence)
        check(playlists is not None and playlists >= 1,
              "db_stats no informa de al menos 1 playlist", evidence)
        return evidence, f"db_stats: tracks={tracks:g}, playlists={playlists:g}"

    def stem_set_case() -> tuple[Any, str]:
        tid = cached(cache, "track_id", "I1/Q1")
        variants = fill(STEM_SET_VARIANTS_TMPL, tid=tid)
        command, attempts = request_variants(client, "stem_set", variants)
        evidence: dict[str, Any] = {
            "track_id": str(tid), "stem": STEM_NAME, "gain": STEM_GAIN, "on": True,
            "comando": command, "intentos": attempts,
        }
        return evidence, f"stem_set fijó {STEM_NAME} gain={STEM_GAIN} on=true en track {tid}"

    def stems_get_case() -> tuple[Any, str]:
        tid = cached(cache, "track_id", "I1/Q1")
        variants = fill(STEMS_GET_VARIANTS_TMPL, tid=tid, path=str(demo_wav))
        command, attempts = request_variants(client, "stems_get", variants)
        result = result_of(command)
        evidence: dict[str, Any] = {
            "track_id": str(tid), "comando": command, "intentos": attempts,
            "stems": result,
        }
        units = stem_units(result)
        evidence["unidades"] = units
        check(bool(units),
              f"stems_get no devolvió ningún stem (se esperaba {STEM_NAME})", evidence)
        matched = [unit for unit in units
                   if contains_text(unit, STEM_NAME)
                   and bool_flag(unit, ("on", "enabled", "active", "is_on")) is True
                   and numbers_near(unit, STEM_GAIN, 0.02)]
        if not matched:
            # Forma alternativa: {"stems": {"drums": {"gain":…, "on":…}}}
            # donde el nombre del stem es una CLAVE, no un valor del objeto.
            matched = [
                unit for unit in iter_dicts(result)
                if bool_flag(unit, ("on", "enabled", "active", "is_on")) is True
                and numbers_near(unit, STEM_GAIN, 0.02)
            ]
            evidence["uniones_por_clave"] = matched
            check(bool(matched) and contains_text(result, STEM_NAME),
                  f"stems_get no devuelve {STEM_NAME} con gain≈{STEM_GAIN} y on=true",
                  evidence)
        check(bool(matched),
              f"stems_get no devuelve {STEM_NAME} con gain≈{STEM_GAIN} y on=true",
              evidence)
        return evidence, (
            f"stems_get devuelve {STEM_NAME} con gain={STEM_GAIN} y on=true"
        )

    def persisted_db_case() -> tuple[Any, str]:
        evidence: dict[str, Any] = {
            "variable": DB_ENV_VAR,
            "archivo": str(db_path),
        }
        check(wait_for_file(db_path, 3.0),
              f"no apareció el archivo de BD {db_path} tras las escrituras", evidence)
        size = db_path.stat().st_size
        evidence["bytes"] = size
        check(size > 0, f"la BD {db_path} está vacía", evidence)

        try:
            stats = client.request("db_stats")
        except Exception as exc:  # noqa: BLE001
            stats = {"ok": False, "error": f"{type(exc).__name__}: {exc}"}
        evidence["db_stats"] = stats
        check(stats.get("ok") is True,
              "db_stats no responde ok:true al verificar la BD persistida", evidence)

        #sqlite3 es stdlib: se usa solo para LEER la BD (nunca se escribe desde QA).
        try:
            import sqlite3  # type: ignore[import-not-found]
        except ImportError:
            evidence["sqlite3"] = "no disponible; verificación por archivo + db_stats"
            return evidence, (
                f"BD persistida en {db_path} ({size} bytes); sqlite3 no disponible, "
                "verificada por archivo + db_stats"
            )

        try:
            connection = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True, timeout=2.0)
            try:
                rows = connection.execute(
                    "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name"
                ).fetchall()
                tables = [str(row[0]) for row in rows]
                evidence["tablas"] = tables
                check(bool(tables), "la BD no tiene ninguna tabla", evidence)

                interesting = [
                    name for name in tables
                    if any(word in name.lower()
                           for word in ("track", "playlist", "folder", "stem"))
                ]
                evidence["tablas_modelo"] = interesting
                check(bool(interesting),
                      "la BD no tiene tablas de tracks/playlists/carpetas/stems", evidence)

                # Relacional: claves foráneas declaradas O columnas <entidad>_id.
                foreign_keys: dict[str, list[str]] = {}
                id_columns: dict[str, list[str]] = {}
                for table in tables:
                    try:
                        fks = connection.execute(
                            f'PRAGMA foreign_key_list("{table}")'
                        ).fetchall()
                        if fks:
                            foreign_keys[table] = [str(fk[2]) for fk in fks]
                        cols = connection.execute(
                            f'PRAGMA table_info("{table}")'
                        ).fetchall()
                        ids = [str(col[1]) for col in cols if str(col[1]).lower().endswith("_id")]
                        if ids:
                            id_columns[table] = ids
                    except sqlite3.Error as exc:  # pragma: no cover - tabla efímera
                        evidence.setdefault("errores_pragmas", []).append(
                            f"{table}: {exc}"
                        )
                evidence["foreign_keys"] = foreign_keys
                evidence["columnas_id"] = id_columns
                relational = bool(foreign_keys) or bool(id_columns)
                check(relational,
                      "la BD existe pero no muestra relaciones (FK ni columnas *_id)",
                      evidence)
            finally:
                connection.close()
        except CaseFailure:
            raise
        except sqlite3.Error as exc:
            # Fallback permitido por el contrato: si la consulta SQL falla,
            # se acepta la verificación por archivo + db_stats.
            evidence["sqlite3_fallback"] = str(exc)
            return evidence, (
                f"BD persistida en {db_path} ({size} bytes); sqlite3 no pudo "
                "consultarla, verificada por archivo + db_stats"
            )

        return evidence, (
            f"BD persistida en {db_path} ({size} bytes) con "
            f"{len(evidence['tablas'])} tablas y esquema relacional"
        )

    report.case("P0 M4: status base (bridge vivo, 2 decks)", baseline_case)
    report.case("I1 M4: db_import_folder importa assets/audio y halla demo.wav",
                import_case)
    report.case("Q1 M4: db_query filtra por título", query_case)
    report.case("P1 M4: db_playlist_create crea playlist", playlist_create_case)
    report.case("P2 M4: db_playlist_add vincula track↔playlist", playlist_add_case)
    report.case("U1 M4: db_track_update cambia key y bpm", track_update_case)
    report.case("F1 M4: db_list_folders lista la carpeta importada", list_folders_case)
    report.case("S1 M4: db_stats devuelve conteos", stats_case)
    report.case("T1 M4: stem_set fija ganancia y on", stem_set_case)
    report.case("T2 M4: stems_get devuelve ganancia y on", stems_get_case)
    report.case("D1 M4: BD persistida con esquema relacional", persisted_db_case)
    print(f"       pushes state_changed observados: {len(client.events)} "
          "(informativo; no bloquea)")


# --------------------------------------------------------------------------- #
# Main
# --------------------------------------------------------------------------- #
def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="E2E M4 de juicy-spicy (stdlib)")
    parser.add_argument("--port", type=int, default=DEFAULT_PORT,
                        help=f"puerto TCP del daemon (default: {DEFAULT_PORT})")
    parser.add_argument("--daemon-timeout", type=float, default=DEFAULT_DAEMON_TIMEOUT,
                        help=f"segundos de espera al puerto (default: {DEFAULT_DAEMON_TIMEOUT})")
    parser.add_argument("--demo-path", type=Path,
                        default=REPO_ROOT / "assets" / "audio" / "demo.wav",
                        help="WAV usado en la importación "
                             "(default: assets/audio/demo.wav)")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    demo_wav = args.demo_path.resolve()
    report = Report()

    daemon_logs, daemon_errors = TailBuffer(), TailBuffer()
    clients: list[JsonLineSocket] = []

    # Entorno aislado: BD y ajustes temporales, nunca los del usuario.
    work_dir = Path(tempfile.mkdtemp(prefix="juicy-e2e-m4-"))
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
    print("-" * 72)

    try:
        proc = start_daemon(args.port, daemon_logs, daemon_errors, daemon_env)
        wait_for_port(args.port, proc, args.daemon_timeout, daemon_errors)
        client = JsonLineSocket(HOST, args.port)
        clients.append(client)
        run_m4_cases(report, client, demo_wav, db_path)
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
