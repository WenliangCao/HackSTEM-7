use chrono::{Duration, NaiveDate, NaiveDateTime};
use hackstem_core::model::FactorReading;
use hackstem_core::{
    Action, AssessmentReport, LocaleCode, MetricKind, MetricStatus, PlannedPeriod, RiskLevel,
    TaskId, TimeWindow, evaluator,
};
use hackstem_providers::AiProtocolKind;
use nsh_base::{ButtonElement, SheetEvent, button, sheet, theme};
use nsh_core::prelude::*;

use crate::state::{AppStore, ai_protocol_display_name, app_store};
use crate::ui::controls::{empty_state, grouped_card, list_divider, section_title, sheet_grabber};
use crate::ui::icons::{Icon, dynamic_icon_view, icon_tile, icon_view};
use crate::ui::motion::{BASE_MS, FAST_MS, enter_fade_up};
use crate::ui::theme::{
    action_tone, caution_tone, go_tone, hero_chip_bg, hero_foreground, metric_tone, nogo_tone,
    scrim_color, text_subtle,
};

const TIMELINE_HOURS: std::ops::Range<u32> = 6..22;

pub fn decision_view() -> impl IntoElement {
    let store = app_store();
    let factors = computed(move || store.report.with(evaluator::window_factor_readings));
    view().flex_1().min_h(px(0.0)).child(
        scroll()
            .test_id("decision-scroll")
            .flex_1()
            .refreshing(store.loading_forecast)
            .on_refresh(move || store.refresh_forecast())
            .child(
                view()
                    .p_4()
                    .gap_4()
                    .child(task_context_row(store))
                    .child(decision_hero(store, factors))
                    .child(today_timeline(store))
                    .child(factors_section(store, factors))
                    .child(guidance_card(store)),
            ),
    )
}

fn row_button() -> ButtonElement {
    button()
        .flex_row()
        .items_center()
        .transition_colors()
        .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
        .hover(|style| style.bg(|| theme().muted))
        .active(|style| style.bg(|| theme().accent))
        .focus_visible(|style| style.outline(px(2.0)).outline_color(|| theme().ring))
}

fn task_context_row(store: AppStore) -> impl IntoElement {
    row_button()
        .test_id("task-context-row")
        .rounded(px(16.0))
        .bg(|| theme().card)
        .px(px(14.0))
        .py(px(12.0))
        .gap_3()
        .on_press(move || store.task_sheet_open.set(true))
        .child(icon_tile(
            Icon::Wrench,
            18.0,
            36.0,
            10.0,
            || theme().accent,
            || theme().primary,
        ))
        .child(
            view()
                .flex_1()
                .gap(px(2.0))
                .child(
                    text(move || {
                        let id = store.task_id.get();
                        task_label(&id, &store.task_spec(&id).name, store.locale.get())
                    })
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(|| theme().foreground),
                )
                .child(
                    text(move || {
                        let locale = store.locale.get();
                        let offset = store.planned_day_offset.get();
                        store.report.with(|report| {
                            let period = report.planned;
                            let today = period.start.date() - Duration::days(offset);
                            let day = day_label(period.start.date(), today, locale);
                            let planned = localized(locale, "planned", "geplant", "previsto");
                            let end = time_label(period.end, period.start.date(), today, locale);
                            format!("{day} · {planned} {}–{end}", period.start.format("%H:%M"))
                        })
                    })
                    .test_id("planned-period-readout")
                    .text_size(px(13.0))
                    .tabular_nums()
                    .text_color(|| theme().muted_foreground),
                ),
        )
        .child(icon_view(Icon::ChevronsUpDown, 18.0, text_subtle))
}

