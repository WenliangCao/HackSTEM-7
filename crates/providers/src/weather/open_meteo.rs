use std::collections::BTreeMap;

use chrono::NaiveDateTime;
use hackstem_core::{ForecastSeries, HourlyWeather, LpiBreakpoint, OpenMeteoConfig};
use serde::Deserialize;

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
/// The configured 1 J/kg endpoint is preserved; the band above it starts at at least 5%.
pub fn map_lpi_to_probability(lpi_j_kg: f64, breakpoints: &[LpiBreakpoint]) -> f64 {
    if lpi_j_kg.is_nan() || lpi_j_kg <= 0.0 {
        return 0.0;
    }
    for pair in breakpoints.windows(2) {
        let [lower, upper] = [pair[0], pair[1]];
        if lpi_j_kg <= upper.lpi_j_kg && upper.lpi_j_kg > lower.lpi_j_kg {
            let lower_probability = if lower.lpi_j_kg == 0.0 {
                lower.probability_pct.max(1.0)
            } else if lower.lpi_j_kg == 1.0 && upper.lpi_j_kg == 3.0 {
                lower.probability_pct.max(5.0)
            } else {
                lower.probability_pct
            };
            let fraction = (lpi_j_kg - lower.lpi_j_kg) / (upper.lpi_j_kg - lower.lpi_j_kg);
            return (lower_probability + fraction * (upper.probability_pct - lower_probability))
                .clamp(1.0, 95.0);
        }
    }
    breakpoints
        .last()
        .map_or(0.0, |point| point.probability_pct.clamp(1.0, 95.0))
}

/// Fallback lightning probability estimate from WMO weather_code + CAPE (J/kg) beyond ICON-D2 horizon.
pub fn estimate_lightning_from_wmo_cape(weather_code: Option<u16>, cape_j_kg: Option<f64>) -> f64 {
    match weather_code {
        Some(99) => 85.0,
        Some(96) => 75.0,
        Some(95) => 60.0,
        _ => match cape_j_kg {
            Some(cape) if cape >= 2000.0 => 50.0,
            Some(cape) if cape >= 1000.0 => 25.0,
            Some(cape) if cape >= 500.0 => 8.0,
            Some(cape) if cape >= 100.0 => 2.0,
            _ => 0.0,
        },
    }
}

impl WeatherProvider for OpenMeteoProvider {
    fn id(&self) -> &'static str {
        "open_meteo"
    }

    fn build_requests(&self, spec: &WeatherFetchSpec) -> Result<Vec<HttpRequest>, ProviderError> {
        let separator = if self.config.base_url.contains('?') {
            '&'
        } else {
            '?'
        };
        let common = format!(
            "{}{separator}latitude={}&longitude={}&wind_speed_unit={}&timezone={}&timeformat=iso8601",
            self.config.base_url,
            spec.site.lat,
            spec.site.lon,
            encode_query_value(&self.config.wind_speed_unit),
            encode_query_value(&spec.site.timezone),
        );
        Ok(vec![
            HttpRequest::get(format!(
                "{common}&forecast_days={}&hourly=wind_speed_10m,wind_gusts_10m,precipitation,temperature_2m,relative_humidity_2m,visibility,snowfall,weather_code,cape",
                spec.forecast_days.clamp(1, 7),
            )),
            HttpRequest::get(format!(
                "{common}&models={}&hourly=lightning_potential&forecast_days=2",
                encode_query_value(&self.config.icon_d2_model),
            )),
        ])
    }

    fn parse_responses(
        &self,
        spec: &WeatherFetchSpec,
        responses: &[HttpResponse],
        fetched_at_epoch_ms: i64,
    ) -> Result<ForecastSeries, ProviderError> {
        let response = responses
            .first()
            .ok_or_else(|| ProviderError::Parse("missing Open-Meteo forecast response".into()))?;
        if !response.is_success() {
            return Err(ProviderError::HttpStatus {
                status: response.status,
                body: response.body_text(),
            });
        }
        let forecast: ForecastPayload = serde_json::from_slice(&response.body)
            .map_err(|error| ProviderError::Parse(error.to_string()))?;
        let hourly = forecast.hourly;
        if hourly.time.is_empty() {
            return Err(ProviderError::Parse("Open-Meteo forecast is empty".into()));
        }
        for (name, values) in [
            ("wind_speed_10m", &hourly.wind_speed_10m),
            ("wind_gusts_10m", &hourly.wind_gusts_10m),
            ("precipitation", &hourly.precipitation),
            ("temperature_2m", &hourly.temperature_2m),
            ("relative_humidity_2m", &hourly.relative_humidity_2m),
        ] {
            if values.len() != hourly.time.len() {
                return Err(ProviderError::Parse(format!(
                    "Open-Meteo {name} length does not match hourly.time"
                )));
            }
        }
        let lightning = responses
            .get(1)
            .filter(|response| response.is_success())
            .and_then(|response| parse_lightning(response, forecast.utc_offset_seconds).ok())
            .unwrap_or_default();
        let mut hours = Vec::with_capacity(hourly.time.len());
        for (index, time) in hourly.time.iter().enumerate() {
            let (local_time, epoch_ms) = parse_time(time, forecast.utc_offset_seconds)?;
            let weather_code = hourly.weather_code.get(index).copied().flatten();
            let cape_j_kg = hourly.cape.get(index).copied().flatten();
            let lpi_j_kg = lightning.get(&epoch_ms).copied();
            hours.push(HourlyWeather {
                local_time,
                epoch_ms,
                wind_speed_ms: required_number(&hourly.wind_speed_10m, index, "wind_speed_10m")?,
                wind_gust_ms: required_number(&hourly.wind_gusts_10m, index, "wind_gusts_10m")?,
                lightning_probability_pct: lpi_j_kg.map_or_else(
                    || estimate_lightning_from_wmo_cape(weather_code, cape_j_kg),
                    |lpi| map_lpi_to_probability(lpi, &self.config.lpi_breakpoints),
                ),
                lightning_is_estimated: true,
                precipitation_mm_h: required_number(&hourly.precipitation, index, "precipitation")?,
                temperature_2m_c: required_number(&hourly.temperature_2m, index, "temperature_2m")?,
                relative_humidity_pct: required_number(
                    &hourly.relative_humidity_2m,
                    index,
                    "relative_humidity_2m",
                )?,
                visibility_m: hourly.visibility.get(index).copied().flatten(),
                snowfall_cm_h: hourly.snowfall.get(index).copied().flatten(),
                weather_code,
                cape_j_kg,
                lpi_j_kg,
                extra: BTreeMap::new(),
                missing_fields: Vec::new(),
            });
        }
        Ok(ForecastSeries {
            site: spec.site.clone(),
            source: self.id().into(),
            fetched_at_epoch_ms,
            hours,
        })
    }
}

