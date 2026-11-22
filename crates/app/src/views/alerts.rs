use std::collections::BTreeMap;

use chrono::{Duration, NaiveDateTime};
use hackstem_core::{
    Action, AssessmentReport, CautionReason, ForecastSeries, LocaleCode, MetricCheck, MetricKind,
    MetricStatus, Role, sms::SMS_MAX_CHARS,
};
use nsh_base::theme;
use nsh_core::prelude::*;

use super::decision::{localized, metric_label};
use super::top_bar::tab_page_content;
use crate::state::{AppStore, app_store};
use crate::ui::controls::{empty_state, grouped_card, section_title};
use crate::ui::icons::{Icon, icon_tile, icon_view};
use crate::ui::motion::enter_fade_down;
use crate::ui::theme::{SemanticTone, caution_tone, go_tone, nogo_tone, text_subtle};

#[derive(Clone, PartialEq)]
enum AlertKind {
    Warning(MetricKind),
    Descend,
    Stop(MetricCheck),
    Lightning,
}

impl AlertKind {
    const fn severity_rank(&self) -> u8 {
        match self {
            Self::Warning(_) => 0,
            Self::Descend => 1,
            Self::Stop(_) => 2,
            Self::Lightning => 3,
        }
    }

    const fn is_critical(&self) -> bool {
        matches!(self, Self::Stop(_) | Self::Lightning)
    }
}

#[derive(Clone, PartialEq)]
struct FieldAlert {
    kind: AlertKind,
    at: NaiveDateTime,
    trigger: NaiveDateTime,
}

#[derive(Clone, PartialEq)]
struct MergedFieldAlert {
    trigger: NaiveDateTime,
    primary: FieldAlert,
    items: Vec<FieldAlert>,
}

pub fn alerts_view() -> impl IntoElement {
    let store = app_store();
    let timeline = computed(move || {
        if !store.has_pending_alerts() {
            return Vec::new();
        }
        let role = store.role.get();
        store.report.with(|report| {
            if report.role != role {
                return Vec::new();
            }
            store
                .forecast
                .with(local_forecast_now)
                .map_or_else(Vec::new, |now| upcoming_alerts(report, now))
        })
    });

    scroll()
        .flex_1()
        .test_id("alerts-scroll")
        .refreshing(store.pulling_to_refresh)
        .on_refresh(move || store.pull_to_refresh())
        .child(
            tab_page_content(store)
                .child(offline_ready_banner(store))
                .child(daily_briefing_card(store))
                .child(section_title(move || t!("alerts_upcoming_today")).px_1())
                .child(
                    grouped_card(20.0)
                        .py_2()
                        .test_id("alerts-timeline-card")
                        .child(when(
                            move || timeline.with(Vec::is_empty),
                            || empty_state(move || t!("alerts_none")),
                        ))
                        .child(each(
                            timeline,
                            |alert| alert.trigger,
                            move |alert, _| alert_row(store, alert),
                        )),
                )
                .child(alert_polish_callout(store))
                .child(section_title(move || t!("alerts_sms_section")).px_1())
                .child(sms_card(store, timeline)),
        )
}

fn daily_briefing_card(store: AppStore) -> impl IntoElement {
    when(
        move || {
            store
                .daily_briefings
                .with(|briefings| !briefings.is_empty())
        },
        move || {
            grouped_card(20.0)
                .p_4()
                .gap_3()
                .test_id("alerts-daily-briefing-card")
                .child(section_title(move || t!("alerts_briefing_section")))
                .child(
                    text(move || {
                        store.daily_briefings.with(|briefings| {
                            briefings
                                .first()
                                .map(|briefing| briefing.headline.clone())
                                .unwrap_or_default()
                        })
                    })
                    .test_id("alerts-briefing-headline")
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || theme().foreground),
                )
                .child(
                    text(move || {
                        store.daily_briefings.with(|briefings| {
                            briefings
                                .first()
                                .map(|briefing| briefing.summary.clone())
                                .unwrap_or_default()
                        })
                    })
                    .test_id("alerts-briefing-summary")
                    .text_size(px(13.0))
                    .text_color(move || theme().muted_foreground),
                )
                .child(
                    text(move || {
                        store.daily_briefings.with(|briefings| {
                            briefings
                                .first()
                                .map(|briefing| briefing.action_hint.clone())
                                .unwrap_or_default()
                        })
                    })
                    .text_size(px(13.0))
                    .text_color(move || theme().foreground),
                )
                .child(compact_tag(move || t!("alerts_briefing_offline_badge")))
        },
    )
}

