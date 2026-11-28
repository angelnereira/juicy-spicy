//! Servidor MCP sobre JSON-RPC 2.0 por stdio.
//!
//! Las herramientas `juicy.*` (excepto `juicy.ai.complete`) se reenvían al
//! daemon `juicy-bridge` por TCP; `juicy.ai.complete` se resuelve enlocal con
//! `juicy-ai`, sin cambiar su API. Si el daemon no responde, el `tools/call`
//! devuelve un tool result con `isError: true` y un mensaje explícito.

use juicy_ai::{default_provider, AiRequest, AiProvider};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Dirección por defecto del daemon `juicy-bridge`.
pub const DEFAULT_BRIDGE_ADDR: &str = "127.0.0.1:8787";
const IO_TIMEOUT: Duration = Duration::from_secs(2);

/// Descriptor de una herramienta MCP (`tools/list`).
#[derive(Clone, Debug)]
pub struct ToolDescriptor {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

impl From<ToolDescriptor> for Value {
    fn from(tool: ToolDescriptor) -> Self {
        json!({
            "name": tool.name,
            "description": tool.description,
            "inputSchema": tool.input_schema,
        })
    }
}

/// Cliente mínimo del puente TCP: una conexión por llamada, con timeout.
#[derive(Clone, Debug)]
pub struct BridgeClient {
    addr: SocketAddr,
    next_id: Arc<AtomicU64>,
}

impl BridgeClient {
    pub fn new(host: &str, port: u16) -> Result<Self, String> {
        let addr = format!("{host}:{port}")
            .to_socket_addrs()
            .map_err(|e| format!("dirección del daemon inválida ({host}:{port}): {e}"))?
            .next()
            .ok_or_else(|| format!("dirección del daemon inválida: {host}:{port}"))?;
        Ok(Self::from_addr(addr))
    }

