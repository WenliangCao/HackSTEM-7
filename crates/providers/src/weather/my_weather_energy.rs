use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, NaiveDateTime, TimeDelta};
use hackstem_core::{ForecastSeries, HourlyWeather, MyWeatherEnergyConfig};
use serde_json::{Map, Value, json};

use crate::error::ProviderError;
use crate::http::{HttpRequest, HttpResponse};
use crate::weather::open_meteo::estimate_lightning_from_wmo_cape;
use crate::weather::{WeatherFetchSpec, WeatherProvider};

type ParsedRows = (Vec<Map<String, Value>>, Vec<i64>);

/// Parses MyWeather&Energy forecasts from JSON rows, columnar JSON, or CSV.
#[derive(Debug, Clone)]
pub struct MyWeatherEnergyProvider {
    pub config: MyWeatherEnergyConfig,
}

impl MyWeatherEnergyProvider {
    pub fn new(config: MyWeatherEnergyConfig) -> Self {
        Self { config }
    }

    fn variable_ids(&self) -> [(&str, &str); 8] {
        let variables = &self.config.variables;
        [
            (&variables.wind_speed_ms, "wind_speed_ms"),
            (&variables.wind_gust_ms, "wind_gust_ms"),
            (
                &variables.lightning_probability_pct,
                "lightning_probability_pct",
            ),
            (&variables.precipitation_mm_h, "precipitation_mm_h"),
            (&variables.temperature_2m_c, "temperature_2m_c"),
            (&variables.relative_humidity_pct, "relative_humidity_pct"),
            (&variables.visibility_m, "visibility_m"),
            (&variables.snowfall_cm_h, "snowfall_cm_h"),
        ]
    }

    fn standard_id<'a>(&'a self, canonical: &'a str) -> &'a str {
        self.variable_ids()
            .into_iter()
            .find(|(_, name)| *name == canonical)
            .map(|(configured, _)| configured)
            .unwrap_or(canonical)
    }