fn compact_tag(label: impl IntoReactive<SharedString>) -> impl IntoElement {
    view()
        .self_start()
        .rounded_full()
        .bg(move || theme().muted)
        .px_2()
        .py_1()
        .child(
            text(label)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme().muted_foreground),
        )
}

fn alert_polish_callout(store: AppStore) -> impl IntoElement {
    when(
        move || store.alert_polish_note.get().is_some(),
        move || {
            grouped_card(12.0)
                .p_3()
                .gap_1()
                .test_id("alerts-ai-polished")
                .child(
                    text(move || t!("alerts_ai_polished_label"))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme().muted_foreground),
                )
                .child(
                    text(move || {
                        store
                            .alert_polish_note
                            .get()
                            .unwrap_or_default()
                            .to_string()
                    })
                    .text_size(px(13.0))
                    .text_color(move || theme().foreground),
                )
        },
    )
}

fn offline_ready_banner(store: AppStore) -> impl IntoElement {
    view()
        .test_id("alerts-offline-ready")
        .rounded(px(16.0))
        .px(px(14.0))
        .py(px(12.0))
        .bg(move || theme().card)
        .flex_row()
        .items_center()
        .gap_3()
        .child(icon_tile(
            Icon::ShieldCheck,
            18.0,
            36.0,
            10.0,
            || go_tone().surface,
            || go_tone().on_surface,
        ))
        .child(
            view()
                .flex_1()
                .gap(px(2.0))
                .child(alert_title(move || t!("alerts_work_offline")))
                .child(
                    alert_caption(move || {
                        t!(
                            "alerts_cached_next",
                            hours = store.cache_status.get().remaining_horizon_hours
                        )
                    })
                    .tabular_nums(),
                ),
        )
}

fn alert_title(label: impl IntoReactive<SharedString>) -> Text {
    text(label)
        .text_size(px(15.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || theme().foreground)
}

fn alert_caption(label: impl IntoReactive<SharedString>) -> Text {
    text(label)
        .text_size(px(13.0))
        .text_color(move || theme().muted_foreground)
}

fn alert_row(store: AppStore, alert: ReadSignal<MergedFieldAlert>) -> impl IntoElement {
    let (icon, tone) = alert.with_untracked(|alert| -> (Icon, fn() -> SemanticTone) {
        match alert.primary.kind {
            AlertKind::Warning(_) => (Icon::Bell, caution_tone),
            AlertKind::Descend => (Icon::Timer, caution_tone),
            AlertKind::Stop(_) => (Icon::OctagonAlert, nogo_tone),
            AlertKind::Lightning => (Icon::CloudLightning, nogo_tone),
        }
    });
    let entrance = enter_fade_down();
    view()
        .px_4()
        .py_3()
        .flex_row()
        .gap_3()
        .items_start()
        .bind_motion(&entrance)
        .child(
            view()
                .w(px(44.0))
                .flex_shrink_0()
                .items_center()
                .gap(px(6.0))
                .child(
                    text(move || alert.with(|alert| time_label(alert.trigger)))
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().foreground)
                        .tabular_nums(),
                )
                .child(icon_tile(
                    icon,
                    15.0,
                    30.0,
                    15.0,
                    move || tone().surface,
                    move || tone().on_surface,
                )),
        )
        .child(
            view()
                .flex_1()
                .gap(px(3.0))
                .child(alert_role_badge(store))
                .child(alert_title(move || {
                    let locale = store.locale.get();
                    let role = store.role.get();
                    let crew_size = store.weekly_plan_crew_size.get().max(1);
                    store.report.with(|report| {
                        alert.with(|alert| alert.role_title(report, locale, role, crew_size))
                    })
                }))
                .child(
                    alert_caption(move || {
                        let locale = store.locale.get();
                        let role = store.role.get();
                        alert.with(|alert| alert.role_description(locale, role))
                    })
                    .tabular_nums(),
                ),
        )
}

fn alert_role_badge(store: AppStore) -> impl IntoElement {
    compact_tag(move || match store.role.get() {
        Role::SiteTechnician => t!("alerts_role_technician_badge"),
        Role::SiteManager => {
            let crews = store.weekly_plan_crew_size.get().max(1);
            if crews == 1 {
                t!("alerts_role_manager_badge_single")
            } else {
                t!("alerts_role_manager_badge_plural", crews = crews)
            }
        }
    })
}

