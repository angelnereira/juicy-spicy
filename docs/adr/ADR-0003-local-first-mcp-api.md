# ADR-0003 — Arquitectura local-first con adaptadores MCP/API opcionales

- **Estado**: **Propuesto** — requiere aprobación humana (igual que ADR-0001 y ADR-0002).
- **Fecha**: 2026-11-29
- **Relación**: `docs/KAIZEN-LOCAL-FIRST-MCP-UI.md`, `docs/PARIDAD-MIXXX.md`, ADR-0001/0002.

## Contexto

juicy-spicy es una app DJ local-first: el núcleo Rust (`juicy-core` + `juicy-bridge` en
`127.0.0.1:8787`) posee el estado, la BD SQLite y la configuración en disco
(`JUICY_DB_PATH`, `JUICY_CONFIG_DIR`). Sobre ese núcleo se montan dos servidores MCP
(Rust con 7 tools; gateway Go con 42 tools) y una API REST/WebSocket en `127.0.0.1:8080`,
además de una UI Flutter Material 3. El único egress permitido es la API de metadatos de
YouTube (OAuth *readonly*, `crates/juicy-ytmusic/src/lib.rs:25-28`), nunca audio ni streams.

## Decisión

1. **Rust es la única fuente de verdad y único escritor.** La BD se abre en el hilo de
   control del daemon (`crates/juicy-bridge/src/lib.rs:43,106-120`). MCP y REST/WS son
   adaptadores **sin estado**, *read-through* y deshabilitables; el gateway no persiste.
2. **Deny-by-default para nuevos tools/endpoints**: catálogo cerrado validado por test;
   `stdout` reservado al protocolo; `isError:true` / `502` explícitos si el daemon no responde.
3. **Superficie de red auditable**: CORS solo `localhost|127.0.0.1|::1` (resto `403`),
   timeouts de 2 s al daemon y 5/15/30/60 s HTTP, cuerpos ≤1 MiB, cero secretos en logs.
4. **Allowlist de egress**: solo `juicy-ytmusic`. Cualquier nueva salida a red, gasto, pago o
   cambio regulatorio requiere aprobación humana.
5. **Estética local**: tokens y skins derivados del `ColorScheme` M3, sin fuentes/assets
   remotos y sin copiar código/QML/PNG de Mixxx (GPL). Licencia MIT.

## Consecuencias

- **Positivo**: la app funciona sin red; la superficie de red es auditable y verificable con
  `cargo test --workspace --offline`, `go test ./...` y los E2E M1–M5.
- **Coste**: dos catálogos MCP (7 Rust / 42 Go) deben pasar el mismo contrato; cada tool
  nuevo exige evidencia y revisión de egress.
- **Verificación**: `docs/KAIZEN-LOCAL-FIRST-MCP-UI.md` §2 define los KPI y el sello de
  evidencia (commit + fecha + hash + exit code).

## Alternativas descartadas

- Gateway con persistencia propia → *split-brain*; el estado dejaría de ser authoritative en Rust.
- Transporte remoto/TLS como defecto → rompe local-first y amplía la superficie de red.
- Tema con fuentes o assets remotos → segundo egress no auditado y fallo sin red.
- Copiar componentes QML/PNG de Mixxx → incompatibilidad de licencia GPL/MIT.

## Veto arquitectónico

Se bloquea y escala a humano cualquier cambio que (a) persista en el gateway, (b) amplíe el
egress fuera de `juicy-ytmusic`, (c) haga depender el tema de la red o (d) introduzca código
o recursos de Mixxx. La aprobación de este ADR no sustituye la de ADR-0001/0002 ni autoriza
acciones con gasto, pagos o cambios regulatorios.
