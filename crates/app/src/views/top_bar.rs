use hackstem_core::CacheStatus;
use hackstem_core::Site;
use nsh_base::{SheetEvent, button, sheet, theme};
use nsh_core::prelude::*;

use crate::state::{AppStore, ForecastSource, app_store};
use crate::ui::controls::{
    ButtonVariant, app_button, grouped_card, list_divider, section_title, sheet_grabber,
    styled_input,
};
use crate::ui::icons::{Icon, icon_view};
use crate::ui::motion::{FAST_MS, enter_fade_down};
use crate::ui::theme::{go_tone, scrim_color, text_subtle};

pub fn top_bar() -> impl IntoElement {
    let store = app_store();
    view()
        .test_id("top-bar")
        .flex_shrink_0()
        .bg(|| theme().background)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .px(px(20.0))
                .pt(px(4.0))
                .pb(px(12.0))
                .child(site_picker_button(store))
                .child(
                    button()
                        .test_id("open-settings-btn")
                        .accessibility_label(move || Some(t!("settings_title").into()))
                        .size(px(44.0))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(|| theme().card)
                        .border_1()
                        .border_color(|| theme().border)
                        .hover(|style| style.bg(|| theme().muted))
                        .active(|style| style.bg(|| theme().accent))
                        .focus_visible(|style| {
                            style.outline(px(2.0)).outline_color(|| theme().ring)
                        })
                        .on_press(move || store.settings_open.set(true))
                        .child(icon_view(Icon::Settings, 20.0, || theme().foreground)),
                ),
        )
        .child(when(store.offline_mode, move || {
            view().px_4().pb_2().child(offline_banner(store))
        }))
}

/// The padded column a scrolling tab page lays its sections in, with room
/// at the bottom for the floating iOS tab bar.
pub fn tab_page_content(store: AppStore) -> View {
    view()
        .p_4()
        .pb(move || px(16.0 + store.tab_bar_height.get()))
        .gap_4()
}

/// A fetch problem or fallback the user should know about.
pub fn status_notice_text(store: AppStore) -> Text {
    text(move || store.status_notice.get().unwrap_or_default().to_string())
        .test_id("forecast-status-notice")
        .text_xs()
        .text_color(|| theme().muted_foreground)
}

fn status_dot(store: AppStore) -> View {
    view()
        .size(px(7.0))
        .flex_shrink_0()
        .rounded_full()
        .when(!reduce_motion(), |dot| {
            dot.transition_colors().duration(FAST_MS)
        })
        .bg(move || {
            if store.using_cached_forecast()
                || store.forecast_source.get() == ForecastSource::Fixture
            {
                text_subtle()
            } else {
                go_tone().solid
            }
        })
}

fn site_picker_button(store: AppStore) -> impl IntoElement {
    button()
        .test_id("site-picker-btn")
        .accessibility_label(move || {
            Some(
                format!(
                    "{} · {} · {}",
                    store.current_site().name,
                    store.forecast_source_label(),
                    forecast_update_summary(store),
                )
                .into(),
            )
        })
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(44.0))
        .justify_center()
        .gap(px(3.0))
        .rounded_md()
        .hover(|style| style.bg(|| theme().muted))
        .active(|style| style.bg(|| theme().accent))
        .focus_visible(|style| style.outline(px(2.0)).outline_color(|| theme().ring))
        .on_press(move || store.site_sheet_open.set(true))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_1()
                .child(
                    text(move || store.current_site().name)
                        .min_w(px(0.0))
                        .truncate()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .text_color(|| theme().foreground),
                )
                .child(icon_view(Icon::ChevronDown, 18.0, || {
                    theme().muted_foreground
                })),
        )
        .child(dynamic(move || {
            text(store.forecast_source_label())
                .test_id("forecast-source-label")
                .text_xs()
                .min_w(px(0.0))
                .truncate()
                .text_color(|| theme().muted_foreground)
                .when(!reduce_motion(), |label| {
                    label.bind_motion(&enter_fade_up(FAST_MS))
                })
        }))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(status_dot(store))
                .child(
                    text(move || forecast_update_summary(store))
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .text_color(|| theme().muted_foreground)
                        .tabular_nums(),
                ),
        )
}

