use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{Action, LocaleCode};

/// Protocol-agnostic JSON-Schema descriptor for one deterministic Safety Copilot tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpecDescriptor {
    pub name: String,
    pub description: String,
    pub parameters_schema: Value,
}

/// Compact, serializable output returned by a deterministic core tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolExecutionOutput {
    pub tool_name: String,
    pub ok: bool,
    pub title_en: String,
    pub title_de: String,
    pub title_es: String,
    pub summary_en: String,
    pub summary_de: String,
    pub summary_es: String,
    pub verdict: Option<Action>,
    pub data: Value,
}

impl ToolExecutionOutput {
    pub fn title(&self, locale: LocaleCode) -> &str {
        match locale {
            LocaleCode::En => &self.title_en,
            LocaleCode::De => &self.title_de,
            LocaleCode::Es => &self.title_es,
        }
    }

    pub fn summary(&self, locale: LocaleCode) -> &str {
        match locale {
            LocaleCode::En => &self.summary_en,
            LocaleCode::De => &self.summary_de,
            LocaleCode::Es => &self.summary_es,
        }
    }
}
