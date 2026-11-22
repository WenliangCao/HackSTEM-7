use std::cmp::Reverse;

use chrono::{Datelike, Duration, NaiveDate, Timelike, Weekday};
use hackstem_core::planner::{DayPlanSummary, ScheduledTaskSlot, UnscheduledTask};
use hackstem_core::{
    ExtraMetricCheck, ForecastSeries, HourEvaluation, LocaleCode, MetricCheck, MetricKind,
    MetricStatus, Priority, TaskId, TaskSpec, ThresholdDirection, TimeWindow, WorkingHours,
    evaluator,
};
use nsh_base::{ButtonElement, button, theme};
use nsh_core::prelude::*;

use super::top_bar::tab_page_content;
use crate::state::{AppStore, app_store, effective_now_ms};
use crate::ui::controls::{
    empty_state, grouped_card, hour_disclosure_section, list_divider, section_title,
    segmented_container, segmented_option, single_choice_chip, single_choice_group, status_badge,
};
use crate::ui::icons::{Icon, dynamic_icon_tile, dynamic_icon_view, icon_view};
use crate::ui::motion::{FAST_MS, enter_fade_up};
use crate::ui::theme::{
    brand_tone, caution_tone, go_tone, metric_tone, neutral_tone, nogo_tone, text_subtle,
};

use super::decision::{localized, metric_label};

const BLOCK_LABELS: [&str; 4] = ["00–06", "06–12", "12–18", "18–24"];
const DAY_LABEL_WIDTH: f32 = 88.0;
const BLOCK_GAP: f32 = 6.0;

pub fn windows_view() -> impl IntoElement {
    let store = app_store();
    let days = computed(move || {
        let task_id = store.task_id.get();
        let task = store.task_spec(&task_id);
        let working_hours = store.effective_working_hours(&task_id);
        let required = task
            .min_consecutive_hours
            .unwrap_or_else(|| store.planned_duration_hours.get().max(1) as usize);
        store
            .forecast
            .with(|forecast| day_schedules(forecast, &task, required, working_hours))
    });

    scroll()
        .test_id("windows-scroll")
        .flex_1()
        .refreshing(store.pulling_to_refresh)
        .on_refresh(move || store.pull_to_refresh())
        .child(
            tab_page_content(store)
                .child(
                    segmented_container(move || Some(t!("windows_range").into()))
                        .test_id("windows-range-segmented")
                        .child(segmented_option(
                            move || t!("windows_seg_24h"),
                            "windows-seg-24h",
                            move || !store.windows_range_7d.get(),
                            move || store.set_windows_range_7d(false),
                        ))
                        .child(segmented_option(
                            move || t!("windows_seg_7d"),
                            "windows-seg-7d",
                            move || store.windows_range_7d.get(),
                            move || store.set_windows_range_7d(true),
                        )),
                )
                .child(
                    section_title(move || {
                        let id = store.task_id.get();
                        t!(
                            "windows_best_for",
                            task = task_short_localized(
                                &id,
                                &store.task_spec(&id).name,
                                store.locale.get()
                            )
                            .to_uppercase()
                        )
                    })
                    .px_1(),
                )
                .child(
                    view()
                        .flex_row()
                        .gap_3()
                        .child(best_window_card(days, 0, "best-window-today", || {
                            t!("windows_today")
                        }))
                        .child(best_window_card(days, 1, "best-window-tomorrow", || {
                            t!("windows_tomorrow")
                        })),
                )
                .child(
                    when(
                        move || store.windows_range_7d.get(),
                        move || seven_day_outlook(store, days),
                    )
                    .otherwise(move || hourly_outlook(store)),
                ),
        )
}

fn best_window_card(
    days: Memo<Vec<DaySchedule>>,
    day_offset: usize,
    test_id: &'static str,
    day_label: impl Fn() -> String + 'static,
) -> impl IntoElement {
    let best = computed(move || days.with(|days| days.get(day_offset)?.best.clone()));
    let status = move || {
        best.with(|window| match window {
            Some(window) if window.has_warn => MetricStatus::Warn,
            Some(_) => MetricStatus::Ok,
            None => MetricStatus::Exceeded,
        })
    };

    view()
        .test_id(test_id)
        .flex_1()
        .p(px(14.0))
        .gap_1()
        .rounded(px(16.0))
        .bg(move || theme().card)
        .child(
            text(day_label)
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().muted_foreground),
        )
        .child(
            text(move || {
                best.with(|window| {
                    window
                        .as_ref()
                        .map_or_else(|| "—".into(), |window| window_range(window, false))
                })
            })
            .text_size(px(20.0))
            .font_weight(FontWeight::BOLD)
            .text_color(move || theme().foreground)
            .tabular_nums(),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_1()
                .child(dynamic_icon_view(
                    move || match status() {
                        MetricStatus::Ok => Icon::CircleCheck,
                        MetricStatus::Warn => Icon::TriangleAlert,
                        MetricStatus::Exceeded => Icon::OctagonX,
                    },
                    13.0,
                    move || match status() {
                        MetricStatus::Ok => go_tone().on_surface,
                        MetricStatus::Warn => caution_tone().on_surface,
                        MetricStatus::Exceeded => nogo_tone().on_surface,
                    },
                ))
                .child(
                    text(move || {
                        best.with(|window| match window {
                            Some(window) => {
                                let label = if window.has_warn {
                                    t!("windows_with_caution")
                                } else {
                                    t!("windows_all_clear")
                                };
                                format!("{} h · {label}", window.hours)
                            }
                            None => t!("windows_no_slots"),
                        })
                    })
                    .flex_1()
                    .text_size(px(12.0))
                    .text_color(move || theme().muted_foreground)
                    .tabular_nums(),
                ),
        )
}

