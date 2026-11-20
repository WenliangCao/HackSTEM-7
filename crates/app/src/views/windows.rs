use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};
use hackstem_core::{HourEvaluation, MetricKind, Role, TimeWindow, evaluator};
use nsh_base::theme;
use nsh_core::prelude::*;

use crate::state::{AppStore, app_store};
use crate::ui::controls::{
    ButtonVariant, app_button, empty_state, section_title, status_badge, surface_card,
};
use crate::ui::motion::{FAST_MS, enter_fade_up};
use crate::ui::theme::{SemanticTone, caution_tone, go_tone, neutral_tone, nogo_tone};

use super::decision::{localized, metric_label, metric_row};

pub fn windows_view() -> impl IntoElement {
    let store = app_store();
    scroll().test_id("windows-scroll").flex_1().child(
        view().p_4().gap_4().child(
            when(
                move || store.role.get() == Role::SiteTechnician,
                move || technician_windows(store),
            )
            .otherwise(move || manager_windows(store)),
        ),
    )
}

fn technician_windows(store: AppStore) -> impl IntoElement {
    view()
        .test_id("windows-technician")
        .gap_4()
        .child(
            text(move || t!("windows_24h_title"))
                .text_lg()
                .font_weight(FontWeight::BOLD),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(status_badge(move || t!("windows_suitable"), go_tone))
                .child(status_badge(move || t!("windows_caution"), caution_tone))
                .child(status_badge(move || t!("windows_unsafe"), nogo_tone)),
        )
        .child(
            view()
                .test_id("qualifying-windows")
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(each(
                    move || {
                        store
                            .report
                            .with(|report| report.all_windows_in_horizon.clone())
                    },
                    |window| window.start,
                    move |window, _| {
                        status_badge(
                            move || window.with(window_label),
                            move || {
                                if window.with(|window| window.has_warn) {
                                    caution_tone()
                                } else {
                                    go_tone()
                                }
                            },
                        )
                        .tabular_nums()
                    },
                )),
        )
        .child(when(
            move || {
                store
                    .report
                    .with(|report| report.all_windows_in_horizon.is_empty())
            },
            move || empty_state(move || t!("windows_no_slots")),
        ))
        .child(
            text(move || t!("windows_tap_hint"))
                .text_sm()
                .text_color(move || theme().muted_foreground),
        )
        .child(
            scroll()
                .test_id("hour-safety-strip")
                .horizontal()
                .h_28()
                .child(view().flex_row().gap_2().items_start().child(each(
                    move || {
                        store.report.with(|report| {
                            report.hourly.iter().take(24).cloned().collect::<Vec<_>>()
                        })
                    },
                    |hour| hour.local_time,
                    move |hour, index| {
                        let time = hour.with_untracked(|hour| hour.local_time);
                        app_button(
                            move || hour.with(|hour| hour.local_time.format("%H:%M").to_string()),
                            ButtonVariant::Secondary,
                            move || store.selected_hour_index.set(Some(index.get_untracked())),
                        )
                        .test_id(&format!("hour-{}", time.format("%H")))
                        .accessibility_label(move || {
                            Some(
                                hour.with(|hour| {
                                    format!(
                                        "{} · {}",
                                        hour.local_time.format("%Y-%m-%d %H:%M"),
                                        hour_status(hour)
                                    )
                                })
                                .into(),
                            )
                        })
                        .selected(move || store.selected_hour_index.get() == Some(index.get()))
                        .w_28()
                        .min_h(px(80.0))
                        .px_2()
                        .gap_1()
                        .border_2()
                        .border_color(move || {
                            if store.selected_hour_index.get() == Some(index.get()) {
                                theme().ring
                            } else {
                                hour.with(hour_tone).solid
                            }
                        })
                        .bg(move || hour.with(hour_tone).surface)
                        .transition_colors()
                        .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
                        .tabular_nums()
                        .child(
                            text(move || hour.with(hour_status))
                                .text_xs()
                                .text_color(move || hour.with(hour_tone).on_surface),
                        )
                        .child(
                            text(move || {
                                hour.with(|hour| {
                                    hour.violated_metrics.first().map_or("✓", |metric| {
                                        metric_label(*metric, store.locale.get())
                                    })
                                })
                            })
                            .text_xs()
                            .text_color(move || hour.with(hour_tone).on_surface),
                        )
                    },
                ))),
        )
        .child(hour_inspector(store))
}

