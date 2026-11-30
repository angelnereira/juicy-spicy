#!/usr/bin/env python3
"""UI probe de juicy-spicy: clic AT-SPI real -> estado del daemon por TCP.

Conecta a la sesión accesible (Atspi.get_desktop(0)), localiza la ventana de la
app Flutter, imprime el árbol de nodos (role/nombre, profundidad <= 16), busca las
etiquetas semánticas por nombre exacto y, para los botones de play/pause,
ejecuta `do_action(0)` y comprueba el snapshot del daemon en 127.0.0.1:8787.

Uso:
    python3 scripts/ui_probe.py --help
    python3 scripts/ui_probe.py --list-only
    python3 scripts/ui_probe.py --host 127.0.0.1 --port 8787

Exit codes:
    0  todos los casos PASS
    1  al menos un caso FAIL (app y daemon accesibles, aserción incumplida)
    2  problema de entorno/precondición (AT-SPI, app sin semántica, daemon caído)

Este script NO arranca ni recompila la app: la abre el launcher
`~/.local/bin/juicy-spicy`. No modifica código Rust/Dart. Ver docs/UI-PROBE.md.
"""

from __future__ import annotations

import argparse
import json
import socket
import sys
import time
from typing import Any

# --------------------------------------------------------------------------- #
# Contrato verificado (fuentes en docs/UI-PROBE.md, tabla de source_ids)
#   - daemon TCP JSON-por-línea, request {"id","method","params"}: bridge_protocol.rs
#   - snapshot con decks[].playing:                               juicy-core/state.rs
#   - --demo deja deck 1 en playing=true:                         juicy-bridge/main.rs
# --------------------------------------------------------------------------- #
DEFAULT_HOST = "127.0.0.1"
DEFAULT_PORT = 8787
DEFAULT_SETTLE = 0.5
READ_TIMEOUT = 5.0
MAX_DEPTH = 16
MAX_CHILDREN = 200
MAX_NODES = 600
EVIDENCE_MAX_CHARS = 2600
APP_MARKERS = ("juicy_spicy", "juicy-spicy")
FRAME_ROLES = ("frame", "window")

# Etiquetas que el probe exige para poder cerrar los casos interactivos.
REQUIRED_LABELS = (
    "deck-1-play",
    "deck-2-play",
    "deck-1-bpm",
    "deck-2-bpm",
    "crossfader",
)
# Se informan en el árbol/informe pero no bloquean: pueden añadirse después.
OPTIONAL_LABELS = (
    "deck-1-track",
    "deck-2-track",
    "bridge-status",
    "load-demo",
)
EXPECTED_LABELS = REQUIRED_LABELS + OPTIONAL_LABELS

# Botón -> id de deck en el snapshot del daemon.
TOGGLE_DECKS = (("deck-1-play", 1), ("deck-2-play", 2))


# --------------------------------------------------------------------------- #
# Errores y evidencia
# --------------------------------------------------------------------------- #
class SetupError(Exception):
    """Precondición rota: se reporta sin traceback y con exit 2."""


class CaseFailure(AssertionError):
    """Fallo de un caso; arrastra el JSON recibido como evidencia."""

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


def safe(fn: Any, default: Any) -> Any:
    """Los nodos AT-SPI pueden desaparecer durante el recorrido."""
    try:
        value = fn()
    except Exception:  # noqa: BLE001 - accesibilidad es externa y volátil
        return default
    return default if value is None else value


class Report:
    def __init__(self) -> None:
        self.cases: list[tuple[str, bool]] = []

    def case(self, name: str, fn: Any) -> None:
        evidence: Any = None
        try:
            evidence, detail = fn()
            status = "PASS"
        except CaseFailure as exc:
            evidence, detail = exc.evidence, str(exc)
            status = "FAIL"
        except Exception as exc:  # noqa: BLE001 - cualquier fallo es FAIL
            detail = f"{type(exc).__name__}: {exc}"
            status = "FAIL"
        self.cases.append((name, status == "PASS"))
        print(f"[{status}] {name} — {detail}")
        print(f"       evidencia: {fmt_evidence(evidence)}")

    def fail(self, name: str, detail: str, evidence: Any = None) -> None:
        self.cases.append((name, False))
        print(f"[FAIL] {name} — {detail}")
        print(f"       evidencia: {fmt_evidence(evidence)}")

    @property
    def ok(self) -> bool:
        return bool(self.cases) and all(passed for _, passed in self.cases)

    def summary(self) -> str:
        passed = sum(1 for _, ok in self.cases if ok)
        return f"{passed}/{len(self.cases)} casos PASS"


