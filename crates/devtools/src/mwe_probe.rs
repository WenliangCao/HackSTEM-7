use std::collections::BTreeMap;
use std::fmt;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Command, Stdio};

use chrono::{Duration, Utc};
use serde_json::{Map, Value, json};

use hackstem_core::config::encode_base64_url;
type ParsedPayload = (
    String,
    Vec<Map<String, Value>>,
    Option<BTreeMap<String, Vec<Value>>>,
    String,
);

#[derive(Debug, Clone, PartialEq)]
pub struct VariableReport {
    pub id: String,
    pub canonical: String,
    pub sample_values: Vec<f64>,
    pub min: f64,
    pub max: f64,
    pub null_count: usize,
    pub guessed_unit: String,
}

#[derive(Clone, PartialEq)]
pub struct ProbeReport {
    pub shape: String,
    pub timestamp_field: String,
    pub time_format: String,
    pub hour_count: usize,
    pub first_timestamp: String,
    pub last_timestamp: String,
    pub variables: Vec<VariableReport>,
    pub toml: String,
    pub deeplink: String,
    redacted_toml: String,
    redacted_deeplink: String,
}

impl fmt::Debug for ProbeReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProbeReport")
            .field("shape", &self.shape)
            .field("timestamp_field", &self.timestamp_field)
            .field("time_format", &self.time_format)
            .field("hour_count", &self.hour_count)
            .field("first_timestamp", &self.first_timestamp)
            .field("last_timestamp", &self.last_timestamp)
            .field("variables", &self.variables)
            .field("toml", &self.redacted_toml)
            .field("deeplink", &self.redacted_deeplink)
            .finish()
    }
}

pub fn probe_payload(
    raw_bytes: &[u8],
    endpoint: &str,
    auth_header: &str,
    auth_value: &str,
) -> Result<ProbeReport, String> {
    let text = std::str::from_utf8(raw_bytes).map_err(|error| error.to_string())?;
    let (shape, rows, columns, timestamp_field) = parse_payload(text)?;
    if rows.is_empty() {
        return Err("forecast response contains no rows".into());
    }
    let timestamps: Vec<&Value> = rows
        .iter()
        .filter_map(|row| row.get(&timestamp_field))
        .collect();
    let first = timestamps
        .first()
        .map(|value| display(value))
        .unwrap_or_default();
    let last = timestamps
        .last()
        .map(|value| display(value))
        .unwrap_or_default();
    let time_format = timestamps
        .first()
        .map(|value| detect_time_format(value))
        .unwrap_or_else(|| "unknown".into());
    let mut all_ids = BTreeMap::<String, Vec<Option<f64>>>::new();
    if let Some(columns) = columns {
        for (id, values) in columns {
            all_ids.insert(id, values.iter().map(as_number).collect());
        }
    } else {
        for row in &rows {
            for (id, value) in row {
                if id != &timestamp_field && id != "lat" && id != "lon" && id != "location_index" {
                    all_ids
                        .entry(id.clone())
                        .or_default()
                        .push(as_number(value));
                }
            }
        }
    }
    let variables: Vec<VariableReport> = all_ids
        .into_iter()
        .map(|(id, values)| {
            let numbers: Vec<f64> = values
                .iter()
                .flatten()
                .copied()
                .filter(|number| number.is_finite())
                .collect();
            let min = numbers.iter().copied().fold(f64::INFINITY, f64::min);
            let max = numbers.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let (min, max) = if numbers.is_empty() {
                (0.0, 0.0)
            } else {
                (min, max)
            };
            let canonical = map_variable(&id, &numbers);
            let guessed_unit = guess_unit(&canonical, min, max);
            VariableReport {
                id,
                canonical,
                sample_values: numbers.iter().take(5).copied().collect(),
                min,
                max,
                null_count: values.iter().filter(|value| value.is_none()).count(),
                guessed_unit,
            }
        })
        .collect();
    let toml = format_toml(
        endpoint,
        auth_header,
        auth_value,
        &timestamp_field,
        &time_format,
        &variables,
    );
    let redacted_toml = format_toml(
        endpoint,
        auth_header,
        "***",
        &timestamp_field,
        &time_format,
        &variables,
    );
    let deeplink = format_deeplink(&toml);
    let redacted_deeplink = format_deeplink(&redacted_toml);
    Ok(ProbeReport {
        shape,
        timestamp_field,
        time_format,
        hour_count: rows.len(),
        first_timestamp: first,
        last_timestamp: last,
        variables,
        toml,
        deeplink,
        redacted_toml,
        redacted_deeplink,
    })
}