fn forecast_update_summary(store: AppStore) -> String {
    let time = store.updated_at_label();
    if store.offline_mode.get() || store.using_cached_forecast() {
        t!("header_offline_data", time = time)
    } else if store.forecast_source.get() == ForecastSource::Fixture {
        t!("header_demo_data", time = time)
    } else {
        t!("header_online_updated", time = time)
    }
}

fn enter_fade_up(duration_ms: f32) -> Motion {
    motion().entering(
        MotionSpec::new(KeyframeTiming::new(duration_ms))
            .values(MotionChannel::Opacity, [0.0, 1.0])
            .track(
                MotionChannel::TranslateY,
                [
                    Keyframe::at(0.0, 8.0).ease(Easing::EaseOut),
                    Keyframe::at(1.0, 0.0),
                ],
            ),
    )
}

fn offline_banner(store: AppStore) -> impl IntoElement {
    view()
        .test_id("offline-banner")
        .when(!reduce_motion(), |banner| {
            banner.bind_motion(&enter_fade_down())
        })
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .px(px(14.0))
        .py(px(10.0))
        .rounded(px(12.0))
        .bg(|| theme().muted)
        .child(icon_view(Icon::CloudOff, 16.0, || theme().muted_foreground))
        .child(
            text(move || {
                if store.forecast_source.get() == ForecastSource::Fixture {
                    return t!("header_offline_demo");
                }
                match offline_banner_copy(store.cache_status.get()) {
                    OfflineBannerCopy::Valid(hours) => {
                        t!("offline_banner_valid", hours = hours.to_string())
                    }
                    OfflineBannerCopy::Expired => t!("offline_banner_expired"),
                }
            })
            .flex_1()
            .min_w(px(0.0))
            .text_size(px(13.0))
            .text_color(|| theme().foreground)
            .tabular_nums(),
        )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OfflineBannerCopy {
    Valid(usize),
    Expired,
}

fn offline_banner_copy(cache: CacheStatus) -> OfflineBannerCopy {
    if !cache.is_stale && cache.remaining_horizon_hours > 0 {
        OfflineBannerCopy::Valid(cache.remaining_horizon_hours)
    } else {
        OfflineBannerCopy::Expired
    }
}

pub fn site_picker_sheet() -> impl IntoElement {
    let store = app_store();
    sheet()
        .open(move || Some(store.site_sheet_open.get()))
        .on_open_change(move |event: &SheetEvent| {
            if let SheetEvent::OpenChange(open, _) = event {
                store.site_sheet_open.set(*open);
            }
        })
        .close_on_swipe(true)
        .accessibility_label(move || Some(t!("site_sheet_title").into()))
        .popup_style(|style| {
            style
                .h(percentage(0.85))
                .rounded_t(px(24.0))
                .bg(|| theme().background)
        })
        .backdrop_style(|style| style.bg(scrim_color))
        .child(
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
                            text(move || t!("site_sheet_title"))
                                .flex_1()
                                .min_w(px(0.0))
                                .text_size(px(22.0))
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(super::settings::sheet_done(
                            store.site_sheet_open,
                            "site-sheet-close-btn",
                        )),
                )
                .child(
                    scroll().flex_1().min_h(px(0.0)).child(
                        view()
                            .p_4()
                            .gap_4()
                            .child(grouped_card(16.0).child(each(
                                store.sites,
                                |site| site.id.clone(),
                                move |site, index| {
                                    view()
                                        .child(when(move || index.get() > 0, list_divider))
                                        .child(site_row(store, site))
                                },
                            )))
                            .child(custom_coordinates()),
                    ),
                ),
        )
}

