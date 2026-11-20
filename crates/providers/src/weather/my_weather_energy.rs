use hackstem_core::{ForecastSeries, MyWeatherEnergyConfig};

use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};
use crate::weather::{WeatherFetchSpec, WeatherProvider};

#[derive(Debug, Clone)]
pub struct MyWeatherEnergyProvider {
    pub config: MyWeatherEnergyConfig,
}

impl MyWeatherEnergyProvider {
    pub fn new(config: MyWeatherEnergyConfig) -> Self {
        Self { config }
    }
}

impl WeatherProvider for MyWeatherEnergyProvider {
    fn id(&self) -> &'static str {
        "my_weather_energy"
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
