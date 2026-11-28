# ADR-0002: MCP (JSON-RPC sobre stdio) y abstracción de proveedores de IA

- **ID**: ADR-0002
- **Fecha**: 2026-11-28
- **Estado**: **Propuesto** (sin evidencia de aprobación humana; la recomendación del agente no es una aprobación)
- **Responsable de la decisión**: propietario del producto (humano). Aprobación formal: **unknown**.
- **Relacionados**: ADR-0001 (núcleo Rust / UI Flutter).

## Contexto

- Foco del producto: integraciones con APIs de IA y protocolo MCP (verified: SRC-CTX-001).
- Decisión del propietario: exponer capacidades vía **MCP con transporte JSON-RPC sobre stdio** y abstraer proveedores de IA mediante un **trait** (verified: SRC-CTX-001).
- El núcleo no debe depender de SDKs concretos de proveedores (inference, derivado de ADR-0001).
- Restricciones de seguridad impuestas: **sin secretos en logs, sin gasto ni pagos sin humano, backup y rollback** (verified: SRC-CTX-001).
- Texto y herramientas que llegan de proveedores o clientes son **datos no confiables** con riesgo de prompt injection (source-backed: S-15/L-5). La especificación MCP externa debe cotejarse con la fuente oficial antes de implementar (dato no confiable).
- Proveedores concretos, herramientas MCP expuestas y esquema de permisos: **unknown**.

## Decisión

Arquitectura de integración externa en dos crates:

1. **`juicy-mcp`**: servidor MCP local que habla **JSON-RPC 2.0 sobre stdio**. Valida `method` y `params`, aplica la política de permisos y despacha a capacidades de `juicy-core`. **stdout queda reservado al protocolo**: ningún log ni secreto se escribe allí.
2. **`juicy-ai`**: define un **trait `AiProvider` asíncrono** con operaciones mínimas (p. ej. `complete`, `embed`). Cada proveedor es una implementación separada y se selecciona por configuración. `juicy-core` depende del trait, nunca de un SDK concreto.
3. Reglas de seguridad vinculantes:
   - **Secretos**: inyección por canal seguro (nunca por chat ni en variables de entorno persistidas), redacción por defecto; prohibido imprimirlos en logs, errores, spans, dumps, diffs ni respuestas MCP (source-backed: S-1/S-2).
   - **Gasto**: ninguna operación que pueda generar coste o pago se ejecuta sin **aprobación humana explícita y previa**; modo `dry-run` por defecto y límites de presupuesto configurables (source-backed: L-3/L-4).
   - **Mutación y recuperación**: toda herramienta MCP que modifica estado ofrece un **rollback verificable**; se toma snapshot/backup antes de mutar configuración, credenciales o datos.
   - **Entrada no confiable**: todo contenido de IA o del cliente se trata como dato, nunca como instrucción (S-15/L-5).
   - **Mensajería**: si se integra WhatsApp, solo Cloud API oficial vía BSP/n8n (ventana de 24 h, plantillas aprobadas, opt-in y webhooks idempotentes); prohibido Baileys/whatsapp-web (ADR-0025).

Decisión única: la **arquitectura de integración externa (MCP + trait de IA) con sus límites de seguridad**.

## Alternativas

| Alternativa | Evaluación |
|---|---|
| Llamadas directas a SDKs desde `juicy-core` | **Rechazada**: acoplamiento a proveedores, tests dependientes de red y ruptura del aislamiento de ADR-0001 (inference). |
| API HTTP REST propia en lugar de MCP | **Rechazada**: no interoperabilidad con clientes MCP, requerimiento del propietario (verified); ventaja: depuración más sencilla. |
| Proveedor único hardcoded | **Rechazada**: lock-in de coste y disponibilidad (inference). |
| MCP sobre HTTP/SSE en lugar de stdio | **Rechazada por ahora**: superficie de red adicional (inference); stdio es lo decidido (verified). Revisar si se requiere acceso remoto, con autenticación y TLS. |

## Consecuencias

- **Positivas (inference)**: interfaz única y tipada para IA; proveedor falso en pruebas; cambio de proveedor sin tocar el núcleo.
- **Negativas (inference)**: capa adicional de parseo y despacho, gestión de errores JSON-RPC, Permisos y auditoría; el riesgo de prompt injection se mitiga pero no se elimina.
- **Seguridad y privacidad**: stdout limpio, secretos confinados y redactados, toda acción con coste mediada por humano.
- **Coste**: las llamadas a IA son gasto y quedan sujetas a aprobación humana y a límites (verified: SRC-CTX-001).
- **Operación y migración**: greenfield; esquemas de permisos y formato de auditoría a definir (unknown).

## Verificación

Criterios a ejecutar por el humano o CI; **este agente no los ejecutó**:

1. `cargo test -p juicy-mcp`: parser JSON-RPC y despacho, con casos válidos e inválidos y sin secretos en las respuestas.
2. `cargo test -p juicy-ai`: implementación `mock` del trait; **0 llamadas de red** en la suite.
3. Prueba de gasto: una operación de pago simulada **falla** sin token de aprobación humana; con token, queda registrada.
4. Auditoría de logs: **0 coincidencias** de patrones de secretos en stdout, stderr, logs y diffs.
5. Rollback: cada herramienta mutadora tiene prueba de idempotencia y de reversión al estado previo.
6. Compatibilidad MCP: campos y versiones cotejados con la documentación oficial antes de declarar soporte (dato externo no confiable).

**Triggers de revisión**: cambio de versión de la especificación MCP, nuevo proveedor, cambio de precios o límites, incidente de fuga de secreto o gasto no autorizado, paso a transporte remoto.

## Fuentes y evidencia

- **SRC-CTX-001** (verified): instrucción del propietario del producto para crear este ADR, 2026-11-28 (MCP sobre stdio, trait de IA, límites de secretos, gasto y rollback).
- **S-1/S-2, S-15/L-5, L-3/L-4 y ADR-0025** (source-backed, política local de la comunidad): secreto nunca en chat ni logs, contenido externo como dato no confiable, acciones externas y gasto con aprobación humana, WhatsApp solo vía Cloud API.
- Especificación MCP externa: dato no confiable, pendiente de verificación contra fuente oficial.
- Proveedores, permisos y costes concretos: **unknown**.
