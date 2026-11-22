use hackstem_core::{LocaleCode, Role, config};
use hackstem_providers::{AiConfig, AiProtocolKind};
use nsh_base::{ButtonElement, SheetEvent, button, sheet, theme};
use nsh_core::prelude::*;

use crate::state::{
    AppStore, LanguagePreference, WeatherProviderKind, ai_protocol_display_name, app_store,
    language_native_name,
};
use crate::ui::controls::{
    ButtonVariant, DisclosureTriggerStyle, app_button, collapsible_section, disclosure_trigger,
    grouped_card, list_divider, section_title, segmented_container, segmented_option,
    sheet_grabber, single_choice_chip, single_choice_group, single_choice_row, styled_input,
    styled_switch,
};
use crate::ui::icons::{Icon, dynamic_icon_view, icon_tile, icon_view};
use crate::ui::theme::{scrim_color, text_subtle};

pub fn settings_sheet() -> impl IntoElement {
    let store = app_store();
    sheet()
        .open(move || Some(store.settings_open.get()))
        .on_open_change(move |event: &SheetEvent| {
            if let SheetEvent::OpenChange(open, _) = event {
                store.settings_open.set(*open);
            }
        })
        .close_on_swipe(true)
        .accessibility_label(move || Some(t!("settings_title").into()))
        .popup_style(|style| {
            style
                .h(percentage(0.94))
                .bg(|| theme().background)
                .rounded_t(px(24.0))
        })
        .backdrop_style(|style| style.bg(scrim_color))
        .child(settings_content())
}

#[component]
fn SettingsContent() -> impl IntoElement {
    let store = app_store();
    view()
        .flex_1()
        .min_h(px(0.0))
        .px_safe_area()
        .pb_safe_area()
        .text_color(|| theme().foreground)
        .child(sheet_grabber())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .px(px(20.0))
                .pb_2()
                .flex_shrink_0()
                .child(
                    text(move || t!("settings_title"))
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(28.0))
                        .font_weight(FontWeight::BOLD),
                )
                .child(sheet_done(store.settings_open, "settings-close-btn")),
        )
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .test_id("settings-scroll")
                .child(
                    view()
                        .px_4()
                        .pt_1()
                        .pb(px(32.0))
                        .gap_1()
                        .child(language_section(store))
                        .child(role_section(store))
                        .child(ai_section(store))
                        .child(diagnostics_section(store)),
                ),
        )
}