fn parse_payload(text: &str) -> Result<ParsedPayload, String> {
    if !text.trim_start().starts_with(['{', '[']) {
        return parse_csv(text);
    }
    let value: Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let root = value.as_object().cloned().unwrap_or_default();
    if let Some(locations) = root.get("locations").and_then(Value::as_array) {
        let rows = locations
            .first()
            .and_then(|location| location.get("data"))
            .and_then(Value::as_array)
            .ok_or("nested response has no locations[].data")?;
        let rows = object_rows(rows)?;
        let timestamp = find_timestamp_field(&rows);
        return Ok(("nested".into(), rows, None, timestamp));
    }
    if let Some(timestamps) = root.get("timestamps").and_then(Value::as_array) {
        let variables = root
            .get("variables")
            .and_then(Value::as_object)
            .ok_or("column response has no variables object")?;
        let mut rows = vec![Map::new(); timestamps.len()];
        for (index, timestamp) in timestamps.iter().enumerate() {
            rows[index].insert("timestamp".into(), timestamp.clone());
        }
        let mut columns = BTreeMap::new();
        for (id, values) in variables {
            let values = values
                .as_array()
                .ok_or_else(|| format!("column {id} is not an array"))?
                .clone();
            if values.len() != rows.len() {
                return Err(format!("column {id} length differs from timestamps"));
            }
            for (row, value) in rows.iter_mut().zip(&values) {
                row.insert(id.clone(), value.clone());
            }
            columns.insert(id.clone(), values);
        }
        return Ok(("columns".into(), rows, Some(columns), "timestamp".into()));
    }
    let rows_value = if let Some(rows) = value.as_array() {
        Some(rows)
    } else {
        root.get("data").and_then(Value::as_array)
    };
    let rows = object_rows(rows_value.ok_or("unrecognized JSON response shape")?)?;
    let timestamp = find_timestamp_field(&rows);
    Ok(("rows".into(), rows, None, timestamp))
}

fn object_rows(values: &[Value]) -> Result<Vec<Map<String, Value>>, String> {
    values
        .iter()
        .map(|value| {
            value
                .as_object()
                .cloned()
                .ok_or_else(|| "forecast row must be an object".into())
        })
        .collect()
}

fn parse_csv(text: &str) -> Result<ParsedPayload, String> {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let headers = parse_csv_line(lines.next().ok_or("missing CSV header")?)?;
    let timestamp = headers
        .iter()
        .find(|header| is_timestamp(header))
        .cloned()
        .or_else(|| headers.first().cloned())
        .ok_or("CSV has no recognizable timestamp column")?;
    let mut rows = Vec::new();
    for line in lines {
        let cells = parse_csv_line(line)?;
        if cells.len() != headers.len() {
            return Err("CSV row length differs from header".into());
        }
        rows.push(
            headers
                .iter()
                .cloned()
                .zip(cells.into_iter().map(|cell| parse_csv_value(&cell)))
                .collect(),
        );
    }
    Ok(("csv".into(), rows, None, timestamp))
}

fn parse_csv_line(line: &str) -> Result<Vec<String>, String> {
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = line.trim_end_matches('\r').chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                cells.push(cell.trim().to_owned());
                cell.clear();
            }
            _ => cell.push(ch),
        }
    }
    if quoted {
        return Err("unterminated CSV quoted field".into());
    }
    cells.push(cell.trim().to_owned());
    Ok(cells)
}

fn parse_csv_value(text: &str) -> Value {
    if text.is_empty() {
        Value::Null
    } else if let Ok(value) = text.parse::<i64>() {
        json!(value)
    } else if let Ok(value) = text.parse::<f64>() {
        json!(value)
    } else {
        Value::String(text.to_owned())
    }
}