#[derive(Clone, PartialEq)]
struct ForecastHour {
    evaluation: HourEvaluation,
    wind_speed_ms: f64,
    is_now: bool,
}

#[derive(Clone, PartialEq)]
enum InspectorEntry {
    Metric(MetricCheck),
    Extra(ExtraMetricCheck),
    Missing(String),
}

impl InspectorEntry {
    fn key(&self) -> String {
        match self {
            Self::Metric(check) => format!("metric:{:?}", check.metric),
            Self::Extra(check) => format!("extra:{}", check.id),
            Self::Missing(field) => format!("missing:{field}"),
        }
    }
}

fn hourly_outlook(store: AppStore) -> impl IntoElement {
    let hours = computed(move || {
        let task = store.task_spec(&store.task_id.get());
        store
            .forecast
            .with(|forecast| hourly_outlook_at(forecast, &task, effective_now_ms(forecast)))
    });

    view()
        .test_id("windows-24h")
        .gap_4()
        .child(section_title(move || t!("windows_hour_by_hour")).px_1())
        .child(
            grouped_card(20.0)
                .test_id("hour-vertical-list")
                .child(each(
                    move || hours.get(),
                    |hour| hour.evaluation.epoch_ms,
                    move |hour, index| hour_row(store, hour, index),
                ))
                .child(when(
                    move || hours.with(Vec::is_empty),
                    move || empty_state(move || no_data(store.locale.get())),
                )),
        )
}

fn hourly_outlook_at(forecast: &ForecastSeries, task: &TaskSpec, now_ms: i64) -> Vec<ForecastHour> {
    let mut upcoming = forecast
        .hours
        .iter()
        .skip_while(|hour| hour.epoch_ms < now_ms);
    let Some(now) = upcoming.next() else {
        return Vec::new();
    };
    let end = now
        .epoch_ms
        .saturating_add(Duration::hours(24).num_milliseconds());
    std::iter::once(now)
        .chain(upcoming)
        .take_while(|hour| hour.epoch_ms < end)
        .take(24)
        .enumerate()
        .map(|(index, hour)| ForecastHour {
            evaluation: evaluator::evaluate_hour(hour, task),
            wind_speed_ms: hour.wind_speed_ms,
            is_now: index == 0,
        })
        .collect()
}

fn hour_row(
    store: AppStore,
    hour: ReadSignal<ForecastHour>,
    index: ReadSignal<usize>,
) -> impl IntoElement {
    let time = hour.with_untracked(|hour| hour.evaluation.local_time);
    let trigger_id = format!("hour-{}", time.format("%H"));
    let selected = move || store.selected_hour_index.get() == Some(index.get());
    let status = move || hour.with(|hour| hour_status(&hour.evaluation));

    view()
        .child(when(move || index.get() > 0, list_divider))
        .child(hour_disclosure_section(
            selected,
            move || hour.with(|hour| hour.is_now) || selected(),
            &trigger_id,
            move || {
                let time = if hour.with(|hour| hour.is_now) {
                    format!("{} · {}", t!("windows_now"), time.format("%H:%M"))
                } else {
                    time.format("%H:%M").to_string()
                };
                let summary = hour.with(|hour| hour_summary(hour, store.locale.get()));
                Some(format!("{time} · {} · {summary}", status_label(status())).into())
            },
            move || {
                let index = index.get_untracked();
                store
                    .selected_hour_index
                    .update(|selected| *selected = (*selected != Some(index)).then_some(index));
            },
            view()
                .child(
                    text(move || {
                        if hour.with(|hour| hour.is_now) {
                            t!("windows_now")
                        } else {
                            time.format("%H:%M").to_string()
                        }
                    })
                    .w(px(48.0))
                    .flex_shrink_0()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || theme().foreground)
                    .tabular_nums(),
                )
                .child(dynamic_icon_tile(
                    move || match status() {
                        MetricStatus::Ok => Icon::CircleCheck,
                        MetricStatus::Warn => Icon::TriangleAlert,
                        MetricStatus::Exceeded => Icon::OctagonX,
                    },
                    16.0,
                    30.0,
                    9.0,
                    move || metric_tone(status()).surface,
                    move || metric_tone(status()).on_surface,
                ))
                .child(
                    view()
                        .flex_1()
                        .gap(px(1.0))
                        .child(
                            text(move || status_label(status()))
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || metric_tone(status()).on_surface),
                        )
                        .child(
                            text(move || hour.with(|hour| hour_summary(hour, store.locale.get())))
                                .text_size(px(13.0))
                                .text_color(move || theme().muted_foreground)
                                .tabular_nums(),
                        ),
                )
                .child(dynamic_icon_view(
                    move || {
                        if selected() {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        }
                    },
                    16.0,
                    text_subtle,
                )),
            hour_details(store, hour),
        ))
}

fn hour_details(store: AppStore, hour: ReadSignal<ForecastHour>) -> impl IntoElement {
    view()
        .test_id("hour-hazard-inspector")
        .px_4()
        .py_2()
        .gap_2()
        .when(!reduce_motion(), |details| {
            details.bind_motion(&enter_fade_up())
        })
        .child(each(
            move || hour.with(|hour| inspector_entries(&hour.evaluation)),
            InspectorEntry::key,
            move |entry, index| {
                view()
                    .child(when(move || index.get() > 0, list_divider))
                    .child(inspector_entry_row(store, entry))
            },
        ))
}

fn inspector_entries(hour: &HourEvaluation) -> Vec<InspectorEntry> {
    let mut entries = hour
        .checks
        .iter()
        .cloned()
        .map(InspectorEntry::Metric)
        .chain(hour.extra_checks.iter().cloned().map(InspectorEntry::Extra))
        .collect::<Vec<_>>();
    for missing in &hour.missing_data {
        if !hour.extra_checks.iter().any(|check| check.id == *missing) {
            entries.push(InspectorEntry::Missing(missing.clone()));
        }
    }
    entries
}