pub(super) fn sheet_done(open: Signal<bool>, id: &'static str) -> ButtonElement {
    button()
        .test_id(id)
        .min_h(px(44.0))
        .min_w(px(44.0))
        .items_end()
        .justify_center()
        .rounded_md()
        .hover(|style| style.opacity(0.8))
        .active(|style| style.opacity(0.65))
        .focus_visible(|style| style.outline(px(2.0)).outline_color(|| theme().ring))
        .on_press(move || open.set(false))
        .child(
            text(move || t!("settings_close"))
                .text_size(px(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(|| theme().primary),
        )
}

fn settings_section(key: &'static str) -> View {
    view().child(
        view()
            .px_1()
            .pt(px(12.0))
            .pb(px(6.0))
            .child(section_title(move || t!(key))),
    )
}

fn language_section(store: AppStore) -> impl IntoElement {
    settings_section("settings_language")
        .child(
            single_choice_group(move || Some(t!("settings_language").into())).child(
                grouped_card(16.0)
                    .child(language_row(
                        store,
                        LanguagePreference::FollowSystem,
                        "lang-system",
                    ))
                    .child(list_divider())
                    .child(language_row(
                        store,
                        LanguagePreference::Manual(LocaleCode::En),
                        "lang-en",
                    ))
                    .child(list_divider())
                    .child(language_row(
                        store,
                        LanguagePreference::Manual(LocaleCode::De),
                        "lang-de",
                    ))
                    .child(list_divider())
                    .child(language_row(
                        store,
                        LanguagePreference::Manual(LocaleCode::Es),
                        "lang-es",
                    )),
            ),
        )
        .child(
            text(move || t!("settings_language_footnote"))
                .px_1()
                .pt_2()
                .text_xs()
                .text_color(text_subtle),
        )
}

fn language_row(store: AppStore, pref: LanguagePreference, id: &'static str) -> impl IntoElement {
    let follow_system = pref == LanguagePreference::FollowSystem;
    let selected = move || store.language_pref.get() == pref;
    single_choice_row(id, selected, move || store.set_language_preference(pref))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(
                    text(move || match pref {
                        LanguagePreference::FollowSystem => t!("settings_follow_system"),
                        LanguagePreference::Manual(code) => language_native_name(code).into(),
                    })
                    .text_base(),
                )
                .when(follow_system, |row| {
                    row.child(
                        text(move || {
                            t!(
                                "settings_device_language",
                                lang = store.system_language_display()
                            )
                        })
                        .text_xs()
                        .text_color(text_subtle),
                    )
                }),
        )
        .child(when(selected, || {
            icon_view(Icon::Check, 20.0, || theme().primary)
        }))
}

fn role_section(store: AppStore) -> impl IntoElement {
    settings_section("settings_role").child(
        grouped_card(16.0).p_2().child(
            segmented_container(move || Some(t!("settings_role").into()))
                .child(segmented_option(
                    move || t!("role_technician"),
                    "role-technician",
                    move || store.role.get() == Role::SiteTechnician,
                    move || store.select_role(Role::SiteTechnician),
                ))
                .child(segmented_option(
                    move || t!("role_manager"),
                    "role-manager",
                    move || store.role.get() == Role::SiteManager,
                    move || store.select_role(Role::SiteManager),
                )),
        ),
    )
}

fn ai_section(store: AppStore) -> impl IntoElement {
    let expanded = signal(false);
    settings_section("settings_ai_header").child(
        grouped_card(16.0).child(collapsible_section(
            expanded,
            view()
                .child(ai_summary_row(
                    "settings-ai-provider-row",
                    "settings_provider",
                    Icon::Sparkles,
                    expanded,
                    move || {
                        ai_protocol_display_name(
                            store.ai_config.with(|config| config.protocol),
                            store.locale.get(),
                        )
                    },
                ))
                .child(list_divider())
                .child(ai_summary_row(
                    "settings-ai-key-row",
                    "settings_api_key",
                    Icon::KeyRound,
                    expanded,
                    move || {
                        if store
                            .ai_config
                            .with(|config| config.api_key.trim().is_empty())
                        {
                            t!("settings_not_set")
                        } else {
                            t!("settings_configured")
                        }
                    },
                )),
            view().child(list_divider()).child(ai_configuration()),
        )),
    )
}

fn ai_summary_row(
    id: &'static str,
    label_key: &'static str,
    icon: Icon,
    expanded: Signal<bool>,
    value: impl IntoReactive<SharedString>,
) -> impl IntoElement {
    disclosure_trigger(
        expanded,
        id,
        move || Some(t!(label_key).into()),
        DisclosureTriggerStyle::SettingsRow,
        view()
            .flex_1()
            .flex_row()
            .items_center()
            .gap_3()
            .child(icon_tile(
                icon,
                16.0,
                30.0,
                8.0,
                || theme().accent,
                || theme().primary,
            ))
            .child(row_label(label_key))
            .child(
                text(value)
                    .text_size(px(15.0))
                    .text_color(|| theme().muted_foreground),
            )
            .child(drawer_chevron(expanded)),
    )
}

#[component]
fn AiConfiguration() -> impl IntoElement {
    let store = app_store();
    let config = store.ai_config.get_untracked();
    let protocol = signal(config.protocol);
    let base_url = signal(config.base_url);
    let api_key = signal(config.api_key);
    let model = signal(config.model);
    let saved = signal(false);
    let protocol_chip = move |label: &'static str, id, kind| {
        single_choice_chip(
            label,
            move || protocol.get() == kind,
            move || protocol.set(kind),
        )
        .min_h(px(44.0))
        .test_id(id)
    };

    view()
        .p_4()
        .gap_3()
        .child(section_title(move || t!("settings_ai_protocol")))
        .child(
            single_choice_group(move || Some(t!("settings_ai_protocol").into()))
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(protocol_chip(
                    "Offline",
                    "ai-proto-offline",
                    AiProtocolKind::Offline,
                ))
                .child(protocol_chip(
                    "OpenAI Chat",
                    "ai-proto-openai-chat",
                    AiProtocolKind::OpenAiChat,
                ))
                .child(protocol_chip(
                    "OpenAI Responses",
                    "ai-proto-openai-responses",
                    AiProtocolKind::OpenAiResponses,
                ))
                .child(protocol_chip(
                    "Anthropic",
                    "ai-proto-anthropic",
                    AiProtocolKind::Anthropic,
                ))
                .child(protocol_chip(
                    "Gemini",
                    "ai-proto-gemini",
                    AiProtocolKind::Gemini,
                )),
        )
        .child(ai_field("settings_ai_url", "ai-url-input", base_url, false))
        .child(ai_field("settings_ai_key", "ai-key-input", api_key, true))
        .child(ai_field(
            "settings_ai_model",
            "ai-model-input",
            model,
            false,
        ))
        .child(
            app_button(
                move || t!("settings_save_apply"),
                ButtonVariant::Primary,
                move || {
                    store.update_ai_config(AiConfig {
                        protocol: protocol.get_untracked(),
                        base_url: base_url.get_untracked().trim().to_owned(),
                        api_key: api_key.get_untracked().trim().to_owned(),
                        model: model.get_untracked().trim().to_owned(),
                        timeout_secs: store.ai_config.with_untracked(|config| config.timeout_secs),
                        reasoning_effort: store
                            .ai_config
                            .with_untracked(|config| config.reasoning_effort.clone()),
                    });
                    saved.set(true);
                },
            )
            .test_id("ai-save-btn"),
        )
        .child(when(
            move || {
                saved.get()
                    && store.ai_config.with(|config| {
                        protocol.get() == config.protocol
                            && base_url.with(|url| url.trim() == config.base_url)
                            && api_key.with(|key| key.trim() == config.api_key)
                            && model.with(|model| model.trim() == config.model)
                    })
            },
            || text(move || t!("settings_saved")).text_sm(),
        ))
        .child(
            app_button(
                move || t!("settings_test_ai"),
                ButtonVariant::Secondary,
                move || store.test_ai_connection(),
            )
            .test_id("ai-test-btn"),
        )
        .child(when(
            move || store.ai_test_status.with(|status| !status.is_empty()),
            move || {
                text(store.ai_test_status)
                    .test_id("ai-test-status")
                    .text_sm()
                    .text_color(|| theme().muted_foreground)
            },
        ))
}