fn site_row(store: AppStore, site: ReadSignal<Site>) -> impl IntoElement {
    let selected = move || site.with(|site| store.site_id.with(|id| *id == site.id));
    button()
        .test_id(&site.with_untracked(|site| format!("site-{}", site.id)))
        .min_h(px(56.0))
        .px_4()
        .py_2()
        .flex_row()
        .items_center()
        .gap_3()
        .selected(selected)
        .hover(|style| style.bg(|| theme().muted))
        .active(|style| style.bg(|| theme().accent))
        .focus_visible(|style| style.bg(|| theme().accent))
        .on_press(move || {
            store.select_site(site.with_untracked(|site| site.id.clone()));
            store.site_sheet_open.set(false);
        })
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .gap_1()
                .child(
                    text(move || site.with(|site| site.name.clone()))
                        .text_base()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    text(move || {
                        site.with(|site| {
                            format!(
                                "{:.2}°{}, {:.2}°{} · {}",
                                site.lat.abs(),
                                if site.lat < 0.0 { "S" } else { "N" },
                                site.lon.abs(),
                                if site.lon < 0.0 { "W" } else { "E" },
                                site.timezone,
                            )
                        })
                    })
                    .text_size(px(13.0))
                    .text_color(|| theme().muted_foreground)
                    .tabular_nums(),
                ),
        )
        .child(when(selected, || {
            icon_view(Icon::Check, 20.0, || theme().primary)
        }))
}

#[component]
fn CustomCoordinates() -> impl IntoElement {
    let store = app_store();
    let site = store.current_site_untracked();
    let site_name = signal(site.name);
    let latitude = signal(site.lat.to_string());
    let longitude = signal(site.lon.to_string());
    let timezone = signal(site.timezone);
    let status = signal(String::new());

    grouped_card(16.0)
        .p_4()
        .gap_3()
        .child(
            text(move || t!("settings_custom_coords"))
                .text_base()
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(coordinate_field(
            "site_field_name",
            "custom-site-name-input",
            site_name,
        ))
        .child(coordinate_field(
            "site_field_lat",
            "custom-site-lat-input",
            latitude,
        ))
        .child(coordinate_field(
            "site_field_lon",
            "custom-site-lon-input",
            longitude,
        ))
        .child(coordinate_field(
            "site_field_timezone",
            "custom-site-timezone-input",
            timezone,
        ))
        .child(
            app_button(
                move || t!("settings_apply_coords"),
                ButtonVariant::Primary,
                move || {
                    let lat = latitude.get_untracked().trim().parse::<f64>();
                    let lon = longitude.get_untracked().trim().parse::<f64>();
                    match (lat, lon) {
                        (Ok(lat), Ok(lon))
                            if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) =>
                        {
                            store.apply_custom_coordinates(
                                site_name.get_untracked(),
                                lat,
                                lon,
                                timezone.get_untracked(),
                            );
                            let site = store.current_site_untracked();
                            status.set(format!(
                                "Coordinates applied: {} ({lat:.4}, {lon:.4}) · {}",
                                site.name, site.timezone
                            ));
                        }
                        _ => status.set(
                            "Enter a valid latitude (−90 to 90) and longitude (−180 to 180)."
                                .to_owned(),
                        ),
                    }
                },
            )
            .test_id("custom-site-apply-btn"),
        )
        .child(when(
            move || status.with(|status| !status.is_empty()),
            move || {
                text(move || status.get())
                    .test_id("custom-site-status")
                    .text_sm()
                    .tabular_nums()
            },
        ))
}

fn coordinate_field(
    key: &'static str,
    id: &'static str,
    value: Signal<String>,
) -> impl IntoElement {
    view().gap_1().child(section_title(move || t!(key))).child(
        styled_input(move || t!(key), value)
            .test_id(id)
            .label(move || t!(key)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_cache_with_remaining_hours_uses_expired_banner_copy() {
        let status = CacheStatus {
            fetched_at_epoch_ms: 0,
            age_hours: 9.0,
            is_stale: true,
            remaining_horizon_hours: 12,
        };
        assert_eq!(offline_banner_copy(status), OfflineBannerCopy::Expired);

        let valid = CacheStatus {
            is_stale: false,
            ..status
        };
        assert_eq!(offline_banner_copy(valid), OfflineBannerCopy::Valid(12));
    }
}
