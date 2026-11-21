//! Deep links used by `scripts/verify.sh` to reach every screen without taps:
//! `fieldsafety://open?tab=windows&settings=1`. Android sends them as VIEW intents;
//! iOS passes one at launch in `FIELDSAFETY_LINK` (`SIMCTL_CHILD_FIELDSAFETY_LINK`),
//! because `simctl openurl` shows a confirmation alert.

use hackstem_core::config::{decode_base64_flexible, parse_mwe_config, parse_tasks_config};
use nsh_core::prelude::*;

use crate::state::{AppStore, WeatherProviderKind};

/// What a `fieldsafety://` link asks the app to show.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LinkTarget {
    pub tab: Option<u32>,
    pub settings: Option<bool>,
    pub sheet: Option<SheetTarget>,
    pub range_7d: Option<bool>,
    pub offline: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetTarget {
    None,
    Site,
    Task,
}

/// Parses `fieldsafety://open?tab=<name>&settings=<0|1>&sheet=<none|site|task>&range=<24h|7d>&offline=<0|1>`.
/// Unknown keys and values are ignored.
pub fn parse(url: &str) -> LinkTarget {
    let mut target = LinkTarget::default();
    let Some((_, query)) = url.split_once('?') else {
        return target;
    };
    for pair in query.split('&') {
        match pair.split_once('=') {
            Some(("tab", value)) => {
                target.tab = match value {
                    "decision" => Some(0),
                    "windows" => Some(1),
                    "assistant" => Some(2),
                    "alerts" => Some(3),
                    _ => None,
                }
            }
            Some(("settings", value)) => {
                target.settings = match value {
                    "1" | "true" => Some(true),
                    "0" | "false" => Some(false),
                    _ => None,
                }
            }
            Some(("sheet", value)) => {
                target.sheet = match value {
                    "none" | "0" => Some(SheetTarget::None),
                    "site" => Some(SheetTarget::Site),
                    "task" => Some(SheetTarget::Task),
                    _ => None,
                }
            }
            Some(("range", value)) => {
                target.range_7d = match value {
                    "7d" | "7days" => Some(true),
                    "24h" => Some(false),
                    _ => None,
                }
            }
            Some(("offline", value)) => {
                target.offline = match value {
                    "1" | "true" => Some(true),
                    "0" | "false" => Some(false),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    target
}

/// Applies the launch link (if any), then listens for links for the app's lifetime.
pub fn listen(store: AppStore) {
    if let Ok(url) = std::env::var("FIELDSAFETY_LINK") {
        apply(store, &url);
    }
    spawn(async move {
        loop {
            let url = next_url_scheme_open().await;
            apply(store, &url);
        }
    });
}

fn apply(store: AppStore, url: &str) {
    if url.starts_with("fieldsafety://config") {
        import_config(store, url);
        return;
    }
    let target = parse(url);
    if let Some(tab) = target.tab {
        store.active_tab.set(tab);
    }
    if let Some(open) = target.settings {
        store.settings_open.set(open);
        if open {
            store.site_sheet_open.set(false);
            store.task_sheet_open.set(false);
        }
    }
    if let Some(sheet) = target.sheet {
        match sheet {
            SheetTarget::None => {
                store.site_sheet_open.set(false);
                store.task_sheet_open.set(false);
            }
            SheetTarget::Site => {
                store.settings_open.set(false);
                store.task_sheet_open.set(false);
                store.site_sheet_open.set(true);
            }
            SheetTarget::Task => {
                store.settings_open.set(false);
                store.site_sheet_open.set(false);
                store.task_sheet_open.set(true);
            }
        }
    }
    if let Some(seven_days) = target.range_7d {
        store.set_windows_range_7d(seven_days);
    }
    if let Some(offline) = target.offline {
        store.toggle_offline(offline);
    }
}

fn import_config(store: AppStore, url: &str) {
    let mut failures = Vec::new();
    let mut imported = 0;
    let values = query_values(url);

    if let Some(encoded) = values.get("mwe") {
        match decode_text(encoded)
            .and_then(|text| parse_mwe_config(&text).map_err(|error| error.to_string()))
        {
            Ok(config) => {
                store.update_mwe_config(config);
                store.set_weather_provider(WeatherProviderKind::MyWeatherEnergy);
                imported += 1;
            }
            Err(error) => failures.push(error),
        }
    }
    if let Some(encoded) = values.get("tasks") {
        match decode_text(encoded)
            .and_then(|text| parse_tasks_config(&text).map_err(|error| error.to_string()))
        {
            Ok(config) => {
                store.update_tasks_config(config);
                imported += 1;
            }
            Err(error) => failures.push(error),
        }
    }

    let locale = store.locale.get_untracked();
    let status = if failures.is_empty() && imported > 0 {
        localized_import_status(locale, true).to_owned()
    } else if failures.is_empty() {
        localized_import_status(locale, false).to_owned()
    } else {
        format!(
            "{}: {}",
            localized_import_status(locale, false),
            failures.join("; ")
        )
    };
    store.config_import_status.set(status.into());
}

fn decode_text(encoded: &str) -> Result<String, String> {
    let bytes = decode_base64_flexible(encoded).map_err(|error| error.to_string())?;
    String::from_utf8(bytes).map_err(|error| error.to_string())
}

fn query_values(url: &str) -> std::collections::HashMap<String, String> {
    let Some((_, query)) = url.split_once('?') else {
        return std::collections::HashMap::new();
    };
    query
        .split('&')
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            Some((percent_decode(key)?, percent_decode(value)?))
        })
        .collect()
}

fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' if index + 2 < bytes.len() => {
                let high = (bytes[index + 1] as char).to_digit(16)? as u8;
                let low = (bytes[index + 2] as char).to_digit(16)? as u8;
                decoded.push((high << 4) | low);
                index += 2;
            }
            b'%' => return None,
            byte => decoded.push(byte),
        }
        index += 1;
    }
    String::from_utf8(decoded).ok()
}

