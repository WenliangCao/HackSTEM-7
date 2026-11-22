use crate::model::{
    Action, AdvisorOutput, AssessmentReport, CautionReason, LocaleCode, MetricKind, RiskLevel,
    Role, TaskId, TimeWindow, WhatIfIntentKind, WhatIfResult,
};

/// Deterministic multi-language (EN/DE/ES) risk explanation when offline or LLM unavailable.
pub fn explain_assessment(report: &AssessmentReport, locale: LocaleCode) -> AdvisorOutput {
    let headline = match (report.action, report.risk_level) {
        (Action::NoGo, _) => text(
            locale,
            "Do not start work",
            "Arbeit nicht beginnen",
            "No iniciar el trabajo",
        ),
        (Action::Delay, _) => text(
            locale,
            "Reschedule the work",
            "Arbeit verschieben",
            "Reprogramar el trabajo",
        ),
        (Action::Go, RiskLevel::Low) => text(
            locale,
            "Work can proceed",
            "Arbeit kann beginnen",
            "Se puede trabajar",
        ),
        (Action::Go, RiskLevel::Caution) => text(
            locale,
            "Proceed with caution",
            "Mit Vorsicht arbeiten",
            "Trabajar con precaución",
        ),
        (Action::Go, RiskLevel::High) => text(
            locale,
            "High risk: review before starting",
            "Hohes Risiko: vor Beginn prüfen",
            "Riesgo alto: revisar antes de empezar",
        ),
    };
    let status = match report.action {
        Action::Go => text(
            locale,
            "a suitable working window is available",
            "ein geeignetes Arbeitsfenster ist verfügbar",
            "hay una ventana de trabajo adecuada",
        ),
        Action::Delay => text(
            locale,
            "the planned period is unsuitable; a later window is available",
            "der geplante Zeitraum ist ungeeignet; ein späteres Zeitfenster ist verfügbar",
            "el periodo previsto no es adecuado; hay una ventana posterior",
        ),
        Action::NoGo => text(
            locale,
            "no suitable window was found within the forecast horizon",
            "im Prognosezeitraum wurde kein geeignetes Arbeitsfenster gefunden",
            "no se ha encontrado una ventana adecuada en el horizonte del pronóstico",
        ),
    };
    let mut reasons = Vec::new();
    if !report.primary_hazards.is_empty() {
        reasons.push(format!(
            "{}: {}.",
            text(
                locale,
                "Primary hazards",
                "Hauptgefahren",
                "Peligros principales"
            ),
            hazard_names(&report.primary_hazards, locale)
        ));
    }
    if !report.extra_hazards.is_empty() {
        reasons.push(format!(
            "{}: {}.",
            text(
                locale,
                "Additional site hazards",
                "Weitere Standortgefahren",
                "Peligros adicionales del emplazamiento"
            ),
            report.extra_hazards.join(", ")
        ));
    }
    if report.has_data_gaps {
        reasons.push(
            text(
                locale,
                "Data missing in one or more forecast hours; affected hours are marked unsafe.",
                "Daten fehlen in einer oder mehreren Prognosestunden; betroffene Stunden gelten als unsicher.",
                "Faltan datos en una o más horas del pronóstico; las horas afectadas se marcan como no seguras.",
            )
            .into(),
        );
    }
    for reason in &report.caution_reasons {
        match reason {
            CautionReason::DelayedOrSubWindow => reasons.push(text(locale,
                "Only the recommended window fits the task; the full planned period does not.",
                "Nur das empfohlene Zeitfenster eignet sich für die Aufgabe, nicht der gesamte geplante Zeitraum.",
                "Solo la ventana recomendada permite realizar la tarea, no todo el periodo previsto."
            ).into()),
            CautionReason::WarningMargin { metrics } => reasons.push(format!("{}: {}.",
                text(locale, "Close to task limits", "Nahe an den Aufgabengrenzwerten", "Cerca de los límites de la tarea"),
                hazard_names(metrics, locale)
            )),
            CautionReason::PostWindowHazard { hazard_at, metrics } => reasons.push(format!("{} {}: {}. {}",
                text(locale, "Hazards shortly after the window, at", "Gefahren kurz nach dem Zeitfenster, um", "Peligros poco después de la ventana, a las"),
                hazard_at.format("%Y-%m-%d %H:%M"), hazard_names(metrics, locale),
                text(locale, "Allow time to reach safety.", "Zeit zum sicheren Rückzug einplanen.", "Reserve tiempo para ponerse a salvo.")
            )),
            CautionReason::StaleCache { age_hours } => reasons.push(stale_reason(*age_hours, locale)),
        }
    }
    if report.is_stale
        && !report
            .caution_reasons
            .iter()
            .any(|reason| matches!(reason, CautionReason::StaleCache { .. }))
    {
        reasons.push(stale_reason(report.cache_age_hours, locale));
    }
    if report.uses_estimated_lightning {
        reasons.push(text(locale,
            "Lightning is estimated, not a measured or calibrated probability; confirm before exposure.",
            "Blitzgefahr ist geschätzt, keine gemessene oder kalibrierte Wahrscheinlichkeit; vor dem Einsatz bestätigen.",
            "El riesgo de rayos es estimado, no una probabilidad medida ni calibrada; confírmelo antes de exponerse."
        ).into());
    }
    if reasons.is_empty() {
        reasons.push(
            match report.action {
                Action::Go => text(
                    locale,
                    "Forecast conditions meet the task limits.",
                    "Die vorhergesagten Bedingungen erfüllen die Aufgabengrenzwerte.",
                    "Las condiciones previstas cumplen los límites de la tarea.",
                ),
                _ => text(
                    locale,
                    "The planned period lacks enough consecutive suitable hours.",
                    "Im geplanten Zeitraum fehlen genügend aufeinanderfolgende geeignete Stunden.",
                    "El periodo previsto no tiene suficientes horas consecutivas adecuadas.",
                ),
            }
            .into(),
        );
    }
    let who = match report.role {
        Role::SiteManager => text(
            locale,
            "Site Manager: schedule crews and equipment within the confirmed window and allow time for withdrawal.",
            "Standortleitung: Teams und Geräte im bestätigten Zeitfenster einplanen und Zeit für den Rückzug vorsehen.",
            "Responsable del emplazamiento: programe equipos y personal dentro de la ventana confirmada y reserve tiempo para retirarse.",
        ),
        Role::SiteTechnician => text(
            locale,
            "Site Technician: protect your personal safety, check conditions before entry, and stop if they deteriorate.",
            "Servicetechnik: auf die eigene Sicherheit achten, Bedingungen vor dem Betreten prüfen und bei Verschlechterung abbrechen.",
            "Técnico de campo: proteja su seguridad, compruebe las condiciones antes de acceder y deténgase si empeoran.",
        ),
    };
    let action = match report.action {
        Action::Go if report.risk_level == RiskLevel::Low => text(
            locale,
            "Work only within the confirmed window and monitor conditions.",
            "Nur im bestätigten Zeitfenster arbeiten und die Bedingungen beobachten.",
            "Trabaje solo dentro de la ventana confirmada y vigile las condiciones.",
        ),
        Action::Go => text(
            locale,
            "Confirm the cautions before starting; keep a safe exit route and finish within the window.",
            "Warnhinweise vor Beginn prüfen; sicheren Rückweg freihalten und im Zeitfenster fertig werden.",
            "Revise las precauciones antes de empezar; mantenga una salida segura y termine dentro de la ventana.",
        ),
        Action::Delay => text(
            locale,
            "Postpone the start to the recommended window and recheck the forecast.",
            "Beginn auf das empfohlene Zeitfenster verschieben und die Prognose erneut prüfen.",
            "Aplace el inicio hasta la ventana recomendada y vuelva a comprobar el pronóstico.",
        ),
        Action::NoGo => text(
            locale,
            "Do not start; stay in a safe place and reassess with updated data.",
            "Nicht beginnen; an einem sicheren Ort bleiben und mit aktuellen Daten neu bewerten.",
            "No empiece; permanezca en un lugar seguro y reevalúe con datos actualizados.",
        ),
    };
    let window = report
        .recommended_window
        .as_ref()
        .map(|window| window_text(window, locale));
    let improvement = report.expected_improvement_at.or_else(|| {
        report
            .recommended_window
            .as_ref()
            .filter(|window| report.action == Action::Delay || window.start > report.planned.start)
            .map(|window| window.start)
    });
    AdvisorOutput {
        headline: headline.into(),
        what: format!(
            "{} — {}: {status}.",
            task_label(&report.task, locale),
            report.site.name
        ),
        why: reasons.join(" "),
        who: who.into(),
        action_text: match window {
            Some(window) if report.action != Action::NoGo => format!("{action} {window}"),
            _ => action.into(),
        },
        when_improves: improvement.map(|time| {
            format!(
                "{} {}.",
                text(
                    locale,
                    "Conditions may improve from",
                    "Bedingungen könnten sich verbessern ab",
                    "Las condiciones podrían mejorar a partir de"
                ),
                time.format("%Y-%m-%d %H:%M")
            )
        }),
        source_label: "Offline Deterministic".into(),
    }
}

