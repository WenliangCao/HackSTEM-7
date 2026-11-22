use chrono::NaiveDateTime;
use hackstem_core::alerts::{
    format_role_alert_copy, generate_alert_timeline, generate_role_aware_alert_timeline,
};
use hackstem_core::{
    Action, AlertChannel, AlertSeverity, AssessmentReport, HourEvaluation, LocaleCode, MetricKind,
    PlannedPeriod, RiskLevel, Role, ScheduledAlert, Site, TaskId,
};

fn time(value: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S").expect("fixture time")
}

fn alert(task: TaskId, severity: AlertSeverity, age: f64) -> ScheduledAlert {
    ScheduledAlert {
        id: "site:task:assessment:1".to_owned(),
        trigger_at: time("2026-12-04 08:15:00"),
        trigger_epoch_ms: 1,
        role: Role::SiteTechnician,
        task,
        site_id: "ridge".to_owned(),
        severity,
        channel: AlertChannel::PreArmedOffline,
        headline: "Original headline".to_owned(),
        detail: "Original detail".to_owned(),
        hazards: vec![MetricKind::LightningProbabilityPct, MetricKind::WindGustMs],
        based_on_cache_age_hours: age,
        based_on_stale_cache: age > 6.0,
    }
}

fn report(role: Role) -> AssessmentReport {
    let planned_start = time("2026-12-04 08:00:00");
    let planned_end = time("2026-12-04 16:00:00");
    let trigger = time("2026-12-04 08:15:00");
    AssessmentReport {
        role,
        task: TaskId::CraneOperation,
        site: Site {
            id: "ridge".to_owned(),
            name: "Ridge Wind Farm".to_owned(),
            lat: 51.0,
            lon: 10.0,
            timezone: "Europe/Berlin".to_owned(),
        },
        planned: PlannedPeriod {
            start: planned_start,
            end: planned_end,
        },
        action: Action::NoGo,
        risk_level: RiskLevel::High,
        caution_reasons: Vec::new(),
        recommended_window: None,
        all_windows_in_horizon: Vec::new(),
        hourly: vec![HourEvaluation {
            local_time: trigger,
            epoch_ms: 1,
            suitable: false,
            has_warn: false,
            checks: Vec::new(),
            violated_metrics: vec![MetricKind::LightningProbabilityPct],
            extra_checks: Vec::new(),
            missing_data: Vec::new(),
        }],
        primary_hazards: vec![MetricKind::LightningProbabilityPct],
        expected_improvement_at: None,
        cache_age_hours: 8.0,
        is_stale: true,
        uses_estimated_lightning: false,
        extra_hazards: Vec::new(),
        has_data_gaps: false,
    }
}

#[test]
fn same_weather_event_has_distinct_role_copy_in_each_supported_locale() {
    let expected = [
        (
            LocaleCode::En,
            "Descend immediately",
            "Reschedule Crane Operation, affecting 3 technicians",
            "lightning probability",
        ),
        (
            LocaleCode::De,
            "Sofort absteigen",
            "Kranbetrieb verschieben — 3 Techniker betroffen",
            "Blitzwahrscheinlichkeit",
        ),
        (
            LocaleCode::Es,
            "Desciende de inmediato",
            "Reprogramar Operación de grúa, afecta a 3 técnicos",
            "probabilidad de rayos",
        ),
    ];

    for (locale, tech_headline, manager_headline, localized_hazard) in expected {
        let technician_alert =
            generate_role_aware_alert_timeline(&report(Role::SiteTechnician), locale, 3)
                .into_iter()
                .next()
                .expect("technician alert");
        let manager_alert =
            generate_role_aware_alert_timeline(&report(Role::SiteManager), locale, 3)
                .into_iter()
                .next()
                .expect("manager alert");

        assert_eq!(technician_alert.headline, tech_headline);
        assert_eq!(manager_alert.headline, manager_headline);
        assert_ne!(technician_alert.detail, manager_alert.detail);
        assert!(technician_alert.detail.contains("08:15"));
        assert!(technician_alert.detail.contains(localized_hazard));
        assert!(technician_alert.detail.contains("8.0"));
        assert_ne!(technician_alert.headline, manager_alert.headline);
    }
}