fn sms_card(store: AppStore, timeline: Memo<Vec<MergedFieldAlert>>) -> impl IntoElement {
    let preview = computed(move || {
        let locale = store.locale.get();
        timeline.with(|alerts| {
            let critical = alerts.iter().find(|alert| alert.primary.kind.is_critical());
            let trigger = critical
                .or_else(|| alerts.first())
                .map(|alert| alert.trigger);
            let body = store
                .report
                .with(|report| sms_preview(report, critical, locale));
            (trigger, body)
        })
    });
    grouped_card(20.0)
        .p_4()
        .gap_2()
        .test_id("alerts-sms-card")
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(icon_view(Icon::MessageSquare, 16.0, || {
                    theme().muted_foreground
                }))
                .child(
                    text(move || {
                        let sender = t!("alerts_sms_sender");
                        preview.with(|(trigger, _)| {
                            trigger.map_or_else(
                                || sender.clone(),
                                |at| format!("{sender} · {}", time_label(at)),
                            )
                        })
                    })
                    .text_xs()
                    .text_color(text_subtle)
                    .tabular_nums(),
                ),
        )
        .child(
            view()
                .test_id("alerts-sms-preview")
                .px(px(14.0))
                .py(px(10.0))
                .bg(move || theme().muted)
                .rounded_tl(px(18.0))
                .rounded_tr(px(18.0))
                .rounded_br(px(18.0))
                .rounded_bl(px(4.0))
                .child(
                    text(move || preview.with(|(_, body)| body.clone()))
                        .text_size(px(15.0))
                        .text_color(move || theme().foreground)
                        .tabular_nums(),
                ),
        )
}

fn local_forecast_now(forecast: &ForecastSeries) -> Option<NaiveDateTime> {
    let epoch_ms = match nsh_core::time::unix_ms() as i64 {
        now if now > 0 && forecast.source != "fixture" => now,
        _ => forecast.fetched_at_epoch_ms,
    };
    let anchor = forecast
        .hours
        .iter()
        .rfind(|hour| hour.epoch_ms <= epoch_ms)
        .or_else(|| forecast.hours.first())?;
    anchor
        .local_time
        .checked_add_signed(Duration::try_milliseconds(
            epoch_ms.checked_sub(anchor.epoch_ms)?,
        )?)
}

fn upcoming_alerts(report: &AssessmentReport, now: NaiveDateTime) -> Vec<MergedFieldAlert> {
    let mut alerts = Vec::new();
    let mut push = |kind, at: NaiveDateTime, lead| {
        if at >= now && at.date() == now.date() {
            alerts.push(FieldAlert {
                kind,
                at,
                trigger: (at - Duration::minutes(lead)).max(now),
            });
        }
    };
    let hours = || {
        report
            .hourly
            .iter()
            .filter(|hour| hour.local_time >= now && hour.local_time.date() == now.date())
    };
    let (start, end) = report
        .recommended_window
        .as_ref()
        .map_or((report.planned.start, report.planned.end), |window| {
            (window.start, window.end)
        });
    if let Some((hour, check)) = hours()
        .filter(|hour| hour.suitable && (start..end).contains(&hour.local_time))
        .find_map(|hour| {
            hour.checks
                .iter()
                .find(|check| check.status == MetricStatus::Warn)
                .map(|check| (hour, check))
        })
    {
        push(AlertKind::Warning(check.metric), hour.local_time, 15);
    }
    if let Some(window) = &report.recommended_window
        && report
            .caution_reasons
            .iter()
            .any(|reason| matches!(reason, CautionReason::PostWindowHazard { .. }))
    {
        push(AlertKind::Descend, window.end, 30);
    }
    if let Some((hour, check)) = hours().find_map(|hour| {
        let exceeded = |check: &&MetricCheck| {
            check.status == MetricStatus::Exceeded
                && check.metric != MetricKind::LightningProbabilityPct
        };
        let mut checks = hour.checks.iter().filter(exceeded);
        let primary = checks
            .clone()
            .find(|check| check.metric == MetricKind::WindGustMs)
            .or_else(|| {
                report
                    .primary_hazards
                    .iter()
                    .find_map(|metric| checks.clone().find(|check| check.metric == *metric))
            })
            .or_else(|| checks.next());
        primary.map(|check| (hour, check))
    }) {
        push(AlertKind::Stop(check.clone()), hour.local_time, 15);
    }
    if let Some(hour) = hours().find(|hour| {
        hour.checks.iter().any(|check| {
            check.metric == MetricKind::LightningProbabilityPct
                && check.status == MetricStatus::Exceeded
        })
    }) {
        push(AlertKind::Lightning, hour.local_time, 15);
    }
    alerts.sort_by_key(|alert| (alert.trigger, alert.at));
    merge_field_alerts(alerts)
}

