use crate::model::{AssessmentReport, ScheduledAlert};

/// Derive an ordered timeline of alerts (in-app / pre-armed offline) from an assessment report.
pub fn generate_alert_timeline(_report: &AssessmentReport) -> Vec<ScheduledAlert> {
    todo!("implemented by Agent D")
}

/// Filter pre-armed alerts that should fire at or before `now_epoch_ms` (and after `last_fired_epoch_ms`).
pub fn due_pre_armed_alerts(
    _timeline: &[ScheduledAlert],
    _last_checked_epoch_ms: i64,
    _now_epoch_ms: i64,
) -> Vec<ScheduledAlert> {
    todo!("implemented by Agent D")
}
