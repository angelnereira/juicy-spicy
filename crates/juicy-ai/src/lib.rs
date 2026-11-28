use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiRequest {
    pub prompt: String,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
}

fn default_max_tokens() -> u32 { 256 }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiResponse {
    pub text: String,
    pub provider: &'static str,
}

#[derive(Debug, PartialEq)]
pub enum AiError {
    EmptyPrompt,
    ProviderFailure(String),
}

/// Contrato común para proveedores (mock, local, remotos).
/// Nunca guarda secretos: las credenciales se inyectan fuera del núcleo.
pub trait AiProvider {
    fn name(&self) -> &'static str;
    fn complete(&self, request: &AiRequest) -> Result<AiResponse, AiError>;
}

#[derive(Default)]
pub struct MockProvider;

impl AiProvider for MockProvider {
    fn name(&self) -> &'static str { "mock" }

    fn complete(&self, request: &AiRequest) -> Result<AiResponse, AiError> {
        if request.prompt.trim().is_empty() {
            return Err(AiError::EmptyPrompt);
        }
        let limit = (request.max_tokens as usize) * 4;
        let mut text = format!("juicy-spicy sugiere: {}", request.prompt.trim());
        text.truncate(limit);
        Ok(AiResponse { text, provider: self.name() })
    }
}

pub fn default_provider() -> MockProvider { MockProvider }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_completes() {
        let provider = default_provider();
        let res = provider.complete(&AiRequest {
            prompt: "mezcla el deck 1".into(),
            max_tokens: 64,
        }).unwrap();
        assert_eq!(res.provider, "mock");
        assert!(res.text.contains("deck 1"));
    }

    #[test]
    fn rejects_empty_prompt() {
        let provider = default_provider();
        assert_eq!(
            provider.complete(&AiRequest { prompt: String::new(), max_tokens: 8 }).unwrap_err(),
            AiError::EmptyPrompt
        );
    }
}
