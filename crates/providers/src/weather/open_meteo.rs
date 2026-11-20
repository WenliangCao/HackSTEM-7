use hackstem_core::{ForecastSeries, LpiBreakpoint, OpenMeteoConfig};

use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};
use crate::weather::{WeatherFetchSpec, WeatherProvider};

#[derive(Debug, Clone)]
pub struct OpenMeteoProvider {
    pub config: OpenMeteoConfig,
}

impl OpenMeteoProvider {
    pub fn new(config: OpenMeteoConfig) -> Self {
        Self { config }
    }
}

/// Piecewise linear mapping from DWD ICON-D2 LPI (J/kg) to heuristic lightning probability (%).
pub fn map_lpi_to_probability(_lpi_j_kg: f64, _breakpoints: &[LpiBreakpoint]) -> f64 {
    todo!("implemented by Agent E")
}

/// Fallback lightning probability estimate from WMO weather_code + CAPE (J/kg) beyond ICON-D2 horizon.
pub fn estimate_lightning_from_wmo_cape(_weather_code: Option<u16>, _cape_j_kg: Option<f64>) -> f64 {
    todo!("implemented by Agent E")
}

impl WeatherProvider for OpenMeteoProvider {
    fn id(&self) -> &'static str {
        "open_meteo"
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