    fn parse_hour(
        &self,
        row: &Map<String, Value>,
        offset: i64,
        row_number: usize,
        timestamp_field: &str,
        conversions: Conversions,
    ) -> Result<HourlyWeather, ProviderError> {
        let timestamp = row.get(timestamp_field).ok_or_else(|| {
            ProviderError::Parse(format!(
                "row {row_number}, timestamp field '{timestamp_field}': missing value"
            ))
        })?;
        let (local_time, epoch_ms) = parse_timestamp(timestamp, &self.config.time_unit, offset)
            .map_err(|error| contextual_timestamp_error(error, timestamp_field, row_number))?;

        let mut missing_fields = Vec::new();
        let mut read = |canonical: &str, required: bool| {
            let configured = self.standard_id(canonical);
            let id = configured_id(configured, canonical);
            let value = parse_row_number(row.get(id), id, canonical, row_number)?;
            if required && value.is_none() {
                missing_fields.push(canonical.to_owned());
            }
            Ok::<_, ProviderError>(value)
        };

        let wind_speed_ms = read("wind_speed_ms", true)?.unwrap_or(0.0) * conversions.wind;
        let wind_gust_ms = read("wind_gust_ms", true)?.unwrap_or(0.0) * conversions.wind;
        let supplied_lightning = read("lightning_probability_pct", false)?;
        let precipitation_mm_h =
            read("precipitation_mm_h", true)?.unwrap_or(0.0) * conversions.precipitation;
        let temperature_2m_c =
            conversions.temperature(read("temperature_2m_c", true)?.unwrap_or(0.0));
        let relative_humidity_pct = read("relative_humidity_pct", true)?.unwrap_or(0.0);
        let visibility_m = read("visibility_m", false)?.map(|value| value * conversions.visibility);
        let snowfall_cm_h = read("snowfall_cm_h", false)?.map(|value| value * conversions.snowfall);
        drop(read);

        for (value, canonical) in [
            (visibility_m, "visibility_m"),
            (snowfall_cm_h, "snowfall_cm_h"),
        ] {
            if value.is_some_and(|value| !value.is_finite()) {
                return Err(ProviderError::Parse(format!(
                    "row {row_number}, variable '{}' ({canonical}): converted value is not finite",
                    self.standard_id(canonical)
                )));
            }
        }

        let weather_code = parse_row_number(
            row.get("weather_code"),
            "weather_code",
            "weather_code",
            row_number,
        )?
        .and_then(|code| u16::try_from(code as u64).ok());
        let cape_j_kg = parse_row_number(
            row.get("cape_j_kg").or_else(|| row.get("cape")),
            "cape_j_kg",
            "cape_j_kg",
            row_number,
        )?;
        let (lightning_probability_pct, lightning_is_estimated) = match supplied_lightning {
            Some(value) => (value * conversions.lightning, false),
            None if weather_code.is_some() || cape_j_kg.is_some() => (
                estimate_lightning_from_wmo_cape(weather_code, cape_j_kg),
                true,
            ),
            None => {
                missing_fields.push("lightning_probability_pct".into());
                (0.0, false)
            }
        };

        let standard_ids: HashSet<String> = self
            .variable_ids()
            .into_iter()
            .map(|(configured, canonical)| configured_id(configured, canonical).to_owned())
            .collect();
        let timestamp_field = timestamp_field.to_owned();
        let mut extra = BTreeMap::new();
        for (canonical, provider_id) in &self.config.variables.extra {
            let canonical = canonical.trim();
            if canonical.is_empty() {
                continue;
            }
            let provider_id = configured_id(provider_id, canonical);
            match parse_row_number(row.get(provider_id), provider_id, canonical, row_number)? {
                Some(value) => {
                    extra.insert(canonical.to_owned(), value);
                }
                None => missing_fields.push(canonical.to_owned()),
            }
        }
        for (key, value) in row {
            if key == &timestamp_field
                || standard_ids.contains(key)
                || matches!(
                    key.as_str(),
                    "wind_speed_ms"
                        | "wind_gust_ms"
                        | "lightning_probability_pct"
                        | "precipitation_mm_h"
                        | "temperature_2m_c"
                        | "relative_humidity_pct"
                        | "visibility_m"
                        | "snowfall_cm_h"
                        | "weather_code"
                        | "cape"
                        | "cape_j_kg"
                        | "lat"
                        | "lon"
                        | "utc_offset_seconds"
                )
                || self
                    .config
                    .variables
                    .extra
                    .keys()
                    .any(|canonical| canonical.trim() == key)
                || self
                    .config
                    .variables
                    .extra
                    .values()
                    .any(|provider_id| configured_id(provider_id, "") == key)
            {
                continue;
            }
            if let Some(value) = finite_number(value) {
                extra.entry(key.clone()).or_insert(value);
            }
        }

        for (value, canonical) in [
            (wind_speed_ms, "wind_speed_ms"),
            (wind_gust_ms, "wind_gust_ms"),
            (precipitation_mm_h, "precipitation_mm_h"),
            (temperature_2m_c, "temperature_2m_c"),
            (relative_humidity_pct, "relative_humidity_pct"),
            (lightning_probability_pct, "lightning_probability_pct"),
        ] {
            if !value.is_finite() {
                return Err(ProviderError::Parse(format!(
                    "row {row_number}, variable '{}' ({canonical}): converted value is not finite",
                    self.standard_id(canonical)
                )));
            }
        }

        Ok(HourlyWeather {
            local_time,
            epoch_ms,
            wind_speed_ms,
            wind_gust_ms,
            lightning_probability_pct,
            lightning_is_estimated,
            precipitation_mm_h,
            temperature_2m_c,
            relative_humidity_pct,
            visibility_m,
            snowfall_cm_h,
            weather_code,
            cape_j_kg,
            lpi_j_kg: None,
            extra,
            missing_fields,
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
        let mut seen = HashSet::new();
        let variables: Vec<String> = self
            .variable_ids()
            .into_iter()
            .map(|(id, _)| id.trim())
            .chain(self.config.variables.extra.values().map(|id| id.trim()))
            .filter(|id| !id.is_empty() && seen.insert((*id).to_owned()))
            .map(str::to_owned)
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
        let timestamp_field = if self.config.timestamp_field.trim().is_empty() {
            "timestamp"
        } else {
            self.config.timestamp_field.trim()
        };
        let (rows, offsets) = if text.starts_with(['{', '[']) {
            parse_json_rows(text, spec, timestamp_field)?
        } else {
            let rows = parse_csv_rows(text, timestamp_field)?;
            let offsets = vec![0; rows.len()];
            (rows, offsets)
        };
        if rows.is_empty() {
            return Err(ProviderError::Parse(
                "MyWeather&Energy forecast is empty".into(),
            ));
        }
        let conversions = Conversions::from_config(&self.config)?;
        let hours = rows
            .iter()
            .zip(offsets)
            .enumerate()
            .map(|(index, (row, offset))| {
                self.parse_hour(row, offset, index + 1, timestamp_field, conversions)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ForecastSeries {
            site: spec.site.clone(),
            source: self.id().into(),
            fetched_at_epoch_ms,
            hours,
        })
    }
}

#[derive(Clone, Copy)]
struct Conversions {
    wind: f64,
    lightning: f64,
    precipitation: f64,
    visibility: f64,
    snowfall: f64,
    temperature_unit: TemperatureUnit,
}

#[derive(Clone, Copy)]
enum TemperatureUnit {
    Celsius,
    Kelvin,
    Fahrenheit,
}

impl Conversions {
    fn from_config(config: &MyWeatherEnergyConfig) -> Result<Self, ProviderError> {
        let units = &config.units;
        let wind = match units.wind.trim() {
            "" | "m/s" => 1.0,
            "km/h" => 1.0 / 3.6,
            "knots" => 0.514444,
            unit => return Err(unsupported_unit("wind", unit)),
        };
        let temperature_unit = match units.temperature.trim() {
            "" | "C" | "°C" | "celsius" => TemperatureUnit::Celsius,
            "K" | "kelvin" => TemperatureUnit::Kelvin,
            "F" | "°F" | "fahrenheit" => TemperatureUnit::Fahrenheit,
            unit => return Err(unsupported_unit("temperature", unit)),
        };
        let lightning = match units.lightning.trim() {
            "" | "%" | "pct" | "percent" => 1.0,
            "0-1" | "ratio" | "fraction" => 100.0,
            unit => return Err(unsupported_unit("lightning", unit)),
        };
        let interval = units.precipitation_interval_hours;
        if !interval.is_finite() || interval <= 0.0 {
            return Err(ProviderError::Config(
                "precipitation_interval_hours must be finite and greater than zero".into(),
            ));
        }
        let precipitation = match units.precipitation.trim() {
            "" | "mm/h" | "mm" => 1.0 / interval,
            unit => return Err(unsupported_unit("precipitation", unit)),
        };
        let visibility = match units.visibility.trim() {
            "" | "m" => 1.0,
            "km" => 1000.0,
            unit => return Err(unsupported_unit("visibility", unit)),
        };
        let snowfall = match units.snowfall.trim() {
            "" | "cm/h" => 1.0,
            "mm/h" => 0.1,
            unit => return Err(unsupported_unit("snowfall", unit)),
        };
        Ok(Self {
            wind,
            lightning,
            precipitation,
            visibility,
            snowfall,
            temperature_unit,
        })
    }

    fn temperature(self, value: f64) -> f64 {
        match self.temperature_unit {
            TemperatureUnit::Celsius => value,
            TemperatureUnit::Kelvin => value - 273.15,
            TemperatureUnit::Fahrenheit => (value - 32.0) * 5.0 / 9.0,
        }
    }
}

fn unsupported_unit(variable: &str, unit: &str) -> ProviderError {
    ProviderError::Config(format!("unsupported {variable} unit: {unit}"))
}

fn configured_id<'a>(configured: &'a str, canonical: &'a str) -> &'a str {
    if configured.trim().is_empty() {
        canonical
    } else {
        configured.trim()
    }
}

fn parse_json_rows(
    text: &str,
    spec: &WeatherFetchSpec,
    timestamp_field: &str,
) -> Result<ParsedRows, ProviderError> {
    let payload: Value =
        serde_json::from_str(text).map_err(|error| ProviderError::Parse(error.to_string()))?;
    let top_offset = payload
        .get("utc_offset_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if let Some(locations) = payload
        .get("locations")
        .or_else(|| payload.get("coordinates"))
        .or_else(|| payload.get("sites"))
        .and_then(Value::as_array)
    {
        let location = select_location(locations, spec);
        let location = location
            .ok_or_else(|| ProviderError::Parse("MyWeather&Energy locations are empty".into()))?;
        let offset = location
            .get("utc_offset_seconds")
            .and_then(Value::as_i64)
            .unwrap_or(top_offset);
        let (rows, _) = parse_rows_container(location, timestamp_field)?;
        let offsets = vec![offset; rows.len()];
        return Ok((rows, offsets));
    }
    let (rows, offset) = parse_rows_container(&payload, timestamp_field)?;
    let offsets = vec![offset; rows.len()];
    Ok((rows, offsets))
}

fn select_location<'a>(locations: &'a [Value], spec: &WeatherFetchSpec) -> Option<&'a Value> {
    locations
        .iter()
        .filter_map(|location| {
            Some((
                location,
                (location.get("lat")?.as_f64()? - spec.site.lat).powi(2)
                    + (location.get("lon")?.as_f64()? - spec.site.lon).powi(2),
            ))
        })
        .min_by(|(_, left), (_, right)| left.total_cmp(right))
        .map(|(location, _)| location)
        .or_else(|| locations.first())
}

fn parse_rows_container(
    payload: &Value,
    timestamp_field: &str,
) -> Result<(Vec<Map<String, Value>>, i64), ProviderError> {
    let offset = payload
        .get("utc_offset_seconds")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if let Some(rows) = payload
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| payload.as_array())
    {
        let rows = rows
            .iter()
            .map(|row| {
                row.as_object()
                    .cloned()
                    .ok_or_else(|| ProviderError::Parse("forecast row must be an object".into()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        return Ok((rows, offset));
    }
    let timestamps = payload
        .get("timestamps")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::Parse("missing timestamps or data rows".into()))?;
    let variables = payload
        .get("variables")
        .ok_or_else(|| ProviderError::Parse("missing variables object or array".into()))?;
    let mut rows: Vec<Map<String, Value>> = timestamps
        .iter()
        .map(|timestamp| Map::from_iter([(timestamp_field.to_owned(), timestamp.clone())]))
        .collect();
    if let Some(variables) = variables.as_object() {
        for (id, values) in variables {
            insert_column(id, values, timestamps.len(), &mut rows)?;
        }
    } else if let Some(variables) = variables.as_array() {
        for variable in variables {
            let id = variable
                .get("id")
                .and_then(value_id)
                .ok_or_else(|| ProviderError::Parse("variable array entry is missing id".into()))?;
            let values = variable
                .get("values")
                .ok_or_else(|| ProviderError::Parse(format!("variable {id} is missing values")))?;
            insert_column(&id, values, timestamps.len(), &mut rows)?;
        }
    } else {
        return Err(ProviderError::Parse(
            "variables must be an object or array".into(),
        ));
    }
    Ok((rows, offset))
}

fn value_id(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_number().map(ToString::to_string))
}

fn insert_column(
    id: &str,
    values: &Value,
    timestamp_count: usize,
    rows: &mut [Map<String, Value>],
) -> Result<(), ProviderError> {
    let values = values
        .as_array()
        .filter(|values| values.len() == timestamp_count)
        .ok_or_else(|| {
            ProviderError::Parse(format!("variable {id} must match timestamps length"))
        })?;
    for (row, value) in rows.iter_mut().zip(values) {
        row.insert(id.to_owned(), value.clone());
    }
    Ok(())
}

fn parse_csv_rows(
    text: &str,
    timestamp_field: &str,
) -> Result<Vec<Map<String, Value>>, ProviderError> {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let header = lines
        .next()
        .ok_or_else(|| ProviderError::Parse("missing CSV header".into()))?;
    let headers = parse_csv_line(header)?;
    if !headers.iter().any(|header| header == timestamp_field) {
        return Err(ProviderError::Parse(format!(
            "CSV header is missing timestamp field '{timestamp_field}'"
        )));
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

fn parse_row_number(
    value: Option<&Value>,
    id: &str,
    canonical: &str,
    row_number: usize,
) -> Result<Option<f64>, ProviderError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(None),
        Some(value) => finite_number(value).map(Some).ok_or_else(|| {
            ProviderError::Parse(format!(
                "row {row_number}, variable '{id}' ({canonical}): invalid numeric value {value}"
            ))
        }),
    }
}

fn finite_number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse::<f64>().ok())
        .filter(|number| number.is_finite())
}

fn contextual_timestamp_error(
    error: ProviderError,
    timestamp_field: &str,
    row_number: usize,
) -> ProviderError {
    match error {
        ProviderError::Config(message) => ProviderError::Config(message),
        ProviderError::Parse(message) => ProviderError::Parse(format!(
            "row {row_number}, timestamp field '{timestamp_field}': {message}"
        )),
        other => other,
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