fn inspector_entry_row(store: AppStore, entry: ReadSignal<InspectorEntry>) -> View {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(status_dot(move || {
            let status = entry.with(|entry| match entry {
                InspectorEntry::Metric(check) => check.status,
                InspectorEntry::Extra(check) => check.status,
                InspectorEntry::Missing(_) => MetricStatus::Exceeded,
            });
            metric_tone(status).bar
        }))
        .child(
            view()
                .flex_1()
                .gap(px(1.0))
                .child(
                    text(move || {
                        entry.with(|entry| match entry {
                            InspectorEntry::Metric(check) => {
                                metric_reading(check, store.locale.get())
                            }
                            InspectorEntry::Extra(check) => {
                                extra_metric_reading(check, store.locale.get())
                            }
                            InspectorEntry::Missing(field) => format!(
                                "{} · {}",
                                t!("windows_data_missing"),
                                missing_field_label(field, store.locale.get())
                            ),
                        })
                    })
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || theme().foreground)
                    .tabular_nums(),
                )
                .child(when(
                    move || entry.with(|entry| !matches!(entry, InspectorEntry::Missing(_))),
                    move || {
                        text(move || {
                            entry.with(|entry| match entry {
                                InspectorEntry::Metric(check) => {
                                    metric_thresholds(check, store.locale.get())
                                }
                                InspectorEntry::Extra(check) => {
                                    extra_metric_thresholds(check, store.locale.get())
                                }
                                InspectorEntry::Missing(_) => String::new(),
                            })
                        })
                        .text_size(px(12.0))
                        .text_color(move || theme().muted_foreground)
                        .tabular_nums()
                    },
                )),
        )
}

fn outlook_button() -> ButtonElement {
    button()
        .hover(|style| style.bg(move || theme().accent))
        .active(|style| style.bg(move || theme().secondary))
        .focus_visible(|style| style.outline(px(2.0)).outline_color(move || theme().ring))
        .transition_colors()
        .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
}

fn hour_status(hour: &HourEvaluation) -> MetricStatus {
    if !hour.suitable {
        MetricStatus::Exceeded
    } else if hour.has_warn {
        MetricStatus::Warn
    } else {
        MetricStatus::Ok
    }
}

fn status_label(status: MetricStatus) -> String {
    match status {
        MetricStatus::Ok => t!("windows_suitable"),
        MetricStatus::Warn => t!("windows_caution"),
        MetricStatus::Exceeded => t!("windows_unsafe"),
    }
}

fn hour_summary(hour: &ForecastHour, locale: LocaleCode) -> String {
    let status = hour_status(&hour.evaluation);
    if !hour.evaluation.missing_data.is_empty() {
        let fields = hour
            .evaluation
            .missing_data
            .iter()
            .map(|field| {
                hour.evaluation
                    .extra_checks
                    .iter()
                    .find(|check| check.id == *field)
                    .map_or_else(
                        || missing_field_label(field, locale),
                        |check| check.label.clone(),
                    )
            })
            .collect::<Vec<_>>()
            .join(", ");
        return format!(
            "{} · {fields}",
            localized(locale, "Data missing", "Daten fehlen", "Faltan datos")
        );
    }
    if status != MetricStatus::Ok
        && let Some(check) = hour
            .evaluation
            .extra_checks
            .iter()
            .find(|check| check.status == status)
    {
        return extra_metric_reading(check, locale);
    }
    if status != MetricStatus::Ok
        && let Some(check) = hour
            .evaluation
            .checks
            .iter()
            .find(|check| check.status == status)
    {
        let (label, threshold) = match status {
            MetricStatus::Warn => (warn_label(locale), check.warn),
            _ => (limit_label(locale), check.limit),
        };
        let unit = if check.metric.unit() == "%" { " %" } else { "" };
        let threshold = threshold_value(check, threshold, locale);
        return format!(
            "{} · {label} {threshold}{unit}",
            metric_reading(check, locale)
        );
    }

    let wind = metric_label(MetricKind::WindSpeedMs, locale);
    let actual = localize_decimal(format!("{:.1}", hour.wind_speed_ms), locale);
    format!("{wind} {actual} m/s")
}

fn extra_metric_reading(check: &ExtraMetricCheck, locale: LocaleCode) -> String {
    let label = if check.label.trim().is_empty() {
        &check.id
    } else {
        &check.label
    };
    let Some(actual) = check.actual else {
        return format!(
            "{} · {label}",
            localized(locale, "Data missing", "Daten fehlen", "Faltan datos")
        );
    };
    let reading = localize_decimal(format!("{actual:.1}"), locale);
    format!("{label} {reading} {}", check.unit)
}

fn extra_metric_thresholds(check: &ExtraMetricCheck, locale: LocaleCode) -> String {
    let (warn_operator, limit_operator) = match check.direction {
        ThresholdDirection::Max => ("≥", "<"),
        ThresholdDirection::Min => ("≤", ">"),
    };
    let warn_label = localized(locale, "warn", "Warnung", "aviso");
    let limit_label = localized(locale, "limit", "Grenze", "límite");
    format!(
        "{warn_label} {warn_operator} {} {} · {limit_label} {limit_operator} {} {}",
        localize_decimal(format!("{:.1}", check.warn), locale),
        check.unit,
        localize_decimal(format!("{:.1}", check.limit), locale),
        check.unit,
    )
}

