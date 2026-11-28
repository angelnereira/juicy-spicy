use juicy_ai::{default_provider, AiRequest, AiProvider};
use juicy_core::{AudioStatus, JuicyState};
use serde_json::{json, Value};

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

#[derive(Default)]
pub struct McpServer {
    state: JuicyState,
}

impl McpServer {
    pub fn new() -> Self { Self::default() }

    pub fn tools(&self) -> Vec<ToolDescriptor> {
        vec![
            ToolDescriptor {
                name: "juicy.status".into(),
                description: "Estado del producto: decks y audio".into(),
                input_schema: json!({ "type": "object", "properties": {} }),
            },
            ToolDescriptor {
                name: "juicy.deck.set_bpm".into(),
                description: "Ajusta el BPM de un deck (60..200)".into(),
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
                name: "juicy.ai.complete".into(),
                description: "Completa un prompt usando el proveedor de IA configurado".into(),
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
            "juicy.status" => {
                let audio = match self.state.audio {
                    AudioStatus::Stopped => "stopped".to_string(),
                    AudioStatus::Running { sample_rate } => format!("running@{sample_rate}"),
                };
                Ok(json!({
                    "product": self.state.product,
                    "decks": self.state.decks,
                    "audio": audio,
                }))
            }
            "juicy.deck.set_bpm" => {
                let deck = args.get("deck").and_then(Value::as_u64)
                    .ok_or_else(|| "deck requerido".to_string())?;
                let bpm = args.get("bpm").and_then(Value::as_f64)
                    .ok_or_else(|| "bpm requerido".to_string())?;
                if !(1..=u64::from(self.state.decks)).contains(&deck) {
                    return Err(format!("deck {deck} fuera de rango"));
                }
                if !(60.0..=200.0).contains(&bpm) {
                    return Err("bpm debe estar entre 60 y 200".into());
                }
                Ok(json!({ "deck": deck, "bpm": bpm }))
            }
            "juicy.ai.complete" => {
                let prompt = args.get("prompt").and_then(Value::as_str)
                    .ok_or_else(|| "prompt requerido".to_string())?;
                let provider = default_provider();
                let response = provider.complete(&AiRequest {
                    prompt: prompt.to_string(),
                    max_tokens: 256,
                }).map_err(|e| format!("{e:?}"))?;
                Ok(json!({ "text": response.text, "provider": response.provider }))
            }
            other => Err(format!("tool desconocida: {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_three_tools() {
        assert_eq!(McpServer::new().tools().len(), 3);
    }

    #[test]
    fn status_works() {
        let status = McpServer::new().call_tool("juicy.status", &json!({})).unwrap();
        assert_eq!(status["product"], "juicy-spicy");
    }

    #[test]
    fn bpm_is_validated() {
        let server = McpServer::new();
        assert!(server.call_tool("juicy.deck.set_bpm", &json!({"deck": 1, "bpm": 128})).is_ok());
        assert!(server.call_tool("juicy.deck.set_bpm", &json!({"deck": 3, "bpm": 128})).is_err());
    }
}
