use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate, NaiveDateTime, Timelike};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    SiteManager,
    SiteTechnician,
}

impl Role {
    pub const fn planning_horizon_hours(self) -> usize {
        match self {
            Self::SiteManager => 168,
            Self::SiteTechnician => 24,
        }
    }

    pub const fn default_tasks(self) -> &'static [TaskId] {
        match self {
            Self::SiteManager => &[
                TaskId::SiteAccess,
                TaskId::MajorCorrectiveMaintenance,
                TaskId::CraneOperation,
            ],
            Self::SiteTechnician => &[
                TaskId::BladeReplacement,
                TaskId::BladeDelaminationRepair,
                TaskId::TowerNacelleInspection,
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TaskId {
    SiteAccess,
    MajorCorrectiveMaintenance,
    CraneOperation,
    BladeReplacement,
    BladeDelaminationRepair,
    TowerNacelleInspection,
    Custom(String),
}

impl TaskId {
    pub const ALL: [TaskId; 6] = [
        TaskId::SiteAccess,
        TaskId::MajorCorrectiveMaintenance,
        TaskId::CraneOperation,
        TaskId::BladeReplacement,
        TaskId::BladeDelaminationRepair,
        TaskId::TowerNacelleInspection,
    ];

    pub fn from_slug(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let normalized = trimmed.to_ascii_lowercase();
        Some(match normalized.as_str() {
            "site_access" => Self::SiteAccess,
            "major_corrective_maintenance" => Self::MajorCorrectiveMaintenance,
            "crane_operation" => Self::CraneOperation,
            "blade_replacement" => Self::BladeReplacement,
            "blade_delamination_repair" => Self::BladeDelaminationRepair,
            "tower_nacelle_inspection" => Self::TowerNacelleInspection,
            _ => Self::Custom(trimmed.to_owned()),
        })
    }

    pub fn is_custom(&self) -> bool {
        matches!(self, Self::Custom(_))
    }

    pub fn primary_role(&self) -> Role {
        match self {
            Self::SiteAccess | Self::MajorCorrectiveMaintenance | Self::CraneOperation => {
                Role::SiteManager
            }
            Self::BladeReplacement
            | Self::BladeDelaminationRepair
            | Self::TowerNacelleInspection
            | Self::Custom(_) => Role::SiteTechnician,
        }
    }

    pub fn slug(&self) -> &str {
        match self {
            Self::SiteAccess => "site_access",
            Self::MajorCorrectiveMaintenance => "major_corrective_maintenance",
            Self::CraneOperation => "crane_operation",
            Self::BladeReplacement => "blade_replacement",
            Self::BladeDelaminationRepair => "blade_delamination_repair",
            Self::TowerNacelleInspection => "tower_nacelle_inspection",
            Self::Custom(slug) => slug.as_str(),
        }
    }

    pub fn short_label(&self) -> &str {
        match self {
            Self::SiteAccess => "Site Access",
            Self::MajorCorrectiveMaintenance => "Major Maintenance",
            Self::CraneOperation => "Crane Op",
            Self::BladeReplacement => "Blade Replacement",
            Self::BladeDelaminationRepair => "Blade Repair",
            Self::TowerNacelleInspection => "Tower Inspection",
            Self::Custom(slug) => slug.as_str(),
        }
    }
}

impl Serialize for TaskId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.slug())
    }
}

