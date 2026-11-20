use chrono::{DateTime, NaiveDateTime, TimeDelta};
use hackstem_core::{ForecastSeries, HourlyWeather, MyWeatherEnergyConfig};
use serde_json::{Map, Value, json};

use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};
use crate::weather::open_meteo::estimate_lightning_from_wmo_cape;
use crate::weather::{WeatherFetchSpec, WeatherProvider};

/// Parses epoch timestamps with the response's `utc_offset_seconds`, defaulting to UTC.
/// RFC 3339 timestamps retain their explicit offset.
#[derive(Debug, Clone)]
pub struct MyWeatherEnergyProvider {
    pub config: MyWeatherEnergyConfig,
}

impl MyWeatherEnergyProvider {
    pub fn new(config: MyWeatherEnergyConfig) -> Self {
        Self { config }
    }

    fn variable_ids(&self) -> [&str; 8] {
        let variables = &self.config.variables;
        [
            &variables.wind_speed_ms,
            &variables.wind_gust_ms,
            &variables.lightning_probability_pct,
            &variables.precipitation_mm_h,
            &variables.temperature_2m_c,
            &variables.relative_humidity_pct,
            &variables.visibility_m,
            &variables.snowfall_cm_h,
        ]
    }

    fn parse_hour(
        &self,
        row: &Map<String, Value>,
        offset: i64,
    ) -> Result<HourlyWeather, ProviderError> {
        let timestamp = row
            .get("timestamp")
            .ok_or_else(|| ProviderError::Parse("missing MyWeather&Energy timestamp".into()))?;
        let (local_time, epoch_ms) = parse_timestamp(timestamp, &self.config.time_unit, offset)?;
        let wind_factor = match self.config.units.wind.trim() {
            "" | "m/s" => 1.0,
            "km/h" => 1.0 / 3.6,
            "knots" => 0.514444,
            unit => {
                return Err(ProviderError::Config(format!(
                    "unsupported wind unit: {unit}"
                )));
            }
        };
        let variables = &self.config.variables;
        let number = |configured: &str, canonical: &str| {
            let id = if configured.trim().is_empty() {
                canonical
            } else {
                configured.trim()
            };
            parse_number(row.get(id), id)
        };
        let required = |configured: &str, canonical: &str| {
            number(configured, canonical)?.ok_or_else(|| {
                ProviderError::Parse(format!("missing required variable {canonical}"))
            })
        };
        let lightning = number(
            &variables.lightning_probability_pct,
            "lightning_probability_pct",
        )?;
        let weather_code = row
            .get("weather_code")
            .and_then(Value::as_u64)
            .and_then(|code| u16::try_from(code).ok());
        let cape_j_kg = parse_number(row.get("cape_j_kg").or_else(|| row.get("cape")), "cape")?;
        Ok(HourlyWeather {
            local_time,
            epoch_ms,
            wind_speed_ms: required(&variables.wind_speed_ms, "wind_speed_ms")? * wind_factor,
            wind_gust_ms: required(&variables.wind_gust_ms, "wind_gust_ms")? * wind_factor,
            lightning_probability_pct: lightning
                .unwrap_or_else(|| estimate_lightning_from_wmo_cape(weather_code, cape_j_kg)),
            lightning_is_estimated: lightning.is_none(),
            precipitation_mm_h: required(&variables.precipitation_mm_h, "precipitation_mm_h")?,
            temperature_2m_c: required(&variables.temperature_2m_c, "temperature_2m_c")?,
            relative_humidity_pct: required(
                &variables.relative_humidity_pct,
                "relative_humidity_pct",
            )?,
            visibility_m: number(&variables.visibility_m, "visibility_m")?,
            snowfall_cm_h: number(&variables.snowfall_cm_h, "snowfall_cm_h")?,
            weather_code,
            cape_j_kg,
            lpi_j_kg: None,
        })
    }
}

impl WeatherProvider for MyWeatherEnergyProvider {
    fn id(&self) -> &'static str {
        "my_weather_energy"
    }

    fn build_requests(&self, spec: &WeatherFetchSpec) -> Result<Vec<HttpRequest>, ProviderError> {
        if self.config.endpoint.trim().is_empty() {
            return Err(ProviderError::Config(
                "MyWeather&Energy endpoint must not be empty".into(),
            ));
        }
        let variables: Vec<_> = self
            .variable_ids()
            .into_iter()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .collect();
        let body = serde_json::to_vec(&json!({
            "from": spec.from_epoch_ms,
            "to": spec.to_epoch_ms,
            "coordinates": [{"lat": spec.site.lat, "lon": spec.site.lon}],
            "variables": variables,
        }))
        .map_err(|error| ProviderError::Parse(error.to_string()))?;
        let mut request = HttpRequest::post_json(self.config.endpoint.trim(), body);
        if !self.config.auth_header.trim().is_empty() && !self.config.auth_value.trim().is_empty() {
            request = request.with_header(self.config.auth_header.trim(), &self.config.auth_value);
        }
        Ok(vec![request])
    }

    fn parse_responses(
        &self,
        spec: &WeatherFetchSpec,
        responses: &[HttpResponse],
        fetched_at_epoch_ms: i64,
    ) -> Result<ForecastSeries, ProviderError> {
        let response = responses
            .first()
            .ok_or_else(|| ProviderError::Parse("missing MyWeather&Energy response".into()))?;
        if !response.is_success() {
            return Err(ProviderError::HttpStatus {
                status: response.status,
                body: response.body_text(),
            });
        }
        let text = std::str::from_utf8(&response.body)
            .map_err(|error| ProviderError::Parse(error.to_string()))?
            .trim_start_matches('\u{feff}')
            .trim();
        let (rows, offset) = if text.starts_with(['{', '[']) {
            parse_json_rows(text)?
        } else {
            (parse_csv_rows(text)?, 0)
        };
        if rows.is_empty() {
            return Err(ProviderError::Parse(
                "MyWeather&Energy forecast is empty".into(),
            ));
        }
        let hours = rows
            .iter()
            .map(|row| self.parse_hour(row, offset))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ForecastSeries {
            site: spec.site.clone(),
            source: self.id().into(),
            fetched_at_epoch_ms,
            hours,
        })
    }
}