fn localized_import_status(locale: hackstem_core::LocaleCode, success: bool) -> &'static str {
    match (locale, success) {
        (hackstem_core::LocaleCode::En, true) => "Configuration imported",
        (hackstem_core::LocaleCode::De, true) => "Konfiguration importiert",
        (hackstem_core::LocaleCode::Es, true) => "Configuración importada",
        (hackstem_core::LocaleCode::En, false) => "Configuration could not be imported",
        (hackstem_core::LocaleCode::De, false) => "Konfiguration konnte nicht importiert werden",
        (hackstem_core::LocaleCode::Es, false) => "No se pudo importar la configuración",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AppStore, embedded_translations};
    use crate::ui::theme::embedded_theme_tokens;
    use crate::views::decision::task_picker_sheet;
    use nsh_base::button;
    use nsh_engine::{EngineConfig, Environment, Root};
    use nsh_testing::{Headless, MemoryStorage};

    #[test]
    fn parses_tab_and_settings() {
        assert_eq!(
            parse("fieldsafety://open?tab=alerts&settings=1"),
            LinkTarget {
                tab: Some(3),
                settings: Some(true),
                ..LinkTarget::default()
            }
        );
        assert_eq!(parse("fieldsafety://open?tab=windows").tab, Some(1));
        assert_eq!(parse("fieldsafety://open?settings=0").settings, Some(false));
        assert_eq!(
            parse("fieldsafety://open?sheet=site&range=7d&offline=1"),
            LinkTarget {
                tab: None,
                settings: None,
                sheet: Some(SheetTarget::Site),
                range_7d: Some(true),
                offline: Some(true),
            }
        );
    }

    #[test]
    fn ignores_unknown_input() {
        assert_eq!(parse("fieldsafety://open"), LinkTarget::default());
        assert_eq!(
            parse("fieldsafety://open?tab=nope&x=1"),
            LinkTarget::default()
        );
    }

    #[test]
    fn config_links_decode_url_encoded_values_and_reject_malformed_data() {
        let encoded =
            hackstem_core::config::encode_base64_url(b"endpoint = \"http://localhost\"\n");
        let url = format!(
            "fieldsafety://config?mwe={}",
            encoded.replace('-', "%2B").replace('_', "%2F")
        );
        let decoded = query_values(&url);
        assert_eq!(
            decode_text(&decoded["mwe"]).unwrap(),
            "endpoint = \"http://localhost\"\n"
        );
        assert!(decode_text("%%%bad").is_err());
        assert!(parse_mwe_config("[not valid").is_err());
        assert!(parse_tasks_config("[tasks]").is_err());
    }

    #[test]
    fn config_link_accepts_standard_base64_padding_and_encoded_plus() {
        let encoded = hackstem_core::config::encode_base64_url(b"tasks = []");
        let padded = format!("{}=", encoded.replace('-', "+").replace('_', "/"));
        let url = format!("fieldsafety://config?tasks={}", padded.replace('+', "%2B"));
        let values = query_values(&url);
        assert_eq!(decode_text(&values["tasks"]).unwrap(), "tasks = []");
    }

    #[component]
    fn ConfigImportHarness() -> impl IntoElement {
        let store = AppStore::new();
        provide_context(store);
        let mwe = hackstem_core::config::encode_base64_url(
            b"endpoint = \"http://127.0.0.1:8787/forecast\"\nauth_value = \"local secret\"\n",
        );
        let tasks = hackstem_core::config::encode_base64_url(
            b"[[tasks]]\nid = \"ice_repair\"\nrole = \"site_technician\"\npriority = \"high\"\nname = \"Ice repair\"\n[tasks.thresholds.extra.ice_thickness]\nlimit = 1.0\nwarn = 0.5\ndirection = \"max\"\nunit = \"mm\"\nlabel = \"Ice thickness\"\n",
        );
        let valid_url = format!("fieldsafety://config?mwe={mwe}&tasks={tasks}");
        let malformed_url = "fieldsafety://config?mwe=%%%&tasks=%5Btasks%5D";
        view()
            .child(
                button()
                    .test_id("import-config")
                    .on_press(move || import_config(store, &valid_url))
                    .child(text("Import")),
            )
            .child(
                button()
                    .test_id("import-malformed")
                    .on_press(move || import_config(store, malformed_url))
                    .child(text("Import malformed")),
            )
            .child(
                button()
                    .test_id("open-task-picker")
                    .on_press(move || store.task_sheet_open.set(true))
                    .child(text("Choose a task")),
            )
            .child(text(store.config_import_status).test_id("import-status"))
            .child(text(move || store.task_id.get().slug().to_owned()).test_id("active-task"))
            .child(task_picker_sheet())
    }

    #[test]
    fn config_deeplink_import_updates_device_settings_and_reports_errors() -> Result<(), String> {
        let storage = MemoryStorage::new([("hackstem.offline_mode.v1".into(), "1".into())]);
        let mut app = Headless::start(EngineConfig {
            storage: Some(storage.clone()),
            environment: Environment::default(),
            ..EngineConfig::new(
                Root::of::<ConfigImportHarness>()
                    .tokens(embedded_theme_tokens())
                    .translations(embedded_translations()),
            )
        })
        .map_err(|error| error.to_string())?;
        app.first_render()?;
        app.press("id:import-config")?;
        app.wait_for("Configuration imported")?;
        assert_eq!(
            storage.entries()["hackstem.weather_provider.v1"],
            "my_weather_energy"
        );
        let mwe: serde_json::Value =
            serde_json::from_str(&storage.entries()["hackstem.mwe_config.v1"])
                .map_err(|error| error.to_string())?;
        assert_eq!(mwe["auth_value"], "local secret");
        let tasks: serde_json::Value =
            serde_json::from_str(&storage.entries()["hackstem.tasks_config.v1"])
                .map_err(|error| error.to_string())?;
        assert_eq!(tasks["tasks"][0]["id"], "ice_repair");
        assert_eq!(
            tasks["tasks"][0]["thresholds"]["extra"]["ice_thickness"]["limit"],
            1.0
        );
        app.press("id:open-task-picker")?;
        app.wait_for("id:task-ice_repair")?;
        app.press("id:task-ice_repair")?;
        assert!(app.shows("ice_repair"));

        app.press("id:import-malformed")?;
        app.wait_for("text:/^Configuration could not be imported:/")?;
        Ok(())
    }
}