fn decision_hero(store: AppStore, factors: Memo<Vec<FactorReading>>) -> impl IntoElement {
    let verdict = computed(move || {
        store
            .report
            .with(|report| (report.action, report.risk_level))
    });
    view()
        .test_id("decision-hero")
        .w_full()
        .rounded(px(24.0))
        .p(px(20.0))
        .gap(px(6.0))
        .bg(move || action_tone(verdict.get().0).solid)
        .transition_colors()
        .duration(move || if reduce_motion() { 0.0 } else { BASE_MS })
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    text(move || match verdict.get().0 {
                        Action::Go => t!("action_go"),
                        Action::Delay => t!("action_delay"),
                        Action::NoGo => t!("action_nogo"),
                    })
                    .test_id("decision-action-badge")
                    .text_size(px(48.0))
                    .font_weight(FontWeight::EXTRA_BOLD)
                    .text_color(hero_foreground),
                )
                .child(when(
                    move || verdict.get() != (Action::Go, RiskLevel::Low),
                    move || {
                        view()
                            .test_id("decision-risk-badge")
                            .flex_row()
                            .items_center()
                            .rounded(px(14.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .gap(px(6.0))
                            .bg(hero_chip_bg)
                            .child(dynamic_icon_view(
                                move || match verdict.get().0 {
                                    Action::Go => Icon::TriangleAlert,
                                    Action::Delay => Icon::Hourglass,
                                    Action::NoGo => Icon::OctagonX,
                                },
                                14.0,
                                hero_foreground,
                            ))
                            .child(
                                text(move || match verdict.get().0 {
                                    Action::Go => t!("chip_with_caution"),
                                    Action::Delay => t!("chip_starts_later"),
                                    Action::NoGo => t!("chip_not_today"),
                                })
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(hero_foreground),
                            )
                    },
                )),
        )
        .child(
            text(move || {
                if verdict.get().0 == Action::NoGo {
                    t!("next_safe_window_label")
                } else {
                    t!("safe_window_label")
                }
            })
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(|| hero_foreground().opacity(0.8)),
        )
        .child(
            text(move || {
                let locale = store.locale.get();
                let offset = store.planned_day_offset.get();
                store.report.with(|report| {
                    let planned_day = report.planned.start.date();
                    let today = planned_day - Duration::days(offset);
                    display_window(report).map_or_else(
                        || t!("no_safe_window"),
                        |window| {
                            let start = time_label(window.start, planned_day, today, locale);
                            let end = time_label(window.end, window.start.date(), today, locale);
                            format!("{start} – {end}")
                        },
                    )
                })
            })
            .test_id("decision-window")
            .tabular_nums()
            .font_weight(FontWeight::BOLD)
            .text_color(hero_foreground)
            .text_size(move || {
                store.report.with(|report| {
                    if display_window(report).is_some_and(|window| {
                        window.start.date() == report.planned.start.date()
                            && window.end.date() == window.start.date()
                    }) {
                        px(32.0)
                    } else {
                        px(24.0)
                    }
                })
            }),
        )
        .child(
            text(move || {
                let locale = store.locale.get();
                let offset = store.planned_day_offset.get();
                store.report.with(|report| {
                    factors.with(|factors| decision_reason(report, factors, offset, locale))
                })
            })
            .test_id("decision-reason")
            .text_size(px(15.0))
            .tabular_nums()
            .text_color(|| hero_foreground().opacity(0.92)),
        )
}

fn display_window(report: &AssessmentReport) -> Option<&TimeWindow> {
    report.recommended_window.as_ref().or_else(|| {
        report
            .all_windows_in_horizon
            .iter()
            .filter(|window| window.start >= report.planned.end)
            .min_by_key(|window| window.start)
    })
}

fn day_label(date: NaiveDate, today: NaiveDate, locale: LocaleCode) -> String {
    match (date - today).num_days() {
        0 => localized(locale, "Today", "Heute", "Hoy").into(),
        1 => localized(locale, "Tomorrow", "Morgen", "Mañana").into(),
        _ => date
            .format(localized(locale, "%d/%m", "%d.%m.", "%d/%m"))
            .to_string(),
    }
}

fn time_label(
    time: NaiveDateTime,
    same_day: NaiveDate,
    today: NaiveDate,
    locale: LocaleCode,
) -> String {
    if time.date() == same_day {
        time.format("%H:%M").to_string()
    } else {
        format!(
            "{} {}",
            day_label(time.date(), today, locale),
            time.format("%H:%M")
        )
    }
}