fn merge_field_alerts(alerts: Vec<FieldAlert>) -> Vec<MergedFieldAlert> {
    let mut grouped: BTreeMap<NaiveDateTime, Vec<FieldAlert>> = BTreeMap::new();
    for alert in alerts {
        grouped.entry(alert.trigger).or_default().push(alert);
    }
    grouped
        .into_iter()
        .map(|(trigger, mut items)| {
            items.sort_by(|left, right| {
                right
                    .kind
                    .severity_rank()
                    .cmp(&left.kind.severity_rank())
                    .then_with(|| left.at.cmp(&right.at))
            });
            let primary = items[0].clone();
            MergedFieldAlert {
                trigger,
                primary,
                items,
            }
        })
        .collect()
}

impl MergedFieldAlert {
    fn title(&self, locale: LocaleCode) -> String {
        self.primary.title(locale)
    }

    fn role_title(
        &self,
        report: &AssessmentReport,
        locale: LocaleCode,
        role: Role,
        crew_size: usize,
    ) -> String {
        let task = localized_task_name(&report.task, locale);
        let crew_size = crew_size.max(1);
        if self.primary.kind.is_critical() {
            return match role {
                Role::SiteTechnician => match (&self.primary.kind, locale) {
                    (AlertKind::Lightning, LocaleCode::En) => {
                        "Descend immediately — lightning risk".to_owned()
                    }
                    (AlertKind::Lightning, LocaleCode::De) => {
                        "Sofort absteigen — Blitzgefahr".to_owned()
                    }
                    (AlertKind::Lightning, LocaleCode::Es) => {
                        "Desciende de inmediato — riesgo de rayos".to_owned()
                    }
                    (AlertKind::Stop(check), LocaleCode::En) => format!(
                        "Descend immediately — {} {} limit",
                        metric_label(check.metric, locale).to_lowercase(),
                        if check.metric.is_lower_bound() {
                            "below"
                        } else {
                            "over"
                        }
                    ),
                    (AlertKind::Stop(check), LocaleCode::De) => format!(
                        "Sofort absteigen — {} außerhalb des Grenzwerts",
                        metric_label(check.metric, locale)
                    ),
                    (AlertKind::Stop(check), LocaleCode::Es) => format!(
                        "Desciende de inmediato — {} fuera de límite",
                        metric_label(check.metric, locale).to_lowercase()
                    ),
                    _ => self.primary.title(locale),
                },
                Role::SiteManager => match locale {
                    LocaleCode::En => format!(
                        "Reschedule {task}, affecting {}",
                        english_technician_count(crew_size)
                    ),
                    LocaleCode::De => {
                        format!("{task} verschieben — {crew_size} Techniker betroffen")
                    }
                    LocaleCode::Es => format!(
                        "Reprogramar {task}, afecta a {}",
                        spanish_technician_count(crew_size)
                    ),
                },
            };
        }
        if role == Role::SiteManager
            && matches!(
                &self.primary.kind,
                AlertKind::Descend | AlertKind::Warning(_)
            )
        {
            return match locale {
                LocaleCode::En => format!(
                    "Review {task} schedule — {} affected",
                    english_technician_count(crew_size)
                ),
                LocaleCode::De => {
                    format!("Zeitplan für {task} prüfen — {crew_size} Techniker betroffen")
                }
                LocaleCode::Es => format!(
                    "Revisar horario de {task} — {} afectados",
                    spanish_technician_count(crew_size)
                ),
            };
        }
        self.title(locale)
    }

    fn description(&self, locale: LocaleCode, role: Role) -> String {
        if self.items.len() <= 1 {
            return self.primary.description(locale, role);
        }
        let mut causes = Vec::new();
        for item in &self.items {
            let cause = item.cause_sentence(locale);
            if !causes.contains(&cause) {
                causes.push(cause);
            }
        }
        let instruction = if self.primary.kind.is_critical() {
            match role {
                Role::SiteTechnician => localized(
                    locale,
                    "Leave the nacelle.",
                    "Die Gondel verlassen.",
                    "Sal de la góndola.",
                ),
                Role::SiteManager => localized(
                    locale,
                    "Move crews to safety.",
                    "Teams in Sicherheit bringen.",
                    "Lleva a los equipos a un lugar seguro.",
                ),
            }
        } else {
            localized(
                locale,
                "Start wrapping up.",
                "Arbeiten abschließen.",
                "Empieza a recoger.",
            )
        };
        format!("{} {instruction}", causes.join(" "))
    }

