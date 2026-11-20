use hackstem_core::{LocaleCode, Role};
use nsh_base::theme;
use nsh_core::prelude::*;

use crate::state::{AppStore, app_store};
use crate::ui::controls::{ButtonVariant, app_button, chip_button};
use crate::ui::motion::FAST_MS;
use crate::ui::theme::{go_tone, neutral_tone};

pub fn site_picker_sheet() -> impl IntoElement {
    view().hidden()
}

pub fn top_bar() -> impl IntoElement {
    let store = app_store();
    view()
        .test_id("top-bar")
        .px_4()
        .py_2()
        .gap_2()
        .border_b_1()
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_1()
                .child(
                    app_button(
                        move || {
                            let site = store.current_site();
                            format!(
                                "{} · {:.2}°{}, {:.2}°{}",
                                site.name,
                                site.lat.abs(),
                                if site.lat < 0.0 { "S" } else { "N" },
                                site.lon.abs(),
                                if site.lon < 0.0 { "W" } else { "E" },
                            )
                        },
                        ButtonVariant::Ghost,
                        move || {
                            let current = store.site_id.get_untracked();
                            let next = store.sites.with_untracked(|sites| {
                                let index = sites.iter().position(|site| site.id == current)?;
                                sites
                                    .get((index + 1) % sites.len())
                                    .map(|site| site.id.clone())
                            });
                            if let Some(next) = next {
                                store.select_site(next);
                            }
                        },
                    )
                    .test_id("site-cycle-btn")
                    .accessibility_label(move || {
                        let site = store.current_site();
                        Some(format!("{} · {:.2}, {:.2}", site.name, site.lat, site.lon).into())
                    })
                    .flex_1()
                    .min_w(px(0.0))
                    .px_2()
                    .tabular_nums(),
                )
                .child(
                    app_button("≡", ButtonVariant::Ghost, move || {
                        store.settings_open.set(true);
                    })
                    .test_id("open-settings-btn")
                    .accessibility_label(move || Some(t!("settings_title").into()))
                    .w_12()
                    .px_0(),
                )
                .child(
                    app_button("↻", ButtonVariant::Secondary, move || {
                        store.refresh_forecast();
                    })
                    .test_id("refresh-btn")
                    .accessibility_label(move || Some(t!("refresh").into()))
                    .disabled(move || store.loading_forecast.get())
                    .w_12()
                    .px_0(),
                ),
        )
        .child(
            scroll()
                .horizontal()
                .scrollbar(false)
                .h_12()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                .child(
                    view()
                        .flex_row()
                        .gap_1()
                        .child(role_chip(
                            store,
                            Role::SiteTechnician,
                            "role-technician",
                            "role_technician",
                        ))
                        .child(role_chip(
                            store,
                            Role::SiteManager,
                            "role-manager",
                            "role_manager",
                        )),
                )
                .child(
                    app_button(
                        move || {
                            if store.offline_mode.get() {
                                if store
                                    .cache_status
                                    .with(|cache| cache.remaining_horizon_hours == 0)
                                {
                                    t!("net_sms")
                                } else {
                                    t!("net_offline")
                                }
                            } else {
                                t!("net_online")
                            }
                        },
                        ButtonVariant::Ghost,
                        move || store.toggle_offline(!store.offline_mode.get_untracked()),
                    )
                    .test_id("net-status-pill")
                    .accessibility_label(move || Some(t!("settings_offline_toggle").into()))
                    .selected(store.offline_mode)
                    .rounded_full()
                    .bg(move || {
                        if store.offline_mode.get() {
                            neutral_tone().surface
                        } else {
                            go_tone().surface
                        }
                    })
                    .transition_colors()
                    .duration(move || if reduce_motion() { 0.0 } else { FAST_MS }),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_1()
                        .child(locale_chip(
                            store,
                            LocaleCode::En,
                            "EN",
                            "English",
                            "lang-en",
                        ))
                        .child(locale_chip(
                            store,
                            LocaleCode::De,
                            "DE",
                            "Deutsch",
                            "lang-de",
                        ))
                        .child(locale_chip(
                            store,
                            LocaleCode::Es,
                            "ES",
                            "Español",
                            "lang-es",
                        )),
                )),
        )
        .child(when(
            move || store.loading_forecast.get() || store.status_notice.with(Option::is_some),
            move || {
                text(move || {
                    if store.loading_forecast.get() {
                        t!("loading")
                    } else {
                        store.status_notice.get().unwrap_or_default().to_string()
                    }
                })
                .test_id("status-notice")
                .text_sm()
                .text_color(move || theme().muted_foreground)
            },
        ))
}

fn role_chip(store: AppStore, role: Role, id: &'static str, key: &'static str) -> impl IntoElement {
    chip_button(
        move || t!(key),
        move || store.role.get() == role,
        move || store.select_role(role),
    )
    .test_id(id)
    .accessibility_label(move || Some(t!(key).into()))
    .min_h(px(44.0))
    .selected(move || store.role.get() == role)
    .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
}

fn locale_chip(
    store: AppStore,
    code: LocaleCode,
    label: &'static str,
    name: &'static str,
    id: &'static str,
) -> impl IntoElement {
    chip_button(
        label,
        move || store.locale.get() == code,
        move || store.set_locale_code(code),
    )
    .test_id(id)
    .accessibility_label(name)
    .min_w(px(44.0))
    .min_h(px(44.0))
    .selected(move || store.locale.get() == code)
    .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
}