fn decision_reason(
    report: &AssessmentReport,
    factors: &[FactorReading],
    offset: i64,
    locale: LocaleCode,
) -> String {
    let planned_day = report.planned.start.date();
    let today = planned_day - Duration::days(offset);
    let time = |hour| time_label(hour, planned_day, today, locale);
    let hazards = evaluator::post_window_hazards(report);
    match (report.action, report.recommended_window.as_ref()) {
        (Action::Go, Some(window)) => {
            let finish = time(window.end);
            if let Some(hazard) = hazards.first() {
                let metric = metric_label(hazard.metric, locale);
                let limit = metric_value(hazard.limit, hazard.metric, locale);
                let onset = time(hazard.span_start.unwrap_or(hazard.peak_hour));
                if hazard.metric.is_lower_bound() {
                    match locale {
                        LocaleCode::En => format!(
                            "Finish by {finish}. {metric} drops below {limit} from {onset}."
                        ),
                        LocaleCode::De => format!(
                            "Bis {finish} fertig werden. {metric} fällt ab {onset} unter {limit}."
                        ),
                        LocaleCode::Es => format!(
                            "Termina antes de las {finish}. {metric} baja de {limit} desde las {onset}."
                        ),
                    }
                } else {
                    match locale {
                        LocaleCode::En => {
                            let verb = if hazard.metric == MetricKind::WindGustMs {
                                "exceed"
                            } else {
                                "exceeds"
                            };
                            format!(
                                "Finish by {finish}. {metric} {verb} the {limit} limit from {onset}."
                            )
                        }
                        LocaleCode::De => format!(
                            "Bis {finish} fertig werden. {metric} überschreitet ab {onset} die Grenze von {limit}."
                        ),
                        LocaleCode::Es => format!(
                            "Termina antes de las {finish}. {metric} supera el límite de {limit} desde las {onset}."
                        ),
                    }
                }
            } else if window.end < report.planned.end || window.start > report.planned.start {
                localized(
                    locale,
                    "Work only during the safe window shown.",
                    "Nur im angezeigten sicheren Zeitfenster arbeiten.",
                    "Trabaja solo en la ventana segura indicada.",
                )
                .into()
            } else if let Some(warning) = factors
                .first()
                .filter(|reading| reading.status == MetricStatus::Warn)
            {
                let metric = metric_label(warning.metric, locale);
                match locale {
                    LocaleCode::En => format!("All planned hours pass. Close to limit: {metric}."),
                    LocaleCode::De => format!(
                        "Alle geplanten Stunden sind geeignet. Nahe am Grenzwert: {metric}."
                    ),
                    LocaleCode::Es => {
                        format!("Todas las horas previstas son aptas. Cerca del límite: {metric}.")
                    }
                }
            } else if report.is_stale {
                localized(
                    locale,
                    "Within limits on the cached forecast. Refresh before starting.",
                    "Laut gespeicherter Prognose innerhalb der Grenzwerte. Vor dem Start aktualisieren.",
                    "Dentro de los límites según el pronóstico guardado. Actualízalo antes de empezar.",
                )
                .into()
            } else {
                localized(
                    locale,
                    "Whole planned period is within limits.",
                    "Der gesamte geplante Zeitraum liegt innerhalb der Grenzwerte.",
                    "Todo el periodo previsto está dentro de los límites.",
                )
                .into()
            }
        }
        (Action::Delay, Some(window)) => {
            let start = time(window.start);
            let last_hazard = report
                .hourly
                .iter()
                .find(|hour| window.start - hour.local_time == Duration::hours(1) && !hour.suitable)
                .and_then(|hour| hour.violated_metrics.first());
            if let Some(metric) = last_hazard {
                let metric = metric_label(*metric, locale);
                match locale {
                    LocaleCode::En => {
                        format!("Start at {start}, after the risk from {metric} clears.")
                    }
                    LocaleCode::De => {
                        format!("Ab {start} starten. Die Gefahr durch {metric} ist dann vorüber.")
                    }
                    LocaleCode::Es => {
                        format!("Empieza a las {start}, cuando pase el riesgo por {metric}.")
                    }
                }
            } else {
                match locale {
                    LocaleCode::En => {
                        format!("Start at {start} to get enough consecutive safe hours.")
                    }
                    LocaleCode::De => format!(
                        "Um {start} starten, damit genügend sichere Stunden am Stück bleiben."
                    ),
                    LocaleCode::Es => format!(
                        "Empieza a las {start} para disponer de suficientes horas seguras consecutivas."
                    ),
                }
            }
        }
        _ => {
            if let Some(hazard) = hazards.first() {
                let metric = metric_label(hazard.metric, locale);
                let actual = metric_value(hazard.actual, hazard.metric, locale);
                let limit = metric_value(hazard.limit, hazard.metric, locale);
                match locale {
                    LocaleCode::En => format!(
                        "{metric} outside limits during the plan ({actual}, limit {limit}). Pick another day."
                    ),
                    LocaleCode::De => format!(
                        "{metric} außerhalb der Grenzwerte ({actual}, Grenze {limit}). Anderen Tag wählen."
                    ),
                    LocaleCode::Es => format!(
                        "{metric} fuera de los límites durante el periodo ({actual}, límite {limit}). Elige otro día."
                    ),
                }
            } else {
                localized(
                    locale,
                    "Too few confirmed safe hours in a row. Pick another day.",
                    "Zu wenige bestätigte sichere Stunden am Stück. Anderen Tag wählen.",
                    "Hay muy pocas horas seguras consecutivas confirmadas. Elige otro día.",
                )
                .into()
            }
        }
    }
}