    fn role_description(&self, locale: LocaleCode, role: Role) -> String {
        if self.primary.kind.is_critical() {
            return match role {
                Role::SiteTechnician => self.description(locale, role),
                Role::SiteManager => {
                    let mut causes = Vec::new();
                    for item in &self.items {
                        let cause = item.cause_sentence(locale);
                        if !causes.contains(&cause) {
                            causes.push(cause);
                        }
                    }
                    let action = localized(
                        locale,
                        "Move affected crews to safety, then reschedule the work window.",
                        "Bringen Sie betroffene Teams in Sicherheit und planen Sie das Arbeitszeitfenster neu.",
                        "Ponga a los equipos afectados a salvo y reprograme la franja de trabajo.",
                    );
                    format!("{} {action}", causes.join(" "))
                }
            };
        }
        if role == Role::SiteManager
            && matches!(
                &self.primary.kind,
                AlertKind::Descend | AlertKind::Warning(_)
            )
        {
            return localized(
                locale,
                "Review the schedule and prepare an alternate crew window if conditions worsen.",
                "Prüfen Sie den Zeitplan und bereiten Sie bei einer Verschlechterung ein alternatives Teamzeitfenster vor.",
                "Revise el horario y prepare una franja alternativa para el equipo si empeoran las condiciones.",
            )
            .to_owned();
        }
        self.description(locale, role)
    }
}

fn localized_task_name(task: &hackstem_core::TaskId, locale: LocaleCode) -> String {
    let name = match (task, locale) {
        (hackstem_core::TaskId::SiteAccess, LocaleCode::En) => "Site Access",
        (hackstem_core::TaskId::SiteAccess, LocaleCode::De) => "Standortzugang",
        (hackstem_core::TaskId::SiteAccess, LocaleCode::Es) => "Acceso al sitio",
        (hackstem_core::TaskId::MajorCorrectiveMaintenance, LocaleCode::En) => {
            "Major Corrective Maintenance"
        }
        (hackstem_core::TaskId::MajorCorrectiveMaintenance, LocaleCode::De) => {
            "Größere korrektive Wartung"
        }
        (hackstem_core::TaskId::MajorCorrectiveMaintenance, LocaleCode::Es) => {
            "Mantenimiento correctivo mayor"
        }
        (hackstem_core::TaskId::CraneOperation, LocaleCode::En) => "Crane Operation",
        (hackstem_core::TaskId::CraneOperation, LocaleCode::De) => "Kranbetrieb",
        (hackstem_core::TaskId::CraneOperation, LocaleCode::Es) => "Operación de grúa",
        (hackstem_core::TaskId::BladeReplacement, LocaleCode::En) => "Blade Replacement",
        (hackstem_core::TaskId::BladeReplacement, LocaleCode::De) => "Rotorblattwechsel",
        (hackstem_core::TaskId::BladeReplacement, LocaleCode::Es) => "Reemplazo de pala",
        (hackstem_core::TaskId::BladeDelaminationRepair, LocaleCode::En) => {
            "Blade Delamination Repair"
        }
        (hackstem_core::TaskId::BladeDelaminationRepair, LocaleCode::De) => {
            "Reparatur einer Rotorblatt-Delamination"
        }
        (hackstem_core::TaskId::BladeDelaminationRepair, LocaleCode::Es) => {
            "Reparación de delaminación de pala"
        }
        (hackstem_core::TaskId::TowerNacelleInspection, LocaleCode::En) => {
            "Tower Nacelle Inspection"
        }
        (hackstem_core::TaskId::TowerNacelleInspection, LocaleCode::De) => {
            "Turm- und Gondelinspektion"
        }
        (hackstem_core::TaskId::TowerNacelleInspection, LocaleCode::Es) => {
            "Inspección de torre y góndola"
        }
        (hackstem_core::TaskId::Custom(slug), _) => return humanize_task_slug(slug),
    };
    name.to_owned()
}

fn humanize_task_slug(slug: &str) -> String {
    slug.split(['_', '-'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        })
        .collect::<Vec<String>>()
        .join(" ")
}

fn english_technician_count(count: usize) -> String {
    if count == 1 {
        "1 technician".to_owned()
    } else {
        format!("{count} technicians")
    }
}

fn spanish_technician_count(count: usize) -> String {
    if count == 1 {
        "1 técnico".to_owned()
    } else {
        format!("{count} técnicos")
    }
}