    pub fn from_addr(addr: SocketAddr) -> Self {
        Self {
            addr,
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Envía una petición JSON por línea y devuelve el campo `result`.
    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let unavailable = |e: std::io::Error| {
            format!("daemon juicy-bridge no responde en {}: {e}", self.addr)
        };

        let mut stream = TcpStream::connect_timeout(&self.addr, IO_TIMEOUT).map_err(unavailable)?;
        stream.set_read_timeout(Some(IO_TIMEOUT)).ok();
        stream.set_write_timeout(Some(IO_TIMEOUT)).ok();

        let id = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let request = json!({ "id": id, "method": method, "params": params });
        let mut line = serde_json::to_string(&request)
            .map_err(|e| format!("no se pudo serializar la petición al daemon: {e}"))?;
        line.push('\n');

        stream
            .write_all(line.as_bytes())
            .map_err(|e| format!("daemon juicy-bridge no responde en {}: {e}", self.addr))?;
        stream.flush().ok();

        let mut response = String::new();
        let read = BufReader::new(stream)
            .read_line(&mut response)
            .map_err(unavailable)?;
        if read == 0 {
            return Err(format!(
                "daemon juicy-bridge cerró la conexión sin responder ({})",
                self.addr
            ));
        }

        let value: Value = serde_json::from_str(response.trim())
            .map_err(|e| format!("respuesta inválida del daemon ({}): {e}", self.addr))?;
        if value.get("ok") == Some(&Value::Bool(true)) {
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
        let error = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("respuesta inválida del daemon");
        Err(format!("juicy-bridge ({}): {error}", self.addr))
    }
}

/// Servidor MCP: despacha herramientas locales o al puente TCP.
#[derive(Clone, Debug)]
pub struct McpServer {
    bridge: BridgeClient,
}

impl Default for McpServer {
    fn default() -> Self {
        Self::new()
    }
}

impl McpServer {
    /// Cliente contra la dirección estándar del daemon.
    pub fn new() -> Self {
        Self::from_addr_str(DEFAULT_BRIDGE_ADDR)
            .expect("la dirección por defecto del daemon es válida")
    }

    pub fn from_addr_str(addr: &str) -> Result<Self, String> {
        let socket_addr = addr
            .to_socket_addrs()
            .map_err(|e| format!("dirección del daemon inválida ({addr}): {e}"))?
            .next()
            .ok_or_else(|| format!("dirección del daemon inválida: {addr}"))?;
        Ok(Self::from_addr(socket_addr))
    }

    pub fn with_host_port(host: &str, port: u16) -> Result<Self, String> {
        Ok(Self {
            bridge: BridgeClient::new(host, port)?,
        })
    }

    pub fn from_addr(addr: SocketAddr) -> Self {
        Self {
            bridge: BridgeClient::from_addr(addr),
        }
    }

    /// Cinco herramientas: cuatro vía bridge y una local de IA.
    pub fn tools(&self) -> Vec<ToolDescriptor> {
        vec![
            ToolDescriptor {
                name: "juicy.status".into(),
                description: "Estado del producto (producto, decks, BPM, reproducción y audio) vía juicy-bridge".into(),
                input_schema: json!({ "type": "object", "properties": {} }),
            },
            ToolDescriptor {
                name: "juicy.deck.set_bpm".into(),
                description: "Ajusta el BPM de un deck (deck 1-2, 60-200) vía juicy-bridge".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "deck": { "type": "integer", "minimum": 1, "maximum": 2 },
                        "bpm": { "type": "number", "minimum": 60, "maximum": 200 }
                    },
                    "required": ["deck", "bpm"]
                }),
            },
            ToolDescriptor {
                name: "juicy.deck.play".into(),
                description: "Reproduce el deck indicado (1-2) vía juicy-bridge".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": { "deck": { "type": "integer", "minimum": 1, "maximum": 2 } },
                    "required": ["deck"]
                }),
            },
            ToolDescriptor {
                name: "juicy.deck.load_track".into(),
                description: "Carga una pista en el deck indicado (1-2) vía juicy-bridge".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "deck": { "type": "integer", "minimum": 1, "maximum": 2 },
                        "path": { "type": "string" }
                    },
                    "required": ["deck", "path"]
                }),
            },
            ToolDescriptor {
                name: "juicy.youtube.import".into(),
                description: "Importa metadatos de una playlist de YouTube Music (solo metadatos, sin audio)".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string" }
                    },
                    "required": ["url"]
                }),
            },
            ToolDescriptor {
                name: "juicy.project.open".into(),
                description: "Abre un proyecto .jsmx y sus playlists .mix".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": { "path": { "type": "string" } },
                    "required": ["path"]
                }),
            },
            ToolDescriptor {
                name: "juicy.ai.complete".into(),
                description: "Completa un prompt localmente con el proveedor de IA configurado".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": { "prompt": { "type": "string" } },
                    "required": ["prompt"]
                }),
            },
        ]
    }

    pub fn call_tool(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "juicy.status" => self.bridge.call("status", json!({})),
            "juicy.deck.set_bpm" => {
                let deck = parse_deck(args)?;
                let bpm = args
                    .get("bpm")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "bpm requerido".to_string())?;
                if !(60.0..=200.0).contains(&bpm) {
                    return Err("bpm debe estar entre 60 y 200".into());
                }
                self.bridge.call("set_bpm", json!({ "deck": deck, "bpm": bpm }))
            }
            "juicy.deck.play" => {
                let deck = parse_deck(args)?;
                self.bridge.call("play", json!({ "deck": deck }))
            }
            "juicy.deck.load_track" => {
                let deck = parse_deck(args)?;
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "path requerido".to_string())?;
                if path.trim().is_empty() {
                    return Err("path no puede estar vacío".into());
                }
                self.bridge
                    .call("load_track", json!({ "deck": deck, "path": path }))
            }
            "juicy.youtube.import" => {
                let url = args
                    .get("url")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "url requerido".to_string())?;
                if url.trim().is_empty() {
                    return Err("url no puede estar vacío".into());
                }
                self.bridge.call("youtube_import", json!({ "url": url }))
            }
            "juicy.project.open" => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "path requerido (.jsmx)".to_string())?;
                if path.trim().is_empty() {
                    return Err("path no puede estar vacío".into());
                }
                self.bridge.call("project_open", json!({ "path": path }))
            }
            "juicy.ai.complete" => {
                let prompt = args
                    .get("prompt")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "prompt requerido".to_string())?;
                let response = default_provider()
                    .complete(&AiRequest {
                        prompt: prompt.to_string(),
                        max_tokens: 256,
                    })
                    .map_err(|e| format!("{e:?}"))?;
                Ok(json!({ "text": response.text, "provider": response.provider }))
            }
            other => Err(format!("tool desconocida: {other}")),
        }
    }
}

fn parse_deck(args: &Value) -> Result<u64, String> {
    let deck = args
        .get("deck")
        .and_then(Value::as_u64)
        .ok_or_else(|| "deck requerido".to_string())?;
    if !(1..=2).contains(&deck) {
        return Err(format!("deck {deck} fuera de rango (1-2)"));
    }
    Ok(deck)
}

/// Petición JSON-RPC 2.0 recibida por stdio.
#[derive(Debug, Deserialize)]
pub struct RpcRequest {
    #[allow(dead_code)]
    pub jsonrpc: Option<String>,
    pub id: Option<Value>,
    pub method: String,
    pub params: Option<Value>,
}

/// Parsea una línea y produce la respuesta JSON-RPC (o `None` si es una
/// notificación, que no debe respuesta).
pub fn handle_line(server: &McpServer, line: &str) -> Option<Value> {
    match serde_json::from_str::<RpcRequest>(line) {
        Ok(request) => handle_request(server, request),
        Err(error) => Some(json!({
            "jsonrpc": "2.0",
            "id": Value::Null,
            "error": { "code": -32700, "message": format!("parse error: {error}") }
        })),
    }
}

