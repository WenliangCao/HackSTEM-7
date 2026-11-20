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
}

/// Parses `fieldsafety://open?tab=<name>&settings=<0|1>`. Unknown keys and values are ignored.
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tab_and_settings() {
        assert_eq!(
            parse("fieldsafety://open?tab=alerts&settings=1"),
            LinkTarget { tab: Some(3), settings: Some(true) }
        );
        assert_eq!(parse("fieldsafety://open?tab=windows").tab, Some(1));
        assert_eq!(parse("fieldsafety://open?settings=0").settings, Some(false));
    }

    #[test]
    fn ignores_unknown_input() {
        assert_eq!(parse("fieldsafety://open"), LinkTarget::default());
        assert_eq!(parse("fieldsafety://open?tab=nope&x=1"), LinkTarget::default());
    }
}