impl FieldAlert {
    fn title(&self, locale: LocaleCode) -> String {
        match &self.kind {
            AlertKind::Warning(metric) => {
                let metric = metric_label(*metric, locale);
                match locale {
                    LocaleCode::En => format!("{metric} approaching warning level"),
                    LocaleCode::De => format!("{metric} nähert sich der Warnschwelle"),
                    LocaleCode::Es => format!("{metric} cerca del umbral de aviso"),
                }
            }
            AlertKind::Descend => localized(
                locale,
                "Prepare to descend",
                "Abstieg vorbereiten",
                "Prepárate para descender",
            )
            .to_owned(),
            AlertKind::Stop(check) => {
                let metric = metric_label(check.metric, locale);
                match locale {
                    LocaleCode::En => {
                        let limit = if check.metric.is_lower_bound() {
                            "below limit"
                        } else {
                            "over limit"
                        };
                        format!("Stop work — {} {limit}", metric.to_lowercase())
                    }
                    LocaleCode::De => {
                        format!("Arbeit einstellen — {metric} außerhalb des Grenzwerts")
                    }
                    LocaleCode::Es => format!(
                        "Detén el trabajo — {} fuera de límite",
                        metric.to_lowercase()
                    ),
                }
            }
            AlertKind::Lightning => localized(
                locale,
                "Stop work — lightning risk",
                "Arbeit einstellen — Blitzgefahr",
                "Detén el trabajo — riesgo de rayos",
            )
            .to_owned(),
        }
    }

    fn cause_sentence(&self, locale: LocaleCode) -> String {
        let at = time_label(self.at);
        match &self.kind {
            AlertKind::Warning(metric) => {
                let metric = metric_label(*metric, locale);
                match locale {
                    LocaleCode::En => format!("{metric} approaches warning level at {at}."),
                    LocaleCode::De => format!("{metric} nähert sich um {at} der Warnschwelle."),
                    LocaleCode::Es => format!("{metric} cerca del aviso a las {at}."),
                }
            }
            AlertKind::Descend => match locale {
                LocaleCode::En => format!("Safe window ends at {at}."),
                LocaleCode::De => format!("Das sichere Zeitfenster endet um {at}."),
                LocaleCode::Es => format!("La ventana segura termina a las {at}."),
            },
            AlertKind::Stop(check) => format!("{}.", hazard_description(check, &at, locale)),
            AlertKind::Lightning => match locale {
                LocaleCode::En => format!("Thunderstorm likely from {at}."),
                LocaleCode::De => format!("Ab {at} sind Gewitter wahrscheinlich."),
                LocaleCode::Es => format!("Tormenta probable desde las {at}."),
            },
        }
    }

    fn description(&self, locale: LocaleCode, role: Role) -> String {
        let at = time_label(self.at);
        match &self.kind {
            AlertKind::Warning(MetricKind::WindSpeedMs | MetricKind::WindGustMs)
                if role == Role::SiteTechnician =>
            {
                match locale {
                    LocaleCode::En => format!("Re-check harness and tag lines before {at}."),
                    LocaleCode::De => format!("Gurt und Führungsleinen vor {at} erneut prüfen."),
                    LocaleCode::Es => {
                        format!("Revisa el arnés y las cuerdas guía antes de las {at}.")
                    }
                }
            }
            AlertKind::Warning(_) => match locale {
                LocaleCode::En => format!("Re-check site conditions before {at}."),
                LocaleCode::De => format!("Bedingungen vor Ort vor {at} erneut prüfen."),
                LocaleCode::Es => format!("Revisa las condiciones del lugar antes de las {at}."),
            },
            AlertKind::Descend => match locale {
                LocaleCode::En => format!("Safe window ends at {at}. Start wrapping up."),
                LocaleCode::De => {
                    format!("Das sichere Zeitfenster endet um {at}. Arbeiten abschließen.")
                }
                LocaleCode::Es => {
                    format!("La ventana segura termina a las {at}. Empieza a recoger.")
                }
            },
            AlertKind::Stop(check) => {
                let reason = hazard_description(check, &at, locale);
                let instruction = match role {
                    Role::SiteTechnician => localized(
                        locale,
                        "Leave the nacelle.",
                        "Die Gondel verlassen.",
                        "Sal de la góndola.",
                    ),
                    Role::SiteManager => localized(
                        locale,
                        "Move crews to safety.",
                        "Teams in Sicherheit bringen.",
                        "Lleva a los equipos a un lugar seguro.",
                    ),
                };
                format!("{reason}. {instruction}")
            }
            AlertKind::Lightning => match locale {
                LocaleCode::En => format!("Thunderstorm likely from {at}. Stay off the turbine."),
                LocaleCode::De => {
                    format!("Ab {at} sind Gewitter wahrscheinlich. Windrad nicht betreten.")
                }
                LocaleCode::Es => {
                    format!("Tormenta probable desde las {at}. No subas al aerogenerador.")
                }
            },
        }
    }
}