fn today_timeline(store: AppStore) -> impl IntoElement {
    let planned = computed(move || store.report.with(|report| report.planned));
    view()
        .test_id("today-timeline")
        .rounded(px(20.0))
        .p_4()
        .gap_2()
        .bg(|| theme().card)
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    text(move || {
                        let offset = store.planned_day_offset.get();
                        if offset == 0 {
                            t!("today_timeline_title")
                        } else {
                            let date = planned.get().start.date();
                            let day =
                                day_label(date, date - Duration::days(offset), store.locale.get());
                            format!("{day}, 06–22")
                        }
                    })
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .tabular_nums()
                    .text_color(|| theme().foreground),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(legend_item(|| t!("legend_go"), || go_tone().bar))
                        .child(legend_item(|| t!("legend_caution"), || caution_tone().bar))
                        .child(legend_item(|| t!("legend_nogo"), || nogo_tone().bar)),
                ),
        )
        .child(
            view()
                .flex_row()
                .h(px(28.0))
                .gap(px(2.0))
                .children(TIMELINE_HOURS.map(|hour| {
                    let status = computed(move || {
                        let task = store.task_spec(&store.task_id.get());
                        let (start, existing) = store.report.with(|report| {
                            let start = timeline_hour(report.planned, hour);
                            let existing = report
                                .hourly
                                .iter()
                                .find(|reading| reading.local_time == start)
                                .map(hour_eval_status);
                            (start, existing)
                        });
                        if existing.is_some() {
                            return existing;
                        }
                        store.forecast.with(|forecast| {
                            forecast
                                .hours
                                .iter()
                                .find(|weather| weather.local_time == start)
                                .map(|weather| {
                                    hour_eval_status(&evaluator::evaluate_hour(weather, &task))
                                })
                        })
                    });
                    view()
                        .flex_1()
                        .h_full()
                        .when(hour == TIMELINE_HOURS.start, |segment| {
                            segment.rounded_l(px(6.0)).rounded_r(px(2.0))
                        })
                        .when(hour == TIMELINE_HOURS.end - 1, |segment| {
                            segment.rounded_l(px(2.0)).rounded_r(px(6.0))
                        })
                        .when(
                            hour > TIMELINE_HOURS.start && hour < TIMELINE_HOURS.end - 1,
                            |segment| segment.rounded(px(2.0)),
                        )
                        .bg(move || {
                            status
                                .get()
                                .map_or_else(|| theme().muted, |status| metric_tone(status).bar)
                        })
                        .accessible(true)
                        .label(move || {
                            let label = match status.get() {
                                Some(MetricStatus::Ok) => t!("legend_go"),
                                Some(MetricStatus::Warn) => t!("legend_caution"),
                                Some(MetricStatus::Exceeded) => t!("legend_nogo"),
                                None => localized(
                                    store.locale.get(),
                                    "No data",
                                    "Keine Daten",
                                    "Sin datos",
                                )
                                .into(),
                            };
                            format!("{hour:02}:00 · {label}")
                        })
                })),
        )
        .child(
            view()
                .flex_row()
                .h(px(4.0))
                .gap(px(2.0))
                .children(TIMELINE_HOURS.map(|hour| {
                    view().flex_1().h_full().child(when(
                        move || {
                            let period = planned.get();
                            let start = timeline_hour(period, hour);
                            start < period.end && start + Duration::hours(1) > period.start
                        },
                        || view().h_full().rounded(px(2.0)).bg(|| theme().primary),
                    ))
                })),
        )
        .child(
            view()
                .flex_row()
                .gap(px(2.0))
                .children(TIMELINE_HOURS.map(|hour| {
                    view()
                        .flex_1()
                        .when((hour - TIMELINE_HOURS.start).is_multiple_of(4), |slot| {
                            slot.child(
                                text(format!("{hour:02}"))
                                    .text_size(px(11.0))
                                    .tabular_nums()
                                    .text_color(text_subtle),
                            )
                        })
                })),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    view()
                        .w(px(14.0))
                        .h(px(4.0))
                        .rounded(px(2.0))
                        .bg(|| theme().primary),
                )
                .child(
                    text(move || {
                        let period = planned.get();
                        let range =
                            format!("{}–{}", period.start.format("%H"), period.end.format("%H"));
                        t!("planned_note", range = range)
                    })
                    .text_xs()
                    .tabular_nums()
                    .text_color(|| theme().muted_foreground),
                ),
        )
}

fn timeline_hour(planned: PlannedPeriod, hour: u32) -> NaiveDateTime {
    planned
        .start
        .date()
        .and_hms_opt(hour, 0, 0)
        .expect("valid timeline hour")
}

fn hour_eval_status(reading: &hackstem_core::HourEvaluation) -> MetricStatus {
    if !reading.suitable {
        MetricStatus::Exceeded
    } else if reading.has_warn {
        MetricStatus::Warn
    } else {
        MetricStatus::Ok
    }
}

fn legend_item(
    label: impl IntoReactive<SharedString>,
    color: impl Fn() -> AdaptiveColor + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_1()
        .child(view().w(px(7.0)).h(px(7.0)).rounded_full().bg(color))
        .child(
            text(label)
                .text_xs()
                .text_color(|| theme().muted_foreground),
        )
}

