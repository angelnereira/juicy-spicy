#!/usr/bin/env python3
"""E2E de la milestone M1 (juicy-spicy). Solo Python stdlib.

Arranca el daemon juicy-bridge (JSON por línea sobre TCP), verifica el estado
real de los decks y habla con juicy-mcp por stdin/stdout (JSON-RPC 2.0).

Uso:
    python3 scripts/e2e_m1.py [--port 8787] [--daemon-timeout 30]

Salida: informe PASS/FAIL por caso con el JSON recibido como evidencia.
Exit code 0 solo si TODOS los casos pasan. El daemon y el MCP se matan en finally.

Este script NO ejecuta la UI Flutter; ver docs/M1-verificacion.md.
"""

from __future__ import annotations

import argparse
import json
import os
import select
import socket
import subprocess
import sys
import threading
import time
from collections import deque
from pathlib import Path
from typing import Any, Callable

# La raíz del repo es el padre de scripts/ (funciona desde cualquier cwd).
REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_PORT = 8787
DEFAULT_DAEMON_TIMEOUT = 30.0
READ_TIMEOUT = 5.0
EVIDENCE_MAX_CHARS = 1800
HOST = "127.0.0.1"

DECK_ID = 1
BPM_INICIAL = 128.0
BPM_OBJETIVO = 132.0


# --------------------------------------------------------------------------- #
# Utilidades de evidencia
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
        text = json.dumps(value, ensure_ascii=False, sort_keys=True)
    except (TypeError, ValueError):
        text = str(value)
    if len(text) > EVIDENCE_MAX_CHARS:
        text = text[:EVIDENCE_MAX_CHARS] + "…"
    return text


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
# Cliente JSON-por-línea del daemon (puente TCP)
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


def find_deck(state: Any, deck_id: int = DECK_ID) -> dict[str, Any]:
    check(isinstance(state, dict), "el estado no es un objeto JSON", state)
    decks = state.get("decks")
    check(isinstance(decks, list) and bool(decks), "result.decks no es una lista no vacía", state)
    for deck in decks:
        if isinstance(deck, dict) and deck.get("id") == deck_id:
            return deck
    check(False, f"no hay deck con id={deck_id} en {fmt_evidence(decks)}", state)
    raise AssertionError("unreachable")


def bpm_is(value: Any, expected: float) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and abs(float(value) - expected) < 1e-6