fn is_timestamp(field: &str) -> bool {
    matches!(
        field.to_ascii_lowercase().as_str(),
        "timestamp" | "time" | "ts" | "datetime" | "date_time" | "valid_time"
    )
}
fn find_timestamp_field(rows: &[Map<String, Value>]) -> String {
    rows.first()
        .and_then(|row| row.keys().find(|key| is_timestamp(key)).cloned())
        .or_else(|| {
            rows.first().and_then(|row| {
                row.iter()
                    .find(|(_, value)| {
                        value
                            .as_i64()
                            .is_some_and(|number| number.abs() >= 100_000_000)
                            || value
                                .as_str()
                                .is_some_and(|text| text.contains('T') && text.len() >= 16)
                    })
                    .map(|(key, _)| key.clone())
            })
        })
        .unwrap_or_else(|| "timestamp".into())
}
fn as_number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|value: &f64| value.is_finite())
}
fn display(value: &Value) -> String {
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string())
}

fn detect_time_format(value: &Value) -> String {
    if let Some(number) = value.as_i64() {
        if number.abs() > 10_000_000_000 {
            "epoch_ms"
        } else {
            "epoch_s"
        }
        .into()
    } else if let Some(text) = value.as_str() {
        if text.ends_with('Z')
            || text
                .find('T')
                .is_some_and(|index| text[index + 1..].contains(['+', '-']))
        {
            "iso_offset"
        } else {
            "iso"
        }
        .into()
    } else {
        "unknown".into()
    }
}

fn map_variable(id: &str, values: &[f64]) -> String {
    let lower = id.to_ascii_lowercase();
    if let Some(index) = ["101", "102", "103", "104", "105", "106", "107", "108"]
        .iter()
        .position(|numeric_id| *numeric_id == lower)
    {
        return [
            "wind_speed_ms",
            "wind_gust_ms",
            "lightning_probability_pct",
            "precipitation_mm_h",
            "temperature_2m_c",
            "relative_humidity_pct",
            "visibility_m",
            "snowfall_cm_h",
        ][index]
            .into();
    }
    if lower == "201" {
        return "extra:icing_idx".into();
    }
    if lower == "202" {
        return "extra:wave_h".into();
    }
    let name_matches = [
        ("wind_gust_ms", ["gust"].as_slice()),
        (
            "wind_speed_ms",
            ["wind_speed", "windspeed", "ws100", "wind"].as_slice(),
        ),
        ("lightning_probability_pct", ["lightning", "lpi"].as_slice()),
        ("precipitation_mm_h", ["precip", "rain"].as_slice()),
        (
            "temperature_2m_c",
            ["temperature", "temp", "t2m"].as_slice(),
        ),
        (
            "relative_humidity_pct",
            ["humidity", "humid", "rh2m"].as_slice(),
        ),
        ("visibility_m", ["visibility", "vis"].as_slice()),
        ("snowfall_cm_h", ["snow"].as_slice()),
    ];
    if lower.contains("icing") {
        return "extra:icing_idx".into();
    }
    if lower.contains("wave") {
        return "extra:wave_h".into();
    }
    if let Some((canonical, _)) = name_matches
        .iter()
        .find(|(_, names)| names.iter().any(|name| lower.contains(name)))
    {
        return (*canonical).into();
    }
    if values.is_empty() {
        return "extra".into();
    }
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    if min >= 250.0 && max <= 330.0 {
        "temperature_2m_c"
    } else if max <= 1.0 && min >= 0.0 {
        "lightning_probability_pct"
    } else if max > 1500.0 {
        "visibility_m"
    } else if max <= 100.0 && mean > 40.0 && max - min < 45.0 {
        "relative_humidity_pct"
    } else if max <= 35.0 && mean > 4.0 {
        "wind_speed_ms"
    } else if max <= 55.0 && mean > 5.0 {
        "wind_gust_ms"
    } else if max <= 20.0 && mean < 2.5 {
        "precipitation_mm_h"
    } else {
        "extra"
    }
    .into()
}

fn guess_unit(canonical: &str, min: f64, max: f64) -> String {
    match canonical {
        "temperature_2m_c" if min > 200.0 => "K".into(),
        "temperature_2m_c" if min > 40.0 => "F".into(),
        "temperature_2m_c" => "C".into(),
        "lightning_probability_pct" if max <= 1.0 => "0-1".into(),
        "lightning_probability_pct" => "%".into(),
        "wind_speed_ms" | "wind_gust_ms" if max > 30.0 => "km/h".into(),
        "wind_speed_ms" | "wind_gust_ms" => "m/s".into(),
        "visibility_m" if max <= 50.0 => "km".into(),
        "visibility_m" => "m".into(),
        "precipitation_mm_h" => "mm/h".into(),
        "relative_humidity_pct" => "%".into(),
        "snowfall_cm_h" => "cm/h".into(),
        _ => "unknown".into(),
    }
}