fn missing_field_label(field: &str, locale: LocaleCode) -> String {
    let label = match field {
        "wind_speed_ms" => localized(locale, "Wind", "Wind", "Viento"),
        "wind_gust_ms" => localized(locale, "Gusts", "Böen", "Ráfagas"),
        "lightning_probability_pct" => localized(locale, "Lightning", "Blitzgefahr", "Rayos"),
        "precipitation_mm_h" => localized(locale, "Rain", "Regen", "Lluvia"),
        "temperature_2m_c" => localized(locale, "Temperature", "Temperatur", "Temperatura"),
        "relative_humidity_pct" => localized(locale, "Humidity", "Luftfeuchte", "Humedad"),
        "visibility_m" => localized(locale, "Visibility", "Sichtweite", "Visibilidad"),
        "snowfall_cm_h" => localized(locale, "Snowfall", "Schneefall", "Nevada"),
        other => other,
    };
    label.to_owned()
}

fn metric_reading(check: &MetricCheck, locale: LocaleCode) -> String {
    let label = metric_label(check.metric, locale);
    let unit = check.metric.unit();
    let actual = if unit == "%" {
        check.actual.to_string()
    } else {
        format!("{:.1}", check.actual)
    };
    format!("{label} {} {unit}", localize_decimal(actual, locale))
}

fn metric_thresholds(check: &MetricCheck, locale: LocaleCode) -> String {
    let (warning, limit) = if check.metric.is_lower_bound() {
        ("≤", ">")
    } else {
        ("≥", "<")
    };
    let estimated = if check.is_estimated {
        localized(locale, " · estimated", " · geschätzt", " · estimado")
    } else {
        ""
    };
    let unit = check.metric.unit();
    format!(
        "{} {warning} {} {unit} · {} {limit} {} {unit}{estimated}",
        warn_label(locale),
        threshold_value(check, check.warn, locale),
        limit_label(locale),
        threshold_value(check, check.limit, locale),
    )
}

fn threshold_value(check: &MetricCheck, value: f64, locale: LocaleCode) -> String {
    let value = if check.metric.unit() == "mm/h" && value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        value.to_string()
    };
    localize_decimal(value, locale)
}

fn localize_decimal(value: String, locale: LocaleCode) -> String {
    match locale {
        LocaleCode::En => value,
        LocaleCode::De | LocaleCode::Es => value.replace('.', ","),
    }
}

fn warn_label(locale: LocaleCode) -> &'static str {
    localized(locale, "warn", "Warnung", "aviso")
}

fn limit_label(locale: LocaleCode) -> &'static str {
    localized(locale, "limit", "Grenze", "límite")
}

#[derive(Clone, PartialEq)]
struct DaySchedule {
    date: NaiveDate,
    offset: i64,
    best: Option<TimeWindow>,
    blocks: [Option<MetricStatus>; BLOCK_LABELS.len()],
}

fn day_schedules(
    forecast: &ForecastSeries,
    task: &TaskSpec,
    required: usize,
    working_hours: Option<WorkingHours>,
) -> Vec<DaySchedule> {
    day_schedules_at(
        forecast,
        task,
        required,
        working_hours,
        effective_now_ms(forecast),
    )
}

fn day_schedules_at(
    forecast: &ForecastSeries,
    task: &TaskSpec,
    required: usize,
    working_hours: Option<WorkingHours>,
    now_ms: i64,
) -> Vec<DaySchedule> {
    let Some(first) = forecast
        .hours
        .iter()
        .find(|hour| hour.epoch_ms >= now_ms)
        .or_else(|| forecast.hours.last())
    else {
        return Vec::new();
    };
    let first_date = first.local_time.date();
    (0..7)
        .map(|offset| {
            let date = first_date + Duration::days(offset);
            let hours = forecast
                .hours
                .iter()
                .filter(|hour| hour.local_time.date() == date)
                .map(|hour| evaluator::evaluate_hour(hour, task))
                .collect::<Vec<_>>();
            let upcoming_start = hours.partition_point(|hour| hour.epoch_ms < now_ms);
            let upcoming = &hours[upcoming_start..];
            let block_hours = if forecast.source == "fixture" {
                &hours
            } else {
                upcoming
            };
            let best = evaluator::find_windows_within(upcoming, required, working_hours)
                .into_iter()
                .max_by_key(|window| (window.hours, !window.has_warn, Reverse(window.start)));
            DaySchedule {
                date,
                offset,
                best,
                blocks: std::array::from_fn(|block| block_status(block_hours, block as u32)),
            }
        })
        .collect()
}

fn block_status(hours: &[HourEvaluation], block: u32) -> Option<MetricStatus> {
    let (mut observed, mut suitable, mut with_warn) = (0, 0, false);
    for hour in hours
        .iter()
        .filter(|hour| hour.local_time.hour() / 6 == block)
    {
        observed += 1;
        suitable += usize::from(hour.suitable);
        with_warn |= hour.has_warn;
    }
    match observed {
        0 => None,
        _ if suitable == observed && !with_warn => Some(MetricStatus::Ok),
        _ if suitable == observed || suitable >= 3 => Some(MetricStatus::Warn),
        _ => Some(MetricStatus::Exceeded),
    }
}