fn hazard_description(check: &MetricCheck, at: &str, locale: LocaleCode) -> String {
    let metric = metric_label(check.metric, locale);
    let plural = check.metric == MetricKind::WindGustMs;
    let actual = measurement(check.actual, locale);
    let unit = check.metric.unit();
    match locale {
        LocaleCode::En if plural => format!("{metric} reach {actual} {unit} at {at}"),
        LocaleCode::En => format!("{metric} reaches {actual} {unit} at {at}"),
        LocaleCode::De if plural => format!("{metric} erreichen um {at} {actual} {unit}"),
        LocaleCode::De => format!("{metric} erreicht um {at} {actual} {unit}"),
        LocaleCode::Es if plural => format!("{metric} alcanzan {actual} {unit} a las {at}"),
        LocaleCode::Es => format!("{metric} alcanza {actual} {unit} a las {at}"),
    }
}

fn time_label(at: NaiveDateTime) -> String {
    at.format("%H:%M").to_string()
}

fn measurement(value: f64, locale: LocaleCode) -> String {
    let value = format!("{value:.1}");
    let value = value.strip_suffix(".0").unwrap_or(&value);
    match locale {
        LocaleCode::En => value.to_owned(),
        LocaleCode::De | LocaleCode::Es => value.replace('.', ","),
    }
}

fn sms_preview(
    report: &AssessmentReport,
    critical: Option<&MergedFieldAlert>,
    locale: LocaleCode,
) -> String {
    let action = match (report.action, critical) {
        (Action::Delay, _) => localized(locale, "WAIT", "WARTEN", "ESPERA"),
        (Action::Go, None) => localized(locale, "GO", "FREIGABE", "ADELANTE"),
        _ => localized(locale, "STOP WORK", "ARBEIT EINSTELLEN", "DETÉN EL TRABAJO"),
    };
    let window = report.recommended_window.as_ref().map(|window| {
        let start = if window.start.date() == report.planned.start.date() {
            time_label(window.start)
        } else {
            window.start.format("%d.%m. %H:%M").to_string()
        };
        format!("{start}–{}", time_label(window.end))
    });
    let safe = localized(locale, "Safe", "Sicher", "Seguro");
    let reply = localized(
        locale,
        "Reply OK to confirm.",
        "Mit OK bestätigen.",
        "Responde OK para confirmar.",
    );
    let body = if let Some(alert) = critical {
        let at = time_label(alert.primary.at);
        let from = localized(locale, "from", "ab", "desde");
        let mut hazard_parts = Vec::new();
        for item in &alert.items {
            match &item.kind {
                AlertKind::Lightning => {
                    let risk =
                        localized(locale, "lightning risk", "Blitzgefahr", "riesgo de rayos");
                    hazard_parts.push(risk.to_owned());
                }
                AlertKind::Stop(check) => {
                    let metric = metric_label(check.metric, locale);
                    let metric = if locale == LocaleCode::De {
                        metric.to_owned()
                    } else {
                        metric.to_lowercase()
                    };
                    let actual = measurement(check.actual, locale);
                    let unit = check.metric.unit();
                    let limit = localized(locale, "limit", "Grenze", "límite");
                    hazard_parts.push(format!(
                        "{metric} {actual} {unit} ({limit} {})",
                        measurement(check.limit, locale)
                    ));
                }
                _ => {}
            }
        }
        let joiner = localized(locale, " & ", " & ", " y ");
        let hazard = format!("{} {from} {at}", hazard_parts.join(joiner));
        let instruction = match (report.action, &window) {
            (Action::Delay, Some(window)) => format!("{safe} {window}."),
            (Action::Delay, None) => localized(
                locale,
                "Wait for clearance.",
                "Auf Freigabe warten.",
                "Espera la autorización.",
            )
            .to_owned(),
            _ if report.role == Role::SiteManager => {
                localized(locale, "Seek shelter.", "Schutz suchen.", "Busca refugio.").to_owned()
            }
            _ => localized(
                locale,
                "Descend now.",
                "Jetzt absteigen.",
                "Desciende ahora.",
            )
            .to_owned(),
        };
        format!("{hazard}. {instruction} {reply}")
    } else if let Some(window) = window {
        format!("{safe} {window}. {reply}")
    } else {
        let no_window = localized(
            locale,
            "No safe window.",
            "Kein sicheres Zeitfenster.",
            "Sin ventana segura.",
        );
        format!("{no_window} {reply}")
    };

    let site = report
        .site
        .name
        .strip_suffix(" Wind Farm")
        .unwrap_or(&report.site.name);
    let fixed = action.chars().count() + body.chars().count() + 3;
    let budget = SMS_MAX_CHARS.saturating_sub(fixed);
    let site = site.chars().take(budget).collect::<String>();
    let message = if site.is_empty() {
        format!("{action}: {body}")
    } else {
        format!("{action} {site}: {body}")
    };
    if message.chars().count() <= SMS_MAX_CHARS {
        message
    } else {
        let instruction = localized(
            locale,
            "Check the latest site forecast.",
            "Aktuelle Standortprognose prüfen.",
            "Consulta el pronóstico del lugar.",
        );
        format!("{action}: {instruction} {reply}")
    }
}