fn factors_section(store: AppStore, factors: Memo<Vec<FactorReading>>) -> impl IntoElement {
    let expanded = signal(false);
    let count = computed(move || {
        factors.with(|factors| {
            let limiting = factors
                .iter()
                .take_while(|factor| factor.status != MetricStatus::Ok)
                .count();
            if limiting == 0 {
                factors.len().min(2)
            } else {
                limiting.min(3)
            }
        })
    });
    let remainder = computed(move || {
        factors.with(|factors| {
            factors
                .iter()
                .skip(count.get())
                .filter(|factor| factor.status == MetricStatus::Ok)
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    view()
        .test_id("task-risk-factors")
        .gap_2()
        .child(
            text(move || {
                if store.report.with(|report| report.action) == Action::NoGo {
                    t!("why_nogo")
                } else {
                    t!("conditions_in_window")
                }
            })
            .px_1()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(|| theme().muted_foreground),
        )
        .child(
            grouped_card(20.0)
                .child(each(
                    move || {
                        factors.with(|factors| {
                            factors
                                .iter()
                                .take(count.get())
                                .cloned()
                                .collect::<Vec<_>>()
                        })
                    },
                    |factor| factor.metric,
                    move |factor, index| {
                        view()
                            .child(when(move || index.get() > 0, list_divider))
                            .child(factor_row(factor, store))
                    },
                ))
                .child(when(
                    move || !remainder.with(Vec::is_empty),
                    move || {
                        view()
                            .child(list_divider())
                            .child(
                                row_button()
                                    .test_id("factors-within-limits-row")
                                    .px_4()
                                    .py(px(14.0))
                                    .gap(px(10.0))
                                    .min_h(px(48.0))
                                    .on_press(move || expanded.update(|value| *value = !*value))
                                    .child(icon_view(Icon::CircleCheck, 18.0, || go_tone().solid))
                                    .child(
                                        text(move || {
                                            let locale = store.locale.get();
                                            let factors = remainder.with(|readings| {
                                                readings
                                                    .iter()
                                                    .map(|factor| {
                                                        metric_label(factor.metric, locale)
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join(", ")
                                            });
                                            t!("within_limits_summary", factors = factors)
                                        })
                                        .flex_1()
                                        .text_size(px(13.0))
                                        .text_color(|| theme().muted_foreground),
                                    )
                                    .child(dynamic_icon_view(
                                        move || {
                                            if expanded.get() {
                                                Icon::ChevronDown
                                            } else {
                                                Icon::ChevronRight
                                            }
                                        },
                                        16.0,
                                        text_subtle,
                                    )),
                            )
                            .child(when(
                                move || expanded.get(),
                                move || {
                                    view()
                                        .when(!reduce_motion(), |content| {
                                            content.bind_motion(&enter_fade_up())
                                        })
                                        .child(each(
                                            move || remainder.get(),
                                            |factor| factor.metric,
                                            move |factor, _| {
                                                view()
                                                    .child(list_divider())
                                                    .child(factor_row(factor, store))
                                            },
                                        ))
                                },
                            ))
                    },
                ))
                .child(when(
                    move || factors.with(Vec::is_empty),
                    move || {
                        empty_state(move || {
                            if store.report.with(|report| report.hourly.is_empty()) {
                                localized(
                                    store.locale.get(),
                                    "No forecast data",
                                    "Keine Prognosedaten",
                                    "Sin datos del pronóstico",
                                )
                            } else {
                                localized(
                                    store.locale.get(),
                                    "No limiting reading available",
                                    "Kein kritischer Messwert verfügbar",
                                    "No hay datos disponibles sobre factores limitantes",
                                )
                            }
                        })
                    },
                )),
        )
        .child(when(
            move || store.report.with(|report| report.has_data_gaps),
            move || {
                text(move || t!("windows_missing_hours"))
                    .test_id("decision-data-gaps")
                    .px_1()
                    .text_sm()
                    .text_color(|| theme().muted_foreground)
            },
        ))
        .child(when(
            move || store.report.with(|report| !report.extra_hazards.is_empty()),
            move || {
                view()
                    .test_id("decision-extra-hazards")
                    .gap_1()
                    .child(
                        text(move || t!("decision_extra_hazards"))
                            .px_1()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(|| theme().muted_foreground),
                    )
                    .child(each(
                        move || store.report.with(|report| report.extra_hazards.clone()),
                        |hazard| hazard.clone(),
                        move |hazard, _| {
                            text(move || {
                                let id = hazard.get();
                                store
                                    .task_spec(&store.task_id.get())
                                    .thresholds
                                    .extra
                                    .get(&id)
                                    .and_then(|bound| bound.label.clone())
                                    .unwrap_or(id)
                            })
                            .px_1()
                            .text_sm()
                            .text_color(|| theme().foreground)
                        },
                    ))
            },
        ))
}

fn factor_row(factor: ReadSignal<FactorReading>, store: AppStore) -> impl IntoElement {
    let metric = factor.with_untracked(|factor| factor.metric);
    let tone = move || metric_tone(factor.with(|factor| factor.status));
    view()
        .test_id(&format!("window-metric-{metric:?}"))
        .px_4()
        .py(px(14.0))
        .flex_row()
        .gap_3()
        .items_start()
        .child(icon_tile(
            metric_icon(metric),
            18.0,
            36.0,
            10.0,
            move || tone().surface,
            move || tone().on_surface,
        ))
        .child(
            view()
                .flex_1()
                .gap_1()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            text(move || metric_label(metric, store.locale.get()))
                                .flex_1()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(|| theme().foreground),
                        )
                        .child(
                            text(move || {
                                metric_value(
                                    factor.with(|factor| factor.actual),
                                    metric,
                                    store.locale.get(),
                                )
                            })
                            .text_size(px(15.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || tone().on_surface),
                        ),
                )
                .child(
                    text(move || factor.with(|factor| factor_subtitle(factor, store.locale.get())))
                        .text_size(px(13.0))
                        .tabular_nums()
                        .text_color(|| theme().muted_foreground),
                )
                .child(
                    view()
                        .h(px(4.0))
                        .w_full()
                        .rounded(px(2.0))
                        .bg(|| theme().muted)
                        .overflow_hidden()
                        .child(
                            view()
                                .h_full()
                                .rounded(px(2.0))
                                .w(move || {
                                    percentage(
                                        factor.with(|factor| factor.ratio_to_limit.clamp(0.06, 1.0))
                                            as f32,
                                    )
                                })
                                .bg(move || tone().bar),
                        ),
                ),
        )
}

fn metric_icon(metric: MetricKind) -> Icon {
    match metric {
        MetricKind::WindSpeedMs => Icon::Gauge,
        MetricKind::WindGustMs => Icon::Wind,
        MetricKind::LightningProbabilityPct => Icon::CloudLightning,
        MetricKind::PrecipitationMmH => Icon::CloudRain,
        MetricKind::TemperatureMinC | MetricKind::TemperatureMaxC => Icon::Thermometer,
        MetricKind::RelativeHumidityPct => Icon::Droplets,
        MetricKind::VisibilityMinM => Icon::Eye,
        MetricKind::SnowfallCmH => Icon::Snowflake,
    }
}

fn metric_value(value: f64, metric: MetricKind, locale: LocaleCode) -> String {
    let rounded = format!("{value:.1}");
    let value = rounded.strip_suffix(".0").unwrap_or(&rounded);
    let value = if locale == LocaleCode::En {
        value.to_owned()
    } else {
        value.replace('.', ",")
    };
    format!("{value} {}", metric.unit())
}

fn factor_subtitle(factor: &FactorReading, locale: LocaleCode) -> String {
    let start = factor.span_start.unwrap_or(factor.peak_hour);
    let status = match factor.status {
        MetricStatus::Ok => localized(
            locale,
            "Within limit",
            "Im zulässigen Bereich",
            "Dentro del límite",
        )
        .to_owned(),
        MetricStatus::Warn => {
            let label = localized(
                locale,
                "Close to limit",
                "Nahe am Grenzwert",
                "Cerca del límite",
            );
            if let Some(end) = factor.span_end {
                let end = if start.date() == end.date() {
                    end.format("%H").to_string()
                } else {
                    end.format("%d/%m %H:%M").to_string()
                };
                format!("{label} {}–{end}", start.format("%H"))
            } else {
                format!("{label} {}", start.format("%H:%M"))
            }
        }
        MetricStatus::Exceeded => {
            let label = if factor.metric.is_lower_bound() {
                localized(
                    locale,
                    "At or below limit from",
                    "Am oder unter dem Grenzwert ab",
                    "En el límite o por debajo desde las",
                )
            } else {
                localized(
                    locale,
                    "At or above limit from",
                    "Am oder über dem Grenzwert ab",
                    "En el límite o por encima desde las",
                )
            };
            format!("{label} {}", start.format("%H:%M"))
        }
    };
    let limit_label = localized(locale, "limit", "Grenze", "límite");
    let limit = metric_value(factor.limit, factor.metric, locale);
    let estimated = if factor.is_estimated {
        localized(locale, " · est.", " · geschätzt", " · est.")
    } else {
        ""
    };
    format!("{status} · {limit_label} {limit}{estimated}")
}

fn guidance_card(store: AppStore) -> impl IntoElement {
    let expanded = signal(false);
    grouped_card(16.0)
        .test_id("decision-guidance")
        .child(
            row_button()
                .test_id("explain-toggle-btn")
                .p_4()
                .gap_3()
                .min_h(px(64.0))
                .on_press(move || expanded.update(|value| *value = !*value))
                .child(icon_view(Icon::Sparkles, 20.0, || theme().primary))
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(
                            text(move || t!("ai_guidance"))
                                .text_size(px(15.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(|| theme().foreground),
                        )
                        .child(
                            text(move || {
                                store.ai_config.with(|config| {
                                    if store.offline_mode.get()
                                        || config.protocol == AiProtocolKind::Offline
                                    {
                                        t!("offline_advisor_sub")
                                    } else if config.model.trim().is_empty() {
                                        ai_protocol_display_name(
                                            config.protocol,
                                            store.locale.get(),
                                        )
                                        .into()
                                    } else {
                                        config.model.clone()
                                    }
                                })
                            })
                            .test_id("guidance-source")
                            .text_size(px(13.0))
                            .text_color(|| theme().muted_foreground),
                        ),
                )
                .child(icon_view(Icon::ChevronDown, 18.0, text_subtle)),
        )
        .child(when(
            move || expanded.get(),
            move || {
                view().child(list_divider()).child(
                    view()
                        .p_4()
                        .gap_2()
                        .when(!reduce_motion(), |content| {
                            content.bind_motion(&enter_fade_up())
                        })
                        .child(
                            text(move || store.advice.with(|advice| advice.what.clone()))
                                .test_id("guidance-what")
                                .text_sm(),
                        )
                        .child(
                            text(move || store.advice.with(|advice| advice.why.clone()))
                                .test_id("guidance-why")
                                .text_sm(),
                        )
                        .child(
                            text(move || store.advice.with(|advice| advice.who.clone()))
                                .test_id("guidance-who")
                                .text_sm(),
                        )
                        .child(
                            text(move || store.advice.with(|advice| advice.action_text.clone()))
                                .test_id("decision-action-text")
                                .text_sm(),
                        )
                        .child(when(
                            move || store.advice.with(|advice| advice.when_improves.is_some()),
                            move || {
                                text(move || {
                                    store.advice.with(|advice| {
                                        advice.when_improves.clone().unwrap_or_default()
                                    })
                                })
                                .test_id("guidance-when-improves")
                                .text_sm()
                                .tabular_nums()
                            },
                        )),
                )
            },
        ))
}

pub fn task_picker_sheet() -> impl IntoElement {
    let store = app_store();
    sheet()
        .open(move || Some(store.task_sheet_open.get()))
        .on_open_change(move |event: &SheetEvent| {
            if let SheetEvent::OpenChange(open, _) = event {
                store.task_sheet_open.set(*open);
            }
        })
        .accessibility_label(move || Some(t!("task_sheet_title").into()))
        .popup_style(|style| style.h(percentage(0.94)).rounded_t(px(24.0)).bg(|| theme().background))
        .backdrop_style(|style| style.bg(scrim_color))
        .child(view().flex_1().min_h(px(0.0)).px_safe_area().pb_safe_area()
            .child(sheet_grabber())
            .child(view().flex_row().items_center().gap_3().px(px(20.0)).pb_2().flex_shrink_0()
                .child(text(move || t!("task_sheet_title")).flex_1().text_size(px(22.0))
                    .font_weight(FontWeight::BOLD).text_color(|| theme().foreground))
                .child(super::settings::sheet_done(
                    store.task_sheet_open,
                    "task-sheet-close-btn",
                )))
            .child(scroll().flex_1().min_h(px(0.0)).child(view().p_4().gap_4()
                .child(view().gap_2()
                    .child(section_title(move || t!("task_section_header")).px_1())
                    .child(grouped_card(16.0).child(each(move || {
                    let role = store.role.get();
                    store.all_tasks_ordered(role).into_iter().map(|task| task.id).collect::<Vec<_>>()
                }, |task| task.clone(), move |task, index| {
                    let task = task.get_untracked();
                    let spec = store.task_spec(&task);
                    let minimum_hours = spec.min_consecutive_hours;
                    let task_name = spec.name.clone();
                    let task_for_sel = task.clone();
                    let selected = move || store.task_id.get() == task_for_sel;
                    let task_for_press = task.clone();
                    let task_for_label = task.clone();
                    view().child(when(move || index.get() > 0, list_divider))
                        .child(picker_row(selected.clone(), move || store.select_task(task_for_press.clone()))
                            .test_id(&format!("task-{}", task.slug()))
                            .child(view().flex_1().gap(px(2.0))
                                .child(text(move || task_label(&task_for_label, &task_name, store.locale.get()))
                                    .text_size(px(15.0)).text_color(|| theme().foreground))
                                .child(text(move || minimum_hours.map_or_else(|| {
                                    localized(store.locale.get(), "Full planned period", "Gesamter geplanter Zeitraum", "Todo el periodo previsto").into()
                                }, |hours| format!("≥ {hours} h")))
                                    .text_size(px(13.0)).tabular_nums().text_color(|| theme().muted_foreground)))
                            .child(picker_check(selected)))
                }))))
                .child(planned_period_choices(store)))))
}

fn planned_period_choices(store: AppStore) -> impl IntoElement {
    let choices = [
        (
            "plan-today-08-16",
            0,
            8,
            8,
            ["Today 08–16", "Heute 08–16", "Hoy 08–16"],
        ),
        (
            "plan-morning-08-12",
            0,
            8,
            4,
            ["Morning 08–12", "Vormittag 08–12", "Mañana 08–12"],
        ),
        (
            "plan-afternoon-13-18",
            0,
            13,
            5,
            ["Afternoon 13–18", "Nachmittag 13–18", "Tarde 13–18"],
        ),
        (
            "plan-tomorrow-08-16",
            1,
            8,
            8,
            [
                "Tomorrow 08–16",
                "Morgen 08–16",
                "Mañana (día siguiente) 08–16",
            ],
        ),
    ];
    view()
        .gap_2()
        .child(section_title(move || t!("planned_period").to_uppercase()).px_1())
        .child(
            grouped_card(16.0).children(choices.into_iter().enumerate().map(
                |(index, (id, day, start, duration, labels))| {
                    let selected = move || {
                        store.planned_day_offset.get() == day
                            && store.planned_start_hour.get() == start
                            && store.planned_duration_hours.get() == duration
                    };
                    view()
                        .when(index > 0, |row| row.child(list_divider()))
                        .child(
                            picker_row(selected, move || {
                                store.set_planned_window(day, start, duration)
                            })
                            .test_id(id)
                            .child(
                                text(move || {
                                    localized(store.locale.get(), labels[0], labels[1], labels[2])
                                })
                                .flex_1()
                                .text_size(px(15.0))
                                .tabular_nums()
                                .text_color(|| theme().foreground),
                            )
                            .child(picker_check(selected)),
                        )
                },
            )),
        )
}

fn picker_row(
    selected: impl Fn() -> bool + 'static,
    on_press: impl Fn() + 'static,
) -> ButtonElement {
    row_button()
        .min_h(px(52.0))
        .px_4()
        .py_2()
        .gap_3()
        .selected(selected)
        .on_press(on_press)
}

fn picker_check(selected: impl Fn() -> bool + 'static) -> impl IntoElement {
    view().w(px(18.0)).flex_shrink_0().child(when(selected, || {
        icon_view(Icon::Check, 18.0, || theme().primary)
    }))
}

pub(super) fn localized(
    locale: LocaleCode,
    en: &'static str,
    de: &'static str,
    es: &'static str,
) -> &'static str {
    match locale {
        LocaleCode::En => en,
        LocaleCode::De => de,
        LocaleCode::Es => es,
    }
}

pub(super) fn metric_label(metric: MetricKind, locale: LocaleCode) -> &'static str {
    match metric {
        MetricKind::WindSpeedMs => localized(locale, "Wind", "Wind", "Viento"),
        MetricKind::WindGustMs => localized(locale, "Gusts", "Böen", "Ráfagas"),
        MetricKind::LightningProbabilityPct => {
            localized(locale, "Lightning", "Blitzgefahr", "Rayos")
        }
        MetricKind::PrecipitationMmH => localized(locale, "Rain", "Regen", "Lluvia"),
        MetricKind::TemperatureMinC => localized(
            locale,
            "Minimum temperature",
            "Mindesttemperatur",
            "Temperatura mínima",
        ),
        MetricKind::TemperatureMaxC => localized(
            locale,
            "Maximum temperature",
            "Höchsttemperatur",
            "Temperatura máxima",
        ),
        MetricKind::RelativeHumidityPct => localized(locale, "Humidity", "Luftfeuchte", "Humedad"),
        MetricKind::VisibilityMinM => localized(locale, "Visibility", "Sichtweite", "Visibilidad"),
        MetricKind::SnowfallCmH => {
            localized(locale, "Snow / icing", "Schnee / Eis", "Nieve / hielo")
        }
    }
}

pub(super) fn task_label(task: &TaskId, fallback_name: &str, locale: LocaleCode) -> String {
    match task {
        TaskId::SiteAccess => localized(
            locale,
            "Site access",
            "Standortzugang",
            "Acceso al emplazamiento",
        )
        .to_owned(),
        TaskId::MajorCorrectiveMaintenance => localized(
            locale,
            "Major maintenance",
            "Große Instandsetzung",
            "Mantenimiento mayor",
        )
        .to_owned(),
        TaskId::CraneOperation => localized(
            locale,
            "Crane operation",
            "Kranbetrieb",
            "Operación de grúa",
        )
        .to_owned(),
        TaskId::BladeReplacement => localized(
            locale,
            "Blade replacement",
            "Rotorblattaustausch",
            "Sustitución de pala",
        )
        .to_owned(),
        TaskId::BladeDelaminationRepair => localized(
            locale,
            "Blade delamination repair",
            "Rotorblattreparatur",
            "Reparación de delaminación de pala",
        )
        .to_owned(),
        TaskId::TowerNacelleInspection => localized(
            locale,
            "Tower and nacelle inspection",
            "Turm- und Gondelinspektion",
            "Inspección de torre y góndola",
        )
        .to_owned(),
        TaskId::Custom(_) => fallback_name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use nsh_engine::{EngineConfig, Environment, Root};
    use nsh_testing::{Headless, MemoryStorage};

    use crate::state::embedded_translations;
    use crate::ui::theme::embedded_theme_tokens;

    #[test]
    fn decision_picker_updates_plan_and_disclosures_open_on_demand() -> Result<(), String> {
        let mut app = Headless::start(EngineConfig {
            environment: Environment {
                os: nsh_core::platform::Os::MacOs,
                ..Environment::default()
            },
            storage: Some(MemoryStorage::new(Vec::new())),
            ..EngineConfig::new(
                Root::of::<crate::App>()
                    .tokens(embedded_theme_tokens())
                    .translations(embedded_translations()),
            )
        })
        .map_err(|error| error.to_string())?;

        app.wait_for("id:decision-action-badge")?;
        assert!(app.shows("GO"));
        assert!(app.shows("08:00 – 14:00"));
        assert!(app.shows("With caution"));
        assert!(app.screen().matches("label:06:00 · Caution")?);
        assert!(app.screen().matches("label:07:00 · Go")?);
        assert!(app.shows("Offline advisor · no network needed"));
        assert!(!app.screen().matches("id:plan-morning-08-12")?);
        assert!(!app.screen().matches("id:guidance-what")?);
        assert!(!app.screen().matches("id:window-metric-TemperatureMinC")?);

        app.press("id:factors-within-limits-row")?;
        app.wait_for("id:window-metric-TemperatureMinC")?;
        app.press("id:explain-toggle-btn")?;
        app.wait_for("id:guidance-why")?;

        app.press("id:task-context-row")?;
        app.wait_for("id:task-sheet-close-btn")?;
        assert!(app.screen().selected("id:task-blade_delamination_repair")?);
        app.press("id:plan-afternoon-13-18")?;
        assert!(app.screen().selected("id:plan-afternoon-13-18")?);
        app.press("id:task-sheet-close-btn")?;
        app.wait_for("WAIT")?;
        app.wait_for("Today · planned 13:00–18:00")?;
        Ok(())
    }
}