fn seven_day_outlook(store: AppStore, days: Memo<Vec<DaySchedule>>) -> impl IntoElement {
    let plan = computed(move || store.compute_weekly_plan());
    let planned_days = computed(move || {
        plan.with(|plan| {
            plan.by_day
                .iter()
                .filter(|day| !day.slots.is_empty())
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let mut header = view().flex_1().flex_row().gap(px(BLOCK_GAP));
    for label in BLOCK_LABELS {
        header = header.child(
            text(label)
                .flex_1()
                .text_center()
                .text_size(px(11.0))
                .text_color(text_subtle)
                .tabular_nums(),
        );
    }

    view()
        .test_id("windows-7d")
        .gap_2()
        .child(weekly_plan_card(store, plan, planned_days))
        .child(section_title(move || t!("windows_7d_grid_title")).px_1())
        .child(
            grouped_card(20.0)
                .test_id("daily-schedule-matrix")
                .p(px(14.0))
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .child(view().w(px(DAY_LABEL_WIDTH)).flex_shrink_0())
                        .child(header),
                )
                .child(each(
                    move || days.get(),
                    |day| day.date,
                    move |day, _| day_row(store, day),
                ))
                .child(when(
                    move || days.with(Vec::is_empty),
                    move || empty_state(move || no_data(store.locale.get())),
                ))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_3()
                        .child(legend_item(store, Some(MetricStatus::Ok)))
                        .child(legend_item(store, Some(MetricStatus::Warn)))
                        .child(legend_item(store, Some(MetricStatus::Exceeded)))
                        .child(legend_item(store, None)),
                ),
        )
}

fn weekly_plan_card(
    store: AppStore,
    plan: Memo<hackstem_core::planner::WeeklyPlan>,
    planned_days: Memo<Vec<DayPlanSummary>>,
) -> impl IntoElement {
    view()
        .gap_2()
        .child(section_title(move || t!("weekly_plan_section")).px_1())
        .child(
            grouped_card(20.0)
                .test_id("weekly-plan-card")
                .p(px(14.0))
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .flex_1()
                                .gap_1()
                                .child(
                                    text(move || t!("weekly_plan_title"))
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme().foreground),
                                )
                                .child(
                                    text(move || {
                                        plan.with(|plan| {
                                            if plan.crew_size == 1 {
                                                t!(
                                                    "weekly_plan_summary_single",
                                                    scheduled = plan.scheduled.len()
                                                )
                                            } else {
                                                t!(
                                                    "weekly_plan_summary_plural",
                                                    scheduled = plan.scheduled.len(),
                                                    crews = plan.crew_size
                                                )
                                            }
                                        })
                                    })
                                    .text_size(px(12.0))
                                    .text_color(move || theme().muted_foreground),
                                ),
                        )
                        .child(weekly_plan_why_button(store)),
                )
                .child(weekly_plan_crew_selector(store))
                .child(when(
                    move || plan.with(|plan| plan.scheduled.is_empty()),
                    move || {
                        text(move || t!("weekly_plan_none_scheduled"))
                            .test_id("weekly-plan-none-scheduled")
                            .text_size(px(13.0))
                            .text_color(move || theme().muted_foreground)
                    },
                ))
                .child(each(
                    move || planned_days.get(),
                    |day| day.date,
                    move |day, _| weekly_plan_day(store, day),
                ))
                .child(when(
                    move || plan.with(|plan| !plan.unscheduled.is_empty()),
                    move || weekly_plan_unscheduled(store, plan),
                )),
        )
}

fn weekly_plan_why_button(store: AppStore) -> ButtonElement {
    button()
        .test_id("weekly-plan-why-btn")
        .min_h(px(44.0))
        .px_3()
        .gap_2()
        .flex_row()
        .items_center()
        .justify_center()
        .rounded(move || theme().radius)
        .bg(move || theme().secondary)
        .transition_colors()
        .duration(FAST_MS)
        .hover(|style| style.opacity(0.92))
        .when(!reduce_motion(), |el| el.active(|style| style.opacity(0.8)))
        .focus_visible(|style| style.outline(px(2.0)).outline_color(move || theme().ring))
        .on_press(move || {
            store.ask_weekly_plan_why();
        })
        .child(icon_view(Icon::Sparkles, 14.0, move || theme().primary))
        .child(
            text(move || t!("weekly_plan_why"))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().foreground),
        )
}

fn weekly_plan_crew_selector(store: AppStore) -> impl IntoElement {
    view()
        .test_id("weekly-plan-crew-selector")
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            text(move || t!("weekly_plan_crews"))
                .flex_1()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().muted_foreground),
        )
        .child(
            single_choice_group(move || Some(t!("weekly_plan_crews").into()))
                .flex_row()
                .items_center()
                .gap_2()
                .child(weekly_plan_crew_button(store, 1, "weekly-plan-crew-1"))
                .child(weekly_plan_crew_button(store, 2, "weekly-plan-crew-2"))
                .child(weekly_plan_crew_button(store, 3, "weekly-plan-crew-3")),
        )
}

fn weekly_plan_crew_button(
    store: AppStore,
    crew_count: usize,
    test_id: &'static str,
) -> impl IntoElement {
    let selected = move || store.weekly_plan_crew_size.get() == crew_count;
    single_choice_chip(crew_count.to_string(), selected, move || {
        store.set_weekly_plan_crew_size(crew_count);
    })
    .test_id(test_id)
    .min_w(px(36.0))
    .px_2()
}

fn weekly_plan_day(store: AppStore, day: ReadSignal<DayPlanSummary>) -> impl IntoElement {
    let date = day.with_untracked(|day| day.date);
    view()
        .test_id(&format!("weekly-plan-day-{date}"))
        .gap_1()
        .child(
            text(move || day_label(date, store.locale.get()))
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().foreground),
        )
        .child(each(
            move || day.with(|day| day.slots.clone()),
            |slot| slot.task_id.slug().to_owned(),
            move |slot, _| weekly_plan_slot(store, slot),
        ))
}

