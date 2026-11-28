#!/usr/bin/env python3
"""E2E de la milestone M2 (juicy-spicy). Solo Python stdlib.

Arranca el daemon juicy-bridge (JSON por línea sobre TCP) y comprueba por el
mismo puente los casos nuevos de M2: settings (get/set), biblioteca
(scan/load), que `status` sigue exponiendo los dos decks y la persistencia de
settings en disco entre ejecuciones del daemon (S3, reinicio incluido).

Uso:
    python3 scripts/e2e_m2.py [--port 8788] [--daemon-timeout 30]

Salida: informe PASS/FAIL por caso con el JSON recibido como evidencia.
Exit code 0 solo si TODOS los casos pasan. El daemon se mata en `finally`.
Los settings se aíslan con JUICY_CONFIG_DIR=<dir temporal> y se borran al final.
No imprime secretos: solo JSON de estado/settings y rutas de assets.

La ejecución real la hace el coordinador tras integrar M2; este script fue
escrito por QA y NO fue ejecutado contra el daemon. Ver docs/M2-verificacion.md.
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
from typing import Any, Callable

# La raíz del repo es el padre de scripts/ (funciona desde cualquier cwd).
REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_PORT = 8788          # distinto de M1 (8787) para poder correr ambos
DEFAULT_DAEMON_TIMEOUT = 30.0
READ_TIMEOUT = 5.0
EVIDENCE_MAX_CHARS = 1800
HOST = "127.0.0.1"

DECK_ID = 2                  # library_load se prueba en el deck 2
EXPECTED_DECK_IDS = {1, 2}
BPM_ALIASES = ("bpm", "bpm_estimated", "estimated_bpm")
PATH_ALIASES = ("path", "file", "filepath", "name", "uri")
ENTRY_LIST_ALIASES = ("tracks", "files", "entries", "items", "library")
MISSING = object()           # distingue "clave ausente" de "valor null"

# Persistencia (crates/juicy-core/src/settings.rs): JUICY_CONFIG_DIR redirige
# el directorio y el archivo es settings.json. Se usa un dir temporal para no
# tocar la configuración real del usuario.
SETTINGS_ENV_VAR = "JUICY_CONFIG_DIR"
SETTINGS_FILE_NAME = "settings.json"
# Claves seguras para el centinela: cambiar bridge_port/bridge_host alteraría
# el enlace TCP y haría imposible el reinicio en el MISMO puerto.
SAFE_SETTING_KEYS = ("theme_seed", "last_project", "audio_latency_ms")
DANGEROUS_SETTING_KEYS = ("port", "host", "addr", "bind", "socket", "url")


# --------------------------------------------------------------------------- #
# Utilidades de evidencia (mismo estilo que e2e_m1.py)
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


def is_scalar(value: Any) -> bool:
    """Los ajustes son pares clave -> escalar (bool/número/string/null)."""
    return value is None or isinstance(value, (bool, int, float, str))


def same_value(left: Any, right: Any) -> bool:
    """Igualdad estricta para booleanos (True == 1 no cuenta como cambio)."""
    return isinstance(left, bool) == isinstance(right, bool) and left == right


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
        except Exception as exc:  # noqa: BLE001 - queremos cualquier fallo como FAIL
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
# Cliente JSON-por-línea del daemon (idéntico al de e2e_m1.py)
# --------------------------------------------------------------------------- #
class JsonLineSocket:
    def __init__(self, host: str, port: int, read_timeout: float = READ_TIMEOUT) -> None:
        self.sock = socket.create_connection((host, port), timeout=read_timeout)
        self.sock.settimeout(read_timeout)
        self._buffer = bytearray()
        self._next_id = 0
        self.events: list[dict[str, Any]] = []  # pushes {"event":"state_changed",...}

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
            self.events.append(msg)  # respuesta de otro id / push inesperado


# --------------------------------------------------------------------------- #
# Helpers de contrato M2
# --------------------------------------------------------------------------- #
def find_deck(state: Any, deck_id: int = DECK_ID) -> dict[str, Any]:
    check(isinstance(state, dict), "el estado no es un objeto JSON", state)
    decks = state.get("decks")
    check(isinstance(decks, list) and bool(decks), "result.decks no es una lista no vacía", state)
    for deck in decks:
        if isinstance(deck, dict) and deck.get("id") == deck_id:
            return deck
    check(False, f"no hay deck con id={deck_id} en {fmt_evidence(decks)}", state)
    raise AssertionError("unreachable")


def value_for_key(result: Any, key: str) -> Any:
    """Busca `key` en un resultado de settings_get/set, con envoltorios comunes."""
    if isinstance(result, dict):
        if key in result:
            return result[key]
        for wrapper in ("settings", "result", "values"):
            nested = result.get(wrapper)
            if isinstance(nested, dict) and key in nested:
                return nested[key]
    return MISSING


def pick_bool_setting(settings: dict[str, Any]) -> tuple[str, bool]:
    """Elige un ajuste booleano para probar settings_set sin ambigüedad de tipo."""
    prefer = ("autoplay", "auto_play", "quantize", "vinyl_mode", "vinyl")
    bools = [(k, v) for k, v in settings.items() if isinstance(v, bool)]
    check(bool(bools),
          "no hay ningún ajuste booleano para probar settings_set "
          "(se espera p. ej. autoplay/quantize/vinyl_mode)",
          settings)
    for wanted in prefer:
        for key, value in bools:
            if wanted in key.lower():
                return key, value
    return bools[0]


def sentinel_for(key: str, value: Any) -> Any:
    """Valor distinto del original y válido para el tipo del ajuste."""
    token = f"qa-e2e-m2-s3-{int(time.time())}"
    if isinstance(value, bool):
        return not value
    if is_number(value):
        # 987 está dentro del rango de audio_latency_ms (0..1000) del backend.
        return 987 if not same_value(value, 987) else 42
    if value is None or isinstance(value, str):
        return f"{token}-{key}"
    return token


def pick_persistent_setting(settings: dict[str, Any]) -> tuple[str, Any, Any]:
    """Elige (clave, original, centinela) sin alterar el enlace TCP."""
    candidates = [
        (k, v) for k, v in settings.items()
        if is_scalar(v) and not any(word in k.lower() for word in DANGEROUS_SETTING_KEYS)
    ]
    check(bool(candidates),
          "no hay ajustes seguros para probar persistencia en disco "
          "(se excluyen claves de puerto/host/bind)",
          settings)
    for wanted in SAFE_SETTING_KEYS:
        for key, value in candidates:
            if key == wanted:
                return key, value, sentinel_for(key, value)
    key, value = candidates[0]
    return key, value, sentinel_for(key, value)


def extract_entries(result: Any) -> list[Any] | None:
    """Acepta `result` como lista o como objeto con una lista de entradas."""
    if isinstance(result, list):
        return result
    if isinstance(result, dict):
        for alias in ENTRY_LIST_ALIASES:
            value = result.get(alias)
            if isinstance(value, list):
                return value
    return None


def entry_bpm(entry: Any) -> Any:
    if not isinstance(entry, dict):
        return MISSING
    for alias in BPM_ALIASES:
        if alias in entry:
            return entry[alias]
    for wrapper in ("metadata", "meta"):
        nested = entry.get(wrapper)
        if isinstance(nested, dict):
            for alias in BPM_ALIASES:
                if alias in nested:
                    return nested[alias]
    return MISSING


def entry_path(entry: Any) -> Any:
    if not isinstance(entry, dict):
        return MISSING
    for alias in PATH_ALIASES:
        value = entry.get(alias)
        if isinstance(value, str) and value:
            return value
    return MISSING


# --------------------------------------------------------------------------- #
# Arranque de procesos (idéntico al de e2e_m1.py)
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
    last_error: str = "sin conexión"
    while time.monotonic() < deadline:
        if daemon.poll() is not None:
            time.sleep(0.1)  # deja que el hilo de drenaje capture el stderr final
            raise RuntimeError(
                f"el daemon terminó con rc={daemon.returncode} antes de abrir el puerto.\n"
                f"stderr:\n{errors.tail(20)}"
            )
        try:
            with socket.create_connection((HOST, port), timeout=0.5):
                time.sleep(0.05)  # deja que el accept loop quede listo
                return
        except OSError as exc:
            last_error = str(exc)
            time.sleep(0.2)
    raise TimeoutError(f"el puerto {port} no respondió en {timeout}s ({last_error})")


class DaemonController:
    """Arranca, para y reinicia el daemon con el mismo entorno aislado."""

    def __init__(self, port: int, env: dict[str, str], logs: TailBuffer,
                 errors: TailBuffer, timeout: float) -> None:
        self.port = port
        self.env = env
        self.logs = logs
        self.errors = errors
        self.timeout = timeout
        self.proc: subprocess.Popen | None = None

    def start(self) -> None:
        self.proc = start_daemon(self.port, self.logs, self.errors, self.env)
        wait_for_port(self.port, self.proc, self.timeout, self.errors)

    def stop(self) -> None:
        terminate_process(self.proc)
        self.proc = None
        # Da tiempo a liberar el puerto antes de volver a enlazarlo.
        deadline = time.monotonic() + 5.0
        while time.monotonic() < deadline:
            try:
                with socket.create_connection((HOST, self.port), timeout=0.2):
                    time.sleep(0.1)
            except OSError:
                return
        # Si sigue ocupado, start() lo reportará como fallo de arranque.

    def restart(self) -> None:
        self.stop()
        self.start()


# --------------------------------------------------------------------------- #
# Casos M2
# --------------------------------------------------------------------------- #
def run_m2_cases(report: Report, client: JsonLineSocket,
                 clients: list[JsonLineSocket], controller: DaemonController,
                 port: int, config_dir: Path, audio_dir: Path,
                 demo_wav: Path) -> None:
    # Memoria compartida entre casos: settings_get informs settings_set y
    # library_scan informa la ruta usada por library_load.
    cache: dict[str, Any] = {}

    def settings_get_case() -> tuple[Any, str]:
        response = client.request("settings_get")
        check(response.get("ok") is True, "settings_get no devolvió ok:true", response)
        settings = response.get("result")
        check(isinstance(settings, dict), "settings_get.result no es un objeto JSON", response)
        check(bool(settings), "settings_get.result está vacío (sin campos)", response)
        non_scalar = {k: v for k, v in settings.items() if not is_scalar(v)}
        check(not non_scalar,
              f"los ajustes deben ser escalares; no escalares={fmt_evidence(non_scalar)}",
              response)
        cache["settings"] = settings
        return response, (
            f"settings_get devolvió {len(settings)} campos: {sorted(settings)}"
        )

    def settings_set_case() -> tuple[Any, str]:
        settings = cache.get("settings")
        check(isinstance(settings, dict) and bool(settings),
              "no hay snapshot de settings_get previo", None)
        key, old_value = pick_bool_setting(settings)
        new_value = not old_value
        sent = {"key": key, "value": new_value, "settings": {key: new_value}}
        command = client.request("settings_set", sent)
        check(command.get("ok") is True, "settings_set no devolvió ok:true", command)

        fresh = client.request("settings_get")
        check(fresh.get("ok") is True,
              "settings_get posterior a settings_set no devolvió ok:true", fresh)
        fresh_value = value_for_key(fresh.get("result"), key)
        response_value = value_for_key(command.get("result"), key)
        evidence = {
            "enviado": sent,
            "settings_set": command,
            "settings_get_despues": fresh,
        }
        in_snapshot = fresh_value is not MISSING and same_value(fresh_value, new_value)
        in_response = response_value is not MISSING and same_value(response_value, new_value)
        check(in_snapshot or in_response,
              f"el cambio no persistió: {key}={old_value!r} -> {new_value!r}; "
              f"settings_get posterior={fresh_value!r}, respuesta={response_value!r}",
              evidence)
        where = "snapshot (settings_get posterior)" if in_snapshot else "respuesta de settings_set"
        return evidence, (
            f"settings_set {key}: {old_value!r} -> {new_value!r} persistido en {where}"
        )

    def library_scan_case() -> tuple[Any, str]:
        response = client.request("library_scan", {"path": str(audio_dir)})
        check(response.get("ok") is True, "library_scan no devolvió ok:true", response)
        result = response.get("result")
        entries = extract_entries(result)
        check(entries is not None,
              "library_scan.result no contiene una lista de entradas "
              "(se esperaba lista o {tracks|files|entries|items|library})",
              response)
        mentions = [e for e in entries if "demo.wav" in json.dumps(e, ensure_ascii=False)]
        check(bool(mentions),
              f"library_scan sobre {audio_dir} no encontró demo.wav "
              f"({len(entries)} entradas)",
              response)
        objects = [e for e in mentions if isinstance(e, dict)]
        check(bool(objects),
              "la entrada de demo.wav no es un objeto con metadatos", response)
        entry = objects[0]
        bpm = entry_bpm(entry)
        check(bpm is not MISSING,
              f"la entrada de demo.wav no expone campo bpm "
              f"({','.join(BPM_ALIASES)}); entrada={fmt_evidence(entry)}",
              response)
        check(bpm is None or is_number(bpm),
              f"bpm={bpm!r} no es un número ni null", response)
        scanned = entry_path(entry)
        if isinstance(scanned, str) and scanned:
            candidate = Path(scanned)
            if not candidate.is_absolute():
                candidate = audio_dir / candidate
            if candidate.is_file():
                cache["scanned_demo_path"] = str(candidate.resolve())
        return response, (
            f"library_scan: {len(entries)} entradas en {audio_dir}; "
            f"demo.wav encontrado con bpm={bpm!r}"
        )

    def library_load_case() -> tuple[Any, str]:
        path = cache.get("scanned_demo_path") or str(demo_wav)
        # Precondición fuerte: dejamos un track centinela en el deck 2 y exigimos
        # que library_load lo reemplace. --demo precarga el deck 2 con demo.wav,
        # así que sin este paso el caso no distinguiría un load real de un no-op.
        sentinel = str(audio_dir / "__qa_m2_sentinel__.wav")
        pre = client.request("load_track", {"deck": DECK_ID, "path": sentinel})
        pre_state = client.request("status")
        pre_track = find_deck(pre_state.get("result")).get("track")
        precondition = (
            pre.get("ok") is True
            and isinstance(pre_track, str)
            and sentinel in pre_track
        )

        command = client.request("library_load", {"deck": DECK_ID, "path": path})
        check(command.get("ok") is True, "library_load no devolvió ok:true", command)
        state = client.request("status")
        deck = find_deck(state.get("result"))
        track = deck.get("track")
        check(bool(track), f"el deck {DECK_ID} no tiene track tras library_load", state)
        check("demo.wav" in json.dumps(track, ensure_ascii=False),
              f"track={fmt_evidence(track)} no contiene demo.wav", state)
        if precondition:
            check(sentinel not in json.dumps(track, ensure_ascii=False),
                  f"library_load no reemplazó el track centinela en el deck {DECK_ID}",
                  state)
        evidence = {
            "precondicion": {
                "load_track_centinela": pre,
                "status_pre": pre_state,
                "establecida": precondition,
            },
            "library_load": command,
            "status_despues": state,
        }
        suffix = " (centinela reemplazado)" if precondition else (
            " (sin centinela: solo se verifica track presente)"
        )
        return evidence, (
            f"library_load deck={DECK_ID} path={path} -> track={fmt_evidence(track)}{suffix}"
        )

    def status_two_decks_case() -> tuple[Any, str]:
        response = client.request("status")
        check(response.get("ok") is True, "status no devolvió ok:true", response)
        result = response.get("result")
        check(isinstance(result, dict), "status.result no es un objeto JSON", response)
        decks = result.get("decks")
        check(isinstance(decks, list), "status.result.decks no es una lista", response)
        ids = [d.get("id") for d in decks if isinstance(d, dict)]
        check(len(decks) == 2,
              f"status devuelve {len(decks)} decks; esperado 2", response)
        check(set(ids) == EXPECTED_DECK_IDS,
              f"ids={ids}; esperado {sorted(EXPECTED_DECK_IDS)}", response)
        return response, f"status sigue devolviendo {len(decks)} decks, ids={ids}"

    def settings_disk_persistence_case() -> tuple[Any, str]:
        """S3 (bloqueante): el ajuste sobrevive a parar y reiniciar el daemon."""
        baseline = client.request("settings_get")
        check(baseline.get("ok") is True,
              "settings_get inicial no devolvió ok:true", baseline)
        settings = baseline.get("result")
        check(isinstance(settings, dict) and bool(settings),
              "settings_get inicial sin campos", baseline)
        key, original, sentinel = pick_persistent_setting(settings)
        evidence: dict[str, Any] = {
            "config": {
                "variable": SETTINGS_ENV_VAR,
                "directorio": str(config_dir),
                "archivo": SETTINGS_FILE_NAME,
            },
            "clave": key,
            "valor_original": None if original is MISSING else original,
            "centinela": sentinel,
            "settings_get_inicial": baseline,
        }
        restored = False

        def do_restore(active: JsonLineSocket) -> None:
            """Restaura el valor previo y lo verifica; nunca lanza desde finally."""
            nonlocal restored
            if restored:
                return
            sent = {"key": key, "value": original, "settings": {key: original}}
            try:
                reset = active.request("settings_set", sent)
            except Exception as exc:  # noqa: BLE001
                evidence["restauracion"] = {
                    "ok": False, "error": f"{type(exc).__name__}: {exc}",
                }
                return
            if reset.get("ok") is not True:
                evidence["restauracion"] = {"ok": False, "settings_set": reset}
                return
            restored = True
            try:
                after = active.request("settings_get")
                value = value_for_key(after.get("result"), key)
                evidence["restauracion"] = {
                    "enviado": sent,
                    "settings_set": reset,
                    "settings_get": after,
                    "valor": None if value is MISSING else value,
                    "ok": value is not MISSING and same_value(value, original),
                }
            except Exception as exc:  # noqa: BLE001
                evidence["restauracion"] = {
                    "ok": False, "error": f"{type(exc).__name__}: {exc}",
                }

        try:
            sent = {"key": key, "value": sentinel, "settings": {key: sentinel}}
            write = client.request("settings_set", sent)
            evidence["settings_set_centinela"] = {"enviado": sent, "respuesta": write}
            check(write.get("ok") is True,
                  "settings_set del centinela no devolvió ok:true", evidence)

            before = client.request("settings_get")
            evidence["settings_get_antes_del_reinicio"] = before
            check(before.get("ok") is True,
                  "settings_get antes del reinicio no devolvió ok:true", evidence)
            before_value = value_for_key(before.get("result"), key)
            check(before_value is not MISSING and same_value(before_value, sentinel),
                  f"el centinela no quedó fijado antes del reinicio: "
                  f"{key}={fmt_evidence(before_value)}", evidence)

            # Reinicio real en el MISMO puerto y con el MISMO JUICY_CONFIG_DIR.
            client.close()
            controller.restart()
            restarted = JsonLineSocket(HOST, port)
            clients.append(restarted)

            after = restarted.request("settings_get")
            evidence["settings_get_despues_del_reinicio"] = after
            check(after.get("ok") is True,
                  "settings_get tras el reinicio no devolvió ok:true", evidence)
            persisted = value_for_key(after.get("result"), key)
            check(persisted is not MISSING and same_value(persisted, sentinel),
                  f"{key} no persistió en disco tras reiniciar el daemon: "
                  f"esperado {sentinel!r}, obtenido {fmt_evidence(persisted)}",
                  evidence)

            do_restore(restarted)
            check(bool(evidence.get("restauracion", {}).get("ok")),
                  "no se pudo restaurar el valor original tras la prueba", evidence)
            return evidence, (
                f"{key}={fmt_evidence(sentinel)} sobrevivió al reinicio en "
                f"{SETTINGS_ENV_VAR}={config_dir}; original {fmt_evidence(original)} restaurado"
            )
        finally:
            # Red de seguridad: si un check falló antes de restaurar, intentarlo
            # igualmente para no dejar basura en la configuración de prueba.
            active = clients[-1] if len(clients) > 1 else client
            try:
                do_restore(active)
            except Exception:  # noqa: BLE001 - no enmascara el CaseFailure original
                pass

    report.case("S1 M2: settings_get (campos presentes)", settings_get_case)
    report.case("S2 M2: settings_set (cambio persistido)", settings_set_case)
    report.case("L1 M2: library_scan assets/audio (demo.wav + bpm|null)", library_scan_case)
    report.case("L2 M2: library_load en deck 2 (track cargado)", library_load_case)
    report.case("D1 M2: status sigue devolviendo 2 decks", status_two_decks_case)
    report.case("S3 M2: settings persisten en disco tras reinicio (bloqueante)",
                settings_disk_persistence_case)
    print(f"       pushes state_changed observados: {len(client.events)} "
          "(informativo; no bloquea)")


# --------------------------------------------------------------------------- #
# Main
# --------------------------------------------------------------------------- #
def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="E2E M2 de juicy-spicy (stdlib)")
    parser.add_argument("--port", type=int, default=DEFAULT_PORT,
                        help=f"puerto TCP del daemon (default: {DEFAULT_PORT})")
    parser.add_argument("--daemon-timeout", type=float, default=DEFAULT_DAEMON_TIMEOUT,
                        help=f"segundos de espera al puerto (default: {DEFAULT_DAEMON_TIMEOUT})")
    parser.add_argument("--audio-dir", type=Path,
                        default=REPO_ROOT / "assets" / "audio",
                        help="directorio a escanear (default: assets/audio)")
    parser.add_argument("--demo-path", type=Path,
                        default=REPO_ROOT / "assets" / "audio" / "demo.wav",
                        help="WAV usado como fallback en library_load "
                             "(default: assets/audio/demo.wav)")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    audio_dir = args.audio_dir.resolve()
    demo_wav = args.demo_path.resolve()
    report = Report()

    daemon_logs, daemon_errors = TailBuffer(), TailBuffer()
    clients: list[JsonLineSocket] = []

    # Configuración aislada: el backend honra JUICY_CONFIG_DIR
    # (crates/juicy-core/src/settings.rs) y escribe settings.json dentro.
    config_dir = Path(tempfile.mkdtemp(prefix="juicy-e2e-m2-"))
    daemon_env = os.environ.copy()
    daemon_env[SETTINGS_ENV_VAR] = str(config_dir)
    controller = DaemonController(args.port, daemon_env, daemon_logs,
                                  daemon_errors, args.daemon_timeout)

    print(f"Repo: {REPO_ROOT}")
    print(f"Daemon: cargo run -p juicy-bridge --offline -- --port {args.port} --demo")
    print(f"Config aislada: {SETTINGS_ENV_VAR}={config_dir} ({SETTINGS_FILE_NAME})")
    print(f"Audio dir: {audio_dir} (existe={audio_dir.is_dir()})")
    print(f"Demo WAV: {demo_wav} (existe={demo_wav.is_file()})")
    print("-" * 72)

    try:
        controller.start()
        client = JsonLineSocket(HOST, args.port)
        clients.append(client)
        run_m2_cases(report, client, clients, controller, args.port,
                     config_dir, audio_dir, demo_wav)
    except Exception as exc:  # noqa: BLE001 - fallo de arranque = FAIL global
        report.add_setup_failure(f"{type(exc).__name__}: {exc}")
    finally:
        for active in clients:
            active.close()
        controller.stop()
        shutil.rmtree(config_dir, ignore_errors=True)  # no dejar basura

    print("-" * 72)
    print(f"stdout del daemon (tail):\n{daemon_logs.tail(10)}")
    print(f"stderr del daemon (tail):\n{daemon_errors.tail(10)}")
    print(f"RESUMEN: {report.summary()}")
    return 0 if report.ok else 1


if __name__ == "__main__":
    sys.exit(main())
