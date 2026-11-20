pub mod ai;
pub mod error;
pub mod http;
pub mod weather;

pub use ai::{AiConfig, AiPrompt, AiProtocol, AiProtocolKind, protocol_for};
pub use error::ProviderError;
pub use http::{HttpMethod, HttpRequest, HttpResponse};
pub use weather::{WeatherFetchSpec, WeatherProvider};
