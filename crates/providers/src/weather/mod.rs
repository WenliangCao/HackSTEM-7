pub mod fixture;
pub mod my_weather_energy;
pub mod open_meteo;

use hackstem_core::{ForecastSeries, Site};

use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherFetchSpec {
    pub site: Site,
    pub from_epoch_ms: i64,
    pub to_epoch_ms: i64,
    pub forecast_days: u8,
}

/// Pure-function weather forecast adapter: builds HTTP request(s) and parses response(s)
/// into a unified `ForecastSeries`. Network IO is performed by the caller (NSH `fetch`).
pub trait WeatherProvider: Send + Sync {
    fn id(&self) -> &'static str;

    fn build_requests(&self, spec: &WeatherFetchSpec) -> Result<Vec<HttpRequest>, ProviderError>;

    fn parse_responses(
        &self,
        spec: &WeatherFetchSpec,
        responses: &[HttpResponse],
        fetched_at_epoch_ms: i64,
    ) -> Result<ForecastSeries, ProviderError>;
}
