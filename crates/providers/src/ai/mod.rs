pub mod anthropic;
pub mod gemini;
pub mod openai_chat;
pub mod openai_responses;
pub mod prompt;
pub mod tools;

pub use tools::{
    AgentMessage, AgentTurnRequest, AgentTurnResponse, TokenUsage, ToolCall, ToolDefinition,
};

use serde::{Deserialize, Serialize};

use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProtocolKind {
    OpenAiChat,
    OpenAiResponses,
    Anthropic,
    Gemini,
    #[default]
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiConfig {
    pub protocol: AiProtocolKind,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub timeout_secs: u64,
    /// OpenAI-style `reasoning_effort` (for example "low"). Empty: not sent. Set centrally in
    /// `config/app.toml`, not by field users. Anthropic and Gemini ignore it.
    #[serde(default)]
    pub reasoning_effort: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiPrompt {
    pub system: String,
    pub user: String,
    pub expect_json: bool,
    pub max_tokens: u32,
}

/// Pure-function AI protocol adapter: builds one non-streaming HTTP request and extracts text
/// from the HTTP response. Network IO and timeout fallback are handled by the app layer.
pub trait AiProtocol: Send + Sync {
    fn kind(&self) -> AiProtocolKind;

    fn build_request(
        &self,
        config: &AiConfig,
        prompt: &AiPrompt,
    ) -> Result<HttpRequest, ProviderError>;

    fn parse_response(&self, response: &HttpResponse) -> Result<String, ProviderError>;

    fn build_tool_request(
        &self,
        config: &AiConfig,
        turn: &AgentTurnRequest,
    ) -> Result<HttpRequest, ProviderError>;

    fn parse_tool_response(
        &self,
        response: &HttpResponse,
    ) -> Result<AgentTurnResponse, ProviderError>;
}

pub fn protocol_for(kind: AiProtocolKind) -> Option<Box<dyn AiProtocol>> {
    match kind {
        AiProtocolKind::OpenAiChat => Some(Box::new(openai_chat::OpenAiChatProtocol)),
        AiProtocolKind::OpenAiResponses => {
            Some(Box::new(openai_responses::OpenAiResponsesProtocol))
        }
        AiProtocolKind::Anthropic => Some(Box::new(anthropic::AnthropicProtocol)),
        AiProtocolKind::Gemini => Some(Box::new(gemini::GeminiProtocol)),
        AiProtocolKind::Offline => None,
    }
}