fn weekly_plan_slot(store: AppStore, slot: ReadSignal<ScheduledTaskSlot>) -> impl IntoElement {
    let task_id = slot.with_untracked(|slot| slot.task_id.clone());
    let task_slug = task_id.slug().to_owned();
    let fallback_name = slot.with_untracked(|slot| slot.task_name.clone());
    let priority = slot.with_untracked(|slot| slot.priority);
    view()
        .test_id(&format!("weekly-plan-slot-{task_slug}"))
        .p(px(8.0))
        .gap_2()
        .rounded(px(12.0))
        .bg(move || theme().background)
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(
                    text(move || {
                        task_short_localized(&task_id, &fallback_name, store.locale.get())
                    })
                    .flex_1()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || theme().foreground),
                )
                .child(status_badge(
                    move || priority_label(priority),
                    move || priority_tone(priority),
                )),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(
                    text(move || slot.with(|slot| window_range(&slot.window, false)))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme().foreground)
                        .tabular_nums(),
                )
                .child(when(
                    move || slot.with(|slot| slot.has_warn),
                    move || {
                        view()
                            .test_id(&format!("weekly-plan-caution-{task_slug}"))
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(icon_view(Icon::TriangleAlert, 13.0, move || {
                                caution_tone().on_surface
                            }))
                            .child(
                                text(move || t!("windows_with_caution"))
                                    .text_size(px(11.0))
                                    .text_color(move || caution_tone().on_surface),
                            )
                    },
                ))
                .child(status_badge(
                    move || {
                        t!(
                            "weekly_plan_crew_badge",
                            n = slot.with(|slot| slot.crew_index)
                        )
                    },
                    brand_tone,
                )),
        )
}

fn weekly_plan_unscheduled(
    store: AppStore,
    plan: Memo<hackstem_core::planner::WeeklyPlan>,
) -> impl IntoElement {
    view()
        .test_id("weekly-plan-unscheduled")
        .gap_2()
        .child(
            text(move || t!("weekly_plan_unscheduled"))
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme().foreground),
        )
        .child(each(
            move || plan.with(|plan| plan.unscheduled.clone()),
            |task| task.task_id.slug().to_owned(),
            move |task, _| unscheduled_task_row(store, task),
        ))
}

fn unscheduled_task_row(store: AppStore, task: ReadSignal<UnscheduledTask>) -> impl IntoElement {
    let task_id = task.with_untracked(|task| task.task_id.clone());
    let task_slug = task_id.slug().to_owned();
    let fallback_name = task.with_untracked(|task| task.task_name.clone());
    view()
        .test_id(&format!("weekly-plan-unscheduled-{task_slug}"))
        .gap_1()
        .child(
            text(move || task_short_localized(&task_id, &fallback_name, store.locale.get()))
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().foreground),
        )
        .child(
            text(move || task.with(|task| task.reason.clone()))
                .text_size(px(11.0))
                .text_color(move || theme().muted_foreground),
        )
}

fn priority_label(priority: Priority) -> String {
    match priority {
        Priority::Critical => t!("weekly_plan_priority_critical"),
        Priority::High => t!("weekly_plan_priority_high"),
        Priority::Medium => t!("weekly_plan_priority_medium"),
    }
}

fn priority_tone(priority: Priority) -> crate::ui::theme::SemanticTone {
    match priority {
        Priority::Critical => nogo_tone(),
        Priority::High => caution_tone(),
        Priority::Medium => neutral_tone(),
    }
}

fn day_row(store: AppStore, day: ReadSignal<DaySchedule>) -> impl IntoElement {
    let date = day.with_untracked(|day| day.date);
    let selected = move || day.with(|day| day.offset) == store.planned_day_offset.get();
    let caption = move || {
        day.with(|day| {
            day.best.as_ref().map_or_else(
                || {
                    localized(
                        store.locale.get(),
                        "No window",
                        "Kein Fenster",
                        "Sin ventana",
                    )
                    .into()
                },
                |window| window_range(window, true),
            )
        })
    };
    let mut blocks = view().flex_1().flex_row().gap(px(BLOCK_GAP));
    for block in 0..BLOCK_LABELS.len() {
        blocks = blocks.child(
            view()
                .flex_1()
                .h(px(32.0))
                .rounded(px(8.0))
                .bg(move || day.with(|day| block_color(day.blocks[block]))),
        );
    }

    outlook_button()
        .test_id(&format!("day-{date}"))
        .selected(selected)
        .min_h(px(44.0))
        .rounded(px(8.0))
        .flex_row()
        .items_center()
        .accessibility_label(move || {
            let locale = store.locale.get();
            let blocks = day.with(|day| {
                BLOCK_LABELS
                    .iter()
                    .zip(day.blocks)
                    .map(|(range, status)| format!("{range} {}", block_label(status, locale)))
                    .collect::<Vec<_>>()
                    .join(" · ")
            });
            Some(format!("{} · {} · {blocks}", day_label(date, locale), caption()).into())
        })
        .on_press(move || {
            store.set_planned_window(
                day.with_untracked(|day| day.offset),
                store.planned_start_hour.get_untracked(),
                store.planned_duration_hours.get_untracked(),
            );
        })
        .child(
            view()
                .w(px(DAY_LABEL_WIDTH))
                .flex_shrink_0()
                .gap(px(1.0))
                .child(
                    text(move || day_label(date, store.locale.get()))
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            if selected() {
                                theme().primary
                            } else {
                                theme().foreground
                            }
                        })
                        .tabular_nums(),
                )
                .child(
                    text(caption)
                        .text_size(px(11.0))
                        .text_color(move || theme().muted_foreground)
                        .tabular_nums(),
                ),
        )
        .child(blocks)
}

fn legend_item(store: AppStore, status: Option<MetricStatus>) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_1()
        .child(status_dot(move || block_color(status)))
        .child(
            text(move || block_label(status, store.locale.get()))
                .text_size(px(11.0))
                .text_color(move || theme().muted_foreground),
        )
}

