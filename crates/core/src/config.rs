use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;

use crate::model::{LocaleCode, Site, TaskId, TaskSpec, WorkingHours};

pub const EMBEDDED_APP_TOML: &str = include_str!("../../../config/app.toml");
pub const EMBEDDED_SITES_TOML: &str = include_str!("../../../config/sites.toml");
pub const EMBEDDED_TASKS_TOML: &str = include_str!("../../../config/tasks.toml");
pub const EMBEDDED_PROVIDERS_TOML: &str = include_str!("../../../config/providers.toml");

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to parse TOML configuration: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("invalid configuration: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiDefaultConfig {
    pub protocol: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub timeout_secs: u64,
    /// Sent to providers that support it (OpenAI-style APIs); empty means the provider default.
    #[serde(default)]
    pub reasoning_effort: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    pub default_weather_provider: String,
    pub default_site_id: String,
    pub default_locale: LocaleCode,
    pub stale_after_hours: f64,
    pub post_window_buffer_hours: usize,
    #[serde(default)]
    pub working_hours: WorkingHours,
    pub ai: AiDefaultConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SitesConfig {
    pub sites: Vec<Site>,
}

impl SitesConfig {
    pub fn find(&self, id: &str) -> Option<&Site> {
        self.sites.iter().find(|site| site.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TasksConfig {
    pub tasks: Vec<TaskSpec>,
}

impl TasksConfig {
    pub fn find(&self, id: impl Borrow<TaskId>) -> Option<&TaskSpec> {
        let target = id.borrow();
        self.tasks.iter().find(|task| &task.id == target)
    }

    pub fn find_by_slug(&self, slug: &str) -> Option<&TaskSpec> {
        let trimmed = slug.trim();
        self.tasks
            .iter()
            .find(|task| task.id.slug().eq_ignore_ascii_case(trimmed))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LpiBreakpoint {
    pub lpi_j_kg: f64,
    pub probability_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenMeteoConfig {
    pub base_url: String,
    pub wind_speed_unit: String,
    pub icon_d2_model: String,
    pub icon_d2_horizon_hours: usize,
    pub lpi_breakpoints: Vec<LpiBreakpoint>,
}

fn deserialize_string_or_int<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrInt {
        Str(String),
        Int(i64),
        Uint(u64),
    }
    match StringOrInt::deserialize(deserializer)? {
        StringOrInt::Str(value) => Ok(value),
        StringOrInt::Int(value) => Ok(value.to_string()),
        StringOrInt::Uint(value) => Ok(value.to_string()),
    }
}

fn deserialize_extra_var_map<'de, D>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrInt {
        Str(String),
        Int(i64),
        Uint(u64),
    }
    let raw: BTreeMap<String, StringOrInt> = BTreeMap::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .map(|(key, value)| {
            let mapped = match value {
                StringOrInt::Str(text) => text,
                StringOrInt::Int(num) => num.to_string(),
                StringOrInt::Uint(num) => num.to_string(),
            };
            (key, mapped)
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MyWeatherEnergyVariables {
    #[serde(default, deserialize_with = "deserialize_string_or_int")]
    pub wind_speed_ms: String,
    #[serde(default, deserialize_with = "deserialize_string_or_int")]
    pub wind_gust_ms: String,
    #[serde(default, deserialize_with = "deserialize_string_or_int")]
    pub lightning_probability_pct: String,
    #[serde(default, deserialize_with = "deserialize_string_or_int")]
    pub precipitation_mm_h: String,
    #[serde(default, deserialize_with = "deserialize_string_or_int")]
    pub temperature_2m_c: String,
    #[serde(default, deserialize_with = "deserialize_string_or_int")]
    pub relative_humidity_pct: String,
    #[serde(default, deserialize_with = "deserialize_string_or_int")]
    pub visibility_m: String,
    #[serde(default, deserialize_with = "deserialize_string_or_int")]
    pub snowfall_cm_h: String,
    #[serde(default, deserialize_with = "deserialize_extra_var_map")]
    pub extra: BTreeMap<String, String>,
}

impl MyWeatherEnergyVariables {
    pub fn format_mapping_lines(&self) -> String {
        let mut lines = Vec::new();
        for (key, value) in [
            ("wind_speed_ms", &self.wind_speed_ms),
            ("wind_gust_ms", &self.wind_gust_ms),
            ("lightning_probability_pct", &self.lightning_probability_pct),
            ("precipitation_mm_h", &self.precipitation_mm_h),
            ("temperature_2m_c", &self.temperature_2m_c),
            ("relative_humidity_pct", &self.relative_humidity_pct),
            ("visibility_m", &self.visibility_m),
            ("snowfall_cm_h", &self.snowfall_cm_h),
        ] {
            if !value.trim().is_empty() {
                lines.push(format!("{key} = {}", value.trim()));
            }
        }
        for (key, value) in &self.extra {
            if !key.trim().is_empty() && !value.trim().is_empty() {
                lines.push(format!("{} = {}", key.trim(), value.trim()));
            }
        }
        lines.join("\n")
    }

    pub fn parse_mapping_lines(text: &str) -> Result<Self, ConfigError> {
        let mut vars = Self::default();
        for (idx, raw_line) in text.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(ConfigError::Validation(format!(
                    "line {}: expected `canonical_name = provider_id`",
                    idx + 1
                )));
            };
            let key = key.trim();
            let value = value.trim().trim_matches('"').trim_matches('\'').to_owned();
            if key.is_empty() {
                return Err(ConfigError::Validation(format!(
                    "line {}: variable key must not be empty",
                    idx + 1
                )));
            }
            match key {
                "wind_speed_ms" => vars.wind_speed_ms = value,
                "wind_gust_ms" => vars.wind_gust_ms = value,
                "lightning_probability_pct" => vars.lightning_probability_pct = value,
                "precipitation_mm_h" => vars.precipitation_mm_h = value,
                "temperature_2m_c" => vars.temperature_2m_c = value,
                "relative_humidity_pct" => vars.relative_humidity_pct = value,
                "visibility_m" => vars.visibility_m = value,
                "snowfall_cm_h" => vars.snowfall_cm_h = value,
                other => {
                    let extra_key = other.strip_prefix("extra.").unwrap_or(other);
                    if !value.is_empty() {
                        vars.extra.insert(extra_key.to_owned(), value);
                    }
                }
            }
        }
        Ok(vars)
    }
}

fn default_wind_unit() -> String {
    "m/s".to_owned()
}
fn default_temp_unit() -> String {
    "C".to_owned()
}
fn default_lightning_unit() -> String {
    "%".to_owned()
}
fn default_precip_unit() -> String {
    "mm/h".to_owned()
}
fn default_precip_interval_hours() -> f64 {
    1.0
}
fn default_visibility_unit() -> String {
    "m".to_owned()
}
fn default_snowfall_unit() -> String {
    "cm/h".to_owned()
}
fn default_timestamp_field() -> String {
    "timestamp".to_owned()
}
fn default_time_unit() -> String {
    "epoch_ms".to_owned()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MyWeatherEnergyUnits {
    #[serde(default = "default_wind_unit")]
    pub wind: String,
    #[serde(default = "default_temp_unit")]
    pub temperature: String,
    #[serde(default = "default_lightning_unit")]
    pub lightning: String,
    #[serde(default = "default_precip_unit")]
    pub precipitation: String,
    #[serde(default = "default_precip_interval_hours")]
    pub precipitation_interval_hours: f64,
    #[serde(default = "default_visibility_unit")]
    pub visibility: String,
    #[serde(default = "default_snowfall_unit")]
    pub snowfall: String,
}

impl Default for MyWeatherEnergyUnits {
    fn default() -> Self {
        Self {
            wind: default_wind_unit(),
            temperature: default_temp_unit(),
            lightning: default_lightning_unit(),
            precipitation: default_precip_unit(),
            precipitation_interval_hours: default_precip_interval_hours(),
            visibility: default_visibility_unit(),
            snowfall: default_snowfall_unit(),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct MyWeatherEnergyConfig {
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub auth_header: String,
    #[serde(default)]
    pub auth_value: String,
    #[serde(default = "default_time_unit")]
    pub time_unit: String,
    #[serde(default = "default_timestamp_field")]
    pub timestamp_field: String,
    #[serde(default)]
    pub variables: MyWeatherEnergyVariables,
    #[serde(default)]
    pub units: MyWeatherEnergyUnits,
}

impl fmt::Debug for MyWeatherEnergyConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MyWeatherEnergyConfig")
            .field("endpoint", &self.endpoint)
            .field("auth_header", &self.auth_header)
            .field("auth_value", &"***")
            .field("time_unit", &self.time_unit)
            .field("timestamp_field", &self.timestamp_field)
            .field("variables", &self.variables)
            .field("units", &self.units)
            .finish()
    }
}

impl Default for MyWeatherEnergyConfig {
    fn default() -> Self {
        Self {
            endpoint: String::new(),
            auth_header: "Authorization".to_owned(),
            auth_value: String::new(),
            time_unit: default_time_unit(),
            timestamp_field: default_timestamp_field(),
            variables: MyWeatherEnergyVariables::default(),
            units: MyWeatherEnergyUnits::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProvidersConfig {
    pub open_meteo: OpenMeteoConfig,
    pub my_weather_energy: MyWeatherEnergyConfig,
}

pub fn load_embedded_app_config() -> Result<AppConfig, ConfigError> {
    parse_app_config(EMBEDDED_APP_TOML)
}

pub fn parse_app_config(src: &str) -> Result<AppConfig, ConfigError> {
    let config: AppConfig = toml::from_str(src)?;
    if config.stale_after_hours <= 0.0 {
        return Err(ConfigError::Validation(
            "stale_after_hours must be positive".into(),
        ));
    }
    if !config.working_hours.is_valid() {
        return Err(ConfigError::Validation(
            "working_hours must satisfy 0 <= start_hour < end_hour <= 24".into(),
        ));
    }
    Ok(config)
}

pub fn load_embedded_sites_config() -> Result<SitesConfig, ConfigError> {
    parse_sites_config(EMBEDDED_SITES_TOML)
}

pub fn parse_sites_config(src: &str) -> Result<SitesConfig, ConfigError> {
    let config: SitesConfig = toml::from_str(src)?;
    if config.sites.is_empty() {
        return Err(ConfigError::Validation("sites must not be empty".into()));
    }
    Ok(config)
}

pub fn load_embedded_tasks_config() -> Result<TasksConfig, ConfigError> {
    parse_tasks_config(EMBEDDED_TASKS_TOML)
}

pub fn parse_tasks_config(src: &str) -> Result<TasksConfig, ConfigError> {
    let config: TasksConfig = toml::from_str(src)?;
    if config.tasks.is_empty() {
        return Err(ConfigError::Validation("tasks must not be empty".into()));
    }
    for task in &config.tasks {
        if let Some(hours) = task.working_hours
            && !hours.is_valid()
        {
            return Err(ConfigError::Validation(format!(
                "task {} working_hours must satisfy 0 <= start_hour < end_hour <= 24",
                task.id.slug()
            )));
        }
    }
    Ok(config)
}

pub fn load_embedded_providers_config() -> Result<ProvidersConfig, ConfigError> {
    parse_providers_config(EMBEDDED_PROVIDERS_TOML)
}

pub fn parse_providers_config(src: &str) -> Result<ProvidersConfig, ConfigError> {
    let config: ProvidersConfig = toml::from_str(src)?;
    if config.open_meteo.lpi_breakpoints.len() < 2 {
        return Err(ConfigError::Validation(
            "open_meteo.lpi_breakpoints requires at least 2 entries".into(),
        ));
    }
    Ok(config)
}

pub fn parse_mwe_config(src: &str) -> Result<MyWeatherEnergyConfig, ConfigError> {
    #[derive(Deserialize)]
    struct Wrapped {
        my_weather_energy: MyWeatherEnergyConfig,
    }
    if let Ok(wrapped) = toml::from_str::<Wrapped>(src) {
        return Ok(wrapped.my_weather_energy);
    }
    let config: MyWeatherEnergyConfig = toml::from_str(src)?;
    Ok(config)
}

const B64_URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// URL-safe base64 without padding for compact `fieldsafety://config?...` deep links.
pub fn encode_base64_url(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut index = 0;
    while index < input.len() {
        let b0 = input[index];
        let b1 = if index + 1 < input.len() {
            input[index + 1]
        } else {
            0
        };
        let b2 = if index + 2 < input.len() {
            input[index + 2]
        } else {
            0
        };
        out.push(B64_URL_ALPHABET[(b0 >> 2) as usize] as char);
        out.push(B64_URL_ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if index + 1 < input.len() {
            out.push(B64_URL_ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if index + 2 < input.len() {
            out.push(B64_URL_ALPHABET[(b2 & 0x3f) as usize] as char);
        }
        index += 3;
    }
    out
}

/// Accepts standard or URL-safe base64, with or without `=` padding, ignoring whitespace.
pub fn decode_base64_flexible(input: &str) -> Result<Vec<u8>, ConfigError> {
    let mut vals = Vec::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() || byte == b'=' {
            continue;
        }
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => {
                return Err(ConfigError::Validation(format!(
                    "invalid base64 character '{}'",
                    char::from(byte)
                )));
            }
        };
        vals.push(val);
    }
    if vals.len() % 4 == 1 {
        return Err(ConfigError::Validation("invalid base64 length".into()));
    }
    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut index = 0;
    while index + 1 < vals.len() {
        let a = vals[index];
        let b = vals[index + 1];
        out.push((a << 2) | (b >> 4));
        if index + 2 < vals.len() {
            let c = vals[index + 2];
            out.push(((b & 0x0f) << 4) | (c >> 2));
            if index + 3 < vals.len() {
                let d = vals[index + 3];
                out.push(((c & 0x03) << 6) | d);
            }
        }
        index += 4;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TaskId;

    #[test]
    fn embedded_configs_parse_cleanly() {
        let app = load_embedded_app_config().expect("app.toml");
        assert_eq!(app.default_site_id, "hardegsen");
        assert_eq!(app.working_hours, WorkingHours::DEFAULT);

        let sites = load_embedded_sites_config().expect("sites.toml");
        assert!(sites.find("hardegsen").is_some());

        let tasks = load_embedded_tasks_config().expect("tasks.toml");
        for task_id in TaskId::ALL {
            assert!(tasks.find(&task_id).is_some(), "missing task {task_id:?}");
        }

        let providers = load_embedded_providers_config().expect("providers.toml");
        assert_eq!(providers.open_meteo.wind_speed_unit, "ms");
        assert_eq!(providers.open_meteo.lpi_breakpoints.len(), 7);
    }

    #[test]
    fn my_weather_energy_config_debug_redacts_auth_value_and_keeps_fields() {
        let config = MyWeatherEnergyConfig {
            endpoint: "https://weather.example.test/forecast".into(),
            auth_header: "Authorization".into(),
            auth_value: "test-only-not-a-real-mwe-key".into(),
            ..MyWeatherEnergyConfig::default()
        };

        let debug = format!("{config:?}");
        assert!(!debug.contains(&config.auth_value));
        assert!(debug.contains("***"));
        assert!(debug.contains("https://weather.example.test/forecast"));
        assert!(debug.contains("Authorization"));
        assert!(debug.contains(&config.timestamp_field));
    }
}