# --------------------------------------------------------------------------- #
# AT-SPI: sesión, árbol y búsqueda por nombre exacto
# --------------------------------------------------------------------------- #
def load_atspi() -> Any:
    try:
        import gi

        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi
    except (ImportError, ValueError) as exc:
        raise SetupError(
            "AT-SPI 2.0 no disponible desde Python. Comprueba "
            "`python3 -c \"import gi; gi.require_version('Atspi','2.0'); "
            "from gi.repository import Atspi\"` (en Debian/Ubuntu: python3-gi "
            "y gir1.2-atspi-2.0)."
        ) from exc
    return Atspi


def describe(node: Any) -> dict[str, Any]:
    children = safe(node.get_child_count, 0)
    actions = safe(node.get_n_actions, 0)
    if not isinstance(children, int) or children < 0:
        children = 0
    if not isinstance(actions, int) or actions < 0:
        actions = 0
    return {
        "name": str(safe(node.get_name, "") or ""),
        "role": str(safe(node.get_role_name, "") or ""),
        "children": children,
        "actions": actions,
    }


def walk(node: Any, depth: int, lines: list[str], found: dict[str, Any],
         counter: list[int]) -> None:
    """Recorre en profundidad (max. MAX_DEPTH) y guarda nodos por nombre."""
    info = describe(node)
    if info["name"] and info["name"] not in found:
        found[info["name"]] = node
    suffix = f"  actions={info['actions']}" if info["actions"] else ""
    lines.append(f"{'  ' * depth}[{info['role']}] {info['name']!r}{suffix}")
    if depth >= MAX_DEPTH:
        return
    for index in range(min(info["children"], MAX_CHILDREN)):
        try:
            child = node.get_child_at_index(index)
        except Exception:  # noqa: BLE001 - nodo inconsistente, se omite
            continue
        if child is None:
            continue
        counter[0] += 1
        if counter[0] > MAX_NODES:
            lines.append(f"{'  ' * (depth + 1)}... tope de {MAX_NODES} nodos (árbol truncado)")
            return
        walk(child, depth + 1, lines, found, counter)


def find_app(atspi: Any) -> tuple[Any, str]:
    try:
        desktop = atspi.get_desktop(0)
    except Exception as exc:  # noqa: BLE001
        raise SetupError(f"Atspi.get_desktop(0) falló: {exc}") from exc
    if desktop is None:
        raise SetupError("Atspi.get_desktop(0) devolvió None (sin sesión accesible)")

    count = safe(desktop.get_child_count, 0)
    for index in range(min(count, MAX_CHILDREN)):
        try:
            app = desktop.get_child_at_index(index)
        except Exception:  # noqa: BLE001
            continue
        if app is None:
            continue
        name = str(safe(app.get_name, "") or "")
        lowered = name.lower()
        if any(marker in lowered for marker in APP_MARKERS):
            return app, name
    raise SetupError(
        "No hay ninguna aplicación con 'juicy_spicy'/'juicy-spicy' en la sesión "
        "accesible. Abre la app con `~/.local/bin/juicy-spicy` y vuelve a intentar. "
        "Si ya está abierta, revisa que la ventana no esté en otro escritorio/sesión."
    )