/// Deterministic multi-language explanation for a solved what-if result.
pub fn explain_what_if(result: &WhatIfResult, locale: LocaleCode) -> AdvisorOutput {
    let mut output = explain_assessment(&result.primary_report, locale);
    match result.intent.intent {
        WhatIfIntentKind::Explain => {}
        WhatIfIntentKind::Reschedule => {
            output.headline = format!(
                "{}: {}",
                text(locale, "Rescheduling", "Umplanung", "Reprogramación"),
                output.headline
            );
            output.what.push_str(&format!(
                " {} {}.",
                text(
                    locale,
                    "Requested start",
                    "Gewünschter Beginn",
                    "Inicio solicitado"
                ),
                result.primary_report.planned.start.format("%Y-%m-%d %H:%M")
            ));
        }
        WhatIfIntentKind::EarliestWindow => {
            if let Some(window) = result
                .primary_report
                .all_windows_in_horizon
                .iter()
                .min_by_key(|window| (window.start, window.end))
            {
                output.headline = text(
                    locale,
                    "Earliest suitable window found",
                    "Frühestes geeignetes Zeitfenster gefunden",
                    "Primera ventana adecuada encontrada",
                )
                .into();
                output.what = window_text(window, locale);
                output.action_text = format!(
                    "{} {}",
                    text(
                        locale,
                        "Schedule the task in this window and recheck before starting.",
                        "Aufgabe in diesem Zeitfenster einplanen und vor Beginn erneut prüfen.",
                        "Programe la tarea en esta ventana y vuelva a comprobar las condiciones antes de empezar."
                    ),
                    window_text(window, locale)
                );
                output.when_improves = Some(window_text(window, locale));
            } else {
                output.headline = text(
                    locale,
                    "No suitable window found",
                    "Kein geeignetes Zeitfenster gefunden",
                    "No se ha encontrado una ventana adecuada",
                )
                .into();
                output.what = text(
                    locale,
                    "No suitable window exists in the evaluated horizon.",
                    "Im bewerteten Zeitraum gibt es kein geeignetes Zeitfenster.",
                    "No hay una ventana adecuada en el horizonte evaluado.",
                )
                .into();
                output.action_text = text(
                    locale,
                    "Do not schedule work yet; reassess with updated data.",
                    "Arbeit noch nicht einplanen; mit aktuellen Daten neu bewerten.",
                    "No programe el trabajo todavía; reevalúe con datos actualizados.",
                )
                .into();
            }
        }
        WhatIfIntentKind::ChainTasks => {
            if let Some(secondary) = &result.secondary_report {
                output.why.push_str(&format!(
                    " {}: {}",
                    task_label(&secondary.task, locale),
                    explain_assessment(secondary, locale).why
                ));
            }
            if let Some((first, second)) = &result.chained_windows {
                output.headline = text(
                    locale,
                    "Both tasks fit without overlap",
                    "Beide Aufgaben passen ohne Überschneidung",
                    "Ambas tareas caben sin solaparse",
                )
                .into();
                output.what = format!(
                    "{}: {} {}: {}",
                    task_label(&result.intent.task, locale),
                    window_text(first, locale),
                    result
                        .intent
                        .second_task
                        .as_ref()
                        .map(|task| task_label(task, locale))
                        .unwrap_or_else(|| text(
                            locale,
                            "Second task",
                            "Zweite Aufgabe",
                            "Segunda tarea"
                        )
                        .to_owned()),
                    window_text(second, locale)
                );
                output.action_text = text(locale,
                    "Perform the tasks in the displayed time order, one at a time; keep each task within its own window.",
                    "Aufgaben in der angezeigten zeitlichen Reihenfolge nacheinander ausführen; jeweils im eigenen Zeitfenster bleiben.",
                    "Realice las tareas de una en una en el orden horario indicado; mantenga cada tarea dentro de su propia ventana."
                ).into();
                output.when_improves = Some(window_text(
                    if first.start <= second.start {
                        first
                    } else {
                        second
                    },
                    locale,
                ));
            } else {
                output.headline = text(
                    locale,
                    "Both tasks cannot fit on this day",
                    "Beide Aufgaben passen nicht an diesen Tag",
                    "Ambas tareas no caben en este día",
                )
                .into();
                output.what = text(locale, "No pair of suitable windows can fit both task durations without overlap on the requested day.", "Am gewünschten Tag gibt es keine geeigneten Zeitfenster für beide Aufgabendauern ohne Überschneidung.", "En el día solicitado no hay dos ventanas adecuadas que permitan completar ambas tareas sin solaparse.").into();
                output.action_text = text(locale, "Schedule the tasks on separate days or choose another day; do not shorten safety requirements.", "Aufgaben auf getrennte Tage verteilen oder anderen Tag wählen; Sicherheitsanforderungen nicht verkürzen.", "Programe las tareas en días distintos o elija otro día; no reduzca los requisitos de seguridad.").into();
                output.when_improves = None;
            }
        }
    }
    output
}