#[cfg(test)]
mod tests {
    use nsh_engine::{EngineConfig, Environment, Root};
    use nsh_testing::{Headless, MemoryStorage};

    use super::*;
    use crate::state::embedded_translations;
    use crate::ui::controls::{ButtonVariant, app_button};
    use crate::ui::theme::embedded_theme_tokens;

    #[component]
    fn AlertsHarness() -> impl IntoElement {
        let store = AppStore::new();
        provide_context(store);
        view().flex_1().child(alerts_view()).child(
            view()
                .flex_row()
                .child(app_button("Deutsch", ButtonVariant::Secondary, move || {
                    store.set_locale_code(LocaleCode::De);
                }))
                .child(app_button(
                    "Español",
                    ButtonVariant::Secondary,
                    move || {
                        store.set_locale_code(LocaleCode::Es);
                    },
                ))
                .child(app_button(
                    "Other role",
                    ButtonVariant::Secondary,
                    move || {
                        store.alerts_timeline.update(|alerts| {
                            for alert in alerts {
                                alert.role = Role::SiteManager;
                            }
                        });
                    },
                ))
                .child(app_button("Clear", ButtonVariant::Secondary, move || {
                    store.alerts_timeline.set(Vec::new());
                })),
        )
    }

    #[test]
    fn fixture_alerts_show_forecast_times_and_localized_sms() -> Result<(), String> {
        let root = Root::of::<AlertsHarness>()
            .tokens(embedded_theme_tokens())
            .translations(embedded_translations());
        let mut app = Headless::start(EngineConfig {
            environment: Environment {
                reduce_motion: true,
                ..Environment::default()
            },
            storage: Some(MemoryStorage::new([
                ("hackstem.offline_mode.v1".to_owned(), "1".to_owned()),
                ("hackstem.language_pref.v1".to_owned(), "en".to_owned()),
            ])),
            ..EngineConfig::new(root)
        })
        .map_err(|error| error.to_string())?;
        app.first_render()?;
        app.wait_for("id:alerts-offline-ready")?;
        app.wait_for("Wind approaching warning level")?;
        app.wait_for("Safe window ends at 14:00. Start wrapping up.")?;
        app.wait_for("Descend immediately — lightning risk")?;
        app.wait_for(
            "Thunderstorm likely from 14:00. Gusts reach 14.8 m/s at 14:00. Leave the nacelle.",
        )?;
        assert_eq!(
            app.screen()
                .texts()
                .into_iter()
                .filter(|t| *t == "13:45")
                .count(),
            1
        );
        app.wait_for("Site Alert Service · 13:45")?;

        for (language, headline, prefix, reading) in [
            (
                None,
                "Descend immediately — lightning risk",
                "STOP WORK Hardegsen",
                "lightning risk & gusts 14.8 m/s (limit 12) from 14:00",
            ),
            (
                Some("Deutsch"),
                "Sofort absteigen — Blitzgefahr",
                "ARBEIT EINSTELLEN Hardegsen",
                "Blitzgefahr & Böen 14,8 m/s (Grenze 12) ab 14:00",
            ),
            (
                Some("Español"),
                "Desciende de inmediato — riesgo de rayos",
                "DETÉN EL TRABAJO Hardegsen",
                "riesgo de rayos y ráfagas 14,8 m/s (límite 12) desde 14:00",
            ),
        ] {
            if let Some(language) = language {
                app.press(language)?;
            }
            app.wait_for(&format!("text:{headline}"))?;
            app.wait_for(&format!("text:/^{prefix}/"))?;
            let texts = app.screen().texts();
            let sms = texts
                .into_iter()
                .find(|text| text.starts_with(prefix))
                .expect("SMS preview");
            assert!(sms.contains(reading));
            assert!(sms.chars().count() <= SMS_MAX_CHARS);
        }
        app.press("Other role")?;
        app.wait_for("Sin alertas activas para el plan actual.")?;
        app.press("Deutsch")?;
        app.wait_for("Sofort absteigen — Blitzgefahr")?;
        app.press("Clear")?;
        app.wait_for("Keine aktiven Warnungen für den Plan.")?;
        Ok(())
    }
}
