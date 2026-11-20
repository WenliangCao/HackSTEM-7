use hackstem_providers::{AiConfig, AiProtocolKind};
use nsh_base::{SheetEvent, sheet, theme};
use nsh_core::prelude::*;

use crate::state::{WeatherProviderKind, app_store};
use crate::ui::controls::{
    ButtonVariant, app_button, chip_button, section_title, styled_input, styled_switch,
    surface_card,
};

pub fn settings_sheet() -> impl IntoElement {
    let store = app_store();
    sheet()
        .open(move || Some(store.settings_open.get()))
        .on_open_change(move |event: &SheetEvent| {
            if let SheetEvent::OpenChange(open, _) = event {
                store.settings_open.set(*open);
            }
        })
        .accessibility_label(move || Some(t!("settings_title").into()))
        .popup_style(|style| {
            style
                .h(percentage(0.94))
                .bg(move || theme().card)
                .rounded_t(move || theme().radius)
        })
        .backdrop_style(|style| style.bg(move || theme().foreground.opacity(0.24)))
        .child(settings_content())
}

#[component]
fn SettingsContent() -> impl IntoElement {
    let store = app_store();
    let protocol = signal(store.ai_config.with_untracked(|config| config.protocol));
    let base_url = signal(
        store
            .ai_config
            .with_untracked(|config| config.base_url.clone()),
    );
    let api_key = signal(
        store
            .ai_config
            .with_untracked(|config| config.api_key.clone()),
    );
    let model = signal(
        store
            .ai_config
            .with_untracked(|config| config.model.clone()),
    );
    let site_name = signal(store.current_site_untracked().name);
    let latitude = signal(store.current_site_untracked().lat.to_string());
    let longitude = signal(store.current_site_untracked().lon.to_string());
    let timezone = signal(store.current_site_untracked().timezone);
    let coordinate_status = signal(String::new());
    let config_saved = signal(false);
    let provider_chip = move |label: &'static str, id: &'static str, kind| {
        chip_button(
            label,
            move || store.weather_provider.get() == kind,
            move || store.set_weather_provider(kind),
        )
        .min_h(px(44.0))
        .test_id(id)
        .accessibility_label(Some(label.into()))
        .selected(move || store.weather_provider.get() == kind)
    };
    let protocol_chip = move |label: &'static str, id: &'static str, kind| {
        chip_button(
            label,
            move || protocol.get() == kind,
            move || {
                protocol.set(kind);
                config_saved.set(false);
            },
        )
        .min_h(px(44.0))
        .test_id(id)
        .accessibility_label(Some(label.into()))
        .selected(move || protocol.get() == kind)
    };

    view().flex_1().min_h(px(0.0)).p_safe_area().text_color(move || theme().foreground)
        .child(view().flex_row().items_center().gap_3().p_4().flex_shrink_0()
            .child(text(move || t!("settings_title")).text_lg().font_weight(FontWeight::BOLD).flex_1())
            .child(app_button(move || t!("settings_close"), ButtonVariant::Ghost, move || store.settings_open.set(false))
                .test_id("settings-close-btn").accessibility_label(move || Some(t!("settings_close").into()))))
        .child(scroll().flex_1().min_h(px(0.0)).test_id("settings-scroll").child(view().p_4().gap_4()
            .child(surface_card()
                .child(section_title("Demo Connectivity"))
                .child(styled_switch(move || t!("settings_offline_toggle"), store.offline_mode, move |value| store.toggle_offline(value))
                    .test_id("settings-offline-switch").accessibility_label(move || Some(t!("settings_offline_toggle").into()))))
            .child(surface_card()
                .child(section_title(move || t!("settings_weather_source")))
                .child(view().flex_row().flex_wrap().gap_2()
                    .child(provider_chip("Fixture (Hardegsen Demo)", "provider-fixture", WeatherProviderKind::Fixture))
                    .child(provider_chip("Open-Meteo (Live)", "provider-open-meteo", WeatherProviderKind::OpenMeteo))
                    .child(provider_chip("MyWeather&Energy (Hackathon)", "provider-mwe", WeatherProviderKind::MyWeatherEnergy))))
            .child(surface_card()
                .child(section_title(move || t!("settings_ai_section")))
                .child(section_title(move || t!("settings_ai_protocol")))
                .child(view().flex_row().flex_wrap().gap_2()
                    .child(protocol_chip("Offline", "ai-proto-offline", AiProtocolKind::Offline))
                    .child(protocol_chip("OpenAI Chat", "ai-proto-openai-chat", AiProtocolKind::OpenAiChat))
                    .child(protocol_chip("OpenAI Responses", "ai-proto-openai-responses", AiProtocolKind::OpenAiResponses))
                    .child(protocol_chip("Anthropic", "ai-proto-anthropic", AiProtocolKind::Anthropic))
                    .child(protocol_chip("Gemini", "ai-proto-gemini", AiProtocolKind::Gemini)))
                .child(view().gap_1()
                    .child(section_title(move || t!("settings_ai_url")))
                    .child(styled_input(move || t!("settings_ai_url"), base_url).test_id("ai-url-input").label(move || t!("settings_ai_url"))))
                .child(view().gap_1()
                    .child(section_title(move || t!("settings_ai_key")))
                    .child(styled_input(move || t!("settings_ai_key"), api_key).masked(true).test_id("ai-key-input").label(move || t!("settings_ai_key"))))
                .child(view().gap_1()
                    .child(section_title(move || t!("settings_ai_model")))
                    .child(styled_input(move || t!("settings_ai_model"), model).test_id("ai-model-input").label(move || t!("settings_ai_model"))))
                .child(app_button("Save / Apply", ButtonVariant::Primary, move || {
                    store.update_ai_config(AiConfig {
                        protocol: protocol.get_untracked(),
                        base_url: base_url.get_untracked().trim().to_owned(),
                        api_key: api_key.get_untracked().trim().to_owned(),
                        model: model.get_untracked().trim().to_owned(),
                        timeout_secs: store.ai_config.with_untracked(|config| config.timeout_secs),
                    });
                    config_saved.set(true);
                }).test_id("ai-save-btn").accessibility_label(Some("Save AI configuration".into())))
                .child(when(move || config_saved.get(), || text("AI configuration saved").text_sm()))
                .child(app_button(move || t!("settings_test_ai"), ButtonVariant::Secondary, move || store.test_ai_connection())
                    .test_id("ai-test-btn").accessibility_label(move || Some(t!("settings_test_ai").into())))
                .child(when(move || store.ai_test_status.with(|status| !status.is_empty()), move || {
                    text(move || store.ai_test_status.get()).test_id("ai-test-status").text_sm()
                })))
            .child(surface_card()
                .child(section_title(move || t!("settings_custom_coords")))
                .child(coordinate_field("Site Name", "custom-site-name-input", site_name))
                .child(coordinate_field("Latitude", "custom-site-lat-input", latitude))
                .child(coordinate_field("Longitude", "custom-site-lon-input", longitude))
                .child(coordinate_field("Timezone", "custom-site-timezone-input", timezone))
                .child(app_button(move || t!("settings_apply_coords"), ButtonVariant::Primary, move || {
                    let lat = latitude.get_untracked().trim().parse::<f64>();
                    let lon = longitude.get_untracked().trim().parse::<f64>();
                    match (lat, lon) {
                        (Ok(lat), Ok(lon)) if lat.is_finite() && lon.is_finite() && (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) => {
                            store.apply_custom_coordinates(site_name.get_untracked(), lat, lon, timezone.get_untracked());
                            coordinate_status.set(format!("Coordinates applied: {} ({lat:.4}, {lon:.4}) · {}", store.current_site_untracked().name, store.current_site_untracked().timezone));
                        }
                        _ => coordinate_status.set("Enter a valid latitude (−90 to 90) and longitude (−180 to 180).".to_owned()),
                    }
                }).test_id("custom-site-apply-btn").accessibility_label(move || Some(t!("settings_apply_coords").into())))
                .child(when(move || coordinate_status.with(|status| !status.is_empty()), move || {
                    text(move || coordinate_status.get()).test_id("custom-site-status").text_sm()
                })))
        ))
}

fn coordinate_field(
    label: &'static str,
    id: &'static str,
    value: Signal<String>,
) -> impl IntoElement {
    view()
        .gap_1()
        .child(section_title(label))
        .child(styled_input(label, value).test_id(id).label(label))
}
