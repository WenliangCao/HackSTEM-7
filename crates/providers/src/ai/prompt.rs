use hackstem_core::{AssessmentReport, LocaleCode, Role, Site, WhatIfResult};

use crate::ai::AiPrompt;

/// Build the strict-JSON intent extraction prompt for free-form What-if user questions.
pub fn build_intent_prompt(
    _question: &str,
    _current_role: Role,
    _current_site: &Site,
    _known_sites: &[Site],
    _today_iso: &str,
) -> AiPrompt {
    todo!("implemented by Agent F")
}

/// Build a role-aware, locale-aware explanation prompt from a deterministic `AssessmentReport`.
pub fn build_assessment_explanation_prompt(
    _report: &AssessmentReport,
    _locale: LocaleCode,
) -> AiPrompt {
    todo!("implemented by Agent F")
}

/// Build a role-aware, locale-aware explanation prompt from a deterministic `WhatIfResult`.
pub fn build_what_if_explanation_prompt(
    _result: &WhatIfResult,
    _question: &str,
    _locale: LocaleCode,
) -> AiPrompt {
    todo!("implemented by Agent F")
}