#[test]
fn manager_copy_localizes_all_standard_tasks_and_custom_slugs() {
    let cases = [
        (
            TaskId::SiteAccess,
            "Site Access",
            "Standortzugang",
            "Acceso al sitio",
        ),
        (
            TaskId::MajorCorrectiveMaintenance,
            "Major Corrective Maintenance",
            "Größere korrektive Wartung",
            "Mantenimiento correctivo mayor",
        ),
        (
            TaskId::CraneOperation,
            "Crane Operation",
            "Kranbetrieb",
            "Operación de grúa",
        ),
        (
            TaskId::BladeReplacement,
            "Blade Replacement",
            "Rotorblattwechsel",
            "Reemplazo de pala",
        ),
        (
            TaskId::BladeDelaminationRepair,
            "Blade Delamination Repair",
            "Reparatur einer Rotorblatt-Delamination",
            "Reparación de delaminación de pala",
        ),
        (
            TaskId::TowerNacelleInspection,
            "Tower Nacelle Inspection",
            "Turm- und Gondelinspektion",
            "Inspección de torre y góndola",
        ),
        (
            TaskId::Custom("custom_welding-window".to_owned()),
            "Custom Welding Window",
            "Custom Welding Window",
            "Custom Welding Window",
        ),
    ];

    for (task, en, de, es) in cases {
        for (locale, expected_label) in [
            (LocaleCode::En, en),
            (LocaleCode::De, de),
            (LocaleCode::Es, es),
        ] {
            let copy = format_role_alert_copy(
                &alert(task.clone(), AlertSeverity::Critical, 2.0),
                Role::SiteManager,
                locale,
                3,
            );
            assert!(copy.headline.contains(expected_label));
        }
    }
}

#[test]
fn manager_count_is_clamped_and_uses_singular_or_plural_forms() {
    let alert = alert(TaskId::CraneOperation, AlertSeverity::Critical, 1.0);
    let one = format_role_alert_copy(&alert, Role::SiteManager, LocaleCode::En, 1);
    let three = format_role_alert_copy(&alert, Role::SiteManager, LocaleCode::En, 3);
    let zero = format_role_alert_copy(&alert, Role::SiteManager, LocaleCode::En, 0);
    let one_es = format_role_alert_copy(&alert, Role::SiteManager, LocaleCode::Es, 1);

    assert_eq!(one.affected_technicians, 1);
    assert!(one.headline.contains("1 technician"));
    assert!(!one.headline.contains("technicians"));
    assert!(three.headline.contains("3 technicians"));
    assert_eq!(zero.affected_technicians, 1);
    assert!(zero.headline.contains("1 technician"));
    assert!(one_es.headline.contains("1 técnico"));
}

#[test]
fn role_aware_timeline_preserves_alert_metadata_and_adds_operational_copy() {
    let report = report(Role::SiteManager);
    let original = generate_alert_timeline(&report)
        .into_iter()
        .next()
        .expect("original alert");
    let localized = generate_role_aware_alert_timeline(&report, LocaleCode::En, 2)
        .into_iter()
        .next()
        .expect("localized alert");

    assert_eq!(localized.id, original.id);
    assert_eq!(localized.trigger_at, original.trigger_at);
    assert_eq!(localized.trigger_epoch_ms, original.trigger_epoch_ms);
    assert_eq!(localized.role, original.role);
    assert_eq!(localized.task, original.task);
    assert_eq!(localized.site_id, original.site_id);
    assert_eq!(localized.severity, original.severity);
    assert_eq!(localized.channel, original.channel);
    assert_eq!(localized.hazards, original.hazards);
    assert_eq!(
        localized.based_on_cache_age_hours,
        original.based_on_cache_age_hours
    );
    assert!(localized.detail.contains("Move affected crews to safety"));
}

#[test]
fn technician_severity_actions_and_cache_age_are_explicit() {
    let critical = format_role_alert_copy(
        &alert(TaskId::CraneOperation, AlertSeverity::Critical, 8.0),
        Role::SiteTechnician,
        LocaleCode::En,
        4,
    );
    let warning = format_role_alert_copy(
        &alert(TaskId::CraneOperation, AlertSeverity::Warning, 2.5),
        Role::SiteTechnician,
        LocaleCode::De,
        4,
    );
    let info = format_role_alert_copy(
        &alert(TaskId::CraneOperation, AlertSeverity::Info, 1.0),
        Role::SiteTechnician,
        LocaleCode::Es,
        4,
    );

    assert!(critical.action_line.contains("immediately"));
    assert!(critical.action_line.contains("turbine or nacelle"));
    assert!(critical.detail.contains("8.0 h (stale)"));
    assert_eq!(warning.headline, "Abstieg vorbereiten");
    assert!(warning.action_line.contains("Gondel"));
    assert_eq!(info.headline, "Supervisar condiciones");
}

#[test]
fn alert_cache_label_follows_the_assessment_stale_flag_not_a_fixed_age() {
    let mut fresh_at_six = alert(TaskId::CraneOperation, AlertSeverity::Warning, 6.0);
    fresh_at_six.based_on_stale_cache = false;
    let copy = format_role_alert_copy(&fresh_at_six, Role::SiteManager, LocaleCode::En, 1);
    assert!(copy.detail.contains("6.0 h."), "{}", copy.detail);
    assert!(!copy.detail.contains("stale"), "{}", copy.detail);

    let mut stale_at_four = alert(TaskId::CraneOperation, AlertSeverity::Warning, 4.0);
    stale_at_four.based_on_stale_cache = true;
    let copy = format_role_alert_copy(&stale_at_four, Role::SiteManager, LocaleCode::En, 1);
    assert!(copy.detail.contains("4.0 h (stale)"), "{}", copy.detail);
}