fn hour_inspector(store: AppStore) -> impl IntoElement {
    let selected = computed(move || {
        let index = store.selected_hour_index.get();
        store
            .report
            .with(|report| index.and_then(|index| report.hourly.get(index).cloned()))
    });
    when(
        move || selected.with(Option::is_some),
        move || {
            surface_card()
                .test_id("hour-hazard-inspector")
                .when(!reduce_motion(), |card| card.bind_motion(&enter_fade_up()))
                .child(section_title(move || {
                    localized(
                        store.locale.get(),
                        "Hour Hazard Inspector",
                        "Stündliche Gefahrenprüfung",
                        "Inspector de riesgos por hora",
                    )
                }))
                .child(
                    text(move || {
                        selected.with(|hour| {
                            hour.as_ref().map_or_else(String::new, |hour| {
                                format!(
                                    "{} · {}",
                                    hour.local_time.format("%Y-%m-%d %H:%M"),
                                    store.report.with(|report| report.site.timezone.clone())
                                )
                            })
                        })
                    })
                    .test_id("inspector-timestamp")
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums(),
                )
                .child(
                    status_badge(
                        move || {
                            selected.with(|hour| {
                                hour.as_ref()
                                    .map_or_else(|| t!("windows_unsafe"), hour_status)
                            })
                        },
                        move || {
                            selected.with(|hour| hour.as_ref().map_or_else(nogo_tone, hour_tone))
                        },
                    )
                    .test_id("inspector-status"),
                )
                .child(each(
                    move || {
                        selected.with(|hour| {
                            hour.as_ref()
                                .map_or_else(Vec::new, |hour| hour.checks.clone())
                        })
                    },
                    |check| check.metric,
                    move |check, _| metric_row(check, store, "inspector"),
                ))
        },
    )
}

fn hour_status(hour: &HourEvaluation) -> String {
    if !hour.suitable {
        t!("windows_unsafe")
    } else if hour.has_warn {
        t!("windows_caution")
    } else {
        t!("windows_suitable")
    }
}

fn hour_tone(hour: &HourEvaluation) -> SemanticTone {
    if !hour.suitable {
        nogo_tone()
    } else if hour.has_warn {
        caution_tone()
    } else {
        go_tone()
    }
}

fn window_label(window: &TimeWindow) -> String {
    let start = window.start.format("%d %b %H:%M");
    let end = if window.start.date() == window.end.date() {
        window.end.format("%H:%M")
    } else {
        window.end.format("%d %b %H:%M")
    };
    format!("{start}–{end} ({}h)", window.hours)
}

#[derive(Clone, PartialEq)]
struct DaySchedule {
    date: NaiveDate,
    observed_hours: usize,
    windows: Vec<TimeWindow>,
    blocking_hazard: Option<MetricKind>,
}

impl DaySchedule {
    fn best_window(&self) -> Option<&TimeWindow> {
        self.windows.iter().max_by_key(|window| {
            (
                window.hours,
                !window.has_warn,
                std::cmp::Reverse(window.start),
            )
        })
    }

    fn tone(&self) -> SemanticTone {
        if self.observed_hours == 0 {
            neutral_tone()
        } else if self.windows.is_empty() {
            nogo_tone()
        } else if self.blocking_hazard.is_some()
            || self.observed_hours < 24
            || self.windows.iter().any(|window| window.has_warn)
        {
            caution_tone()
        } else {
            go_tone()
        }
    }
}

