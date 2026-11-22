use chrono::NaiveDate;
use hackstem_core::config::{load_embedded_sites_config, load_embedded_tasks_config};
use hackstem_core::model::{HourlyWeather, TaskSpec};
use hackstem_core::offline_intent::{
    parse_offline_intent, resolve_site_id, resolve_target_date, resolve_target_date_from,
    resolve_tasks, resolve_time_period,
};
use hackstem_core::what_if::solve;
use hackstem_core::{
    EvalOptions, ForecastSeries, ParsedIntent, PlannedPeriod, Role, Site, TaskId, TasksConfig,
    WhatIfIntentKind,
};

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 7).expect("valid test date")
}

fn sites() -> Vec<Site> {
    load_embedded_sites_config().expect("embedded sites").sites
}

fn tasks() -> TasksConfig {
    load_embedded_tasks_config().expect("embedded tasks")
}

fn parse(question: &str, current_task: &TaskId, current_site: &str, role: Role) -> ParsedIntent {
    parse_offline_intent(
        question,
        today(),
        role,
        current_task,
        current_site,
        &sites(),
        &tasks(),
    )
}

#[test]
fn brief_6_1_reschedule_question_is_parsed_in_english_german_and_spanish() {
    let expected_day = date(2026, 12, 9);
    let questions = [
        "Can I move this task from Tuesday to Wednesday at Hardegsen?",
        "Kann ich diese Aufgabe von Dienstag auf Mittwoch in Hardegsen verschieben?",
        "¿Puedo mover esta tarea del martes al miércoles en Hardegsen?",
    ];
    for question in questions {
        let parsed = parse(
            question,
            &TaskId::BladeDelaminationRepair,
            "hardegsen",
            Role::SiteTechnician,
        );
        assert_eq!(parsed.intent, WhatIfIntentKind::Reschedule, "{question}");
        assert_eq!(parsed.task, TaskId::BladeDelaminationRepair, "{question}");
        assert_eq!(parsed.site, "hardegsen", "{question}");
        assert_eq!(parsed.target_day, Some(expected_day), "{question}");
        assert_eq!(parsed.second_task, None, "{question}");
    }
}

#[test]
fn brief_6_1_two_task_question_is_parsed_in_english_german_and_spanish() {
    let expected_day = date(2026, 12, 8);
    let questions = [
        "Can one technician safely perform two tasks at the North Sea tomorrow?",
        "Kann ein Techniker morgen zwei Aufgaben an der Nordsee sicher erledigen?",
        "¿Puede un técnico realizar dos tareas de forma segura en el Mar del Norte mañana?",
    ];
    for question in questions {
        let parsed = parse(
            question,
            &TaskId::BladeDelaminationRepair,
            "hardegsen",
            Role::SiteTechnician,
        );
        assert_eq!(parsed.intent, WhatIfIntentKind::ChainTasks, "{question}");
        assert_eq!(parsed.task, TaskId::BladeDelaminationRepair, "{question}");
        assert_eq!(parsed.site, "north_sea", "{question}");
        assert_eq!(parsed.target_day, Some(expected_day), "{question}");
        assert_eq!(
            parsed.second_task,
            Some(TaskId::TowerNacelleInspection),
            "{question}"
        );
    }
}

#[test]
fn brief_6_1_earliest_question_is_parsed_in_english_german_and_spanish() {
    let questions = [
        "What is the earliest time window for this maintenance activity at Zaragoza?",
        "Was ist das früheste Zeitfenster für diese Wartungsarbeit in Zaragoza?",
        "¿Cuál es la primera ventana para esta actividad de mantenimiento en Zaragoza?",
    ];
    for question in questions {
        let parsed = parse(
            question,
            &TaskId::BladeDelaminationRepair,
            "hardegsen",
            Role::SiteTechnician,
        );
        assert_eq!(
            parsed.intent,
            WhatIfIntentKind::EarliestWindow,
            "{question}"
        );
        assert_eq!(parsed.task, TaskId::BladeDelaminationRepair, "{question}");
        assert_eq!(parsed.site, "zaragoza", "{question}");
        assert_eq!(parsed.target_day, None, "{question}");
        assert_eq!(parsed.second_task, None, "{question}");
    }
}