def find_frame(app: Any, atspi: Any) -> tuple[Any | None, dict[str, Any] | None]:
    """BFS corta para localizar el frame/window de la aplicación."""
    queue: list[tuple[Any, int]] = [(app, 0)]
    seen = 0
    while queue and seen < MAX_NODES:
        node, depth = queue.pop(0)
        info = describe(node)
        if info["role"] in FRAME_ROLES:
            return node, info
        try:
            if node.get_role() == atspi.Role.FRAME:
                return node, info
        except Exception:  # noqa: BLE001
            pass
        if depth >= 3:
            continue
        for index in range(min(info["children"], MAX_CHILDREN)):
            try:
                child = node.get_child_at_index(index)
            except Exception:  # noqa: BLE001
                continue
            if child is not None:
                queue.append((child, depth + 1))
                seen += 1
    return None, None


def print_labels(found: dict[str, Any]) -> None:
    present = [label for label in EXPECTED_LABELS if label in found]
    missing = [label for label in EXPECTED_LABELS if label not in found]
    print("=== Etiquetas semánticas (nombre exacto) ===")
    print(f"  encontradas: {', '.join(present) if present else '(ninguna)'}")
    print(f"  faltan:      {', '.join(missing) if missing else '(ninguna)'}")
    for label in missing:
        near = [name for name in found if label in name or name in label]
        if near:
            print(f"    parecidas a {label!r}: {', '.join(sorted(near)[:6])}")


def labels_case(found: dict[str, Any]) -> tuple[dict[str, Any], str]:
    present = [label for label in EXPECTED_LABELS if label in found]
    missing_required = [label for label in REQUIRED_LABELS if label not in found]
    evidence = {
        "encontradas": present,
        "requeridas_faltantes": missing_required,
        "opcionales_faltantes": [x for x in OPTIONAL_LABELS if x not in found],
    }
    check(not missing_required,
          f"faltan etiquetas requeridas: {', '.join(missing_required)}", evidence)
    return evidence, f"{len(present)} etiquetas encontradas, todas las requeridas presentes"


# --------------------------------------------------------------------------- #
# Cliente del daemon (JSON por línea sobre TCP)
# --------------------------------------------------------------------------- #
class DaemonClient:
    def __init__(self, host: str, port: int, timeout: float = READ_TIMEOUT) -> None:
        self.host = host
        self.port = port
        self.timeout = timeout

    def status(self) -> dict[str, Any]:
        request = {"id": "u1", "method": "status", "params": {}}
        payload = json.dumps(request, separators=(",", ":")).encode("utf-8")
        try:
            sock = socket.create_connection((self.host, self.port), timeout=self.timeout)
        except OSError as exc:
            raise CaseFailure(
                f"no se pudo conectar al daemon {self.host}:{self.port}: {exc}",
                {"request": request},
            ) from exc
        with sock:
            sock.settimeout(self.timeout)
            buffer = b""
            deadline = time.monotonic() + self.timeout
            try:
                sock.sendall(payload + b"\n")
                while time.monotonic() < deadline:
                    idx = buffer.find(b"\n")
                    if idx < 0:
                        remaining = deadline - time.monotonic()
                        if remaining <= 0:
                            break
                        sock.settimeout(remaining)
                        chunk = sock.recv(4096)
                        if not chunk:
                            break
                        buffer += chunk
                        continue
                    raw, buffer = buffer[:idx], buffer[idx + 1:]
                    if not raw.strip():
                        continue
                    try:
                        message = json.loads(raw.decode("utf-8", "replace"))
                    except json.JSONDecodeError:
                        continue
                    if isinstance(message, dict) and str(message.get("id")) == "u1":
                        return message
            except OSError as exc:
                raise CaseFailure(
                    f"error TCP con el daemon {self.host}:{self.port}: {exc}",
                    {"request": request},
                ) from exc
        raise CaseFailure(
            f"sin respuesta de status (id=u1) del daemon {self.host}:{self.port}",
            {"request": request},
        )


def find_deck(state: Any, deck_id: int) -> dict[str, Any] | None:
    decks = state.get("decks") if isinstance(state, dict) else None
    if not isinstance(decks, list):
        return None
    for deck in decks:
        if isinstance(deck, dict) and deck.get("id") == deck_id:
            return deck
    return None


