use hackstem_core::{
    Action, AssessmentReport, LocaleCode, MetricCheck, MetricKind, MetricStatus, RiskLevel, TaskId,
};
use nsh_base::theme;
use nsh_core::prelude::*;

use crate::state::{AppStore, app_store};
use crate::ui::controls::{chip_button, empty_state, section_title, status_badge, surface_card};
use crate::ui::motion::{BASE_MS, FAST_MS, enter_fade_up};
use crate::ui::theme::{action_tone, caution_tone, metric_tone, neutral_tone, risk_tone};

pub fn task_picker_sheet() -> impl IntoElement {
    view().hidden()
}

pub fn decision_view() -> impl IntoElement {
    let store = app_store();
    scroll().test_id("decision-scroll").flex_1().child(
        view()
            .p_4()
            .gap_4()
            .child(task_selector(store))
            .child(planned_period_selector(store))
            .child(decision_card(store))
            .child(guidance_card(store))
            .child(risk_factors_card(store)),
    )
}

fn task_selector(store: AppStore) -> impl IntoElement {
    view()
        .gap_2()
        .child(section_title(move || t!("select_task")))
        .child(
            scroll()
                .horizontal()
                .scrollbar(false)
                .h_12()
                .test_id("task-selector")
                .child(view().flex_row().items_center().gap_2().child(each(
                    move || {
                        let role = store.role.get();
                        let mut tasks = role.default_tasks().to_vec();
                        tasks.extend(
                            TaskId::ALL
                                .into_iter()
                                .filter(|task| task.primary_role() != role),
                        );
                        tasks
                    },
                    |task| *task,
                    move |task, _| {
                        let task_id = task.get_untracked();
                        chip_button(
                            move || task_label(task_id, store.locale.get()),
                            move || store.task_id.get() == task_id,
                            move || store.select_task(task_id),
                        )
                        .test_id(&format!("task-{}", task_id.slug()))
                        .accessibility_label(move || {
                            Some(task_label(task_id, store.locale.get()).into())
                        })
                        .min_h(px(44.0))
                        .selected(move || store.task_id.get() == task_id)
                        .duration(move || if reduce_motion() { 0.0 } else { FAST_MS })
                    },
                ))),
        )
}

fn planned_period_selector(store: AppStore) -> impl IntoElement {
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
        .child(section_title(move || t!("planned_period")))
        .child(
            text(move || {
                store.report.with(|report| {
                    format!(
                        "{} – {}",
                        report.planned.start.format("%d %b %H:%M"),
                        report.planned.end.format("%H:%M")
                    )
                })
            })
            .test_id("planned-period-readout")
            .text_sm()
            .tabular_nums(),
        )
        .child(
            scroll().horizontal().scrollbar(false).h_12().child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .children(
                        choices
                            .into_iter()
                            .map(|(id, day, start, duration, labels)| {
                                let selected = move || {
                                    store.planned_day_offset.get() == day
                                        && store.planned_start_hour.get() == start
                                        && store.planned_duration_hours.get() == duration
                                };
                                chip_button(
                                    move || {
                                        localized(
                                            store.locale.get(),
                                            labels[0],
                                            labels[1],
                                            labels[2],
                                        )
                                    },
                                    selected,
                                    move || store.set_planned_window(day, start, duration),
                                )
                                .test_id(id)
                                .min_h(px(44.0))
                                .tabular_nums()
                                .selected(selected)
                            }),
                    ),
            ),
        )
}