#[test]
fn parses_relative_dates_weekdays_and_explicit_dates_in_three_languages() {
    let cases = [
        ("day after tomorrow", date(2026, 12, 9)),
        ("übermorgen", date(2026, 12, 9)),
        ("uebermorgen", date(2026, 12, 9)),
        ("pasado mañana", date(2026, 12, 9)),
        ("pasado manana", date(2026, 12, 9)),
        ("tomorrow", date(2026, 12, 8)),
        ("mañana", date(2026, 12, 8)),
        ("manana", date(2026, 12, 8)),
        ("today", date(2026, 12, 7)),
        ("hoy", date(2026, 12, 7)),
        (
            "Can we move it from Tuesday to Wednesday?",
            date(2026, 12, 9),
        ),
        (
            "Kann ich von Dienstag auf Mittwoch verschieben?",
            date(2026, 12, 9),
        ),
        ("Mover del martes al miércoles", date(2026, 12, 9)),
        ("next week", date(2026, 12, 14)),
        ("nächste Woche", date(2026, 12, 14)),
        ("naechste Woche", date(2026, 12, 14)),
        ("próxima semana", date(2026, 12, 14)),
        ("proxima semana", date(2026, 12, 14)),
        ("semana que viene", date(2026, 12, 14)),
        ("next week Thursday", date(2026, 12, 17)),
        ("nächste Woche Donnerstag", date(2026, 12, 17)),
        ("miércoles de la próxima semana", date(2026, 12, 16)),
        ("am Mittwoch Morgen", date(2026, 12, 9)),
        ("on 2026-12-18", date(2026, 12, 18)),
        ("08.12.", date(2026, 12, 8)),
        ("08/12", date(2026, 12, 8)),
    ];
    for (question, expected) in cases {
        assert_eq!(
            resolve_target_date(question, today()),
            Some(expected),
            "{question}"
        );
    }
}

#[test]
fn parses_named_month_dates_in_english_german_and_spanish() {
    let expected = date(2026, 12, 12);
    for question in ["December 12", "12. Dezember", "12 de diciembre"] {
        assert_eq!(
            resolve_target_date(question, today()),
            Some(expected),
            "{question}"
        );
    }
    assert_eq!(
        resolve_target_date("12 de diciembre de 2026", today()),
        Some(expected)
    );
    assert_eq!(
        resolve_target_date("January 10", today()),
        Some(date(2027, 1, 10))
    );
    assert_eq!(
        resolve_target_date("im März 12", today()),
        Some(date(2027, 3, 12))
    );
}

#[test]
fn parses_explicit_and_relative_working_hour_periods() {
    for (question, expected) in [
        ("at 15:00", (15, 16)),
        ("at 23:00", (23, 24)),
        ("ab 15 Uhr", (15, 16)),
        ("a las 15:00", (15, 16)),
        ("between 08:00 and 14:00", (8, 14)),
        ("08:00–14:00 this afternoon", (8, 14)),
        ("08-14", (8, 14)),
        ("from 9 to 13", (9, 13)),
        ("von 8 bis 14 Uhr", (8, 14)),
        ("de 8 a 14", (8, 14)),
        ("this afternoon", (12, 16)),
        ("am Nachmittag", (12, 16)),
        ("por la tarde", (12, 16)),
    ] {
        assert_eq!(resolve_time_period(question), Some(expected), "{question}");
    }
    for question in ["2026-12-18", "2026-12-03", "18.12.2026", "18/12/2026"] {
        assert_eq!(resolve_time_period(question), None, "{question}");
    }
    assert_eq!(resolve_time_period("2026-12-18 08:00-14:00"), Some((8, 14)));
    assert_eq!(resolve_time_period("December 12"), None);
    assert_eq!(resolve_time_period("today"), None);
}

#[test]
fn weekday_followups_resolve_from_the_prior_assessment_date() {
    let prior_date = date(2026, 12, 9);
    assert_eq!(
        resolve_target_date_from("What about Thursday?", prior_date),
        Some(date(2026, 12, 10))
    );
}

#[test]
fn weekday_abbreviations_have_boundaries_and_language_context() {
    assert_eq!(resolve_target_date("Do I need a crane?", today()), None);
    assert_eq!(
        resolve_target_date("I need a crane on safety day", today()),
        None
    );
    assert_eq!(
        resolve_target_date("am Do verschieben", today()),
        Some(date(2026, 12, 10))
    );
    assert_eq!(
        resolve_target_date("am Mi", today()),
        Some(date(2026, 12, 9))
    );
    assert_eq!(
        resolve_target_date("on sat", today()),
        Some(date(2026, 12, 12))
    );
    assert_eq!(
        resolve_target_date("miércoles", today()),
        Some(date(2026, 12, 9))
    );
    assert_eq!(
        resolve_target_date("miercoles", today()),
        Some(date(2026, 12, 9))
    );
    assert_eq!(
        resolve_target_date("sábado", today()),
        Some(date(2026, 12, 12))
    );
    assert_eq!(
        resolve_target_date("sabado", today()),
        Some(date(2026, 12, 12))
    );
}

#[test]
fn resolves_configured_sites_and_localized_north_sea_aliases() {
    let all_sites = sites();
    for (question, expected) in [
        ("at Hardegsen", "hardegsen"),
        ("work at North Sea", "north_sea"),
        ("arbeiten an der Nordsee", "north_sea"),
        ("trabajo en el Mar del Norte", "north_sea"),
        ("near Zaragoza", "zaragoza"),
    ] {
        assert_eq!(resolve_site_id(question, "hardegsen", &all_sites), expected);
    }
    let custom = Site {
        id: "custom_ridge".into(),
        name: "Silver Ridge Facility".into(),
        lat: 0.0,
        lon: 0.0,
        timezone: "UTC".into(),
    };
    assert_eq!(
        resolve_site_id("Schedule Silver Ridge tomorrow", "hardegsen", &[custom]),
        "custom_ridge"
    );
    assert_eq!(
        resolve_site_id("somewhere else", "zaragoza", &all_sites),
        "zaragoza"
    );
}