def playing_state(response: dict[str, Any], deck_id: int) -> tuple[bool | None, Any]:
    """Devuelve (playing|None, deck). None = campo ausente o deck inexistente."""
    deck = find_deck(response.get("result"), deck_id)
    if deck is None or not isinstance(deck.get("playing"), bool):
        return None, deck
    return deck["playing"], deck


def click_node(node: Any, atspi: Any) -> dict[str, Any]:
    n_actions = safe(node.get_n_actions, 0)
    action: dict[str, Any] = {
        "do_action_index": 0,
        "n_actions": n_actions,
        "action_name": safe(lambda: node.get_action_name(0), None) if n_actions else None,
        "action_label": safe(lambda: node.get_name(0), None) if n_actions else None,
        "action_description": safe(lambda: node.get_action_description(0), None)
        if n_actions else None,
    }
    check(bool(n_actions), "el nodo no expone acciones AT-SPI (get_n_actions=0)", action)
    try:
        action["do_action_result"] = node.do_action(0)
    except Exception as exc:  # noqa: BLE001 - fallback a la interfaz explícita
        try:
            action["do_action_result"] = atspi.Action.do_action(node, 0)
        except Exception as exc2:  # noqa: BLE001
            raise CaseFailure(
                f"do_action(0) falló: {exc}; fallback Atspi.Action: {exc2}", action
            ) from exc2
    return action


# --------------------------------------------------------------------------- #
# Casos interactivos
# --------------------------------------------------------------------------- #
def run_toggle(report: Report, label: str, deck_id: int, nodes: dict[str, Any],
               daemon: DaemonClient, atspi: Any, settle: float, number: int) -> None:
    node = nodes.get(label)
    if node is None:
        report.fail(f"U{number} {label}: nodo AT-SPI ausente",
                    f"no hay nodo con nombre exacto {label!r}",
                    {"requerida": label, "encontradas": sorted(nodes)})
        return
    node_desc = describe(node)

    # El launcher con --demo deja el deck 1 en playing=true. Normalizamos a
    # false antes de medir para que el primer clic siempre pueda ir a true.
    before = daemon.status()
    playing_before, deck_before = playing_state(before, deck_id)
    if deck_before is None:
        report.fail(f"U{number} {label}: deck {deck_id} inexistente en el daemon",
                    f"el daemon no expone el deck {deck_id}; no se puede verificar el clic",
                    {"node": node_desc, "status": before})
        return
    if playing_before is None:
        report.fail(f"U{number} {label}: playing no booleano",
                    f"deck {deck_id} sin campo playing booleano en el snapshot",
                    {"node": node_desc, "status": before})
        return
    if playing_before is True:
        try:
            click_node(node, atspi)
        except CaseFailure as exc:
            report.fail(f"U{number} {label}: precondición", str(exc), exc.evidence)
            return
        time.sleep(settle)
        normalized = daemon.status()
        playing_norm, _ = playing_state(normalized, deck_id)
        if playing_norm is not False:
            report.fail(f"U{number} {label}: precondición",
                        f"no se pudo normalizar el deck {deck_id} a playing=false "
                        f"(quedó {playing_norm!r}); ¿el botón es toggle?",
                        {"node": node_desc, "status": normalized})
            return
        print(f"       precondición: deck {deck_id} estaba playing=true; normalizado a false")

    def to_true() -> tuple[dict[str, Any], str]:
        action = click_node(node, atspi)
        time.sleep(settle)
        after = daemon.status()
        actual, _ = playing_state(after, deck_id)
        evidence = {
            "node": node_desc, "accion": action,
            "status_pre": before, "status_despues": after,
            "deck_id": deck_id, "playing_esperado": True, "playing_actual": actual,
        }
        check(actual is True,
              f"tras clic en {label}, deck {deck_id} playing={actual!r} (esperado True)",
              evidence)
        return evidence, f"clic en {label} -> deck {deck_id} playing=true"

    def to_false() -> tuple[dict[str, Any], str]:
        action = click_node(node, atspi)
        time.sleep(settle)
        after = daemon.status()
        actual, _ = playing_state(after, deck_id)
        evidence = {
            "node": node_desc, "accion": action,
            "status_pre": before, "status_despues": after,
            "deck_id": deck_id, "playing_esperado": False, "playing_actual": actual,
        }
        check(actual is False,
              f"tras 2º clic en {label}, deck {deck_id} playing={actual!r} (esperado False)",
              evidence)
        return evidence, f"2º clic en {label} -> deck {deck_id} playing=false"

    report.case(f"U{number} {label}: clic -> playing=true", to_true)
    report.case(f"U{number + 1} {label}: 2º clic -> playing=false", to_false)