fn format_toml(
    endpoint: &str,
    auth_header: &str,
    auth_value: &str,
    timestamp: &str,
    time_format: &str,
    variables: &[VariableReport],
) -> String {
    let mut mappings = BTreeMap::new();
    let mut units = BTreeMap::new();
    for variable in variables {
        if variable.canonical != "extra" && !mappings.contains_key(&variable.canonical) {
            mappings.insert(variable.canonical.clone(), variable.id.clone());
        }
        if variable.canonical == "wind_speed_ms" || variable.canonical == "wind_gust_ms" {
            units.insert("wind".to_owned(), variable.guessed_unit.clone());
        }
        if variable.canonical == "temperature_2m_c" {
            units.insert("temperature".to_owned(), variable.guessed_unit.clone());
        }
        if variable.canonical == "lightning_probability_pct" {
            units.insert("lightning".to_owned(), variable.guessed_unit.clone());
        }
    }
    let config_time_unit = if time_format == "epoch_s" {
        "epoch_s"
    } else {
        "epoch_ms"
    };
    let mut output = format!(
        "[my_weather_energy]\nendpoint = {}\nauth_header = {}\nauth_value = {}\ntime_unit = {}\ntimestamp_field = {}\n\n[my_weather_energy.variables]\n",
        toml_quote(endpoint),
        toml_quote(auth_header),
        toml_quote(auth_value),
        toml_quote(config_time_unit),
        toml_quote(timestamp)
    );
    for canonical in [
        "wind_speed_ms",
        "wind_gust_ms",
        "lightning_probability_pct",
        "precipitation_mm_h",
        "temperature_2m_c",
        "relative_humidity_pct",
        "visibility_m",
        "snowfall_cm_h",
    ] {
        output.push_str(&format!(
            "{canonical} = {}\n",
            toml_quote(mappings.get(canonical).map(String::as_str).unwrap_or(""))
        ));
    }
    let extras: Vec<_> = variables
        .iter()
        .filter(|variable| {
            variable.canonical.starts_with("extra")
                || ![
                    "wind_speed_ms",
                    "wind_gust_ms",
                    "lightning_probability_pct",
                    "precipitation_mm_h",
                    "temperature_2m_c",
                    "relative_humidity_pct",
                    "visibility_m",
                    "snowfall_cm_h",
                ]
                .contains(&variable.canonical.as_str())
        })
        .collect();
    if !extras.is_empty() {
        output.push_str("\n[my_weather_energy.variables.extra]\n");
        for variable in extras {
            let key = variable
                .canonical
                .strip_prefix("extra:")
                .unwrap_or(&variable.id);
            output.push_str(&format!(
                "{} = {}\n",
                toml_quote(key),
                toml_quote(&variable.id)
            ));
        }
    }
    output.push_str("\n[my_weather_energy.units]\n");
    for (key, fallback) in [("wind", "m/s"), ("temperature", "C"), ("lightning", "%")] {
        output.push_str(&format!(
            "{key} = {}\n",
            toml_quote(units.get(key).map(String::as_str).unwrap_or(fallback))
        ));
    }
    output.push_str("precipitation = \"mm/h\"\nprecipitation_interval_hours = 1.0\nvisibility = \"m\"\nsnowfall = \"cm/h\"\n");
    output
}

fn format_deeplink(toml: &str) -> String {
    format!(
        "fieldsafety://config?mwe={}",
        encode_base64_url(toml.as_bytes())
    )
}

fn toml_quote(text: &str) -> String {
    format!(
        "\"{}\"",
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
    )
}

