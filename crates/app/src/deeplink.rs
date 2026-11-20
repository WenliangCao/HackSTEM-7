//! Deep links used by `scripts/verify.sh` to reach every screen without taps:
//! `fieldsafety://open?tab=windows&settings=1`. Android sends them as VIEW intents;
//! iOS passes one at launch in `FIELDSAFETY_LINK` (`SIMCTL_CHILD_FIELDSAFETY_LINK`),
//! because `simctl openurl` shows a confirmation alert.

use nsh_core::prelude::*;

use crate::state::AppStore;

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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(parse("fieldsafety://open?tab=nope&x=1"), LinkTarget::default());
    }
}