fn parse_json_rows(text: &str) -> Result<(Vec<Map<String, Value>>, i64), ProviderError> {
    let payload: Value =
        serde_json::from_str(text).map_err(|error| ProviderError::Parse(error.to_string()))?;
    let offset = payload
        .get("utc_offset_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if let Some(rows) = payload
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| payload.as_array())
    {
        return rows
            .iter()
            .map(|row| {
                row.as_object()
                    .cloned()
                    .ok_or_else(|| ProviderError::Parse("forecast row must be an object".into()))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|rows| (rows, offset));
    }
    let timestamps = payload
        .get("timestamps")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Parse("missing timestamps or data rows".into()))?;
    let variables = payload
        .get("variables")
        .and_then(Value::as_object)
        .ok_or_else(|| ProviderError::Parse("missing variables object".into()))?;
    let mut rows: Vec<Map<String, Value>> = timestamps
        .iter()
        .map(|timestamp| Map::from_iter([("timestamp".into(), timestamp.clone())]))
        .collect();
    for (id, values) in variables {
        let values = values
            .as_array()
            .filter(|values| values.len() == timestamps.len())
            .ok_or_else(|| {
                ProviderError::Parse(format!("variable {id} must match timestamps length"))
            })?;
        for (row, value) in rows.iter_mut().zip(values) {
            row.insert(id.clone(), value.clone());
        }
    }
    Ok((rows, offset))
}

fn parse_csv_rows(text: &str) -> Result<Vec<Map<String, Value>>, ProviderError> {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let header = lines
        .next()
        .ok_or_else(|| ProviderError::Parse("missing CSV header".into()))?;
    let headers = parse_csv_line(header)?;
    if !headers.iter().any(|header| header == "timestamp") {
        return Err(ProviderError::Parse(
            "CSV header is missing timestamp".into(),
        ));
    }
    lines
        .map(|line| {
            let values = parse_csv_line(line)?;
            if values.len() != headers.len() {
                return Err(ProviderError::Parse(
                    "CSV row length does not match header".into(),
                ));
            }
            Ok(headers
                .iter()
                .cloned()
                .zip(values.into_iter().map(Value::String))
                .collect())
        })
        .collect()
}

fn parse_csv_line(line: &str) -> Result<Vec<String>, ProviderError> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut characters = line.trim_end_matches('\r').chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '"' if quoted && characters.peek() == Some(&'"') => {
                field.push('"');
                characters.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                fields.push(field.trim().to_owned());
                field.clear();
            }
            _ => field.push(character),
        }
    }
    if quoted {
        return Err(ProviderError::Parse("unterminated CSV quoted field".into()));
    }
    fields.push(field.trim().to_owned());
    Ok(fields)
}

fn parse_number(value: Option<&Value>, id: &str) -> Result<Option<f64>, ProviderError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(value) => value
            .as_f64()
            .or_else(|| value.as_str()?.trim().parse::<f64>().ok())
            .filter(|number| number.is_finite())
            .map(Some)
            .ok_or_else(|| {
                ProviderError::Parse(format!("invalid numeric value for {id}: {value}"))
            }),
    }
}

fn parse_timestamp(
    timestamp: &Value,
    time_unit: &str,
    offset: i64,
) -> Result<(NaiveDateTime, i64), ProviderError> {
    let offset = TimeDelta::try_seconds(offset)
        .ok_or_else(|| ProviderError::Parse("UTC offset out of range".into()))?;
    let numeric = timestamp
        .as_i64()
        .or_else(|| timestamp.as_str()?.trim().parse::<i64>().ok());
    if let Some(epoch) = numeric {
        let epoch_ms = match time_unit {
            "epoch_ms" => Some(epoch),
            "epoch_s" | "epoch_seconds" => epoch.checked_mul(1000),
            unit => {
                return Err(ProviderError::Config(format!(
                    "unsupported time unit: {unit}"
                )));
            }
        }
        .ok_or_else(|| ProviderError::Parse("epoch timestamp out of range".into()))?;
        let local_time = DateTime::from_timestamp_millis(epoch_ms)
            .and_then(|time| time.naive_utc().checked_add_signed(offset))
            .ok_or_else(|| ProviderError::Parse("epoch timestamp out of range".into()))?;
        return Ok((local_time, epoch_ms));
    }
    if let Some(text) = timestamp.as_str() {
        if let Ok(time) = DateTime::parse_from_rfc3339(text) {
            return Ok((time.naive_local(), time.timestamp_millis()));
        }
        if let Ok(local_time) = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f")
            .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M"))
        {
            let utc = local_time
                .checked_sub_signed(offset)
                .ok_or_else(|| ProviderError::Parse("timestamp out of range".into()))?;
            return Ok((local_time, utc.and_utc().timestamp_millis()));
        }
    }
    Err(ProviderError::Parse(format!(
        "invalid timestamp: {timestamp}"
    )))
}