fn status_dot(color: impl Fn() -> AdaptiveColor + 'static) -> View {
    view().w_2().h_2().flex_shrink_0().rounded_full().bg(color)
}

fn block_color(status: Option<MetricStatus>) -> AdaptiveColor {
    status.map_or_else(|| theme().muted, |status| metric_tone(status).bar)
}

fn block_label(status: Option<MetricStatus>, locale: LocaleCode) -> String {
    status.map_or_else(|| no_data(locale).into(), status_label)
}

fn no_data(locale: LocaleCode) -> &'static str {
    localized(locale, "No data", "Keine Daten", "Sin datos")
}

fn day_label(date: NaiveDate, locale: LocaleCode) -> String {
    let weekday = match date.weekday() {
        Weekday::Mon => localized(locale, "Mon", "Mo", "lun"),
        Weekday::Tue => localized(locale, "Tue", "Di", "mar"),
        Weekday::Wed => localized(locale, "Wed", "Mi", "mié"),
        Weekday::Thu => localized(locale, "Thu", "Do", "jue"),
        Weekday::Fri => localized(locale, "Fri", "Fr", "vie"),
        Weekday::Sat => localized(locale, "Sat", "Sa", "sáb"),
        Weekday::Sun => localized(locale, "Sun", "So", "dom"),
    };
    format!("{weekday} {:02}", date.day())
}

fn window_range(window: &TimeWindow, short: bool) -> String {
    let pattern = if short { "%H" } else { "%H:%M" };
    let ends_at_midnight = window.start.date() != window.end.date() && window.end.hour() == 0;
    let end = if ends_at_midnight {
        if short { "24".into() } else { "24:00".into() }
    } else {
        window.end.format(pattern).to_string()
    };
    format!("{}–{end}", window.start.format(pattern))
}