#[test]
fn dynamically_matches_custom_tasks_and_preserves_mention_order() {
    let configured = custom_tasks();
    assert_eq!(
        resolve_tasks("Can we move gearbox oil change to Thursday?", &configured),
        vec![TaskId::Custom("gearbox_oil_change".into())]
    );
    let parsed = parse_offline_intent(
        "Chain offshore boat transfer and gearbox oil change tomorrow",
        today(),
        Role::SiteManager,
        &TaskId::Custom("gearbox_oil_change".into()),
        "hardegsen",
        &sites(),
        &configured,
    );
    assert_eq!(parsed.intent, WhatIfIntentKind::ChainTasks);
    assert_eq!(parsed.task, TaskId::Custom("offshore_boat_transfer".into()));
    assert_eq!(
        parsed.second_task,
        Some(TaskId::Custom("gearbox_oil_change".into()))
    );
    assert_eq!(parsed.target_day, Some(date(2026, 12, 8)));

    let standard = tasks();
    assert_eq!(
        resolve_tasks("blade repair and tower inspection", &standard),
        vec![
            TaskId::BladeDelaminationRepair,
            TaskId::TowerNacelleInspection
        ]
    );
    assert_eq!(
        resolve_tasks("kran and reparación de pala", &standard),
        vec![TaskId::CraneOperation, TaskId::BladeDelaminationRepair]
    );
}

#[test]
fn custom_runtime_tasks_replace_all_standard_tasks() {
    let configured = custom_tasks();
    let parsed = parse_offline_intent(
        "Can we move gearbox oil change to Thursday?",
        today(),
        Role::SiteManager,
        &TaskId::Custom("offshore_boat_transfer".into()),
        "hardegsen",
        &sites(),
        &configured,
    );
    assert_eq!(parsed.intent, WhatIfIntentKind::Reschedule);
    assert_eq!(parsed.task, TaskId::Custom("gearbox_oil_change".into()));
    assert_eq!(parsed.site, "hardegsen");
    assert_eq!(parsed.target_day, Some(date(2026, 12, 10)));
    assert_eq!(parsed.second_task, None);
}

#[test]
fn brief_questions_run_through_the_offline_what_if_solver() {
    let mut fixture: Fixture =
        serde_json::from_str(include_str!("../../../fixtures/hardegsen_demo.json"))
            .expect("Hardegsen demo fixture");
    let site = sites()
        .into_iter()
        .find(|site| site.id == fixture.site_id)
        .expect("fixture site");
    let forecast = ForecastSeries {
        site,
        source: "hardegsen-demo-fixture".into(),
        fetched_at_epoch_ms: fixture.fetched_at_epoch_ms,
        hours: std::mem::take(&mut fixture.hours),
    };
    let default_planned = PlannedPeriod {
        start: NaiveDate::from_ymd_opt(2026, 12, 4)
            .expect("fixture day")
            .and_hms_opt(8, 0, 0)
            .expect("fixture hour"),
        end: NaiveDate::from_ymd_opt(2026, 12, 4)
            .expect("fixture day")
            .and_hms_opt(16, 0, 0)
            .expect("fixture hour"),
    };
    let current = TaskId::BladeDelaminationRepair;
    let scenarios = [
        "Can I move this task from Tuesday to Wednesday at Hardegsen?",
        "Can one technician safely perform two tasks at Hardegsen tomorrow?",
        "What is the earliest time window for this maintenance activity at Hardegsen?",
    ];
    for question in scenarios {
        let parsed = parse_offline_intent(
            question,
            today(),
            Role::SiteTechnician,
            &current,
            "hardegsen",
            std::slice::from_ref(&forecast.site),
            &tasks(),
        );
        let result = solve(
            &parsed,
            &forecast,
            Role::SiteTechnician,
            &tasks(),
            default_planned,
            EvalOptions::new(forecast.fetched_at_epoch_ms),
        )
        .expect("offline what-if solve");
        assert_eq!(result.intent, parsed, "{question}");
        assert_eq!(result.primary_report.site.id, "hardegsen", "{question}");
    }
}

fn custom_tasks() -> TasksConfig {
    let mut configured = tasks();
    let mut gearbox: TaskSpec = configured.tasks[0].clone();
    gearbox.id = TaskId::Custom("gearbox_oil_change".into());
    gearbox.name = "Gearbox oil change".into();
    let mut transfer = configured.tasks[2].clone();
    transfer.id = TaskId::Custom("offshore_boat_transfer".into());
    transfer.name = "Offshore boat transfer".into();
    transfer.role = Role::SiteManager;
    configured.tasks = vec![gearbox, transfer];
    configured
}

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).expect("valid expected date")
}

#[derive(serde::Deserialize)]
struct Fixture {
    site_id: String,
    fetched_at_epoch_ms: i64,
    hours: Vec<HourlyWeather>,
}