pub fn request(
    endpoint: &str,
    body: &Value,
    auth_header: &str,
    auth_value: &str,
) -> Result<Vec<u8>, String> {
    if !auth_header.is_empty()
        && (auth_header.contains(['\r', '\n']) || auth_value.contains(['\r', '\n']))
    {
        return Err("authentication header and value must not contain line breaks".into());
    }
    if endpoint.starts_with("https://") {
        let mut command = Command::new("curl");
        command.args([
            "-sS",
            "--fail",
            "-X",
            "POST",
            endpoint,
            "-H",
            "Content-Type: application/json",
            "-d",
            &body.to_string(),
        ]);
        let output = if auth_header.is_empty() {
            command.output().map_err(|error| error.to_string())?
        } else {
            command.args(["-H", "@-"]).stdin(Stdio::piped());
            let mut child = command.spawn().map_err(|error| error.to_string())?;
            let write_result = match child.stdin.take() {
                Some(mut stdin) => writeln!(stdin, "{auth_header}: {auth_value}")
                    .map_err(|error| error.to_string()),
                None => Err("curl stdin is unavailable".to_owned()),
            };
            if let Err(error) = write_result {
                let _ = child.wait();
                return Err(error);
            }
            child
                .wait_with_output()
                .map_err(|error| error.to_string())?
        };
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return Err(redact_auth_value(error.trim(), auth_value));
        }
        return Ok(output.stdout);
    }
    let url = endpoint
        .strip_prefix("http://")
        .ok_or("endpoint must be http:// or https://")?;
    let (authority, path) = url
        .split_once('/')
        .map(|(host, path)| (host, format!("/{path}")))
        .unwrap_or((url, "/".into()));
    let mut stream = TcpStream::connect(authority).map_err(|error| error.to_string())?;
    let payload = body.to_string();
    let mut headers = format!(
        "POST {path} HTTP/1.1\r\nHost: {authority}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        payload.len()
    );
    if !auth_header.is_empty() {
        headers.push_str(&format!("{auth_header}: {auth_value}\r\n"));
    }
    headers.push_str("\r\n");
    stream
        .write_all(headers.as_bytes())
        .and_then(|_| stream.write_all(payload.as_bytes()))
        .map_err(|error| error.to_string())?;
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|error| error.to_string())?;
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or("invalid HTTP response")?
        + 4;
    let status = std::str::from_utf8(&response[..split])
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("")
        .to_owned();
    if !status.contains(" 200 ") {
        let response_body = String::from_utf8_lossy(&response[split..]);
        return Err(format!(
            "server returned {status}: {}",
            redact_auth_value(&response_body, auth_value)
        ));
    }
    Ok(response[split..].to_vec())
}

fn redact_auth_value(text: &str, auth_value: &str) -> String {
    if auth_value.is_empty() {
        text.to_owned()
    } else {
        text.replace(auth_value, "***")
    }
}

pub fn make_request_body(lat: f64, lon: f64, days: u32) -> Value {
    let now = Utc::now();
    json!({"from":now.timestamp_millis(),"to":(now + Duration::days(days.into())).timestamp_millis(),"coordinates":[{"lat":lat,"lon":lon}],"variables":[]})
}

pub fn format_report(report: &ProbeReport) -> String {
    let mut output = format!(
        "MWE probe: {} | {} | {} hours ({} → {})",
        report.shape,
        report.time_format,
        report.hour_count,
        report.first_timestamp,
        report.last_timestamp
    );
    output.push_str(&format!(
        "\nTimestamp field: {}\nVariables:\n",
        report.timestamp_field
    ));
    for variable in &report.variables {
        output.push_str(&format!(
            "  {:<12} -> {:<30} sample={:?} min={:.3} max={:.3} nulls={} unit={}",
            variable.id,
            variable.canonical,
            variable.sample_values,
            variable.min,
            variable.max,
            variable.null_count,
            variable.guessed_unit
        ));
        output.push('\n');
    }
    output.push_str(&format!(
        "\nSuggested TOML:\n{}\nDeeplink (redacted; embedded auth_value=\"***\"):\n{}\n",
        report.redacted_toml, report.redacted_deeplink
    ));
    output
}

pub fn print_report(report: &ProbeReport) {
    print!("{}", format_report(report));
}

pub fn probe(
    endpoint: &str,
    auth_header: &str,
    auth_value: &str,
    lat: f64,
    lon: f64,
    days: u32,
) -> Result<ProbeReport, String> {
    let raw = request(
        endpoint,
        &make_request_body(lat, lon, days),
        auth_header,
        auth_value,
    )?;
    probe_payload(&raw, endpoint, auth_header, auth_value)
}