fn text<'a>(locale: LocaleCode, en: &'a str, de: &'a str, es: &'a str) -> &'a str {
    match locale {
        LocaleCode::En => en,
        LocaleCode::De => de,
        LocaleCode::Es => es,
    }
}

fn stale_reason(age_hours: f64, locale: LocaleCode) -> String {
    format!(
        "{} {age_hours:.1} h; {}",
        text(
            locale,
            "Cached forecast is stale:",
            "Zwischengespeicherte Prognose ist veraltet:",
            "El pronóstico en caché está desactualizado:"
        ),
        text(
            locale,
            "refresh before starting when a connection is available.",
            "vor Beginn aktualisieren, sobald eine Verbindung verfügbar ist.",
            "actualícelo antes de empezar cuando haya conexión."
        )
    )
}

fn window_text(window: &TimeWindow, locale: LocaleCode) -> String {
    format!(
        "{}: {} – {}.",
        text(
            locale,
            "Suitable window",
            "Geeignetes Zeitfenster",
            "Ventana adecuada"
        ),
        window.start.format("%Y-%m-%d %H:%M"),
        window.end.format("%Y-%m-%d %H:%M")
    )
}

fn task_label(task: &TaskId, locale: LocaleCode) -> String {
    match task {
        TaskId::SiteAccess => text(
            locale,
            "Site access",
            "Standortzugang",
            "Acceso al emplazamiento",
        )
        .to_owned(),
        TaskId::MajorCorrectiveMaintenance => text(
            locale,
            "Major maintenance",
            "Große Instandsetzung",
            "Mantenimiento correctivo mayor",
        )
        .to_owned(),
        TaskId::CraneOperation => text(
            locale,
            "Crane operation",
            "Kranbetrieb",
            "Operación de grúa",
        )
        .to_owned(),
        TaskId::BladeReplacement => text(
            locale,
            "Blade replacement",
            "Rotorblattaustausch",
            "Sustitución de pala",
        )
        .to_owned(),
        TaskId::BladeDelaminationRepair => text(
            locale,
            "Blade repair",
            "Rotorblattreparatur",
            "Reparación de pala",
        )
        .to_owned(),
        TaskId::TowerNacelleInspection => text(
            locale,
            "Tower inspection",
            "Turminspektion",
            "Inspección de torre",
        )
        .to_owned(),
        TaskId::Custom(slug) => slug.replace('_', " "),
    }
}

