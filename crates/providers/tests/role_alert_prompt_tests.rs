use chrono::NaiveDateTime;
use hackstem_core::alerts::{RoleAlertCopy, format_role_alert_copy};
use hackstem_core::{
    AlertChannel, AlertSeverity, LocaleCode, MetricKind, Role, ScheduledAlert, TaskId,
};
use hackstem_providers::ai::prompt::build_alert_polish_prompt;
use serde_json::Value;

fn alert(role: Role, severity: AlertSeverity) -> ScheduledAlert {
    ScheduledAlert {
        id: "ridge:crane_operation:assessment:123".to_owned(),
        trigger_at: NaiveDateTime::parse_from_str("2026-12-04 08:15:00", "%Y-%m-%d %H:%M:%S")
            .expect("fixture time"),
        trigger_epoch_ms: 123,
        role,
        task: TaskId::CraneOperation,
        site_id: "ridge".to_owned(),
        severity,
        channel: AlertChannel::PreArmedOffline,
        headline: "Original headline".to_owned(),
        detail: "Original detail".to_owned(),
        hazards: vec![MetricKind::LightningProbabilityPct, MetricKind::WindGustMs],
        based_on_cache_age_hours: 8.0,
        based_on_stale_cache: true,
    }
}

fn user_facts(prompt: &hackstem_providers::AiPrompt) -> Value {
    serde_json::from_str(&prompt.user).expect("prompt facts are valid JSON")
}

#[test]
fn critical_technician_prompt_contains_facts_and_preserves_the_safety_action() {
    let alert = alert(Role::SiteTechnician, AlertSeverity::Critical);
    let copy = format_role_alert_copy(&alert, Role::SiteTechnician, LocaleCode::De, 3);
    let prompt = build_alert_polish_prompt(&copy, &alert, Role::SiteTechnician, LocaleCode::De);
    let facts = user_facts(&prompt);

    assert!(!prompt.expect_json);
    assert_eq!(prompt.max_tokens, 128);
    assert!(prompt.system.contains("German"));
    assert!(prompt.system.contains("SiteTechnician"));
    assert!(prompt.system.contains("one crisp sentence"));
    assert!(
        prompt
            .system
            .contains("Preserve EVERY number, time, crew count, hazard name")
    );
    assert!(
        prompt
            .system
            .contains("Never soften a Critical SiteTechnician instruction")
    );
    assert!(prompt.system.contains("technician count"));
    assert_eq!(facts["trigger_time"], "08:15");
    assert_eq!(facts["task"], "crane_operation");
    assert_eq!(facts["role"], "site_technician");
    assert_eq!(facts["severity"], "critical");
    assert_eq!(facts["affected_technicians"], 3);
    assert_eq!(
        facts["hazards"],
        serde_json::json!(["lightning_probability_pct", "wind_gust_ms"])
    );
    assert_eq!(facts["template_headline"], "Sofort absteigen");
    assert!(
        facts["template_action_line"]
            .as_str()
            .expect("action line")
            .contains("sofort")
    );
    assert!(
        facts["template_detail"]
            .as_str()
            .expect("detail")
            .contains("08:15")
    );
}

#[test]
fn manager_prompt_uses_the_requested_locale_and_operational_rule() {
    let alert = alert(Role::SiteManager, AlertSeverity::Critical);
    let copy = format_role_alert_copy(&alert, Role::SiteManager, LocaleCode::Es, 1);
    let prompt = build_alert_polish_prompt(&copy, &alert, Role::SiteManager, LocaleCode::Es);
    let facts = user_facts(&prompt);

    assert!(prompt.system.contains("Spanish"));
    assert!(
        prompt
            .system
            .contains("operational scheduling and crew allocation")
    );
    assert!(prompt.system.contains("core directive"));
    assert_eq!(facts["affected_technicians"], 1);
    assert_eq!(
        facts["template_headline"],
        "Reprogramar Operación de grúa, afecta a 1 técnico"
    );
    assert!(
        facts["template_action_line"]
            .as_str()
            .unwrap()
            .contains("Ponga")
    );
}

#[test]
fn prompt_contains_only_the_deterministic_alert_facts_as_json() {
    let alert = alert(Role::SiteTechnician, AlertSeverity::Warning);
    let copy = RoleAlertCopy {
        headline: "Prepare to descend".to_owned(),
        action_line: "Prepare to leave the nacelle.".to_owned(),
        detail: "At 08:15. Hazards: lightning probability. Forecast cache age: 8.0 h.".to_owned(),
        affected_technicians: 2,
    };
    let prompt = build_alert_polish_prompt(&copy, &alert, Role::SiteTechnician, LocaleCode::En);
    let facts = user_facts(&prompt);

    let mut keys = facts
        .as_object()
        .expect("facts object")
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "affected_technicians",
            "hazards",
            "role",
            "severity",
            "task",
            "template_action_line",
            "template_detail",
            "template_headline",
            "trigger_time"
        ]
    );
    assert_eq!(facts["affected_technicians"], 2);
    assert_eq!(facts["trigger_time"], "08:15");
    assert!(!prompt.user.contains("site_id"));
    assert!(!prompt.user.contains("trigger_epoch_ms"));
}