fn manager_windows(store: AppStore) -> impl IntoElement {
    let days = computed(move || {
        let report = store.report.get();
        let mut groups: BTreeMap<NaiveDate, Vec<HourEvaluation>> = BTreeMap::new();
        for hour in &report.hourly {
            groups
                .entry(hour.local_time.date())
                .or_default()
                .push(hour.clone());
        }
        let Some(first_date) = report.hourly.first().map(|hour| hour.local_time.date()) else {
            return Vec::new();
        };
        let required = store
            .task_spec(report.task)
            .min_consecutive_hours
            .unwrap_or_else(|| report.planned.duration_hours().max(1));
        (0..7)
            .map(|offset| {
                let date = first_date + Duration::days(offset);
                let hours = groups.remove(&date).unwrap_or_default();
                let mut hazards: Vec<(MetricKind, usize)> = Vec::new();
                for metric in hours.iter().flat_map(|hour| &hour.violated_metrics) {
                    if let Some((_, count)) = hazards.iter_mut().find(|(kind, _)| kind == metric) {
                        *count += 1;
                    } else {
                        hazards.push((*metric, 1));
                    }
                }
                hazards.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
                DaySchedule {
                    date,
                    observed_hours: hours.len(),
                    windows: evaluator::find_windows(&hours, required),
                    blocking_hazard: hazards.first().map(|(metric, _)| *metric),
                }
            })
            .collect::<Vec<_>>()
    });
    view()
        .test_id("windows-manager")
        .gap_4()
        .child(
            text(move || t!("windows_7d_title"))
                .text_lg()
                .font_weight(FontWeight::BOLD),
        )
        .child(view().test_id("daily-schedule-matrix").gap_3().child(each(
            move || days.get(),
            |day| day.date,
            move |day, _| {
                let date = day.with_untracked(|day| day.date);
                let selected = move || {
                    store
                        .report
                        .with(|report| report.planned.start.date() == date)
                };
                app_button(
                    move || day.with(|day| day.date.format("%a %d %b %Y").to_string()),
                    ButtonVariant::Secondary,
                    move || {
                        let base = store.forecast.with_untracked(|forecast| {
                            forecast.hours.first().map(|hour| hour.local_time.date())
                        });
                        if let Some(base) = base {
                            store.set_planned_window(
                                (date - base).num_days(),
                                store.planned_start_hour.get_untracked(),
                                store.planned_duration_hours.get_untracked(),
                            );
                        }
                    },
                )
                .test_id(&format!("day-{date}"))
                .accessibility_label(move || {
                    Some(format!("{} · {}", t!("planned_period"), date).into())
                })
                .selected(selected)
                .items_start()
                .p_4()
                .gap_2()
                .border_2()
                .border_color(move || {
                    if selected() {
                        theme().ring
                    } else {
                        theme().border
                    }
                })
                .bg(move || theme().card)
                .transition_colors()
                .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
                .tabular_nums()
                .child(
                    text(move || {
                        day.with(|day| {
                            format!(
                                "{} · {} / 24h",
                                localized(
                                    store.locale.get(),
                                    "Qualifying windows",
                                    "Geeignete Fenster",
                                    "Ventanas válidas"
                                ),
                                day.observed_hours
                            )
                        })
                    })
                    .text_sm()
                    .text_color(move || theme().muted_foreground),
                )
                .child(
                    text(move || {
                        day.with(|day| {
                            format!(
                                "{}: {}",
                                localized(
                                    store.locale.get(),
                                    "Window count",
                                    "Fensteranzahl",
                                    "Número de ventanas"
                                ),
                                day.windows.len()
                            )
                        })
                    })
                    .text_sm()
                    .text_color(move || theme().muted_foreground),
                )
                .child(
                    text(move || {
                        day.with(|day| {
                            day.best_window()
                                .map_or_else(|| t!("windows_no_slots").to_string(), window_label)
                        })
                    })
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || theme().foreground),
                )
                .child(status_badge(
                    move || {
                        day.with(|day| {
                            if day.observed_hours == 0 {
                                localized(
                                    store.locale.get(),
                                    "Forecast unavailable",
                                    "Prognose nicht verfügbar",
                                    "Pronóstico no disponible",
                                )
                                .into()
                            } else if day.windows.is_empty() {
                                t!("windows_unsafe")
                            } else if day.blocking_hazard.is_some()
                                || day.observed_hours < 24
                                || day.windows.iter().any(|window| window.has_warn)
                            {
                                t!("windows_caution")
                            } else {
                                t!("windows_suitable")
                            }
                        })
                    },
                    move || day.with(DaySchedule::tone),
                ))
                .child(when(
                    move || day.with(|day| day.blocking_hazard.is_some()),
                    move || {
                        text(move || {
                            day.with(|day| {
                                format!(
                                    "{}: {}",
                                    localized(
                                        store.locale.get(),
                                        "Blocking hazard",
                                        "Blockierende Gefahr",
                                        "Peligro limitante"
                                    ),
                                    day.blocking_hazard.map_or("", |metric| metric_label(
                                        metric,
                                        store.locale.get()
                                    ))
                                )
                            })
                        })
                        .text_sm()
                        .text_color(move || day.with(DaySchedule::tone).on_surface)
                    },
                ))
            },
        )))
        .child(when(
            move || days.with(Vec::is_empty),
            move || empty_state(move || t!("windows_no_slots")),
        ))
}
