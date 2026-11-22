//! HackSTEM Field Safety Assistant — Pure Rust + NSH 0.6.1 native UI.

pub mod deeplink;
pub mod ios_notif;
pub mod net;
pub mod state;
pub mod store;
pub mod ui;
pub mod views;

use nsh_base::theme;
use nsh_core::{
    AccessibilityState, Ripple,
    mobile::{TabBarItem, tab_bar},
    platform::Os,
    prelude::*,
};

use crate::state::AppStore;
use crate::ui::icons::{Icon, dynamic_icon_view};
use crate::ui::motion::FAST_MS;

/// The app's UI set exported to NSH runners and tests.
#[native_module("hackstem-app/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// Root application component for HackSTEM Field Safety Assistant.
#[component]
pub fn App() -> impl IntoElement {
    let store = AppStore::new();
    provide_context(store);
    deeplink::listen(store);

    on_back_press(move || {
        for sheet in [
            store.settings_open,
            store.site_sheet_open,
            store.task_sheet_open,
        ] {
            if sheet.get_untracked() {
                sheet.set(false);
                return true;
            }
        }
        if store.active_tab.get_untracked() != 0 {
            store.active_tab.set(0);
            return true;
        }
        false
    });
    if matches!(os(), Os::MacOs | Os::Windows | Os::Linux) {
        on_key("mod+r", move |_| store.refresh_forecast());
    }

    view()
        .flex_1()
        .bg(move || theme().background)
        .text_color(move || theme().foreground)
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .pb_keyboard()
                .child(
                    view()
                        .flex_1()
                        .min_h(px(0.0))
                        .pt_safe_area()
                        .px_safe_area()
                        .child(views::top_bar::top_bar())
                        .child(tab_content(store)),
                )
                .child(bottom_navigation(store)),
        )
        .child(views::decision::task_picker_sheet())
        .child(views::top_bar::site_picker_sheet())
        .child(views::settings::settings_sheet())
}

fn tab_content(store: AppStore) -> impl IntoElement {
    let pull_distance = animated_value(0.0);
    let pull_threshold = 64.0;
    let content_offset = pull_distance.interpolate(&[0.0, pull_threshold], &[0.0, 28.0]);

    view()
        .test_id("tab-content")
        .flex_1()
        .min_h(px(0.0))
        .overflow_hidden()
        .when(matches!(os(), Os::Ios | Os::Android), |pane| {
            pane.pan_values(None, Some(&pull_distance))
                .pan_scroll_handoff(true)
                .pan_enabled(move || store.active_tab.get() <= 1 && !store.loading_forecast.get())
                .on_pan_end(move |event: &PanEvent| {
                    if reduce_motion() {
                        pull_distance.set(0.0);
                    } else {
                        pull_distance.timing(0.0, FAST_MS, Easing::EaseOut);
                    }
                    if !event.cancelled && event.value_y.unwrap_or(0.0) >= pull_threshold {
                        store.refresh_forecast();
                    }
                })
        })
        .child(when(
            move || {
                store.loading_forecast.get()
                    || (!store.offline_mode.get() && store.status_notice.with(Option::is_some))
            },
            move || {
                text(move || {
                    if store.loading_forecast.get() {
                        t!("loading")
                    } else {
                        store.status_notice.get().unwrap_or_default().to_string()
                    }
                })
                .test_id("forecast-status-notice")
                .px_4()
                .pb_2()
                .text_xs()
                .text_color(|| theme().muted_foreground)
            },
        ))
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .bind_translate_y(&content_offset)
                .child(dynamic(move || {
                    let tab = store.active_tab.get();
                    untracked(|| match tab {
                        0 => views::decision::decision_view().into_element(),
                        1 => views::windows::windows_view().into_element(),
                        2 => views::assistant::assistant_view().into_element(),
                        _ => views::alerts::alerts_view().into_element(),
                    })
                })),
        )
}

