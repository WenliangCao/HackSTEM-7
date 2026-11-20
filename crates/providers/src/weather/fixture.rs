use hackstem_core::{ForecastSeries, HourlyWeather};
use serde::Deserialize;

use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};
use crate::weather::{WeatherFetchSpec, WeatherProvider};

pub const EMBEDDED_HARDEGSEN_FIXTURE: &str =
    include_str!("../../../../fixtures/hardegsen_demo.json");

#[derive(Debug, Clone, Default)]
pub struct FixtureProvider;

impl WeatherProvider for FixtureProvider {
    fn id(&self) -> &'static str {
        "fixture"
    }

    fn build_requests(&self, _spec: &WeatherFetchSpec) -> Result<Vec<HttpRequest>, ProviderError> {
        Ok(Vec::new())
    }

    fn parse_responses(
        &self,
        spec: &WeatherFetchSpec,
        _responses: &[HttpResponse],
        fetched_at_epoch_ms: i64,
    ) -> Result<ForecastSeries, ProviderError> {
        let fixture: FixturePayload = serde_json::from_str(EMBEDDED_HARDEGSEN_FIXTURE)
            .map_err(|error| ProviderError::Parse(error.to_string()))?;
        Ok(ForecastSeries {
            site: spec.site.clone(),
            source: self.id().into(),
            fetched_at_epoch_ms: if fetched_at_epoch_ms > 0 {
                fetched_at_epoch_ms
            } else {
                fixture.fetched_at_epoch_ms
            },
            hours: fixture.hours,
        })
    }
}

#[derive(Deserialize)]
struct FixturePayload {
    fetched_at_epoch_ms: i64,
    hours: Vec<HourlyWeather>,
}