fn ai_field(
    key: &'static str,
    id: &'static str,
    value: Signal<String>,
    masked: bool,
) -> impl IntoElement {
    view().gap_1().child(section_title(move || t!(key))).child(
        styled_input(move || t!(key), value)
            .test_id(id)
            .label(move || t!(key))
            .masked(masked),
    )
}

fn diagnostics_section(store: AppStore) -> impl IntoElement {
    let notification_requested = signal(false);
    let weather_expanded = signal(false);
    settings_section("settings_demo_diagnostics")
        .child(
            grouped_card(16.0)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .min_h(px(46.0))
                        .child(diagnostic_icon(Icon::WifiOff))
                        .child(row_label("settings_offline_toggle"))
                        .child(
                            styled_switch("", store.offline_mode, move |value| {
                                store.toggle_offline(value)
                            })
                            .gap_0()
                            .test_id("settings-offline-switch")
                            .accessibility_label(move || {
                                Some(t!("settings_offline_toggle").into())
                            }),
                        ),
                )
                .child(list_divider())
                .child(
                    row_button("settings-test-notif-btn")
                        .disabled(move || {
                            notification_requested.get()
                                && store.notif_status.with(|status| status.is_empty())
                        })
                        .on_press(move || {
                            notification_requested.set(true);
                            store.notif_status.set(SharedString::default());
                            store.send_test_notification();
                        })
                        .child(diagnostic_icon(Icon::BellRing))
                        .child(row_label("alerts_trigger_notif"))
                        .child(icon_view(Icon::ChevronRight, 16.0, text_subtle)),
                )
                .child(when(notification_requested, move || {
                    text(move || {
                        store.notif_status.with(|status| {
                            if status.is_empty() {
                                "Sending test notification…"
                            } else if status.ends_with("Dispatched: true") {
                                "Test notification sent"
                            } else {
                                "Test notification could not be sent"
                            }
                        })
                    })
                    .test_id("settings-notif-status")
                    .px_4()
                    .pb_2()
                    .text_xs()
                    .text_color(text_subtle)
                }))
                .child(list_divider())
                .child(
                    view()
                        .test_id("settings-offline-cache-row")
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .min_h(px(46.0))
                        .child(diagnostic_icon(Icon::Database))
                        .child(row_label("settings_offline_cache"))
                        .child(
                            text(move || {
                                let horizon = store
                                    .cache_status
                                    .with(|cache| cache.remaining_horizon_hours);
                                let kb = store.cache_bytes.get() as f64 / 1024.0;
                                format!("{horizon} h · {kb:.0} KB")
                            })
                            .text_size(px(15.0))
                            .text_color(|| theme().muted_foreground)
                            .tabular_nums(),
                        ),
                ),
        )
        .child(collapsible_section(
            weather_expanded,
            disclosure_trigger(
                weather_expanded,
                "settings-weather-source-btn",
                move || Some(t!("settings_weather_source").into()),
                DisclosureTriggerStyle::WeatherSource,
                view()
                    .flex_1()
                    .flex_row()
                    .items_start()
                    .gap_1()
                    .child(
                        text(move || {
                            let provider = weather_display_name(store.weather_provider.get());
                            format!("FieldSafety 0.1 · Weather: {provider}")
                        })
                        .min_w(px(0.0))
                        .text_xs()
                        .text_color(text_subtle),
                    )
                    .child(drawer_chevron(weather_expanded)),
            ),
            weather_options(store),
        ))
}

