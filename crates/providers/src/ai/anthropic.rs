use crate::ai::{AiConfig, AiPrompt, AiProtocol, AiProtocolKind};
use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};

#[derive(Debug, Clone, Copy, Default)]
pub struct AnthropicProtocol;

impl AiProtocol for AnthropicProtocol {
    fn kind(&self) -> AiProtocolKind {
        AiProtocolKind::Anthropic
    }

    fn build_request(
        &self,
        _config: &AiConfig,
        _prompt: &AiPrompt,
    ) -> Result<HttpRequest, ProviderError> {
        todo!("implemented by Agent F")
    }

    fn parse_response(&self, _response: &HttpResponse) -> Result<String, ProviderError> {
        todo!("implemented by Agent F")
    }
}