fn bottom_navigation(store: AppStore) -> impl IntoElement {
    if os() == Os::Ios {
        return view()
            .flex_shrink_0()
            .px_safe_area()
            .child(
                tab_bar()
                    .items(move || {
                        vec![
                            TabBarItem::new(t!("tab_decision")).icon("checkmark.shield"),
                            TabBarItem::new(t!("tab_windows")).icon("calendar.badge.clock"),
                            TabBarItem::new(t!("tab_assistant")).icon("sparkles"),
                            TabBarItem::new(t!("tab_alerts")).icon(if store.has_pending_alerts() {
                                "bell.badge"
                            } else {
                                "bell"
                            }),
                        ]
                    })
                    .selected_index(store.active_tab)
                    .on_change(move |index: &u32| store.active_tab.set(*index)),
            )
            .into_element();
    }

    vector_tab_bar(store, os() == Os::Android).into_element()
}

fn vector_tab_bar(store: AppStore, android: bool) -> impl IntoElement {
    view()
        .flex_shrink_0()
        .px_safe_area()
        .pb_safe_area()
        .border_t_1()
        .border_color(|| theme().border)
        .bg(|| theme().card)
        .child(
            view().flex_row().child(
                [
                    ("nav-tab-decision", "tab_decision", Icon::NavVerifiedUser),
                    ("nav-tab-windows", "tab_windows", Icon::NavEventAvailable),
                    ("nav-tab-assistant", "tab_assistant", Icon::NavAutoAwesome),
                    ("nav-tab-alerts", "tab_alerts", Icon::NavNotifications),
                ]
                .into_iter()
                .enumerate()
                .map(move |(index, (test_id, label_key, icon))| {
                    vector_tab(store, index as u32, test_id, label_key, icon, android)
                }),
            ),
        )
}

fn vector_tab(
    store: AppStore,
    index: u32,
    test_id: &'static str,
    label_key: &'static str,
    icon: Icon,
    android: bool,
) -> impl IntoElement {
    let selected = move || store.active_tab.get() == index;
    let foreground = move || {
        if selected() {
            theme().primary
        } else {
            theme().muted_foreground
        }
    };
    let duration = move || if reduce_motion() { 0.0 } else { FAST_MS };

    view()
        .test_id(test_id)
        .role(AccessibilityRole::Tab)
        .label(move || t!(label_key))
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(if android { 68.0 } else { 56.0 }))
        .items_center()
        .justify_center()
        .gap_1()
        .accessibility_state(move || AccessibilityState {
            selected: selected(),
            ..AccessibilityState::default()
        })
        .transition_colors()
        .duration(duration)
        .when(android, |tab| {
            tab.ripple(Ripple {
                foreground: true,
                ..Ripple::default()
            })
        })
        .hover(|style| style.bg(|| theme().muted))
        .active(|style| style.bg(|| theme().accent))
        .focus_visible(|style| style.bg(|| theme().muted))
        .on_press(move || store.active_tab.set(index))
        .child(
            view()
                .w(px(64.0))
                .max_w(percentage(1.0))
                .h(px(if android { 32.0 } else { 28.0 }))
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(move || theme().accent.opacity(if selected() { 1.0 } else { 0.0 }))
                .transition_colors()
                .duration(duration)
                .child(dynamic_icon_view(
                    move || {
                        if matches!(icon, Icon::NavNotifications) && store.has_pending_alerts() {
                            Icon::NavNotificationsActive
                        } else {
                            icon
                        }
                    },
                    if android { 24.0 } else { 20.0 },
                    foreground,
                )),
        )
        .child(
            text(move || t!(label_key))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(foreground)
                .text_center()
                .transition_colors()
                .duration(duration),
        )
}

#[cfg(test)]
mod shell_tests {
    use super::*;
    use crate::{state::embedded_translations, ui::theme::embedded_theme_tokens};
    use nsh_core::{ViewKind, geometry::point};
    use nsh_engine::{ColorScheme, EngineConfig, Environment, Root};
    use nsh_testing::{Headless, MemoryStorage};
    use std::{sync::Arc, time::Duration};

    fn start(os: Os, storage: Arc<MemoryStorage>) -> Result<Headless, String> {
        let root = Root::of::<App>()
            .tokens(embedded_theme_tokens())
            .translations(embedded_translations());
        let mut app = Headless::start(EngineConfig {
            environment: Environment {
                os,
                reduce_motion: true,
                ..Environment::default()
            },
            storage: Some(storage),
            ..EngineConfig::new(root)
        })
        .map_err(|error| error.to_string())?;
        app.first_render()?;
        Ok(app)
    }