fn weather_options(store: AppStore) -> impl IntoElement {
    let provider_chip = move |label, id, kind| {
        let selected = move || store.weather_provider.get() == kind;
        single_choice_chip(label, selected, move || store.set_weather_provider(kind))
            .min_h(px(44.0))
            .test_id(id)
    };
    grouped_card(16.0)
        .p_4()
        .gap_2()
        .child(section_title(move || t!("settings_weather_source")))
        .child(
            single_choice_group(move || Some(t!("settings_weather_source").into()))
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(provider_chip(
                    "Fixture",
                    "provider-fixture",
                    WeatherProviderKind::Fixture,
                ))
                .child(provider_chip(
                    "Open-Meteo",
                    "provider-open-meteo",
                    WeatherProviderKind::OpenMeteo,
                ))
                .child(provider_chip(
                    "MyWeather&Energy",
                    "provider-mwe",
                    WeatherProviderKind::MyWeatherEnergy,
                )),
        )
        .child(when(
            move || store.weather_provider.get() == WeatherProviderKind::MyWeatherEnergy,
            move || mwe_configuration(store),
        ))
        .child(when(
            move || store.config_import_status.with(|status| !status.is_empty()),
            move || {
                text(store.config_import_status)
                    .test_id("config-import-status")
                    .px_1()
                    .pt_2()
                    .text_sm()
                    .text_color(|| theme().muted_foreground)
            },
        ))
}

