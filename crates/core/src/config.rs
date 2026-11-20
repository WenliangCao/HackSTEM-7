use serde::{Deserialize, Serialize};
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
    pub fn find(&self, id: TaskId) -> Option<&TaskSpec> {
        self.tasks.iter().find(|task| task.id == id)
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

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MyWeatherEnergyVariables {
    pub wind_speed_ms: String,
    pub wind_gust_ms: String,
    pub lightning_probability_pct: String,
    pub precipitation_mm_h: String,
    pub temperature_2m_c: String,
    pub relative_humidity_pct: String,
    pub visibility_m: String,
    pub snowfall_cm_h: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MyWeatherEnergyUnits {
    pub wind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MyWeatherEnergyConfig {
    pub endpoint: String,
    pub auth_header: String,
    pub auth_value: String,
    pub time_unit: String,
    pub variables: MyWeatherEnergyVariables,
    pub units: MyWeatherEnergyUnits,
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
            assert!(tasks.find(task_id).is_some(), "missing task {task_id:?}");
        }

        let providers = load_embedded_providers_config().expect("providers.toml");
        assert_eq!(providers.open_meteo.wind_speed_unit, "ms");
        assert_eq!(providers.open_meteo.lpi_breakpoints.len(), 7);
    }
}