/// Despacha `initialize`, `tools/list` y `tools/call`.
pub fn handle_request(server: &McpServer, request: RpcRequest) -> Option<Value> {
    let id = request.id.unwrap_or(Value::Null);
    let params = request.params.unwrap_or_else(|| json!({}));

    match request.method.as_str() {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "juicy-spicy", "version": "0.1.0" }
            }
        })),
        // Notificación de MCP: no lleva respuesta.
        "notifications/initialized" => None,
        "tools/list" => {
            let tools: Vec<Value> = server.tools().into_iter().map(Value::from).collect();
            Some(json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": tools } }))
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let result = match server.call_tool(name, &args) {
                Ok(value) => json!({
                    "content": [{
                        "type": "text",
                        "text": serde_json::to_string(&value).unwrap_or_else(|_| value.to_string())
                    }],
                    "isError": false
                }),
                Err(error) => json!({
                    "content": [{ "type": "text", "text": error }],
                    "isError": true
                }),
            };
            Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": "method not found" }
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use juicy_core::AppState;
    use std::net::TcpListener;

    /// Arranca un bridge real en puerto efímero para las pruebas que antes
    /// usaban estado local: ahora `status` y `set_bpm` pasan por TCP.
    fn test_server() -> McpServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind efímero");
        let addr = listener.local_addr().expect("dirección local");
        std::thread::Builder::new()
            .name("test-mcp-bridge".to_string())
            .spawn(move || {
                let _ = juicy_bridge::serve_listener(listener, AppState::new());
            })
            .expect("hilo del daemon de prueba");
        McpServer::from_addr(addr)
    }

    // --- Tests conservados del scaffold (ajustados al transporte por bridge) ---

    #[test]
    fn lists_three_tools() {
        // Las tres herramientas originales siguen presentes; las dos nuevas se
        // comprueban en `lists_all_tools`.
        let names: Vec<String> = McpServer::new().tools().into_iter().map(|t| t.name).collect();
        for expected in [
            "juicy.status",
            "juicy.deck.set_bpm",
            "juicy.ai.complete",
        ] {
            assert!(names.iter().any(|name| name == expected), "falta {expected}");
        }
    }

    #[test]
    fn status_works() {
        let status = test_server()
            .call_tool("juicy.status", &json!({}))
            .unwrap();
        assert_eq!(status["product"], "juicy-spicy");
        assert_eq!(status["decks"][0]["id"], 1);
    }

    #[test]
    fn bpm_is_validated() {
        let server = test_server();
        assert!(server
            .call_tool("juicy.deck.set_bpm", &json!({"deck": 1, "bpm": 128}))
            .is_ok());
        assert!(server
            .call_tool("juicy.deck.set_bpm", &json!({"deck": 3, "bpm": 128}))
            .is_err());
    }

    // --- Nuevos tests del contrato MCP y del puente ---

    #[test]
    fn lists_all_tools() {
        let names: Vec<String> = McpServer::new().tools().into_iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            vec![
                "juicy.status",
                "juicy.deck.set_bpm",
                "juicy.deck.play",
                "juicy.deck.load_track",
                "juicy.youtube.import",
                "juicy.project.open",
                "juicy.ai.complete",
            ]
        );
    }

    #[test]
    fn mcp_response_format() {
        let server = test_server();

        let init = handle_request(
            &server,
            serde_json::from_str(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(init["jsonrpc"], "2.0");
        assert_eq!(init["id"], 1);
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(init["result"]["serverInfo"]["name"], "juicy-spicy");

        let list = handle_request(
            &server,
            serde_json::from_str(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#).unwrap(),
        )
        .unwrap();
        assert_eq!(list["id"], 2);
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 7);
        for tool in tools {
            assert!(tool["name"].is_string());
            assert!(tool["description"].is_string());
            assert_eq!(tool["inputSchema"]["type"], "object");
        }

        let call = handle_request(
            &server,
            serde_json::from_str(
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"juicy.status","arguments":{}}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(call["jsonrpc"], "2.0");
        assert_eq!(call["id"], 3);
        assert_eq!(call["result"]["isError"], false);
        assert_eq!(call["result"]["content"][0]["type"], "text");
        let text = call["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(serde_json::from_str::<Value>(text).unwrap()["product"], "juicy-spicy");

        let bad = handle_request(
            &server,
            serde_json::from_str(
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"juicy.nope"}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(bad["result"]["isError"], true);
        assert!(bad["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("desconocida"));

        assert!(handle_line(
            &server,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
        )
        .is_none());
        assert_eq!(
            handle_line(&server, "{no es json").unwrap()["error"]["code"],
            -32700
        );
    }

    #[test]
    fn daemon_unreachable_returns_clear_is_error() {
        let server = McpServer::with_host_port("127.0.0.1", 1).unwrap();
        let response = handle_request(
            &server,
            RpcRequest {
                jsonrpc: Some("2.0".into()),
                id: Some(json!("x")),
                method: "tools/call".into(),
                params: Some(json!({ "name": "juicy.status", "arguments": {} })),
            },
        )
        .unwrap();
        assert_eq!(response["id"], "x");
        assert_eq!(response["result"]["isError"], true);
        assert!(response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("daemon juicy-bridge no responde"));
    }

    #[test]
    fn ai_complete_is_local() {
        let server = test_server();
        let response = server
            .call_tool("juicy.ai.complete", &json!({"prompt": "mezcla el deck 1"}))
            .unwrap();
        assert_eq!(response["provider"], "mock");
        assert!(response["text"].as_str().unwrap().contains("deck 1"));
    }
}
