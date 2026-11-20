use crate::model::{AdvisorOutput, AssessmentReport, LocaleCode, WhatIfResult};

/// Deterministic multi-language (EN/DE/ES) risk explanation when offline or LLM unavailable.
pub fn explain_assessment(_report: &AssessmentReport, _locale: LocaleCode) -> AdvisorOutput {
    todo!("implemented by Agent D")
}

/// Deterministic multi-language explanation for a solved what-if result.
pub fn explain_what_if(_result: &WhatIfResult, _locale: LocaleCode) -> AdvisorOutput {
    todo!("implemented by Agent D")
}