fn hazard_names(metrics: &[MetricKind], locale: LocaleCode) -> String {
    metrics
        .iter()
        .map(|metric| match metric {
            MetricKind::WindSpeedMs => text(locale, "strong wind", "starker Wind", "viento fuerte"),
            MetricKind::WindGustMs => text(locale, "wind gusts", "Windböen", "ráfagas de viento"),
            MetricKind::LightningProbabilityPct => {
                text(locale, "lightning", "Blitzgefahr", "rayos")
            }
            MetricKind::PrecipitationMmH => text(locale, "rain", "Regen", "lluvia"),
            MetricKind::TemperatureMinC => text(locale, "cold", "Kälte", "frío"),
            MetricKind::TemperatureMaxC => text(locale, "heat", "Hitze", "calor"),
            MetricKind::RelativeHumidityPct => {
                text(locale, "humidity", "Luftfeuchtigkeit", "humedad")
            }
            MetricKind::VisibilityMinM => text(
                locale,
                "poor visibility",
                "schlechte Sicht",
                "visibilidad reducida",
            ),
            MetricKind::SnowfallCmH => text(
                locale,
                "snow and icing",
                "Schnee und Vereisung",
                "nieve y hielo",
            ),
        })
        .collect::<Vec<_>>()
        .join(", ")
}
