# ADR-0001: Núcleo en Rust e interfaz en Flutter para juicy-spicy

- **ID**: ADR-0001
- **Fecha**: 2026-11-28
- **Estado**: **Propuesto** (sin evidencia de aprobación humana; la recomendación del agente no es una aprobación)
- **Responsable de la decisión**: propietario del producto (humano). Aprobación formal: **unknown**.
- **Relacionados**: ADR-0002 (MCP y proveedores de IA).

## Contexto

- juicy-spicy es un producto **nuevo**, no un fork de Mixxx: toma inspiración de la idea de una app de DJ y **no copia código GPL** (verified: SRC-CTX-001).
- Stack decidido por el propietario: **núcleo Rust, UI Flutter**, con foco en integraciones con APIs de IA y en el protocolo MCP (verified: SRC-CTX-001).
- Scaffold en curso: crates `juicy-core`, `juicy-ai`, `juicy-mcp` y app Flutter en `apps/juicy_spicy_flutter` (verified: inspección local del repo, 2026-11-28).
- Restricción legal: no reutilizar código GPL de Mixxx; licencia propia del producto **a definir** (unknown).
- Motivación técnica esperada (latencia de audio, concurrencia, una sola UI multiplataforma): **inference**; sin benchmark propio todavía.

## Decisión

Separar el sistema en dos capas con un contrato explícito:

1. **`juicy-core` (Rust)** posee el dominio y el motor: estado del DJ, audio/mezcla, invariantes y reglas de negocio. Es la única capa con acceso a capacidades sensibles.
2. **Flutter (`apps/juicy_spicy_flutter`)** es solo presentación: captura la intención del usuario y renderiza estado; **no duplica lógica de dominio**.
3. El puente UI↔núcleo será un **contrato tipado y versionado**. El mecanismo concreto (Dart FFI sobre C ABI frente a RPC local) queda para un ADR de detalle (unknown).
4. Las capacidades hacia agentes externos se exponen según ADR-0002, nunca directamente desde la UI.

Decisión única: la **separación núcleo Rust / UI Flutter**.

## Alternativas

| Alternativa | Evaluación |
|---|---|
| Fork C++/Qt de Mixxx | **Rechazada**: derivar o copiar código GPL viola la restricción del producto (verified: SRC-CTX-001); acoplamiento a Qt y al ciclo de upstream (inference). Inspirarse en la idea no implica copiar código. |
| Todo Flutter (Dart) | **Rechazada**: ventaja de un solo lenguaje, pero el núcleo de audio/concurrencia quedaría en Dart sin la garantía de control de memoria y latencia buscada (inference, sin medición) y con riesgo de mezclar dominio y UI. |
| Todo Rust (UI incluida) | **Rechazada**: ventaja de un solo toolchain y sin bridge, pero menor productividad y ergonomía multiplataforma de UI frente a Flutter (inference). |

## Consecuencias

- **Positivas (inference)**: dominio testeable sin UI; una sola UI para varias plataformas; límites claros para la seguridad (ADR-0002).
- **Coste y operación (inference)**: dos toolchains, dos pipelines de CI, bridge ABI/serialización y modelos de datos duplicados con riesgo de desincronización.
- **Migración (verified)**: greenfield, sin datos heredados; esquemas y contratos se definen desde cero (detalle unknown).
- **Compatibilidad y licencias (unknown)**: verificar que las dependencias Rust y los paquetes Flutter sean compatibles con la licencia final elegida antes de publicar.
- **Seguridad y privacidad**: secretos y llamadas a IA quedan confinados en Rust (`juicy-ai`/`juicy-core`); Flutter no persiste credenciales (regla de diseño propuesta, alineada con ADR-0002).

## Verificación

Criterios a ejecutar por el humano o CI; **este agente no los ejecutó**:

1. `cargo test --workspace` y `flutter test` pasan en el scaffold (comandos como criterio; resultado **unknown**).
2. `juicy-core` no declara dependencias de UI/Dart y la UI no contiene reglas de dominio (revisión de manifiestos y diff).
3. El contrato UI↔núcleo tiene al menos un test de integración por operación crítica.
4. Auditoría de licencias de dependencias (p. ej. `cargo deny check licenses`) sin hallazgos GPL incompatibles.

**Triggers de revisión**: cambio de toolchain Rust/Flutter, definición de licencia, incidente de latencia de audio, nueva plataforma objetivo, aparición de código o dependencia GPL.

## Fuentes y evidencia

- **SRC-CTX-001** (verified): instrucción del propietario del producto para crear este ADR, 2026-11-28 (stack, alcance greenfield, no-fork, no-GPL).
- **Inspección local del repo** (verified): directorios `crates/juicy-*`, `apps/juicy_spicy_flutter` y `docs/adr` vacío al 2026-11-28.
- **ADR-0023/0024** (source-backed, política local de la comunidad): control de cambios con gates y no invasión del repo con `.kaizen/`.
- Afirmaciones de rendimiento/productividad marcadas **inference**; detalles sin decidir marcados **unknown**.
