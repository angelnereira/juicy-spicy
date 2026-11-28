# juicy-spicy

App de DJ **nueva**, inspirada en la idea de Mixxx pero **sin reutilizar su código**
(Mixxx es GPL; este proyecto es MIT). El objetivo es una versión renovada con un
núcleo en Rust, interfaz Flutter y foco en integraciones con APIs de IA y MCP.

## Estado

Scaffold ejecutable (v0.1.0). Incluye motor de dominio, proveedor de IA mock y
servidor MCP por stdio con tres herramientas reales.

## Arquitectura

```
crates/
  juicy-core   eventos, audio (contrato), controladores MIDI, estado
  juicy-ai     trait AiProvider + MockProvider (sin secretos en el núcleo)
  juicy-mcp    servidor MCP JSON-RPC por stdio
apps/juicy_spicy_flutter   UI Material 3 (Decks / IA / MCP)
docs/adr       decisiones de arquitectura
assets/logo    identidad visual (SVG fuente + PNG 512x512)
```

## Arranque rápido

```bash
# Rust: pruebas y servidor MCP
cargo test --workspace --offline
cargo run -p juicy-mcp

# Flutter
cd apps/juicy_spicy_flutter
flutter pub get
flutter analyze
flutter test
flutter run
```

El servidor MCP habla por stdin/stdout, una petición JSON-RPC por línea:

```json
{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}
```

## Herramientas MCP

| Herramienta | Descripción |
|---|---|
| `juicy.status` | producto, número de decks y estado de audio |
| `juicy.deck.set_bpm` | ajusta BPM (deck 1-2, 60-200) |
| `juicy.ai.complete` | completa un prompt con el proveedor configurado |

Ejemplo de configuración para un cliente MCP: `examples/mcp-config.json`.

## Seguridad y límites

- El núcleo no guarda credenciales: los proveedores reales se inyectan detrás de `AiProvider`.
- Sin ejecución de gasto, pagos ni cambios regulatorios sin aprobación humana.
- Los ADR registran alternativas y consecuencias: `docs/adr/`.

## Licencia

MIT. No se copió código de Mixxx; solo se toma inspiración conceptual del dominio DJ.
