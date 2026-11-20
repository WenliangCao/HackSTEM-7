use hackstem_core::ForecastSeries;

use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};
use crate::weather::{WeatherFetchSpec, WeatherProvider};

pub const EMBEDDED_HARDEGSEN_FIXTURE: &str = include_str!("../../../../fixtures/hardegsen_demo.json");

#[derive(Debug, Clone, Default)]
pub struct FixtureProvider;

impl WeatherProvider for FixtureProvider {
    fn id(&self) -> &'static str {
        "fixture"
    }

    fn build_requests(&self, _spec: &WeatherFetchSpec) -> Result<Vec<HttpRequest>, ProviderError> {
        todo!("implemented by Agent E")
    }

    fn parse_responses(
        &self,
        _spec: &WeatherFetchSpec,
        _responses: &[HttpResponse],
        _fetched_at_epoch_ms: i64,
    ) -> Result<ForecastSeries, ProviderError> {
        todo!("implemented by Agent E")
    }
}
