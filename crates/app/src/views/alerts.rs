use hackstem_core::{AlertChannel, AlertSeverity, ScheduledAlert};
use nsh_base::theme;
use nsh_core::prelude::*;

use crate::state::{SmsOutboxEntry, app_store};
use crate::ui::controls::{
    ButtonVariant, app_button, empty_state, section_title, status_badge, surface_card,
};
use crate::ui::motion::enter_fade_down;
use crate::ui::theme::{caution_tone, go_tone, nogo_tone, offline_tone};

pub fn alerts_view() -> impl IntoElement {
    let store = app_store();
    let timeline = computed(move || {
        let role = store.role.get();
        store.alerts_timeline.with(|alerts| {
            alerts
                .iter()
                .filter(|alert| {
                    alert.role == role
                        && matches!(
                            alert.channel,
                            AlertChannel::InApp | AlertChannel::PreArmedOffline
                        )
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    scroll().flex_1().test_id("alerts-scroll").child(
        view()
            .p_4()
            .gap_4()
            .child(
                text(move || t!("alerts_title"))
                    .text_lg()
                    .font_weight(FontWeight::BOLD),
            )
            .child(
                surface_card()
                    .child(section_title(move || t!("alerts_cache_panel")))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .child(status_badge(
                                move || {
                                    if store.offline_mode.get() {
                                        t!("net_offline")
                                    } else {
                                        t!("net_online")
                                    }
                                },
                                move || {
                                    if store.offline_mode.get() {
                                        offline_tone()
                                    } else {
                                        go_tone()
                                    }
                                },
                            ))
                            .child(status_badge(
                                move || {
                                    if store.cache_status.get().is_stale {
                                        "Stale forecast"
                                    } else {
                                        "Fresh forecast"
                                    }
                                },
                                move || {
                                    if store.cache_status.get().is_stale {
                                        caution_tone()
                                    } else {
                                        go_tone()
                                    }
                                },
                            )),
                    )
                    .child(
                        text(move || {
                            format!("Cache age: {:.1} h", store.cache_status.get().age_hours)
                        })
                        .tabular_nums(),
                    )
                    .child(
                        text(move || {
                            format!(
                                "Remaining offline evaluation horizon: {} h",
                                store.cache_status.get().remaining_horizon_hours
                            )
                        })
                        .test_id("alerts-cache-horizon")
                        .tabular_nums(),
                    )
                    .child(
                        text(move || {
                            let bytes = store.cache_bytes.get();
                            format!(
                                "Serialized cache: {:.1} KB ({bytes} bytes)",
                                bytes as f64 / 1024.0
                            )
                        })
                        .test_id("alerts-cache-bytes")
                        .tabular_nums(),
                    )
                    .child(
                        app_button(
                            move || t!("alerts_trigger_notif"),
                            ButtonVariant::Secondary,
                            move || store.send_test_notification(),
                        )
                        .test_id("alerts-test-notif-btn")
                        .accessibility_label(move || Some(t!("alerts_trigger_notif").into())),
                    )
                    .child(when(
                        move || store.notif_status.with(|status| !status.is_empty()),
                        move || {
                            text(move || store.notif_status.get())
                                .test_id("alerts-notif-status")
                                .text_sm()
                        },
                    )),
            )
            .child(
                surface_card()
                    .child(section_title(move || t!("alerts_pre_armed")))
                    .child(when(
                        move || timeline.with(Vec::is_empty),
                        || empty_state(move || t!("alerts_none")),
                    ))
                    .child(each(
                        timeline,
                        |alert: &ScheduledAlert| alert.id.clone(),
                        move |alert, _| {
                            let entrance = enter_fade_down();
                            view()
                                .gap_2()
                                .py_2()
                                .bind_motion(&entrance)
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            text(move || {
                                                alert.with(|alert| {
                                                    alert.trigger_at.format("%H:%M").to_string()
                                                })
                                            })
                                            .tabular_nums(),
                                        )
                                        .child(status_badge(
                                            move || {
                                                alert.with(|alert| match alert.severity {
                                                    AlertSeverity::Critical => "Critical",
                                                    AlertSeverity::Warning => "Warning",
                                                    AlertSeverity::Info => "Info",
                                                })
                                            },
                                            move || {
                                                alert.with(|alert| match alert.severity {
                                                    AlertSeverity::Critical => nogo_tone(),
                                                    AlertSeverity::Warning => caution_tone(),
                                                    AlertSeverity::Info => go_tone(),
                                                })
                                            },
                                        )),
                                )
                                .child(
                                    text(move || {
                                        alert.with(|alert| match alert.channel {
                                            AlertChannel::InApp => "InApp",
                                            AlertChannel::PreArmedOffline => "PreArmedOffline",
                                            AlertChannel::SiteAlertServiceSms => {
                                                "SiteAlertServiceSms"
                                            }
                                        })
                                    })
                                    .text_sm()
                                    .text_color(move || theme().muted_foreground),
                                )
                                .child(
                                    text(move || alert.with(|alert| alert.headline.clone()))
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(
                                    text(move || alert.with(|alert| alert.detail.clone()))
                                        .text_base(),
                                )
                                .child(when(
                                    move || store.offline_mode.get(),
                                    move || {
                                        text(move || {
                                            format!(
                                                "Based on cached forecast · {:.1} h old",
                                                store.cache_status.get().age_hours
                                            )
                                        })
                                        .text_sm()
                                        .text_color(move || offline_tone().on_surface)
                                    },
                                ))
                        },
                    )),
            )
            .child(
                surface_card()
                    .child(section_title(move || t!("alerts_sms_service")))
                    .child(text(move || t!("alerts_sms_note")).text_base())
                    .child(
                        view()
                            .p_3()
                            .gap_2()
                            .rounded(move || theme().radius)
                            .bg(move || theme().muted)
                            .child(
                                text(move || store.sms_preview.get())
                                    .test_id("alerts-sms-preview")
                                    .text_base(),
                            )
                            .child(
                                text(move || {
                                    format!(
                                        "{}/160 chars",
                                        store.sms_preview.with(|text| text.chars().count())
                                    )
                                })
                                .test_id("alerts-sms-char-count")
                                .text_sm()
                                .tabular_nums(),
                            ),
                    )
                    .child(
                        app_button(
                            move || t!("alerts_send_sms"),
                            ButtonVariant::Primary,
                            move || store.simulate_emergency_sms(),
                        )
                        .test_id("alerts-sim-sms-btn")
                        .accessibility_label(move || Some(t!("alerts_send_sms").into())),
                    )
                    .child(section_title("Simulated broadcast outbox"))
                    .child(when(
                        move || store.sms_outbox.with(Vec::is_empty),
                        || empty_state("No simulated broadcasts yet."),
                    ))
                    .child(each(
                        store.sms_outbox,
                        |entry: &SmsOutboxEntry| entry.id,
                        |entry, _| {
                            let entrance = enter_fade_down();
                            view()
                                .gap_2()
                                .py_2()
                                .bind_motion(&entrance)
                                .child(
                                    text(move || {
                                        entry.with(|entry| {
                                            format!(
                                                "Simulated dispatch · {}",
                                                entry.timestamp_label
                                            )
                                        })
                                    })
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(
                                    text(move || entry.with(|entry| entry.payload.clone()))
                                        .text_base(),
                                )
                                .child(
                                    text(move || {
                                        entry
                                            .with(|entry| format!("{}/160 chars", entry.char_count))
                                    })
                                    .text_sm()
                                    .tabular_nums(),
                                )
                        },
                    )),
            ),
    )
}
