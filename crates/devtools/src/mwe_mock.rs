use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use chrono::{DateTime, FixedOffset, NaiveDateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const FIXTURE: &str = include_str!("../../../fixtures/hardegsen_demo.json");
type HttpRequestParts = (String, String, BTreeMap<String, String>, Vec<u8>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResponseShape {
    #[default]
    Rows,
    Columns,
    Nested,
    Csv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TimeFormat {
    #[default]
    EpochMs,
    EpochS,
    Iso,
    IsoOffset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    #[default]
    None,
    Unauthorized,
    Internal,
    Timeout,
    MissingHour,
    MissingVar,
    ShortHorizon,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MockConfig {
    pub bind: String,
    pub shape: ResponseShape,
    pub time_format: TimeFormat,
    pub timestamp_field: String,
    pub wind_unit: String,
    pub temp_unit: String,
    pub lightning_unit: String,
    pub precip_interval_hours: f64,
    pub auth_header: String,
    pub auth_value: String,
    pub fault: Fault,
    pub timeout_delay_ms: u64,
    pub missing_var: String,
    pub fixture: Option<PathBuf>,
    pub source: String,
    pub numeric_ids: bool,
    pub variable_ids: BTreeMap<String, String>,
    pub extra_hourly_values: BTreeMap<String, BTreeMap<String, f64>>,
    pub utc_offset_seconds: i64,
}

impl Default for MockConfig {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:8787".into(),
            shape: ResponseShape::Rows,
            time_format: TimeFormat::EpochMs,
            timestamp_field: "timestamp".into(),
            wind_unit: "m/s".into(),
            temp_unit: "C".into(),
            lightning_unit: "%".into(),
            precip_interval_hours: 1.0,
            auth_header: String::new(),
            auth_value: String::new(),
            fault: Fault::None,
            timeout_delay_ms: 5000,
            missing_var: "relative_humidity_pct".into(),
            fixture: None,
            source: "fixture".into(),
            numeric_ids: false,
            variable_ids: BTreeMap::new(),
            extra_hourly_values: BTreeMap::new(),
            utc_offset_seconds: 3600,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Fixture {
    hours: Vec<FixtureHour>,
}

#[derive(Debug, Clone, Deserialize)]
struct FixtureHour {
    local_time: NaiveDateTime,
    epoch_ms: i64,
    wind_speed_ms: f64,
    wind_gust_ms: f64,
    lightning_probability_pct: f64,
    precipitation_mm_h: f64,
    temperature_2m_c: f64,
    relative_humidity_pct: f64,
    visibility_m: Option<f64>,
    snowfall_cm_h: Option<f64>,
    #[serde(default)]
    icing_idx: Option<f64>,
    #[serde(default)]
    wave_h: Option<f64>,
}

impl FixtureHour {
    fn value(&self, canonical: &str) -> Option<f64> {
        match canonical {
            "wind_speed_ms" => Some(self.wind_speed_ms),
            "wind_gust_ms" => Some(self.wind_gust_ms),
            "lightning_probability_pct" => Some(self.lightning_probability_pct),
            "precipitation_mm_h" => Some(self.precipitation_mm_h),
            "temperature_2m_c" => Some(self.temperature_2m_c),
            "relative_humidity_pct" => Some(self.relative_humidity_pct),
            "visibility_m" => self.visibility_m,
            "snowfall_cm_h" => self.snowfall_cm_h,
            "icing_idx" => Some(self.icing_idx.unwrap_or({
                if self.temperature_2m_c < 2.0
                    && (self.precipitation_mm_h > 0.1 || self.relative_humidity_pct > 90.0)
                {
                    0.75
                } else {
                    0.0
                }
            })),
            "wind_shear" => Some((self.wind_gust_ms - self.wind_speed_ms).max(0.0)),
            "wave_h" => Some(
                self.wave_h
                    .unwrap_or_else(|| (0.6 + self.wind_speed_ms * 0.13).clamp(0.6, 2.4)),
            ),
            _ => None,
        }
    }
}

const CANONICAL: [&str; 11] = [
    "wind_speed_ms",
    "wind_gust_ms",
    "lightning_probability_pct",
    "precipitation_mm_h",
    "temperature_2m_c",
    "relative_humidity_pct",
    "visibility_m",
    "snowfall_cm_h",
    "icing_idx",
    "wave_h",
    "wind_shear",
];

const OPAQUE: [&str; 11] = [
    "ws100",
    "gust",
    "lpi",
    "precip",
    "t2m",
    "rh2m",
    "vis",
    "snow",
    "icing_idx",
    "wave_h",
    "shear",
];
const NUMERIC: [&str; 11] = [
    "101", "102", "103", "104", "105", "106", "107", "108", "201", "202", "203",
];

impl MockConfig {
    pub fn variable_id(&self, canonical: &str) -> String {
        if let Some(id) = self.variable_ids.get(canonical) {
            return id.clone();
        }
        let Some(index) = CANONICAL.iter().position(|name| *name == canonical) else {
            return canonical.to_owned();
        };
        if self.numeric_ids {
            NUMERIC[index].to_owned()
        } else {
            OPAQUE[index].to_owned()
        }
    }
}

pub struct MockServerHandle {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl MockServerHandle {
    pub fn spawn(config: MockConfig) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let addr = listener.local_addr().map_err(|error| error.to_string())?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_shutdown = Arc::clone(&shutdown);
        let thread = thread::spawn(move || {
            let mut connections = Vec::new();
            while !thread_shutdown.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let config = config.clone();
                        connections.push(thread::spawn(move || handle_connection(stream, &config)));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => break,
                }
            }
            for connection in connections {
                let _ = connection.join();
            }
        });
        Ok(Self {
            addr,
            shutdown,
            thread: Some(thread),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
    pub fn endpoint(&self) -> String {
        format!("http://{}/forecast", self.addr)
    }

    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for MockServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_connection(mut stream: TcpStream, config: &MockConfig) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Ok((method, path, headers, body)) = read_request(&mut stream) else {
        return;
    };
    if method == "GET" && path == "/health" {
        return write_response(&mut stream, 200, "application/json", br#"{"status":"ok"}"#);
    }
    if method != "POST" {
        return write_response(&mut stream, 405, "text/plain", b"method not allowed");
    }
    if !config.auth_header.is_empty()
        && headers.get(&config.auth_header.to_ascii_lowercase()) != Some(&config.auth_value)
    {
        return write_response(
            &mut stream,
            401,
            "application/json",
            br#"{"error":"unauthorized"}"#,
        );
    }
    match config.fault {
        Fault::Unauthorized => {
            return write_response(
                &mut stream,
                401,
                "application/json",
                br#"{"error":"injected unauthorized"}"#,
            );
        }
        Fault::Internal => {
            return write_response(
                &mut stream,
                500,
                "application/json",
                br#"{"error":"injected failure"}"#,
            );
        }
        Fault::Timeout => {
            thread::sleep(Duration::from_millis(config.timeout_delay_ms));
            return write_response(&mut stream, 200, "application/json", b"{}");
        }
        _ => {}
    }
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(error) => {
            return write_response(
                &mut stream,
                400,
                "application/json",
                error.to_string().as_bytes(),
            );
        }
    };
    let coordinates = request
        .get("coordinates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let requested: Vec<String> = request
        .get("variables")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| match value {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        })
        .collect();
    let hours = match load_hours(config) {
        Ok(hours) => hours,
        Err(error) => {
            return write_response(
                &mut stream,
                503,
                "application/json",
                format!("{{\"error\":{}}}", json!(error)).as_bytes(),
            );
        }
    };
    let body = render_response(config, &hours, &coordinates, &requested);
    let content_type = if config.shape == ResponseShape::Csv {
        "text/csv"
    } else {
        "application/json"
    };
    write_response(&mut stream, 200, content_type, body.as_bytes());
}

fn read_request(stream: &mut TcpStream) -> Result<HttpRequestParts, String> {
    let mut data = Vec::new();
    let mut buffer = [0; 4096];
    let header_end;
    loop {
        let count = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if count == 0 {
            return Err("connection closed before request headers".into());
        }
        data.extend_from_slice(&buffer[..count]);
        if let Some(position) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = position + 4;
            break;
        }
        if data.len() > 64 * 1024 {
            return Err("request headers too large".into());
        }
    }
    let header_text =
        std::str::from_utf8(&data[..header_end]).map_err(|error| error.to_string())?;
    let mut lines = header_text.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split_whitespace();
    let method = first.next().unwrap_or_default().to_owned();
    let path = first.next().unwrap_or_default().to_owned();
    let mut headers = BTreeMap::new();
    for line in lines.filter(|line| !line.is_empty()) {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let content_length = headers
        .get("content-length")
        .and_then(|length| length.parse::<usize>().ok())
        .unwrap_or(0);
    while data.len() - header_end < content_length {
        let count = stream
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        data.extend_from_slice(&buffer[..count]);
        if data.len() > header_end + 2 * 1024 * 1024 {
            return Err("request body too large".into());
        }
    }
    Ok((
        method,
        path,
        headers,
        data[header_end..]
            .iter()
            .take(content_length)
            .copied()
            .collect(),
    ))
}

fn load_hours(config: &MockConfig) -> Result<Vec<FixtureHour>, String> {
    let text = if config.source == "open-meteo" {
        let output = Command::new("curl").args(["-sS", "--fail", "https://api.open-meteo.com/v1/forecast?latitude=51.65&longitude=9.83&wind_speed_unit=ms&timezone=Europe%2FBerlin&forecast_days=7&hourly=wind_speed_10m,wind_gusts_10m,precipitation,temperature_2m,relative_humidity_2m,visibility,snowfall"]).output().map_err(|error| format!("failed to run curl: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "Open-Meteo unavailable: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let payload: Value =
            serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
        return open_meteo_hours(&payload);
    } else if let Some(path) = &config.fixture {
        std::fs::read_to_string(path).map_err(|error| error.to_string())?
    } else {
        FIXTURE.to_owned()
    };
    let fixture: Fixture =
        serde_json::from_str(&text).map_err(|error| format!("fixture parse failed: {error}"))?;
    Ok(fixture.hours)
}

fn open_meteo_hours(payload: &Value) -> Result<Vec<FixtureHour>, String> {
    let hourly = payload
        .get("hourly")
        .ok_or("Open-Meteo response has no hourly object")?;
    let times = hourly["time"]
        .as_array()
        .ok_or("Open-Meteo response has no hourly times")?;
    let value_at = |field: &str, index: usize| {
        hourly[field]
            .as_array()
            .and_then(|values| values.get(index))
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    };
    times
        .iter()
        .enumerate()
        .map(|(index, time)| {
            let text = time.as_str().ok_or("Open-Meteo time is not text")?;
            let local_time = NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M")
                .map_err(|error| error.to_string())?;
            let epoch_ms = local_time.and_utc().timestamp_millis();
            let wind_speed_ms = value_at("wind_speed_10m", index);
            Ok(FixtureHour {
                local_time,
                epoch_ms,
                wind_speed_ms,
                wind_gust_ms: value_at("wind_gusts_10m", index),
                lightning_probability_pct: 0.0,
                precipitation_mm_h: value_at("precipitation", index),
                temperature_2m_c: value_at("temperature_2m", index),
                relative_humidity_pct: value_at("relative_humidity_2m", index),
                visibility_m: Some(value_at("visibility", index)),
                snowfall_cm_h: Some(value_at("snowfall", index)),
                icing_idx: None,
                wave_h: None,
            })
        })
        .collect()
}

fn render_response(
    config: &MockConfig,
    all_hours: &[FixtureHour],
    coordinates: &[Value],
    requested: &[String],
) -> String {
    let mut hours = all_hours.to_vec();
    if config.fault == Fault::ShortHorizon {
        hours.truncate(6);
    }
    let selected: Vec<(&str, String)> = CANONICAL
        .iter()
        .filter_map(|canonical| {
            let id = config.variable_id(canonical);
            if config.fault == Fault::MissingVar
                && (canonical.eq_ignore_ascii_case(&config.missing_var)
                    || id.eq_ignore_ascii_case(&config.missing_var))
            {
                return None;
            }
            if !requested.is_empty()
                && !requested
                    .iter()
                    .any(|candidate| candidate == &id || candidate == *canonical)
            {
                return None;
            }
            Some((*canonical, id))
        })
        .collect();
    let locations: Vec<Value> = if coordinates.is_empty() {
        vec![json!({"lat":51.65,"lon":9.83})]
    } else {
        coordinates.to_vec()
    };
    let location_data: Vec<Value> = locations.iter().enumerate().map(|(coord_index, coord)| {
        let rows: Vec<Map<String, Value>> = hours.iter().enumerate().map(|(index, hour)| {
            let mut row = Map::new();
            row.insert(config.timestamp_field.clone(), timestamp_value(config, hour));
            for (canonical, id) in &selected {
                let mut value = hour.value(canonical).map(|number| match *canonical {
                    "wind_speed_ms" | "wind_gust_ms" => convert_wind(number, &config.wind_unit),
                    "temperature_2m_c" => convert_temp(number, &config.temp_unit),
                    "lightning_probability_pct" if config.lightning_unit == "0-1" => number / 100.0,
                    "precipitation_mm_h" => number * config.precip_interval_hours,
                    _ => number,
                }).map(Value::from).unwrap_or(Value::Null);
                if let Some(sample) = config
                    .extra_hourly_values
                    .get(*canonical)
                    .and_then(|samples| samples.get(&hour.local_time.hour().to_string()))
                {
                    value = json!(sample);
                }
                if config.fault == Fault::MissingHour && index == 3 && (*canonical == "wind_speed_ms" || *canonical == "temperature_2m_c") { value = Value::Null; }
                row.insert(id.clone(), value);
            }
            if config.shape != ResponseShape::Nested && coordinates.len() > 1 {
                row.insert("lat".into(), coord.get("lat").cloned().unwrap_or(Value::Null));
                row.insert("lon".into(), coord.get("lon").cloned().unwrap_or(Value::Null));
                row.insert("location_index".into(), json!(coord_index));
            }
            row
        }).collect();
        json!({"lat":coord.get("lat").cloned().unwrap_or(Value::Null),"lon":coord.get("lon").cloned().unwrap_or(Value::Null),"data":rows})
    }).collect();
    match config.shape {
        ResponseShape::Rows => serde_json::to_string(&json!({
            "utc_offset_seconds": config.utc_offset_seconds,
            "data": location_data
                .first()
                .map(|location| location["data"].clone())
                .unwrap_or(json!([])),
        }))
        .unwrap_or_else(|_| "[]".into()),
        ResponseShape::Columns => {
            let rows = location_data
                .first()
                .and_then(|location| location["data"].as_array())
                .cloned()
                .unwrap_or_default();
            let mut columns = Map::new();
            columns.insert(
                "utc_offset_seconds".into(),
                json!(config.utc_offset_seconds),
            );
            columns.insert(
                "timestamps".into(),
                Value::Array(
                    rows.iter()
                        .map(|row| row[&config.timestamp_field].clone())
                        .collect(),
                ),
            );
            let mut vars = Map::new();
            for (_, id) in &selected {
                vars.insert(
                    id.clone(),
                    Value::Array(rows.iter().map(|row| row[id].clone()).collect()),
                );
            }
            columns.insert("variables".into(), Value::Object(vars));
            serde_json::to_string(&columns).unwrap_or_else(|_| "{}".into())
        }
        ResponseShape::Nested => serde_json::to_string(
            &json!({"utc_offset_seconds":config.utc_offset_seconds,"locations":location_data}),
        )
        .unwrap_or_else(|_| "{}".into()),
        ResponseShape::Csv => {
            let rows = location_data
                .first()
                .and_then(|location| location["data"].as_array())
                .cloned()
                .unwrap_or_default();
            let mut headers = vec![config.timestamp_field.clone()];
            headers.extend(selected.iter().map(|(_, id)| id.clone()));
            let mut output = headers.join(",");
            for row in rows {
                output.push('\n');
                output.push_str(
                    &headers
                        .iter()
                        .map(|header| match &row[header] {
                            Value::Null => String::new(),
                            Value::String(text) => text.clone(),
                            value => value.to_string(),
                        })
                        .collect::<Vec<_>>()
                        .join(","),
                );
            }
            output
        }
    }
}

fn timestamp_value(config: &MockConfig, hour: &FixtureHour) -> Value {
    match config.time_format {
        TimeFormat::EpochMs => json!(hour.epoch_ms),
        TimeFormat::EpochS => json!(hour.epoch_ms / 1000),
        TimeFormat::Iso => json!(hour.local_time.format("%Y-%m-%dT%H:%M:%S").to_string()),
        TimeFormat::IsoOffset => {
            let Some(utc) = DateTime::<Utc>::from_timestamp_millis(hour.epoch_ms) else {
                return Value::Null;
            };
            let offset_secs = i32::try_from(config.utc_offset_seconds).unwrap_or(0);
            let offset = FixedOffset::east_opt(offset_secs)
                .unwrap_or_else(|| FixedOffset::east_opt(0).expect("UTC offset"));
            json!(
                utc.with_timezone(&offset)
                    .format("%Y-%m-%dT%H:%M:%S%:z")
                    .to_string()
            )
        }
    }
}

fn convert_wind(value: f64, unit: &str) -> f64 {
    match unit {
        "km/h" => value * 3.6,
        "knots" => value / 0.514444,
        _ => value,
    }
}
fn convert_temp(value: f64, unit: &str) -> f64 {
    match unit {
        "K" => value + 273.15,
        "F" => value * 1.8 + 32.0,
        _ => value,
    }
}

fn write_response(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nAccess-Control-Allow-Origin: *\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
}

pub fn parse_config(path: Option<&std::path::Path>) -> Result<MockConfig, String> {
    let Some(path) = path else {
        return Ok(MockConfig::default());
    };
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    if path.extension().and_then(|extension| extension.to_str()) == Some("json") {
        serde_json::from_str(&text).map_err(|error| error.to_string())
    } else {
        toml::from_str(&text).map_err(|error| error.to_string())
    }
}

pub fn serve(config: MockConfig) -> Result<(), String> {
    let listener = TcpListener::bind(&config.bind).map_err(|error| error.to_string())?;
    println!(
        "mwe-mock listening on http://{}",
        listener.local_addr().map_err(|error| error.to_string())?
    );
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => handle_connection(stream, &config),
            Err(error) => eprintln!("connection error: {error}"),
        }
    }
    Ok(())
}