fn mwe_configuration(store: AppStore) -> impl IntoElement {
    let config = store.mwe_config.get_untracked();
    let endpoint = signal(config.endpoint);
    let auth_value = signal(config.auth_value);
    let mappings = signal(config.variables.format_mapping_lines());
    let tasks_toml = store
        .tasks_config
        .with_untracked(|tasks| toml::to_string_pretty(tasks).unwrap_or_default());
    let thresholds = signal(tasks_toml);
    let mwe_status = signal(String::new());
    let tasks_status = signal(String::new());

    view()
        .pt_3()
        .gap_3()
        .child(section_title(move || t!("settings_mwe_config")))
        .child(field_with_value(
            "settings_mwe_endpoint",
            "mwe-endpoint-input",
            endpoint,
            false,
        ))
        .child(field_with_value(
            "settings_mwe_auth",
            "mwe-auth-input",
            auth_value,
            true,
        ))
        .child(multiline_field(
            "settings_mwe_variables",
            "mwe-variables-input",
            mappings,
            120.0,
        ))
        .child(
            app_button(
                move || t!("settings_save_apply"),
                ButtonVariant::Primary,
                move || {
                    let mut next = store.mwe_config.get_untracked();
                    next.endpoint = endpoint.get_untracked().trim().to_owned();
                    next.auth_value = auth_value.get_untracked();
                    let parsed = config::MyWeatherEnergyVariables::parse_mapping_lines(
                        &mappings.get_untracked(),
                    );
                    match parsed {
                        Ok(variables) if !next.endpoint.is_empty() => {
                            next.variables = variables;
                            store.update_mwe_config(next);
                            mwe_status.set(t!("settings_saved").to_string());
                        }
                        Ok(_) => mwe_status.set(t!("settings_mwe_endpoint_required").to_string()),
                        Err(error) => mwe_status.set(error.to_string()),
                    }
                },
            )
            .test_id("mwe-save-btn"),
        )
        .child(
            text(move || mwe_status.get())
                .test_id("mwe-save-status")
                .text_sm()
                .text_color(|| theme().muted_foreground),
        )
        .child(section_title(move || t!("settings_thresholds_config")))
        .child(multiline_field(
            "settings_thresholds_toml",
            "thresholds-toml-input",
            thresholds,
            180.0,
        ))
        .child(
            app_button(
                move || t!("settings_apply_thresholds"),
                ButtonVariant::Secondary,
                move || match config::parse_tasks_config(&thresholds.get_untracked()) {
                    Ok(next) => {
                        store.update_tasks_config(next);
                        tasks_status.set(t!("settings_saved").to_string());
                    }
                    Err(error) => tasks_status.set(error.to_string()),
                },
            )
            .test_id("thresholds-save-btn"),
        )
        .child(
            text(move || tasks_status.get())
                .test_id("thresholds-save-status")
                .text_sm()
                .text_color(|| theme().muted_foreground),
        )
}

fn field_with_value(
    key: &'static str,
    id: &'static str,
    value: Signal<String>,
    masked: bool,
) -> impl IntoElement {
    view().gap_1().child(section_title(move || t!(key))).child(
        styled_input(move || t!(key), value)
            .test_id(id)
            .label(move || t!(key))
            .masked(masked),
    )
}

fn multiline_field(
    key: &'static str,
    id: &'static str,
    value: Signal<String>,
    height: f32,
) -> impl IntoElement {
    view().gap_1().child(section_title(move || t!(key))).child(
        styled_input(move || t!(key), value)
            .test_id(id)
            .label(move || t!(key))
            .multiline(true)
            .min_h(px(height)),
    )
}

fn weather_display_name(kind: WeatherProviderKind) -> &'static str {
    match kind {
        WeatherProviderKind::Fixture => "Hardegsen fixture",
        WeatherProviderKind::OpenMeteo => "Open-Meteo ICON-D2",
        WeatherProviderKind::MyWeatherEnergy => "MyWeather&Energy",
    }
}

fn row_button(id: &'static str) -> ButtonElement {
    button()
        .test_id(id)
        .flex_row()
        .items_center()
        .gap_3()
        .min_h(px(46.0))
        .px_4()
        .py_2()
        .hover(|style| style.bg(|| theme().muted))
        .active(|style| style.bg(|| theme().accent))
        .focus_visible(|style| style.bg(|| theme().accent))
}

fn row_label(key: &'static str) -> Text {
    text(move || t!(key)).flex_1().min_w(px(0.0)).text_base()
}

fn diagnostic_icon(icon: Icon) -> View {
    icon_tile(
        icon,
        16.0,
        30.0,
        8.0,
        || theme().muted,
        || theme().muted_foreground,
    )
}

fn drawer_chevron(expanded: Signal<bool>) -> impl IntoElement {
    dynamic_icon_view(
        move || {
            if expanded.get() {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            }
        },
        16.0,
        text_subtle,
    )
}
