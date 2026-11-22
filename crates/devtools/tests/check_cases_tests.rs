use std::collections::BTreeMap;

use hackstem_core::config::{parse_app_config, parse_sites_config, parse_tasks_config};
use hackstem_core::model::Action;
use hackstem_devtools::check_cases::{
    CaseRunSummary, evaluate_cases, format_comparison_table, load_cases_from_str,
    load_forecast_json,
};

fn default_inputs() -> (
    hackstem_core::config::SitesConfig,
    hackstem_core::config::TasksConfig,
    hackstem_core::config::AppConfig,
    BTreeMap<String, hackstem_core::model::ForecastSeries>,
) {
    let sites = parse_sites_config(include_str!("../../../config/sites.toml")).unwrap();
    let tasks = parse_tasks_config(include_str!("../../../config/tasks.toml")).unwrap();
    let app = parse_app_config(include_str!("../../../config/app.toml")).unwrap();
    let site = sites.find("hardegsen").unwrap();
    let forecast =
        load_forecast_json(include_str!("../../../fixtures/hardegsen_demo.json"), site).unwrap();
    let forecasts = BTreeMap::from([(site.id.clone(), forecast)]);
    (sites, tasks, app, forecasts)
}

#[test]
fn sample_cases_pass_and_render_comparison_table() {
    let (sites, tasks, app, forecasts) = default_inputs();
    let cases = load_cases_from_str(include_str!("../../../fixtures/sample_cases.json")).unwrap();
    assert_eq!(cases.len(), 8);

    let summary = evaluate_cases(&cases, &sites, &tasks, &app, &forecasts);
    assert_eq!((summary.passed, summary.failed, summary.total), (8, 0, 8));
    let table = format_comparison_table(&summary);
    assert!(
        table.starts_with("| ID | Task | Site | Period | Expected | Actual | Window | Result |")
    );
    assert!(table.contains("| PASS |"));
    assert!(table.contains("Summary: 8/8 passed, 0 failed"));
    assert!(!table.contains("Mismatch details:"));
}

#[test]
fn mismatched_action_risk_window_and_hazards_have_diagnostics() {
    let (sites, tasks, app, forecasts) = default_inputs();
    let cases = load_cases_from_str(
        r#"[{"id":"wrong","task":"blade_delamination_repair","site":"hardegsen","date":"2026-12-03","start":"08:00","end":"16:00","expected_action":"NoGo","expected_risk":"High","expected_window_start":"09:00","expected_window_end":"11:00","expected_hazards":["not_a_real_hazard"]}]"#,
    )
    .unwrap();
    let summary = evaluate_cases(&cases, &sites, &tasks, &app, &forecasts);
    let outcome = &summary.outcomes[0];
    assert!(!outcome.passed);
    assert!(
        outcome
            .mismatch_reasons
            .iter()
            .any(|reason| reason.contains("action mismatch"))
    );
    assert!(
        outcome
            .mismatch_reasons
            .iter()
            .any(|reason| reason.contains("risk mismatch"))
    );
    assert!(
        outcome
            .mismatch_reasons
            .iter()
            .any(|reason| reason.contains("window start mismatch"))
    );
    assert!(
        outcome
            .mismatch_reasons
            .iter()
            .any(|reason| reason.contains("window end mismatch"))
    );
    assert!(
        outcome
            .mismatch_reasons
            .iter()
            .any(|reason| reason.contains("expected hazard"))
    );
    assert!(format_comparison_table(&summary).contains("Mismatch details:"));
}

#[test]
fn unknown_tasks_and_sites_fail_with_specific_reasons() {
    let (sites, tasks, app, forecasts) = default_inputs();
    let cases = load_cases_from_str(
        r#"[
            {"id":"unknown-task","task":"windmill_washing","site":"hardegsen","date":"2026-12-04","expected_action":"Go"},
            {"id":"unknown-site","task":"blade_delamination_repair","site":"atlantis","date":"2026-12-04","expected_action":"Go"}
        ]"#,
    )
    .unwrap();
    let summary = evaluate_cases(&cases, &sites, &tasks, &app, &forecasts);
    assert_eq!(summary.failed, 2);
    assert!(summary.outcomes[0].mismatch_reasons[0].contains("unknown task"));
    assert!(summary.outcomes[1].mismatch_reasons[0].contains("unknown site"));
}

#[test]
fn custom_runtime_task_thresholds_and_extra_hazards_work_end_to_end() {
    let sites = parse_sites_config(include_str!("../../../config/sites.toml")).unwrap();
    let app = parse_app_config(include_str!("../../../config/app.toml")).unwrap();
    let tasks = parse_tasks_config(
        r#"[[tasks]]
id = "ice_check"
role = "site_technician"
priority = "high"
name = "Ice check"
min_consecutive_hours = 2

[tasks.thresholds.extra.ice_index]
limit = 5.0
warn = 4.0
direction = "max"
unit = "index"
label = "Ice index"
"#,
    )
    .unwrap();
    let site = sites.find("hardegsen").unwrap();
    let mut forecast =
        load_forecast_json(include_str!("../../../fixtures/hardegsen_demo.json"), site).unwrap();
    for hour in &mut forecast.hours {
        hour.extra.insert("ice_index".to_owned(), 9.0);
    }
    let forecasts = BTreeMap::from([(site.id.clone(), forecast)]);
    let cases = load_cases_from_str(
        r#"{"cases":[{"id":"custom-ice","task":"ice_check","site":"hardegsen","date":"2026-12-04","start":"08:00","end":"10:00","expected_action":"NoGo","expected_risk":"High","expected_hazards":["ice_index"]}]}"#,
    )
    .unwrap();
    let summary: CaseRunSummary = evaluate_cases(&cases, &sites, &tasks, &app, &forecasts);
    assert_eq!(
        summary.failed, 0,
        "{:?}",
        summary.outcomes[0].mismatch_reasons
    );
    assert!(
        summary.outcomes[0]
            .actual_hazards
            .contains(&"ice_index".to_owned())
    );
}

#[test]
fn accepts_bare_arrays_case_insensitive_actions_and_both_forecast_shapes() {
    let cases = load_cases_from_str(
        r#"[
            {"id":"one","task":"blade_delamination_repair","site":"hardegsen","date":"2026-12-03","expected_action":"no-go"},
            {"id":"two","task":"blade_delamination_repair","site":"hardegsen","date":"2026-12-03","expected_action":"dElAy"},
            {"id":"three","task":"blade_delamination_repair","site":"hardegsen","date":"2026-12-03","expected_action":"gO"}
        ]"#,
    )
    .unwrap();
    assert_eq!(cases[0].expected_action, Action::NoGo);
    assert_eq!(cases[1].expected_action, Action::Delay);
    assert_eq!(cases[2].expected_action, Action::Go);

    let (sites, _, _, _) = default_inputs();
    let site = sites.find("hardegsen").unwrap();
    let compact =
        load_forecast_json(include_str!("../../../fixtures/hardegsen_demo.json"), site).unwrap();
    let full_json = serde_json::to_string(&compact).unwrap();
    let full = load_forecast_json(&full_json, site).unwrap();
    assert_eq!(full.hours.len(), compact.hours.len());
    assert_eq!(full.site.id, "hardegsen");
}