fn decision_card(store: AppStore) -> impl IntoElement {
    surface_card()
        .test_id("decision-hero")
        .border_color(move || action_tone(store.report.with(|report| report.action)).solid)
        .transition_colors()
        .duration(move || if reduce_motion() { 0.0 } else { BASE_MS })
        .when(!reduce_motion(), |card| card.bind_motion(&enter_fade_up()))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    view()
                        .px_4()
                        .py_2()
                        .rounded(move || theme().radius)
                        .bg(move || action_tone(store.report.with(|report| report.action)).surface)
                        .child(
                            text(move || {
                                store.report.with(|report| match report.action {
                                    Action::Go => t!("action_go"),
                                    Action::Delay => t!("action_delay"),
                                    Action::NoGo => t!("action_nogo"),
                                })
                            })
                            .test_id("decision-action-badge")
                            .text_3xl()
                            .font_weight(FontWeight::BOLD)
                            .text_color(move || {
                                action_tone(store.report.with(|report| report.action)).on_surface
                            }),
                        ),
                )
                .child(
                    status_badge(
                        move || {
                            store.report.with(|report| match report.risk_level {
                                RiskLevel::Low => t!("risk_low"),
                                RiskLevel::Caution => t!("risk_caution"),
                                RiskLevel::High => t!("risk_high"),
                            })
                        },
                        move || risk_tone(store.report.with(|report| report.risk_level)),
                    )
                    .test_id("decision-risk-badge"),
                ),
        )
        .child(
            text(move || task_label(store.task_id.get(), store.locale.get()))
                .text_base()
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(section_title(move || t!("recommended_window")))
        .child(
            text(move || {
                store.report.with(|report| {
                    report.recommended_window.as_ref().map_or_else(
                        || t!("no_safe_window"),
                        |window| {
                            let start = if window.start.date() != report.planned.start.date()
                                || window.start.date() != window.end.date()
                            {
                                window.start.format("%d %b %H:%M").to_string()
                            } else {
                                window.start.format("%H:%M").to_string()
                            };
                            let end = if window.end.date() != window.start.date() {
                                window.end.format("%d %b %H:%M").to_string()
                            } else {
                                window.end.format("%H:%M").to_string()
                            };
                            format!("{start} – {end}")
                        },
                    )
                })
            })
            .test_id("decision-window")
            .text_2xl()
            .font_weight(FontWeight::BOLD)
            .tabular_nums(),
        )
        .child(
            text(move || store.advice.with(|advice| advice.action_text.clone()))
                .test_id("decision-action-text")
                .text_base(),
        )
        .child(
            text(move || store.advice.with(|advice| advice.headline.clone()))
                .test_id("decision-headline")
                .text_base()
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(when(
            move || store.report.with(|report| report.uses_estimated_lightning),
            move || {
                status_badge(move || t!("estimated_lightning_note"), caution_tone)
                    .test_id("estimated-lightning-note")
            },
        ))
        .child(when(
            move || store.report.with(|report| report.is_stale),
            move || {
                status_badge(
                    move || {
                        t!(
                            "stale_cache_note",
                            hours = format!(
                                "{:.1}",
                                store.report.with(|report| report.cache_age_hours)
                            )
                        )
                    },
                    caution_tone,
                )
                .test_id("stale-cache-note")
                .tabular_nums()
            },
        ))
}

fn guidance_card(store: AppStore) -> impl IntoElement {
    surface_card()
        .test_id("decision-guidance")
        .child(section_title(move || t!("ai_guidance")))
        .child(
            text(move || store.advice.with(|advice| advice.what.clone()))
                .test_id("guidance-what")
                .text_base(),
        )
        .child(
            text(move || store.advice.with(|advice| advice.why.clone()))
                .test_id("guidance-why")
                .text_base(),
        )
        .child(
            text(move || store.advice.with(|advice| advice.who.clone()))
                .test_id("guidance-who")
                .text_base(),
        )
        .child(when(
            move || store.advice.with(|advice| advice.when_improves.is_some()),
            move || {
                text(move || {
                    store
                        .advice
                        .with(|advice| advice.when_improves.clone().unwrap_or_default())
                })
                .test_id("guidance-when-improves")
                .text_base()
                .tabular_nums()
            },
        ))
        .child(
            status_badge(
                move || {
                    if store.loading_ai.get() {
                        localized(
                            store.locale.get(),
                            "Updating AI guidance…",
                            "KI-Empfehlung wird geladen…",
                            "Actualizando guía IA…",
                        )
                        .to_owned()
                    } else {
                        store.advice.with(|advice| advice.source_label.clone())
                    }
                },
                neutral_tone,
            )
            .test_id("guidance-source"),
        )
}

fn risk_factors_card(store: AppStore) -> impl IntoElement {
    let checks = computed(move || store.report.with(planned_metric_peaks));
    surface_card()
        .test_id("task-risk-factors")
        .child(section_title(move || t!("risk_factors")))
        .child(each(
            move || checks.get(),
            |check| check.metric,
            move |check, _| metric_row(check, store, "planned"),
        ))
        .child(when(
            move || checks.with(Vec::is_empty),
            move || {
                empty_state(move || {
                    localized(
                        store.locale.get(),
                        "No forecast data for the planned period",
                        "Keine Prognosedaten für den geplanten Zeitraum",
                        "Sin datos del pronóstico para el periodo previsto",
                    )
                })
            },
        ))
}

fn planned_metric_peaks(report: &AssessmentReport) -> Vec<MetricCheck> {
    let mut peaks: Vec<MetricCheck> = Vec::new();
    for hour in report.hourly.iter().filter(|hour| {
        hour.local_time >= report.planned.start && hour.local_time < report.planned.end
    }) {
        for check in &hour.checks {
            if let Some(peak) = peaks.iter_mut().find(|peak| peak.metric == check.metric) {
                let worse = if check.metric.is_lower_bound() {
                    check.actual < peak.actual
                } else {
                    check.actual > peak.actual
                };
                if worse {
                    *peak = check.clone();
                }
            } else {
                peaks.push(check.clone());
            }
        }
    }
    peaks
}

pub(super) fn metric_row(
    check: ReadSignal<MetricCheck>,
    store: AppStore,
    prefix: &'static str,
) -> impl IntoElement {
    let metric = check.with_untracked(|check| check.metric);
    view()
        .test_id(&format!("{prefix}-metric-{metric:?}"))
        .gap_1()
        .child(
            text(move || check.with(|check| metric_readout(check, store.locale.get())))
                .text_base()
                .tabular_nums(),
        )
        .child(status_badge(
            move || {
                check.with(|check| match check.status {
                    MetricStatus::Ok => t!("windows_suitable"),
                    MetricStatus::Warn => t!("windows_caution"),
                    MetricStatus::Exceeded => t!("windows_unsafe"),
                })
            },
            move || metric_tone(check.with(|check| check.status)),
        ))
}

fn metric_readout(check: &MetricCheck, locale: LocaleCode) -> String {
    let unit = check.metric.unit();
    let gap = if unit == "%" { "" } else { " " };
    let (warning, limit) = if check.metric.is_lower_bound() {
        ("≤", ">")
    } else {
        ("≥", "<")
    };
    format!(
        "{}: {:.1}{gap}{unit} ({} {warning} {:.1}{gap}{unit}; {} {limit} {:.1}{gap}{unit}){}",
        metric_label(check.metric, locale),
        check.actual,
        localized(locale, "warn", "Warnung", "aviso"),
        check.warn,
        localized(locale, "limit", "Grenze", "límite"),
        check.limit,
        if check.is_estimated {
            localized(locale, " · estimated", " · geschätzt", " · estimado")
        } else {
            ""
        },
    )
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

fn task_label(task: TaskId, locale: LocaleCode) -> &'static str {
    match task {
        TaskId::SiteAccess => localized(
            locale,
            "Site access",
            "Standortzugang",
            "Acceso al emplazamiento",
        ),
        TaskId::MajorCorrectiveMaintenance => localized(
            locale,
            "Major maintenance",
            "Große Instandsetzung",
            "Mantenimiento mayor",
        ),
        TaskId::CraneOperation => localized(
            locale,
            "Crane operation",
            "Kranbetrieb",
            "Operación de grúa",
        ),
        TaskId::BladeReplacement => localized(
            locale,
            "Blade replacement",
            "Rotorblattaustausch",
            "Sustitución de pala",
        ),
        TaskId::BladeDelaminationRepair => localized(
            locale,
            "Blade delamination repair",
            "Rotorblattreparatur",
            "Reparación de delaminación de pala",
        ),
        TaskId::TowerNacelleInspection => localized(
            locale,
            "Tower and nacelle inspection",
            "Turm- und Gondelinspektion",
            "Inspección de torre y góndola",
        ),
    }
}