#[derive(Deserialize)]
struct ForecastPayload {
    utc_offset_seconds: i64,
    hourly: ForecastHourly,
}

#[derive(Deserialize)]
struct ForecastHourly {
    time: Vec<String>,
    wind_speed_10m: Vec<Option<f64>>,
    wind_gusts_10m: Vec<Option<f64>>,
    precipitation: Vec<Option<f64>>,
    temperature_2m: Vec<Option<f64>>,
    relative_humidity_2m: Vec<Option<f64>>,
    #[serde(default)]
    visibility: Vec<Option<f64>>,
    #[serde(default)]
    snowfall: Vec<Option<f64>>,
    #[serde(default)]
    weather_code: Vec<Option<u16>>,
    #[serde(default)]
    cape: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct LightningPayload {
    utc_offset_seconds: Option<i64>,
    hourly: LightningHourly,
}

#[derive(Deserialize)]
struct LightningHourly {
    time: Vec<String>,
    lightning_potential: Vec<Option<f64>>,
}

fn parse_lightning(
    response: &HttpResponse,
    primary_offset: i64,
) -> Result<BTreeMap<i64, f64>, ProviderError> {
    let forecast: LightningPayload = serde_json::from_slice(&response.body)
        .map_err(|error| ProviderError::Parse(error.to_string()))?;
    if forecast.hourly.time.len() != forecast.hourly.lightning_potential.len() {
        return Err(ProviderError::Parse(
            "ICON-D2 lightning_potential length does not match hourly.time".into(),
        ));
    }
    let offset = forecast.utc_offset_seconds.unwrap_or(primary_offset);
    let mut lightning = BTreeMap::new();
    for (time, lpi) in forecast
        .hourly
        .time
        .iter()
        .zip(forecast.hourly.lightning_potential)
    {
        if let Some(lpi) = lpi {
            let (_, epoch_ms) = parse_time(time, offset)?;
            lightning.insert(epoch_ms, lpi);
        }
    }
    Ok(lightning)
}

fn parse_time(time: &str, offset: i64) -> Result<(NaiveDateTime, i64), ProviderError> {
    let local_time = NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(time, "%Y-%m-%dT%H:%M:%S"))
        .map_err(|error| ProviderError::Parse(format!("invalid timestamp {time}: {error}")))?;
    let epoch_ms = local_time
        .and_utc()
        .timestamp()
        .checked_sub(offset)
        .and_then(|seconds| seconds.checked_mul(1000))
        .ok_or_else(|| ProviderError::Parse(format!("timestamp out of range: {time}")))?;
    Ok((local_time, epoch_ms))
}

fn required_number(values: &[Option<f64>], index: usize, name: &str) -> Result<f64, ProviderError> {
    values
        .get(index)
        .copied()
        .flatten()
        .ok_or_else(|| ProviderError::Parse(format!("missing {name} at hour {index}")))
}

fn encode_query_value(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}
