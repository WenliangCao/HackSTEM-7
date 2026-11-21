use hackstem_core::{ForecastSeries, MyWeatherEnergyConfig, TasksConfig};
use hackstem_providers::AiConfig;
use nsh_core::storage::Storage;

const FORECAST_CACHE_PREFIX: &str = "hackstem.forecast.v1.";
const AI_CONFIG_KEY: &str = "hackstem.ai_config.v1";
const OFFLINE_MODE_KEY: &str = "hackstem.offline_mode.v1";
const PROVIDER_KEY: &str = "hackstem.weather_provider.v1";
const LANGUAGE_PREF_KEY: &str = "hackstem.language_pref.v1";
const MWE_CONFIG_KEY: &str = "hackstem.mwe_config.v1";
const TASKS_CONFIG_KEY: &str = "hackstem.tasks_config.v1";

pub fn save_forecast(site_id: &str, forecast: &ForecastSeries) -> Result<usize, String> {
    let json = serde_json::to_string(forecast).map_err(|e| e.to_string())?;
    let bytes = json.len();
    Storage::set_item(format!("{FORECAST_CACHE_PREFIX}{site_id}"), json)
        .map_err(|e| format!("{e:?}"))?;
    Ok(bytes)
}

pub fn load_forecast(site_id: &str) -> Option<ForecastSeries> {
    let raw = Storage::get_item(&format!("{FORECAST_CACHE_PREFIX}{site_id}"))?;
    serde_json::from_str(&raw).ok()
}

pub fn save_ai_config(config: &AiConfig) {
    if let Ok(json) = serde_json::to_string(config) {
        let _ = Storage::set_item(AI_CONFIG_KEY, json);
    }
}

pub fn load_ai_config() -> Option<AiConfig> {
    let raw = Storage::get_item(AI_CONFIG_KEY)?;
    serde_json::from_str(&raw).ok()
}

pub fn save_offline_mode(offline: bool) {
    let _ = Storage::set_item(OFFLINE_MODE_KEY, if offline { "1" } else { "0" });
}

pub fn load_offline_mode() -> bool {
    Storage::get_item(OFFLINE_MODE_KEY).as_deref() == Some("1")
}

pub fn save_weather_provider(provider: &str) {
    let _ = Storage::set_item(PROVIDER_KEY, provider);
}

pub fn load_weather_provider() -> Option<String> {
    Storage::get_item(PROVIDER_KEY)
}

pub fn save_language_preference(raw: &str) {
    let _ = Storage::set_item(LANGUAGE_PREF_KEY, raw);
}

pub fn load_language_preference() -> Option<String> {
    Storage::get_item(LANGUAGE_PREF_KEY)
}

pub fn save_mwe_config(config: &MyWeatherEnergyConfig) {
    if let Ok(json) = serde_json::to_string(config) {
        let _ = Storage::set_item(MWE_CONFIG_KEY, json);
    }
}

pub fn load_mwe_config() -> Option<MyWeatherEnergyConfig> {
    let raw = Storage::get_item(MWE_CONFIG_KEY)?;
    serde_json::from_str(&raw).ok()
}

pub fn save_tasks_config(config: &TasksConfig) {
    if let Ok(json) = serde_json::to_string(config) {
        let _ = Storage::set_item(TASKS_CONFIG_KEY, json);
    }
}

pub fn load_tasks_config() -> Option<TasksConfig> {
    let raw = Storage::get_item(TASKS_CONFIG_KEY)?;
    serde_json::from_str(&raw).ok()
}