impl<'de> Deserialize<'de> for TaskId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::from_slug(&raw).ok_or_else(|| serde::de::Error::custom("task id must not be empty"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Critical,
    High,
    Medium,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocaleCode {
    #[default]
    En,
    De,
    Es,
}

impl LocaleCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::De => "de",
            Self::Es => "es",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Site {
    pub id: String,
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub timezone: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricKind {
    WindSpeedMs,
    WindGustMs,
    LightningProbabilityPct,
    PrecipitationMmH,
    TemperatureMinC,
    TemperatureMaxC,
    RelativeHumidityPct,
    VisibilityMinM,
    SnowfallCmH,
}

impl MetricKind {
    pub const fn is_lower_bound(self) -> bool {
        matches!(self, Self::TemperatureMinC | Self::VisibilityMinM)
    }

    pub const fn unit(self) -> &'static str {
        match self {
            Self::WindSpeedMs | Self::WindGustMs => "m/s",
            Self::LightningProbabilityPct | Self::RelativeHumidityPct => "%",
            Self::PrecipitationMmH => "mm/h",
            Self::TemperatureMinC | Self::TemperatureMaxC => "°C",
            Self::VisibilityMinM => "m",
            Self::SnowfallCmH => "cm/h",
        }
    }

    pub const fn canonical_field(self) -> &'static str {
        match self {
            Self::WindSpeedMs => "wind_speed_ms",
            Self::WindGustMs => "wind_gust_ms",
            Self::LightningProbabilityPct => "lightning_probability_pct",
            Self::PrecipitationMmH => "precipitation_mm_h",
            Self::TemperatureMinC | Self::TemperatureMaxC => "temperature_2m_c",
            Self::RelativeHumidityPct => "relative_humidity_pct",
            Self::VisibilityMinM => "visibility_m",
            Self::SnowfallCmH => "snowfall_cm_h",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ThresholdBound {
    pub limit: f64,
    pub warn: Option<f64>,
}

impl ThresholdBound {
    pub const fn new(limit: f64, warn: Option<f64>) -> Self {
        Self { limit, warn }
    }

    /// Resolves the absolute warning threshold. When `warn` is omitted in config
    /// (e.g. hackathon day only supplies limits), derives a physics-appropriate buffer:
    /// wind/gust -1.5 m/s, temp_min +2 C, temp_max -2 C, lightning/precip/snow 50% of limit,
    /// humidity -5 percentage points, visibility +500 m.
    pub fn effective_warn(self, metric: MetricKind) -> f64 {
        if let Some(warn) = self.warn {
            return warn;
        }
        match metric {
            MetricKind::WindSpeedMs | MetricKind::WindGustMs => (self.limit - 1.5).max(0.0),
            MetricKind::LightningProbabilityPct
            | MetricKind::PrecipitationMmH
            | MetricKind::SnowfallCmH => (self.limit * 0.5).max(0.0),
            MetricKind::TemperatureMinC => self.limit + 2.0,
            MetricKind::TemperatureMaxC => self.limit - 2.0,
            MetricKind::RelativeHumidityPct => (self.limit - 5.0).max(0.0),
            MetricKind::VisibilityMinM => self.limit + 500.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThresholdDirection {
    #[default]
    Max,
    Min,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtraThresholdBound {
    pub limit: f64,
    pub warn: Option<f64>,
    #[serde(default)]
    pub direction: ThresholdDirection,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
}

impl ExtraThresholdBound {
    pub fn effective_warn(&self) -> f64 {
        if let Some(warn) = self.warn {
            return warn;
        }
        match self.direction {
            ThresholdDirection::Max => {
                if self.limit > 0.0 {
                    self.limit * 0.85
                } else {
                    self.limit - 1.0
                }
            }
            ThresholdDirection::Min => {
                if self.limit > 0.0 {
                    self.limit * 1.15
                } else {
                    self.limit + 1.0
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TaskThresholds {
    pub wind_speed_ms: Option<ThresholdBound>,
    pub wind_gust_ms: Option<ThresholdBound>,
    pub lightning_probability_pct: Option<ThresholdBound>,
    pub precipitation_mm_h: Option<ThresholdBound>,
    pub temperature_min_c: Option<ThresholdBound>,
    pub temperature_max_c: Option<ThresholdBound>,
    pub relative_humidity_pct: Option<ThresholdBound>,
    pub visibility_min_m: Option<ThresholdBound>,
    pub snowfall_cm_h: Option<ThresholdBound>,
    #[serde(default)]
    pub extra: BTreeMap<String, ExtraThresholdBound>,
}

/// Local-time operating hours during which a task can be scheduled (`[start_hour, end_hour)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkingHours {
    pub start_hour: u8,
    pub end_hour: u8,
}

impl WorkingHours {
    pub const DEFAULT: Self = Self {
        start_hour: 6,
        end_hour: 20,
    };
    pub const ALL_DAY: Self = Self {
        start_hour: 0,
        end_hour: 24,
    };

    pub const fn new(start_hour: u8, end_hour: u8) -> Self {
        Self {
            start_hour,
            end_hour,
        }
    }

    pub const fn is_valid(self) -> bool {
        self.start_hour < self.end_hour && self.end_hour <= 24
    }

    pub fn contains_hour(self, local_time: NaiveDateTime) -> bool {
        let hour = local_time.hour() as u8;
        hour >= self.start_hour && hour < self.end_hour
    }

    /// True when `next` immediately follows `prev` inside the same daily working-hours shift.
    pub fn same_shift(self, prev: NaiveDateTime, next: NaiveDateTime) -> bool {
        prev.date() == next.date()
            && next - prev == Duration::hours(1)
            && self.contains_hour(prev)
            && self.contains_hour(next)
    }
}

impl Default for WorkingHours {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskSpec {
    pub id: TaskId,
    pub role: Role,
    pub priority: Priority,
    pub name: String,
    /// Minimum consecutive suitable hours. `None` means the full planned period (e.g. SiteAccess).
    pub min_consecutive_hours: Option<usize>,
    /// Optional per-task operating-hours override. `None` uses the app default (06:00–20:00).
    #[serde(default)]
    pub working_hours: Option<WorkingHours>,
    pub thresholds: TaskThresholds,
    #[serde(default)]
    pub rationales: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HourlyWeather {
    pub local_time: NaiveDateTime,
    pub epoch_ms: i64,
    pub wind_speed_ms: f64,
    pub wind_gust_ms: f64,
    pub lightning_probability_pct: f64,
    #[serde(default)]
    pub lightning_is_estimated: bool,
    pub precipitation_mm_h: f64,
    pub temperature_2m_c: f64,
    pub relative_humidity_pct: f64,
    pub visibility_m: Option<f64>,
    pub snowfall_cm_h: Option<f64>,
    pub weather_code: Option<u16>,
    pub cape_j_kg: Option<f64>,
    pub lpi_j_kg: Option<f64>,
    #[serde(default)]
    pub extra: BTreeMap<String, f64>,
    #[serde(default)]
    pub missing_fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastSeries {
    pub site: Site,
    pub source: String,
    pub fetched_at_epoch_ms: i64,
    pub hours: Vec<HourlyWeather>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedPeriod {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
}

impl PlannedPeriod {
    pub fn duration_hours(self) -> usize {
        let hours = (self.end - self.start).num_hours();
        usize::try_from(hours.max(0)).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricStatus {
    Ok,
    Warn,
    Exceeded,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricCheck {
    pub metric: MetricKind,
    pub actual: f64,
    pub warn: f64,
    pub limit: f64,
    pub status: MetricStatus,
    pub is_estimated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtraMetricCheck {
    pub id: String,
    pub label: String,
    pub unit: String,
    pub direction: ThresholdDirection,
    pub actual: Option<f64>,
    pub warn: f64,
    pub limit: f64,
    pub status: MetricStatus,
}

/// A factor's worst reading over a forecast interval.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactorReading {
    pub metric: MetricKind,
    pub actual: f64,
    pub warn: f64,
    pub limit: f64,
    pub status: MetricStatus,
    pub is_estimated: bool,
    pub peak_hour: NaiveDateTime,
    pub span_start: Option<NaiveDateTime>,
    pub span_end: Option<NaiveDateTime>,
    pub ratio_to_limit: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HourEvaluation {
    pub local_time: NaiveDateTime,
    pub epoch_ms: i64,
    pub suitable: bool,
    pub has_warn: bool,
    pub checks: Vec<MetricCheck>,
    pub violated_metrics: Vec<MetricKind>,
    #[serde(default)]
    pub extra_checks: Vec<ExtraMetricCheck>,
    #[serde(default)]
    pub missing_data: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeWindow {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub hours: usize,
    pub has_warn: bool,
    pub warn_metrics: Vec<MetricKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Low,
    Caution,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Go,
    Delay,
    NoGo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CautionReason {
    DelayedOrSubWindow,
    WarningMargin {
        metrics: Vec<MetricKind>,
    },
    PostWindowHazard {
        hazard_at: NaiveDateTime,
        metrics: Vec<MetricKind>,
    },
    StaleCache {
        age_hours: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EvalOptions {
    pub now_epoch_ms: i64,
    pub stale_after_hours: f64,
    pub post_window_buffer_hours: usize,
    pub default_working_hours: Option<WorkingHours>,
}

impl EvalOptions {
    pub const fn new(now_epoch_ms: i64) -> Self {
        Self {
            now_epoch_ms,
            stale_after_hours: 6.0,
            post_window_buffer_hours: 2,
            default_working_hours: Some(WorkingHours::DEFAULT),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssessmentReport {
    pub role: Role,
    pub task: TaskId,
    pub site: Site,
    pub planned: PlannedPeriod,
    pub action: Action,
    pub risk_level: RiskLevel,
    pub caution_reasons: Vec<CautionReason>,
    pub recommended_window: Option<TimeWindow>,
    pub all_windows_in_horizon: Vec<TimeWindow>,
    pub hourly: Vec<HourEvaluation>,
    pub primary_hazards: Vec<MetricKind>,
    pub expected_improvement_at: Option<NaiveDateTime>,
    pub cache_age_hours: f64,
    pub is_stale: bool,
    pub uses_estimated_lightning: bool,
    #[serde(default)]
    pub extra_hazards: Vec<String>,
    #[serde(default)]
    pub has_data_gaps: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhatIfIntentKind {
    Reschedule,
    EarliestWindow,
    ChainTasks,
    Explain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedIntent {
    pub intent: WhatIfIntentKind,
    pub task: TaskId,
    pub site: String,
    pub target_day: Option<NaiveDate>,
    pub second_task: Option<TaskId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WhatIfResult {
    pub intent: ParsedIntent,
    pub feasible: bool,
    pub primary_report: AssessmentReport,
    pub secondary_report: Option<AssessmentReport>,
    pub chained_windows: Option<(TimeWindow, TimeWindow)>,
    pub summary_facts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertChannel {
    InApp,
    PreArmedOffline,
    SiteAlertServiceSms,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScheduledAlert {
    pub id: String,
    pub trigger_at: NaiveDateTime,
    pub trigger_epoch_ms: i64,
    pub role: Role,
    pub task: TaskId,
    pub site_id: String,
    pub severity: AlertSeverity,
    pub channel: AlertChannel,
    pub headline: String,
    pub detail: String,
    pub hazards: Vec<MetricKind>,
    pub based_on_cache_age_hours: f64,
    /// Same stale verdict as the assessment, so every view labels the cache alike.
    #[serde(default)]
    pub based_on_stale_cache: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvisorOutput {
    pub headline: String,
    pub what: String,
    pub why: String,
    pub who: String,
    pub action_text: String,
    pub when_improves: Option<String>,
    pub source_label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CacheStatus {
    pub fetched_at_epoch_ms: i64,
    pub age_hours: f64,
    pub is_stale: bool,
    pub remaining_horizon_hours: usize,
}