    #[test]
    fn android_refreshes_and_back_dismisses_the_site_picker_before_switching_tabs()
    -> Result<(), String> {
        let storage =
            MemoryStorage::new([("hackstem.weather_provider.v1".into(), "fixture".into())]);
        let mut app = start(Os::Android, storage.clone())?;
        app.press("id:nav-tab-windows")?;
        app.press("id:site-picker-btn")?;
        app.wait_for("text:41.65°N, 0.88°W · Europe/Madrid")?;
        assert!(app.screen().selected("id:site-hardegsen")?);
        app.press("id:site-zaragoza")?;
        app.wait_for_gone("id:site-sheet-close-btn", Duration::from_secs(2))?;
        app.wait_for("id:top-bar >> text:Zaragoza Wind Park")?;
        app.press("id:site-picker-btn")?;
        app.back()?;
        app.wait_for_gone("id:site-sheet-close-btn", Duration::from_secs(2))?;
        assert!(app.screen().selected("id:nav-tab-windows")?);
        app.back()?;
        assert!(app.screen().selected("id:nav-tab-decision")?);
        let cache_key = "hackstem.forecast.v1.zaragoza";
        app.drag("id:tab-content", point(px(0.0), px(24.0)))?;
        assert!(!storage.entries().contains_key(cache_key));
        app.drag("id:tab-content", point(px(0.0), px(100.0)))?;
        assert!(storage.entries().contains_key(cache_key));
        app.press("id:site-picker-btn")?;
        app.clear("id:custom-site-name-input")?;
        app.type_text("id:custom-site-name-input", "Test site")?;
        app.press("id:custom-site-apply-btn")?;
        app.wait_for("text:/^Coordinates applied: Test site/")?;
        assert!(app.screen().selected("id:site-custom")?);
        Ok(())
    }

    #[test]
    fn settings_collapses_optional_controls_and_updates_the_shell() -> Result<(), String> {
        let storage = MemoryStorage::new([]);
        let mut app = start(Os::MacOs, storage.clone())?;
        app.set_environment("dark appearance and larger text", |environment| {
            environment.color_scheme = ColorScheme::Dark;
            environment.font_scale = 1.3;
        })?;
        app.press("id:open-settings-btn")?;
        assert!(app.screen().selected("id:lang-system")?);
        assert!(!app.screen().matches("id:ai-url-input")?);
        assert!(!app.screen().matches("id:provider-fixture")?);
        assert!(!app.screen().matches("id:settings-notif-status")?);
        app.wait_for("id:settings-offline-cache-row >> text:/^[0-9]+ h · [0-9]+ KB$/")?;
        app.press("id:lang-de")?;
        assert!(app.screen().selected("id:lang-de")?);
        app.press("id:lang-system")?;
        app.press("id:settings-ai-key-row")?;
        app.press("id:ai-proto-gemini")?;
        app.press("id:ai-save-btn")?;
        app.wait_for("id:settings-ai-provider-row >> text:Gemini")?;
        app.press("id:settings-ai-provider-row")?;
        assert!(!app.screen().matches("id:ai-url-input")?);
        app.press("id:settings-weather-source-btn")?;
        assert!(app.screen().selected("id:provider-mwe")?);
        app.press("id:settings-offline-switch")?;
        app.press("id:provider-open-meteo")?;
        app.wait_for("text:FieldSafety 0.1 · Weather: Open-Meteo ICON-D2")?;
        assert_eq!(
            storage.entries()["hackstem.weather_provider.v1"],
            "open_meteo"
        );
        app.press("id:settings-close-btn")?;
        app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
        app.wait_for("id:offline-banner")?;
        Ok(())
    }

    #[test]
    fn ios_mounts_the_native_tab_bar() -> Result<(), String> {
        let app = start(Os::Ios, MemoryStorage::new([]))?;
        assert!(
            app.screen()
                .layout_nodes()
                .iter()
                .any(|node| node.kind == ViewKind::Native)
        );
        assert!(!app.screen().matches("id:nav-tab-decision")?);
        Ok(())
    }
}