pub fn export_forecast(config_toml: &str, output: &Path) -> Result<usize, String> {
    use chrono::{Duration, Utc};
    use hackstem_core::config::{load_embedded_sites_config, parse_mwe_config};
    use hackstem_providers::{
        HttpResponse, WeatherFetchSpec, WeatherProvider,
        weather::my_weather_energy::MyWeatherEnergyProvider,
    };

    let config = parse_mwe_config(config_toml).map_err(|error| error.to_string())?;
    if config.endpoint.trim().is_empty() {
        return Err("MWE config endpoint must not be empty".into());
    }
    let sites = load_embedded_sites_config().map_err(|error| error.to_string())?;
    let site = sites
        .find("hardegsen")
        .ok_or("embedded hardegsen site is missing")?
        .clone();
    let now = Utc::now();
    let spec = WeatherFetchSpec {
        site,
        from_epoch_ms: now.timestamp_millis(),
        to_epoch_ms: (now + Duration::days(7)).timestamp_millis(),
        forecast_days: 7,
    };
    let provider = MyWeatherEnergyProvider::new(config.clone());
    let request_body = provider
        .build_requests(&spec)
        .map_err(|error| error.to_string())?
        .into_iter()
        .next()
        .and_then(|request| request.body)
        .ok_or("provider built no request body")?;
    let body: Value = serde_json::from_slice(&request_body).map_err(|error| error.to_string())?;
    let response = request(
        &config.endpoint,
        &body,
        &config.auth_header,
        &config.auth_value,
    )?;
    let forecast = provider
        .parse_responses(
            &spec,
            &[HttpResponse {
                status: 200,
                body: response,
            }],
            now.timestamp_millis(),
        )
        .map_err(|error| error.to_string())?;
    let count = forecast.hours.len();
    let bytes = serde_json::to_vec_pretty(&forecast).map_err(|error| error.to_string())?;
    std::fs::write(output, bytes).map_err(|error| error.to_string())?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_AUTH_VALUE: &str = "test-only-not-a-real-mwe-key";

    #[test]
    fn probe_accepts_custom_csv_timestamp_field() {
        let body =
            b"valid_at_x7,ws100\n2026-12-03T08:00:00+01:00,6.2\n2026-12-03T09:00:00+01:00,6.5\n";
        let report = probe_payload(body, "http://127.0.0.1:8787/forecast", "", "")
            .expect("custom timestamp CSV probe");
        assert_eq!(report.shape, "csv");
        assert_eq!(report.timestamp_field, "valid_at_x7");
        assert_eq!(report.time_format, "iso_offset");
        assert_eq!(report.hour_count, 2);
    }

    #[test]
    fn formatted_probe_report_redacts_auth_value_from_toml_and_deeplink() {
        let body = br#"[{"timestamp":"2026-12-03T08:00:00Z","wind_speed":6.2}]"#;
        let report = probe_payload(
            body,
            "https://weather.example.test/forecast",
            "Authorization",
            TEST_AUTH_VALUE,
        )
        .expect("probe response");
        let output = format_report(&report);
        let toml_output = output
            .split_once("Suggested TOML:\n")
            .expect("printed TOML")
            .1
            .split_once("\nDeeplink ")
            .expect("printed deeplink")
            .0;
        let deeplink_output = output
            .split_once("\nDeeplink ")
            .expect("printed deeplink")
            .1;

        assert!(report.toml.contains(TEST_AUTH_VALUE));
        assert!(toml_output.contains("auth_value = \"***\""));
        assert!(!toml_output.contains(TEST_AUTH_VALUE));
        assert!(deeplink_output.contains("***"));
        assert!(!deeplink_output.contains(TEST_AUTH_VALUE));

        let link = deeplink_output.lines().last().expect("deeplink value");
        let encoded = link.split_once("?mwe=").expect("MWE deeplink").1;
        let decoded = String::from_utf8(
            hackstem_core::config::decode_base64_flexible(encoded).expect("decode deeplink"),
        )
        .expect("deeplink TOML");
        assert!(decoded.contains("auth_value = \"***\""));
        assert!(!decoded.contains(TEST_AUTH_VALUE));

        let debug = format!("{report:?}");
        assert!(debug.contains("***"));
        assert!(!debug.contains(TEST_AUTH_VALUE));
    }

    #[test]
    fn request_diagnostics_redact_auth_value() {
        let diagnostic = redact_auth_value(
            "server echoed test-only-not-a-real-mwe-key in an error",
            TEST_AUTH_VALUE,
        );

        assert!(diagnostic.contains("***"));
        assert!(!diagnostic.contains(TEST_AUTH_VALUE));
    }
}