# --------------------------------------------------------------------------- #
# Arranque de procesos
# --------------------------------------------------------------------------- #
def start_daemon(port: int, logs: TailBuffer, errors: TailBuffer) -> subprocess.Popen:
    cmd = ["cargo", "run", "-p", "juicy-bridge", "--offline", "--",
           "--port", str(port), "--demo"]
    proc = subprocess.Popen(
        cmd,
        cwd=str(REPO_ROOT),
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


def start_mcp(errors: TailBuffer, port: int = DEFAULT_PORT) -> tuple[subprocess.Popen, str]:
    binary = REPO_ROOT / "target" / "debug" / "juicy-mcp"
    if binary.is_file() and os.access(binary, os.X_OK):
        cmd, origen = [str(binary), "--port", str(port)], str(binary.relative_to(REPO_ROOT))
    else:
        cmd = ["cargo", "run", "-p", "juicy-mcp", "--offline", "--", "--port", str(port)]
        origen = "cargo run -p juicy-mcp"
    proc = subprocess.Popen(
        cmd,
        cwd=str(REPO_ROOT),
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        bufsize=0,
    )
    threading.Thread(target=pump, args=(proc.stderr, errors), daemon=True).start()
    return proc, origen


def mcp_rpc(proc: subprocess.Popen, method: str, params: dict[str, Any], rpc_id: int,
            errors: TailBuffer) -> dict[str, Any]:
    payload = {"jsonrpc": "2.0", "id": rpc_id, "method": method, "params": params}
    raw_request = json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
    assert proc.stdin is not None and proc.stdout is not None
    proc.stdin.write((raw_request + "\n").encode("utf-8"))
    proc.stdin.flush()

    ready, _, _ = select.select([proc.stdout], [], [], READ_TIMEOUT)
    if not ready:
        raise TimeoutError(f"MCP no respondió a {method}. stderr:\n{errors.tail(10)}")
    raw_response = proc.stdout.readline()
    if not raw_response:
        raise ConnectionError(f"MCP cerró stdout. stderr:\n{errors.tail(10)}")
    msg = json.loads(raw_response.decode("utf-8", "replace"))

    check(isinstance(msg, dict), "respuesta MCP no es objeto JSON", msg)
    check(msg.get("jsonrpc") == "2.0", f"jsonrpc={msg.get('jsonrpc')!r} != '2.0'", msg)
    check(str(msg.get("id")) == str(rpc_id), f"id={msg.get('id')!r} != {rpc_id}", msg)
    check("error" not in msg, f"error JSON-RPC: {fmt_evidence(msg.get('error'))}", msg)
    return msg


def mcp_payload(response: dict[str, Any]) -> dict[str, Any]:
    result = response.get("result")
    check(isinstance(result, dict), "falta result en la respuesta MCP", response)
    check(result.get("isError") is False, "la herramienta MCP devolvió isError=true", response)
    content = result.get("content")
    check(isinstance(content, list) and bool(content), "result.content vacío", response)
    text = content[0].get("text") if isinstance(content[0], dict) else None
    check(isinstance(text, str), "content[0].text no es string", response)
    try:
        parsed = json.loads(text)
    except json.JSONDecodeError as exc:
        raise CaseFailure(f"content[0].text no es JSON: {text!r}", response) from exc
    check(isinstance(parsed, dict), "payload de la herramienta no es objeto", response)
    return parsed


# --------------------------------------------------------------------------- #
# Casos: daemon / puente TCP
# --------------------------------------------------------------------------- #
def run_daemon_cases(report: Report, client: JsonLineSocket, demo_wav: Path) -> None:
    def status_baseline() -> tuple[Any, str]:
        response = client.request("status")
        check(response.get("ok") is True, "status no devolvió ok:true", response)
        state = response.get("result")
        deck = find_deck(state)
        bpm = deck.get("bpm")
        check(bpm_is(bpm, BPM_INICIAL), f"bpm inicial={bpm!r}, esperado {BPM_INICIAL}", response)
        return response, f"deck {DECK_ID} bpm={bpm}, audio={state.get('audio')!r}"

    def set_bpm() -> tuple[Any, str]:
        response = client.request("set_bpm", {"deck": DECK_ID, "bpm": BPM_OBJETIVO})
        check(response.get("ok") is True, "set_bpm no devolvió ok:true", response)
        return response, f"set_bpm deck={DECK_ID} bpm={BPM_OBJETIVO} -> ok=true"

    def status_after_bpm() -> tuple[Any, str]:
        response = client.request("status")
        deck = find_deck(response.get("result"))
        bpm = deck.get("bpm")
        check(bpm_is(bpm, BPM_OBJETIVO),
              f"el estado no refleja el cambio: bpm={bpm!r}, esperado {BPM_OBJETIVO}", response)
        return response, f"estado tras set_bpm: deck {DECK_ID} bpm={bpm}"

    def play() -> tuple[Any, str]:
        command = client.request("play", {"deck": DECK_ID})
        check(command.get("ok") is True, "play no devolvió ok:true", command)
        state_response = client.request("status")
        deck = find_deck(state_response.get("result"))
        check(deck.get("playing") is True, f"playing={deck.get('playing')!r} tras play", state_response)
        return {"comando": command, "estado": state_response}, "play -> playing=true"

    def pause() -> tuple[Any, str]:
        command = client.request("pause", {"deck": DECK_ID})
        check(command.get("ok") is True, "pause no devolvió ok:true", command)
        state_response = client.request("status")
        deck = find_deck(state_response.get("result"))
        check(deck.get("playing") is False, f"playing={deck.get('playing')!r} tras pause", state_response)
        return {"comando": command, "estado": state_response}, "pause -> playing=false"

    def load_track() -> tuple[Any, str]:
        command = client.request("load_track", {"deck": DECK_ID, "path": str(demo_wav)})
        check(command.get("ok") is True, "load_track no devolvió ok:true", command)
        state_response = client.request("status")
        deck = find_deck(state_response.get("result"))
        track = deck.get("track")
        check(bool(track), "el deck no tiene track cargado", state_response)
        check(demo_wav.name in json.dumps(track, ensure_ascii=False),
              f"track={fmt_evidence(track)} no contiene {demo_wav.name}", state_response)
        return {"comando": command, "estado": state_response}, (
            f"track cargado en deck {DECK_ID}: {fmt_evidence(track)}"
        )

    report.case("D1 puente: status inicial (bpm 128)", status_baseline)
    report.case("D2 puente: set_bpm 132 -> ok", set_bpm)
    report.case("D3 puente: status refleja bpm 132", status_after_bpm)
    report.case("D4 puente: play cambia playing", play)
    report.case("D5 puente: pause cambia playing", pause)
    report.case("D6 puente: load_track demo.wav", load_track)
    print(f"       pushes state_changed observados: {len(client.events)} "
          "(informativo; no bloquea)")


# --------------------------------------------------------------------------- #
# Casos: MCP (JSON-RPC 2.0 sobre stdio)
# --------------------------------------------------------------------------- #
def bpm_from_payload(payload: Any) -> Any:
    """Extrae el bpm del deck 1 de un payload de juicy.status, si lo expone."""
    if not isinstance(payload, dict):
        return None
    decks = payload.get("decks")
    if isinstance(decks, list):
        for deck in decks:
            if isinstance(deck, dict) and deck.get("id") == DECK_ID and "bpm" in deck:
                return deck.get("bpm")
        if decks and isinstance(decks[0], dict) and "bpm" in decks[0]:
            return decks[0].get("bpm")
    return payload.get("bpm")


def run_mcp_cases(report: Report, proc: subprocess.Popen, errors: TailBuffer,
                  client: JsonLineSocket) -> None:
    def initialize() -> tuple[Any, str]:
        response = mcp_rpc(proc, "initialize", {}, 1, errors)
        result = response.get("result")
        check(isinstance(result, dict), "initialize sin result", response)
        version = result.get("protocolVersion")
        check(isinstance(version, str) and bool(version), "protocolVersion ausente", response)
        check(isinstance(result.get("capabilities"), dict), "capabilities ausente", response)
        server_info = result.get("serverInfo")
        check(isinstance(server_info, dict) and bool(server_info.get("name")),
              "serverInfo.name ausente", response)
        return response, f"protocolVersion={version}, server={server_info.get('name')}"

    def tools_list() -> tuple[Any, str]:
        response = mcp_rpc(proc, "tools/list", {}, 2, errors)
        result = response.get("result")
        check(isinstance(result, dict), "tools/list sin result", response)
        tools = result.get("tools")
        check(isinstance(tools, list) and bool(tools), "tools vacías", response)
        names = [t.get("name") for t in tools if isinstance(t, dict)]
        for required in ("juicy.status", "juicy.deck.set_bpm"):
            check(required in names, f"falta la herramienta {required}; vista={names}", response)
        return response, f"tools={names}"

    def call_status() -> tuple[Any, str]:
        response = mcp_rpc(proc, "tools/call",
                           {"name": "juicy.status", "arguments": {}}, 3, errors)
        payload = mcp_payload(response)
        check(bool(payload), "payload de juicy.status vacío", response)
        # K3 bloqueante: si el MCP expone bpm en status, debe coincidir con el
        # snapshot real del daemon (tras D2 el bpm del deck 1 es 132).
        daemon_status = client.request("status")
        evidence = {"mcp": response, "daemon_status": daemon_status}
        bpm_mcp = bpm_from_payload(payload)
        if bpm_mcp is None:
            return evidence, (
                f"juicy.status payload={fmt_evidence(payload)} "
                "(sin bpm comparable; K3 se cierra con M4)"
            )
        daemon_bpm = find_deck(daemon_status.get("result")).get("bpm")
        check(bpm_is(daemon_bpm, BPM_OBJETIVO),
              f"snapshot del daemon bpm={daemon_bpm!r}, esperado {BPM_OBJETIVO}", evidence)
        check(bpm_is(bpm_mcp, BPM_OBJETIVO) and abs(float(bpm_mcp) - float(daemon_bpm)) < 1e-6,
              f"MCP status bpm={bpm_mcp!r} != daemon bpm={daemon_bpm!r} "
              f"(esperado {BPM_OBJETIVO})", evidence)
        return evidence, f"juicy.status bpm={bpm_mcp} == daemon bpm={daemon_bpm}"

    def call_set_bpm() -> tuple[Any, str]:
        response = mcp_rpc(proc, "tools/call",
                           {"name": "juicy.deck.set_bpm",
                            "arguments": {"deck": DECK_ID, "bpm": BPM_OBJETIVO}}, 4, errors)
        payload = mcp_payload(response)
        # El tool devuelve el StateSnapshot completo del daemon (no un bpm suelto).
        deck_state = find_deck(payload)
        bpm = deck_state.get("bpm")
        check(bpm_is(bpm, BPM_OBJETIVO), f"bpm={bpm!r}, esperado {BPM_OBJETIVO}", response)
        deck = deck_state.get("id", DECK_ID)
        check(deck == DECK_ID, f"deck={deck!r}, esperado {DECK_ID}", response)
        # K3 bloqueante: el bpm devuelto por MCP debe coincidir con el estado
        # real del daemon consultado por TCP, no solo con el valor enviado.
        daemon_status = client.request("status")
        evidence = {"mcp": response, "daemon_status": daemon_status}
        daemon_bpm = find_deck(daemon_status.get("result")).get("bpm")
        check(bpm_is(daemon_bpm, BPM_OBJETIVO),
              f"snapshot del daemon bpm={daemon_bpm!r}, esperado {BPM_OBJETIVO}", evidence)
        check(abs(float(bpm) - float(daemon_bpm)) < 1e-6,
              f"MCP bpm={bpm!r} != daemon bpm={daemon_bpm!r}", evidence)
        return evidence, (
            f"juicy.deck.set_bpm bpm={bpm} == daemon bpm={daemon_bpm} "
            f"== valor enviado {BPM_OBJETIVO}"
        )

    report.case("M1 MCP: initialize", initialize)
    report.case("M2 MCP: tools/list", tools_list)
    report.case("M3 MCP: tools/call juicy.status", call_status)
    report.case("M4 MCP: tools/call juicy.deck.set_bpm", call_set_bpm)


# --------------------------------------------------------------------------- #
# Main
# --------------------------------------------------------------------------- #
def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="E2E M1 de juicy-spicy (stdlib)")
    parser.add_argument("--port", type=int, default=DEFAULT_PORT,
                        help=f"puerto TCP del daemon (default: {DEFAULT_PORT})")
    parser.add_argument("--daemon-timeout", type=float, default=DEFAULT_DAEMON_TIMEOUT,
                        help=f"segundos de espera al puerto (default: {DEFAULT_DAEMON_TIMEOUT})")
    parser.add_argument("--demo-path", type=Path,
                        default=REPO_ROOT / "assets" / "audio" / "demo.wav",
                        help="ruta del WAV a cargar (default: assets/audio/demo.wav)")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    demo_wav = args.demo_path.resolve()
    report = Report()

    daemon_logs, daemon_errors, mcp_errors = TailBuffer(), TailBuffer(), TailBuffer()
    daemon: subprocess.Popen | None = None
    mcp: subprocess.Popen | None = None
    client: JsonLineSocket | None = None

    print(f"Repo: {REPO_ROOT}")
    print(f"Daemon: cargo run -p juicy-bridge --offline -- --port {args.port} --demo")
    print(f"Demo WAV: {demo_wav} (existe={demo_wav.is_file()})")
    print("-" * 72)

    try:
        daemon = start_daemon(args.port, daemon_logs, daemon_errors)
        wait_for_port(args.port, daemon, args.daemon_timeout, daemon_errors)
        client = JsonLineSocket(HOST, args.port)
        run_daemon_cases(report, client, demo_wav)

        mcp, origen = start_mcp(mcp_errors, args.port)
        print(f"MCP: {origen}")
        run_mcp_cases(report, mcp, mcp_errors, client)
    except Exception as exc:  # noqa: BLE001 - fallo de arranque = FAIL global
        report.add_setup_failure(f"{type(exc).__name__}: {exc}")
    finally:
        if client is not None:
            client.close()
        terminate_process(mcp)
        terminate_process(daemon)

    print("-" * 72)
    print(f"stdout del daemon (tail):\n{daemon_logs.tail(10)}")
    print(f"stderr del daemon (tail):\n{daemon_errors.tail(10)}")
    print(f"stderr del MCP (tail):\n{mcp_errors.tail(10)}")
    print(f"RESUMEN: {report.summary()}")
    return 0 if report.ok else 1


if __name__ == "__main__":
    sys.exit(main())
