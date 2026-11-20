use crate::model::AssessmentReport;

pub const SMS_MAX_CHARS: usize = 160;

/// Format a compact field-safety SMS alert guaranteed to fit within 160 ASCII/UTF-8 characters.
pub fn format_sms_alert(_report: &AssessmentReport) -> String {
    todo!("implemented by Agent D")
}