# --------------------------------------------------------------------------- #
# Entrada
# --------------------------------------------------------------------------- #
def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Prueba la UI de juicy-spicy con AT-SPI y el estado real del daemon."
    )
    parser.add_argument("--host", default=DEFAULT_HOST,
                        help=f"host del daemon (default: {DEFAULT_HOST})")
    parser.add_argument("--port", type=int, default=DEFAULT_PORT,
                        help=f"puerto TCP del daemon (default: {DEFAULT_PORT})")
    parser.add_argument("--list-only", action="store_true",
                        help="solo imprime el árbol AT-SPI y las etiquetas; no hace clics")
    parser.add_argument("--settle", type=float, default=DEFAULT_SETTLE,
                        help=f"segundos de espera tras cada clic (default: {DEFAULT_SETTLE})")
    args = parser.parse_args(argv)
    if not 1 <= args.port <= 65535:
        parser.error("--port debe estar entre 1 y 65535")
    if args.settle < 0:
        parser.error("--settle no puede ser negativo")
    return args


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    report = Report()
    try:
        atspi = load_atspi()
        app, app_name = find_app(atspi)
        frame, frame_info = find_frame(app, atspi)

        lines: list[str] = []
        found: dict[str, Any] = {}
        walk(app, 0, lines, found, [0])
        print(f"App AT-SPI: {app_name!r} (role={describe(app)['role']})")
        if frame_info is not None:
            print(f"Frame:      {frame_info['name']!r} (role={frame_info['role']})")
        else:
            print("Frame:      (no encontrado; se recorre la app como raíz)")
        print(f"=== Árbol AT-SPI (profundidad <= {MAX_DEPTH}) ===")
        for line in lines:
            print(line)
        print_labels(found)

        if args.list_only:
            print("Modo --list-only: sin clics ni consultas al daemon.")
            return 0

        if not any(label in found for label in EXPECTED_LABELS):
            raise SetupError(
                "La ventana de la app no expone ninguna etiqueta semántica esperada. "
                "Causas habituales: semántica Flutter desactivada (se necesita un "
                "lector/AT o ensureSemantics), o el binario abierto es anterior a la "
                "versión con etiquetas. Ejecuta `--list-only` para ver el árbol real."
            )

        daemon = DaemonClient(args.host, args.port)
        try:
            baseline = daemon.status()
        except CaseFailure as exc:
            raise SetupError(
                f"daemon no disponible en {args.host}:{args.port}: {exc}"
            ) from exc
        state = baseline.get("result")
        if not isinstance(state, dict) or not isinstance(state.get("decks"), list):
            raise SetupError(
                f"respuesta de status inesperada (sin result.decks): {fmt_evidence(baseline)}"
            )
        print(f"Daemon {args.host}:{args.port}: baseline decks="
              f"{[d.get('id') for d in state['decks'] if isinstance(d, dict)]}")
        print("-" * 72)

        report.case("S1 semántica: etiquetas requeridas", lambda: labels_case(found))
        for index, (label, deck_id) in enumerate(TOGGLE_DECKS, start=1):
            run_toggle(report, label, deck_id, found, daemon, atspi, args.settle, index * 2 + 1)

        print("-" * 72)
        print(f"RESUMEN: {report.summary()}")
        return 0 if report.ok else 1
    except SetupError as exc:
        print(f"ERROR DE ENTORNO: {exc}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print("\nInterrumpido por el usuario.", file=sys.stderr)
        return 2
    except Exception as exc:  # noqa: BLE001 - nunca traceback en el usuario
        print(f"ERROR INESPERADO: {type(exc).__name__}: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
