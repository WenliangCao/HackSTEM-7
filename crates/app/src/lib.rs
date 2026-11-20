//! HackSTEM Field Safety Assistant — Pure Rust + NSH 0.6.1 native UI.

pub mod deeplink;
pub mod ios_notif;
pub mod net;
pub mod state;
pub mod store;
pub mod ui;
pub mod views;

use nsh_base::{button, theme};
use nsh_core::{
    mobile::{TabBarItem, tab_bar},
    platform::Os,
    prelude::*,
};

use crate::state::AppStore;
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
        if store.settings_open.get_untracked() {
            store.settings_open.set(false);
            return true;
        }
        if store.active_tab.get_untracked() != 0 {
            store.active_tab.set(0);
            return true;
        }
        false
    });

    view()
        .flex_1()
        .bg(move || theme().background)
        .text_color(move || theme().foreground)
        .p_safe_area()
        .pb_keyboard()
        .child(views::top_bar::top_bar())
        .child(view().flex_1().min_h(px(0.0)).child(dynamic(move || {
            let tab = store.active_tab.get();
            untracked(|| match tab {
                0 => views::decision::decision_view().into_element(),
                1 => views::windows::windows_view().into_element(),
                2 => views::assistant::assistant_view().into_element(),
                _ => views::alerts::alerts_view().into_element(),
            })
        })))
        .child(bottom_navigation(store))
        .child(views::settings::settings_sheet())
}

fn bottom_navigation(store: AppStore) -> impl IntoElement {
    let use_native_tab_bar = matches!(os(), Os::Ios | Os::Android);
    when(
        move || use_native_tab_bar,
        move || {
            tab_bar()
                .items(move || {
                    let is_android = os() == Os::Android;
                    vec![
                        TabBarItem::new(t!("tab_decision")).icon(if is_android {
                            "android:ic_menu_compass"
                        } else {
                            "shield.checkered"
                        }),
                        TabBarItem::new(t!("tab_windows")).icon(if is_android {
                            "android:ic_menu_my_calendar"
                        } else {
                            "calendar.badge.clock"
                        }),
                        TabBarItem::new(t!("tab_assistant")).icon(if is_android {
                            "android:ic_menu_help"
                        } else {
                            "sparkles"
                        }),
                        TabBarItem::new(t!("tab_alerts")).icon(if is_android {
                            "android:ic_popup_reminder"
                        } else {
                            "bell.badge"
                        }),
                    ]
                })
                .selected_index(store.active_tab)
                .on_change(move |idx: &u32| store.active_tab.set(*idx))
        },
    )
    .otherwise(move || desktop_tab_bar(store))
}

fn desktop_tab_bar(store: AppStore) -> impl IntoElement {
    let tab_btn = move |index: u32, test_id: &'static str, key: &'static str| {
        button()
            .test_id(test_id)
            .flex_1()
            .min_h(px(48.0))
            .items_center()
            .justify_center()
            .rounded_md()
            .transition_colors()
            .duration(FAST_MS)
            .bg(move || {
                if store.active_tab.get() == index {
                    theme().accent
                } else {
                    theme().card
                }
            })
            .on_press(move || store.active_tab.set(index))
            .child(
                text(move || t!(key))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || {
                        if store.active_tab.get() == index {
                            theme().primary
                        } else {
                            theme().muted_foreground
                        }
                    }),
            )
    };

    view()
        .flex_row()
        .gap_1()
        .px_2()
        .py_2()
        .border_t_1()
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .child(tab_btn(0, "nav-tab-decision", "tab_decision"))
        .child(tab_btn(1, "nav-tab-windows", "tab_windows"))
        .child(tab_btn(2, "nav-tab-assistant", "tab_assistant"))
        .child(tab_btn(3, "nav-tab-alerts", "tab_alerts"))
}