fn task_short_localized(task: &TaskId, fallback_name: &str, locale: LocaleCode) -> String {
    let (de, es) = match task {
        TaskId::SiteAccess => ("Standortzugang", "Acceso al sitio"),
        TaskId::MajorCorrectiveMaintenance => ("Große Instandsetzung", "Mantenimiento mayor"),
        TaskId::CraneOperation => ("Kranbetrieb", "Operación de grúa"),
        TaskId::BladeReplacement => ("Rotorblattaustausch", "Sustitución de pala"),
        TaskId::BladeDelaminationRepair => ("Rotorblattreparatur", "Reparación de pala"),
        TaskId::TowerNacelleInspection => ("Turminspektion", "Inspección de torre"),
        TaskId::Custom(_) => return fallback_name.to_owned(),
    };
    match locale {
        LocaleCode::En => task.short_label().to_owned(),
        LocaleCode::De => de.to_owned(),
        LocaleCode::Es => es.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use nsh_core::platform::Os;
    use nsh_engine::{ColorScheme, EngineConfig, Environment, Root};
    use nsh_testing::{Headless, MemoryStorage};

    use super::*;

    fn start_windows(locale: &str, mut entries: Vec<(String, String)>) -> Result<Headless, String> {
        entries.push(("hackstem.language_pref.v1".into(), locale.into()));
        entries.push(("hackstem.weather_provider.v1".into(), "fixture".into()));
        let mut app = Headless::start(EngineConfig {
            storage: Some(MemoryStorage::new(entries)),
            environment: Environment {
                os: Os::MacOs,
                color_scheme: if locale == "en" {
                    ColorScheme::Light
                } else {
                    ColorScheme::Dark
                },
                reduce_motion: locale != "en",
                ..Environment::default()
            },
            ..EngineConfig::new(
                Root::of::<crate::App>()
                    .tokens(crate::ui::theme::embedded_theme_tokens())
                    .translations(crate::state::embedded_translations()),
            )
        })
        .map_err(|error| error.to_string())?;
        app.first_render()?;
        app.press("id:nav-tab-windows")?;
        app.wait_for("id:windows-24h")?;
        Ok(app)
    }

    #[test]
    fn hourly_details_and_seven_day_selection_use_the_full_forecast() -> Result<(), String> {
        let mut app = start_windows("en", Vec::new())?;
        assert!(app.shows("BEST WINDOWS FOR BLADE REPAIR"));
        assert!(app.screen().selected("id:windows-seg-24h")?);
        assert_eq!(
            app.screen().count("id:hour-vertical-list >> role:button")?,
            24
        );
        assert!(
            app.screen()
                .matches("id:best-window-today >> text:08:00–14:00")?
        );
        assert!(
            app.screen()
                .matches("id:best-window-tomorrow >> text:06:00–20:00")?
        );
        assert!(app.screen().matches("id:hour-08 >> text:Now")?);
        app.press("id:hour-14")?;
        assert!(app.screen().selected("id:hour-14")?);
        assert_eq!(
            app.screen().accessibility_state("id:hour-14")?.expanded,
            Some(true)
        );
        assert!(
            app.screen()
                .matches("id:hour-hazard-inspector >> text:Lightning 18 %")?
        );
        assert!(
            app.screen()
                .matches("id:hour-hazard-inspector >> text:warn ≥ 2 % · limit < 5 %")?
        );
        app.press("id:hour-14")?;
        assert!(!app.screen().matches("id:hour-hazard-inspector")?);
        assert_eq!(
            app.screen().accessibility_state("id:hour-14")?.expanded,
            Some(false)
        );

        app.press("id:windows-seg-7d")?;
        assert!(app.screen().selected("id:windows-seg-7d")?);
        assert!(
            app.screen()
                .matches("id:best-window-tomorrow >> text:06:00–20:00")?
        );
        assert!(
            app.screen().matches(
                "label:Thu 03 · 08–14 · 00–06 No data · 06–12 Caution · 12–18 No-go · 18–24 Caution"
            )?,
            "{}",
            app.screen().texts().join(" | ")
        );
        assert!(
            app.screen()
                .matches("label:Fri 04 · 06–20 · 00–06 Caution · 06–12 Go · 12–18 Go · 18–24 Go")?
        );
        assert!(
            app.screen()
                .matches("id:day-2026-12-09 >> text:No window")?
        );
        app.press("id:day-2026-12-04")?;
        assert!(app.screen().selected("id:day-2026-12-04")?);
        assert!(!app.screen().selected("id:day-2026-12-03")?);
        app.press("id:windows-seg-24h")?;
        assert!(app.screen().matches("id:hour-08 >> text:Now")?);
        Ok(())
    }

    #[test]
    fn pull_to_refresh_updates_the_localized_hourly_forecast() -> Result<(), String> {
        let mut fixture: serde_json::Value =
            serde_json::from_str(hackstem_providers::weather::fixture::EMBEDDED_HARDEGSEN_FIXTURE)
                .map_err(|error| error.to_string())?;
        fixture["site"] = serde_json::json!({
            "id": "hardegsen", "name": "Hardegsen Wind Farm", "lat": 51.65, "lon": 9.83,
            "timezone": "Europe/Berlin"
        });
        fixture["source"] = "fixture".into();
        fixture["hours"][2]["wind_speed_ms"] = 6.3.into();

        for (locale, now, original_wind, refreshed_wind, friday) in [
            ("de", "Jetzt", "Wind 6,3 m/s", "Wind 6,2 m/s", "Fr 04"),
            ("es", "Ahora", "Viento 6,3 m/s", "Viento 6,2 m/s", "vie 04"),
        ] {
            let mut app = start_windows(
                locale,
                vec![("hackstem.forecast.v1.hardegsen".into(), fixture.to_string())],
            )?;
            assert!(app.screen().matches(&format!("id:hour-08 >> text:{now}"))?);
            assert!(app.shows(original_wind));
            app.drag("id:hour-08", point(px(0.0), px(300.0)))?;
            app.wait_for(refreshed_wind)?;
            app.press("id:windows-seg-7d")?;
            assert!(
                app.screen()
                    .matches(&format!("id:day-2026-12-04 >> text:{friday}"))?
            );
        }
        Ok(())
    }

    fn fixture_forecast() -> ForecastSeries {
        use hackstem_providers::weather::fixture::FixtureProvider;
        use hackstem_providers::{WeatherFetchSpec, WeatherProvider};

        let site = hackstem_core::config::load_embedded_sites_config()
            .expect("embedded sites")
            .sites
            .into_iter()
            .find(|site| site.id == "hardegsen")
            .expect("Hardegsen site");
        FixtureProvider
            .parse_responses(
                &WeatherFetchSpec {
                    site,
                    from_epoch_ms: 0,
                    to_epoch_ms: 0,
                    forecast_days: 2,
                },
                &[],
                0,
            )
            .expect("embedded forecast")
    }

    #[test]
    fn cached_hourly_outlook_skips_past_hours_and_marks_current_hour() {
        let forecast = fixture_forecast();
        let first_day = forecast.hours[0].local_time.date();
        let current = forecast
            .hours
            .iter()
            .find(|hour| hour.local_time.date() > first_day && hour.local_time.hour() == 10)
            .expect("second-day 10:00 hour");
        let mut cached = forecast.clone();
        cached.source = "open_meteo".into();
        let task = hackstem_core::config::load_embedded_tasks_config()
            .expect("embedded tasks")
            .find(&TaskId::BladeDelaminationRepair)
            .expect("blade repair task")
            .clone();

        let rows = hourly_outlook_at(&cached, &task, current.epoch_ms);
        assert_eq!(
            rows.first().map(|row| row.evaluation.epoch_ms),
            Some(current.epoch_ms)
        );
        assert!(rows.first().is_some_and(|row| row.is_now));
        assert!(
            rows.iter()
                .all(|row| row.evaluation.epoch_ms >= current.epoch_ms)
        );
        let fixture_rows = hourly_outlook_at(&forecast, &task, effective_now_ms(&forecast));
        let fetched_hour = forecast
            .hours
            .iter()
            .find(|hour| hour.epoch_ms >= forecast.fetched_at_epoch_ms)
            .expect("fixture fetch hour");
        assert_eq!(
            fixture_rows.first().map(|row| row.evaluation.epoch_ms),
            Some(fetched_hour.epoch_ms)
        );
        assert!(
            hourly_outlook_at(&cached, &task, forecast.hours.last().unwrap().epoch_ms + 1)
                .is_empty()
        );
    }

    #[test]
    fn cached_day_schedules_start_today_and_skip_past_hours() {
        let forecast = fixture_forecast();
        let first_day = forecast.hours[0].local_time.date();
        let current = forecast
            .hours
            .iter()
            .find(|hour| hour.local_time.date() > first_day && hour.local_time.hour() == 10)
            .expect("second-day 10:00 hour");
        let mut cached = forecast.clone();
        cached.source = "open_meteo".into();
        let task = hackstem_core::config::load_embedded_tasks_config()
            .expect("embedded tasks")
            .find(&TaskId::BladeDelaminationRepair)
            .expect("blade repair task")
            .clone();

        let days = day_schedules_at(&cached, &task, 1, None, current.epoch_ms);
        assert_eq!(days[0].date, current.local_time.date());
        assert!(
            days[0]
                .best
                .as_ref()
                .is_none_or(|window| window.start >= current.local_time)
        );
        let fixture_days = day_schedules(&forecast, &task, 1, None);
        assert_eq!(fixture_days[0].date, first_day);
    }
}
