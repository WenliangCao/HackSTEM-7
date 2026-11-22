use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use chrono::{Duration, NaiveDateTime, NaiveTime};
use hackstem_core::agent::{
    AgentConversation, AgentStep, ConversationTurn, CopilotMessage, CopilotReply, CopilotToolCall,
    CopilotToolRecord, CopilotTurnDriver, build_copilot_system_prompt, offline_copilot_answer,
    preload_copilot_context, record_tool_output, validate_grounding,
};
use hackstem_core::planner::{WeeklyPlan, configured_manager_tasks, plan_week};
use hackstem_core::tools::{ToolContext, VerdictCard, execute_tool, tool_descriptors};
use hackstem_core::{
    Action, AdvisorOutput, AlertSeverity, AppConfig, AssessmentReport, CacheStatus, DailyBriefing,
    EvalOptions, ForecastSeries, LocaleCode, MyWeatherEnergyConfig, ParsedIntent, PlannedPeriod,
    ProvidersConfig, RiskLevel, Role, ScheduledAlert, Site, SitesConfig, TaskId, TaskSpec,
    TasksConfig, WhatIfIntentKind, WorkingHours, alerts, briefing, cache, config, evaluator,
    offline_advisor, sms, what_if,
};
use hackstem_providers::ai::prompt::{
    build_alert_polish_prompt, build_assessment_explanation_prompt,
    build_what_if_explanation_prompt,
};
use hackstem_providers::ai::tools::{
    AgentMessage as ProviderAgentMessage, AgentTurnRequest, ToolCall as ProviderToolCall,
    ToolDefinition as ProviderToolDefinition,
};
use hackstem_providers::weather::fixture::FixtureProvider;
use hackstem_providers::weather::my_weather_energy::MyWeatherEnergyProvider;
use hackstem_providers::weather::open_meteo::OpenMeteoProvider;
use hackstem_providers::{
    AiConfig, AiPrompt, AiProtocolKind, ProviderError, WeatherFetchSpec, WeatherProvider,
    protocol_for,
};
use nsh_core::i18n::{Translations, set_locale};
use nsh_core::notifications::Notification;
use nsh_core::platform::Locale;
use nsh_core::prelude::*;

use crate::{ios_notif, net, store};

// Mirrors ToolContext's fields so call sites share one construction path.
#[allow(clippy::too_many_arguments)]
fn build_tool_context<'a>(
    sites: &'a [Site],
    forecasts: &'a BTreeMap<String, ForecastSeries>,
    default_site_id: &'a str,
    default_task_id: &'a TaskId,
    tasks: &'a TasksConfig,
    role: Role,
    locale: LocaleCode,
    today: chrono::NaiveDate,
    eval_options: EvalOptions,
) -> ToolContext<'a> {
    ToolContext {
        sites,
        forecasts,
        default_site_id,
        default_task_id,
        tasks,
        role,
        locale,
        today,
        eval_options,
    }
}

pub const EMBEDDED_EN_TOML: &str = include_str!("../locales/en.toml");
pub const EMBEDDED_DE_TOML: &str = include_str!("../locales/de.toml");
pub const EMBEDDED_ES_TOML: &str = include_str!("../locales/es.toml");

pub fn embedded_translations() -> Translations {
    let mut map = HashMap::new();
    for (code, raw) in [
        ("en", EMBEDDED_EN_TOML),
        ("de", EMBEDDED_DE_TOML),
        ("es", EMBEDDED_ES_TOML),
    ] {
        let parsed: HashMap<String, String> =
            toml::from_str(raw).expect("embedded locale TOML is valid flat string map");
        map.insert(code.to_owned(), parsed);
    }
    Translations::from_map(map)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherProviderKind {
    Fixture,
    OpenMeteo,
    MyWeatherEnergy,
}

/// The source of the forecast currently displayed, independent of the selected provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForecastSource {
    Fixture,
    OpenMeteo,
    OpenMeteoFallback,
    MyWeatherEnergy,
    Cached,
}

impl ForecastSource {
    fn retained(forecast: &ForecastSeries) -> Self {
        if forecast.source == "fixture" {
            Self::Fixture
        } else {
            Self::Cached
        }
    }
}

impl WeatherProviderKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fixture => "fixture",
            Self::OpenMeteo => "open_meteo",
            Self::MyWeatherEnergy => "my_weather_energy",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "open_meteo" => Self::OpenMeteo,
            "my_weather_energy" => Self::MyWeatherEnergy,
            _ => Self::Fixture,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguagePreference {
    FollowSystem,
    Manual(LocaleCode),
}

impl LanguagePreference {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FollowSystem => "system",
            Self::Manual(LocaleCode::En) => "en",
            Self::Manual(LocaleCode::De) => "de",
            Self::Manual(LocaleCode::Es) => "es",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "en" => Self::Manual(LocaleCode::En),
            "de" => Self::Manual(LocaleCode::De),
            "es" => Self::Manual(LocaleCode::Es),
            _ => Self::FollowSystem,
        }
    }
}

/// Resolves the first supported locale subtag from `nsh_core::prelude::locale_settings().languages`,
/// falling back to English (`LocaleCode::En`).
pub fn resolve_system_locale(languages: &nsh_core::platform::Languages) -> LocaleCode {
    for loc in languages.iter() {
        match loc.language().to_ascii_lowercase().as_str() {
            "en" => return LocaleCode::En,
            "de" => return LocaleCode::De,
            "es" => return LocaleCode::Es,
            _ => {}
        }
    }
    LocaleCode::En
}

pub fn language_native_name(code: LocaleCode) -> &'static str {
    match code {
        LocaleCode::En => "English",
        LocaleCode::De => "Deutsch",
        LocaleCode::Es => "Español",
    }
}

pub fn ai_protocol_display_name(kind: AiProtocolKind, locale: LocaleCode) -> &'static str {
    match kind {
        AiProtocolKind::Offline => match locale {
            LocaleCode::En => "Offline advisor",
            LocaleCode::De => "Offline-Berater",
            LocaleCode::Es => "Asesor sin conexión",
        },
        AiProtocolKind::OpenAiChat => "OpenAI Chat",
        AiProtocolKind::OpenAiResponses => "OpenAI Responses",
        AiProtocolKind::Anthropic => "Anthropic",
        AiProtocolKind::Gemini => "Gemini",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCardEntry {
    pub id: SharedString,
    pub title: SharedString,
    pub summary: SharedString,
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub id: u64,
    pub is_user: bool,
    pub text: SharedString,
    pub source: SharedString,
    pub verdict: Option<Action>,
    pub verdict_lines: Vec<String>,
    /// The verdict lines in parts, as the assistant lays them out.
    pub verdict_cards: Vec<VerdictCard>,
    pub tool_cards: Vec<ToolCardEntry>,
    pub fallback_notice: Option<SharedString>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatMessageDetails {
    pub verdict_lines: Vec<String>,
    pub verdict_cards: Vec<VerdictCard>,
    pub tool_cards: Vec<ToolCardEntry>,
    pub fallback_notice: Option<SharedString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmsOutboxEntry {
    pub id: u64,
    pub timestamp_label: SharedString,
    pub payload: SharedString,
    pub char_count: usize,
}

#[derive(Clone, Copy)]
pub struct AppStore {
    pub active_tab: Signal<u32>,
    pub role: Signal<Role>,
    pub sites: Signal<Vec<Site>>,
    pub site_id: Signal<String>,
    pub task_id: Signal<TaskId>,
    pub planned_day_offset: Signal<i64>,
    pub planned_start_hour: Signal<u32>,
    pub planned_duration_hours: Signal<u32>,
    pub language_pref: Signal<LanguagePreference>,
    pub locale: Signal<LocaleCode>,
    pub settings_open: Signal<bool>,
    pub site_sheet_open: Signal<bool>,
    /// Height of the floating iOS tab bar, so scroll content can clear it.
    pub tab_bar_height: Signal<f32>,
    /// The user pulled a tab to refresh: drives the native spinner.
    pub pulling_to_refresh: Signal<bool>,
    pub task_sheet_open: Signal<bool>,
    pub windows_range_7d: Signal<bool>,
    pub weekly_plan_crew_size: Signal<usize>,
    pub offline_mode: Signal<bool>,
    pub weather_provider: Signal<WeatherProviderKind>,
    pub mwe_config: Signal<MyWeatherEnergyConfig>,
    pub tasks_config: Signal<TasksConfig>,
    pub config_import_status: Signal<SharedString>,
    pub ai_config: Signal<AiConfig>,
    pub ai_test_status: Signal<SharedString>,
    pub forecast: Signal<ForecastSeries>,
    pub forecast_source: Signal<ForecastSource>,
    pub cache_bytes: Signal<usize>,
    pub cache_status: Signal<CacheStatus>,
    pub report: Signal<AssessmentReport>,
    pub advice: Signal<AdvisorOutput>,
    pub alerts_timeline: Signal<Vec<ScheduledAlert>>,
    pub daily_briefings: Signal<Vec<DailyBriefing>>,
    pub alert_polish_note: Signal<Option<SharedString>>,
    pub sms_preview: Signal<SharedString>,
    pub sms_outbox: Signal<Vec<SmsOutboxEntry>>,
    pub notif_status: Signal<SharedString>,
    pub loading_forecast: Signal<bool>,
    pub loading_ai: Signal<bool>,
    pub status_notice: Signal<Option<SharedString>>,
    pub selected_hour_index: Signal<Option<usize>>,
    pub chat_messages: Signal<Vec<ChatMessage>>,

    app_config: Stored<AppConfig>,
    providers_config: Stored<ProvidersConfig>,
    next_id: Stored<u64>,
    scheduled_ios_ids: Stored<Vec<String>>,
    scheduled_briefing_ids: Stored<Vec<String>>,
    running_fetch: Stored<Option<Spawned<()>>>,
    running_ai: Stored<Option<Spawned<()>>>,
    /// The app's owner: background work runs under it, so a page or sheet
    /// closing (its own owner going) never cancels a fetch half way and
    /// leaves a loading flag on.
    owner: Owner,
    running_alert_polish: Stored<Option<Spawned<()>>>,
    copilot_history: Stored<AgentConversation>,
    pending_deeplink_asks: Stored<VecDeque<String>>,
    copilot_generation: Stored<u64>,
}

pub fn app_store() -> AppStore {
    use_context::<AppStore>().expect("App root must provide AppStore")
}

/// Settings the operator sets centrally in `config/app.toml`; a config saved on the device
/// never overrides them.
fn with_central_ai_settings(mut config: AiConfig, app_config: &AppConfig) -> AiConfig {
    config.reasoning_effort = app_config.ai.reasoning_effort.clone();
    config
}

fn default_ai_config(app_config: &AppConfig) -> AiConfig {
    AiConfig {
        protocol: match app_config.ai.protocol.as_str() {
            "openai_chat" => AiProtocolKind::OpenAiChat,
            "openai_responses" => AiProtocolKind::OpenAiResponses,
            "anthropic" => AiProtocolKind::Anthropic,
            "gemini" => AiProtocolKind::Gemini,
            _ => AiProtocolKind::Offline,
        },
        base_url: app_config.ai.base_url.clone(),
        api_key: app_config.ai.api_key.clone(),
        model: app_config.ai.model.clone(),
        timeout_secs: app_config.ai.timeout_secs,
        reasoning_effort: app_config.ai.reasoning_effort.clone(),
    }
}

impl AppStore {
    pub fn new() -> Self {
        let app_config = config::load_embedded_app_config().expect("embedded app.toml");
        let sites_config: SitesConfig =
            config::load_embedded_sites_config().expect("embedded sites.toml");
        let embedded_tasks_config =
            config::load_embedded_tasks_config().expect("embedded tasks.toml");
        let tasks_config = store::load_tasks_config().unwrap_or(embedded_tasks_config);
        let mut providers_config =
            config::load_embedded_providers_config().expect("embedded providers.toml");
        let mwe_config =
            store::load_mwe_config().unwrap_or_else(|| providers_config.my_weather_energy.clone());
        providers_config.my_weather_energy = mwe_config.clone();

        let initial_site = sites_config
            .find(&app_config.default_site_id)
            .cloned()
            .unwrap_or_else(|| sites_config.sites[0].clone());
        let initial_role = Role::SiteTechnician;
        let initial_task = tasks_config
            .find(&TaskId::BladeDelaminationRepair)
            .filter(|task| task.role == initial_role)
            .or_else(|| {
                tasks_config
                    .tasks
                    .iter()
                    .find(|task| task.role == initial_role)
            })
            .or_else(|| tasks_config.tasks.first())
            .expect("tasks config must not be empty")
            .id
            .clone();
        let initial_lang_pref = store::load_language_preference()
            .map(|raw| LanguagePreference::parse(&raw))
            .unwrap_or(LanguagePreference::FollowSystem);
        let initial_locale = match initial_lang_pref {
            LanguagePreference::Manual(code) => code,
            LanguagePreference::FollowSystem => resolve_system_locale(&locale_settings().languages),
        };
        let initial_offline = store::load_offline_mode();
        let initial_provider = store::load_weather_provider()
            .map(|raw| WeatherProviderKind::parse(&raw))
            .unwrap_or_else(|| WeatherProviderKind::parse(&app_config.default_weather_provider));

        let initial_ai = store::load_ai_config()
            .map(|saved| with_central_ai_settings(saved, &app_config))
            .unwrap_or_else(|| default_ai_config(&app_config));

        let (initial_forecast, initial_source) = match store::load_forecast(&initial_site.id) {
            Some(cached) => {
                let source = ForecastSource::retained(&cached);
                (cached, source)
            }
            None => (
                load_fixture_forecast(&initial_site),
                ForecastSource::Fixture,
            ),
        };
        let initial_bytes = serde_json::to_string(&initial_forecast)
            .map(|s| s.len())
            .unwrap_or(0);

        let planned = compute_planned_period(&initial_forecast, 0, 8, 8);
        let now_ms = effective_now_ms(&initial_forecast);
        let eval_opts = EvalOptions {
            now_epoch_ms: now_ms,
            stale_after_hours: app_config.stale_after_hours,
            post_window_buffer_hours: app_config.post_window_buffer_hours,
            default_working_hours: Some(app_config.working_hours),
        };
        let task_spec = tasks_config
            .find(&initial_task)
            .expect("embedded tasks.toml contains initial task");
        let initial_report = evaluator::evaluate(
            &initial_forecast,
            initial_role,
            task_spec,
            planned,
            eval_opts,
        );
        let initial_cache =
            cache::compute_cache_status(&initial_forecast, now_ms, app_config.stale_after_hours);
        let initial_advice = offline_advisor::explain_assessment(&initial_report, initial_locale);
        let initial_crew_size = 1;
        let initial_alerts = alerts::generate_role_aware_alert_timeline(
            &initial_report,
            initial_locale,
            initial_crew_size,
        );
        let initial_briefings = briefing::build_daily_briefing_schedule(
            &initial_forecast,
            &tasks_config,
            &initial_task,
            initial_role,
            initial_locale,
            initial_crew_size,
            eval_opts,
        );
        let initial_briefing_ids: Vec<_> = if ios_notif::sync_daily_briefing_notifications(
            &[],
            &initial_briefings,
            &initial_forecast.site.timezone,
        )
        .is_ok()
        {
            initial_briefings
                .iter()
                .map(|briefing| briefing.id.clone())
                .collect()
        } else {
            Vec::new()
        };
        let initial_sms = SharedString::from(sms::format_merged_alerts_sms(
            &initial_report,
            &initial_alerts,
        ));

        let store = Self {
            active_tab: signal(0),
            role: signal(initial_role),
            sites: signal(sites_config.sites),
            site_id: signal(initial_site.id),
            task_id: signal(initial_task),
            planned_day_offset: signal(0),
            planned_start_hour: signal(8),
            planned_duration_hours: signal(8),
            language_pref: signal(initial_lang_pref),
            locale: signal(initial_locale),
            settings_open: signal(false),
            site_sheet_open: signal(false),
            tab_bar_height: signal(0.0),
            pulling_to_refresh: signal(false),
            task_sheet_open: signal(false),
            windows_range_7d: signal(initial_role == Role::SiteManager),
            weekly_plan_crew_size: signal(1),
            offline_mode: signal(initial_offline),
            weather_provider: signal(initial_provider),
            mwe_config: signal(mwe_config),
            tasks_config: signal(tasks_config.clone()),
            config_import_status: signal(SharedString::default()),
            ai_config: signal(initial_ai),
            ai_test_status: signal(SharedString::from("")),
            forecast: signal(initial_forecast),
            forecast_source: signal(initial_source),
            cache_bytes: signal(initial_bytes),
            cache_status: signal(initial_cache),
            report: signal(initial_report),
            advice: signal(initial_advice),
            alerts_timeline: signal(initial_alerts),
            daily_briefings: signal(initial_briefings),
            alert_polish_note: signal(None),
            sms_preview: signal(initial_sms),
            sms_outbox: signal(Vec::new()),
            notif_status: signal(SharedString::from("")),
            loading_forecast: signal(false),
            loading_ai: signal(false),
            status_notice: signal(None),
            selected_hour_index: signal(None),
            chat_messages: signal(Vec::new()),
            app_config: stored(app_config),
            providers_config: stored(providers_config),
            next_id: stored(1),
            scheduled_ios_ids: stored(Vec::new()),
            scheduled_briefing_ids: stored(initial_briefing_ids),
            running_fetch: stored(None),
            running_ai: stored(None),
            owner: Owner::current(),
            running_alert_polish: stored(None),
            copilot_history: stored(AgentConversation::new()),
            pending_deeplink_asks: stored(VecDeque::new()),
            copilot_generation: stored(0),
        };
        set_locale(Locale::parse(initial_locale.as_str()));
        effect(move || {
            let langs = locale_settings().languages;
            if store.language_pref.get() == LanguagePreference::FollowSystem {
                let resolved = resolve_system_locale(&langs);
                if store.locale.get_untracked() != resolved {
                    store.locale.set(resolved);
                    set_locale(Locale::parse(resolved.as_str()));
                    store.recompute();
                }
            }
        });
        store
    }

    pub fn current_site(&self) -> Site {
        let id = self.site_id.get();
        self.sites.with(|list| {
            list.iter()
                .find(|s| s.id == id)
                .cloned()
                .unwrap_or_else(|| list[0].clone())
        })
    }

    pub fn current_site_untracked(&self) -> Site {
        let id = self.site_id.get_untracked();
        self.sites.with_untracked(|list| {
            list.iter()
                .find(|s| s.id == id)
                .cloned()
                .unwrap_or_else(|| list[0].clone())
        })
    }

    pub fn tasks_for_current_role(&self) -> Vec<TaskId> {
        let role = self.role.get();
        self.all_tasks_ordered(role)
            .into_iter()
            .filter(|task| task.role == role)
            .map(|task| task.id)
            .collect()
    }

    pub fn all_tasks_ordered(&self, role: Role) -> Vec<TaskSpec> {
        self.tasks_config.with(|config| {
            config
                .tasks
                .iter()
                .filter(|task| task.role == role)
                .chain(config.tasks.iter().filter(|task| task.role != role))
                .cloned()
                .collect()
        })
    }

    pub fn task_spec(&self, id: &TaskId) -> hackstem_core::TaskSpec {
        self.tasks_config
            .with(|cfg| cfg.find(id).cloned())
            .or_else(|| self.tasks_config.with(|cfg| cfg.tasks.first().cloned()))
            .expect("task exists in config")
    }

    pub fn effective_working_hours(&self, id: &TaskId) -> Option<WorkingHours> {
        let task = self.task_spec(id);
        let default_hours = self.app_config.with(|cfg| cfg.working_hours);
        task.working_hours.or(Some(default_hours))
    }

    pub fn select_role(&self, role: Role) {
        let current_task = self.task_id.get_untracked();
        let allowed_tasks = self.all_tasks_ordered(role);
        let next_task = allowed_tasks
            .iter()
            .find(|task| task.id == current_task && task.role == role)
            .map(|task| task.id.clone())
            .or_else(|| allowed_tasks.first().map(|task| task.id.clone()))
            .or_else(|| {
                self.tasks_config
                    .with(|config| config.tasks.first().map(|task| task.id.clone()))
            })
            .expect("tasks config must not be empty");
        batch(|| {
            self.role.set(role);
            self.task_id.set(next_task);
            self.windows_range_7d.set(role == Role::SiteManager);
            self.selected_hour_index.set(None);
        });
        self.recompute();
    }

    pub fn set_windows_range_7d(&self, seven_days: bool) {
        let target_role = if seven_days {
            Role::SiteManager
        } else {
            Role::SiteTechnician
        };
        batch(|| {
            self.windows_range_7d.set(seven_days);
            if self.role.get_untracked() != target_role {
                self.role.set(target_role);
            }
            self.selected_hour_index.set(None);
        });
        self.recompute();
    }

    pub fn set_weekly_plan_crew_size(&self, crew_size: usize) {
        let clamped = crew_size.clamp(1, 6);
        if self.weekly_plan_crew_size.get_untracked() != clamped {
            self.weekly_plan_crew_size.set(clamped);
            self.recompute();
        }
    }

    pub fn compute_weekly_plan(&self) -> WeeklyPlan {
        let forecast = self.forecast.get();
        let tasks_cfg = self.tasks_config.get();
        let crew_size = self.weekly_plan_crew_size.get();
        let manager_tasks = configured_manager_tasks(&tasks_cfg);
        let start_date = forecast
            .hours
            .first()
            .map(|hour| hour.local_time.date())
            .unwrap_or_else(|| {
                chrono::NaiveDate::from_ymd_opt(2026, 12, 3).expect("valid fallback date")
            });
        let eval_opts = EvalOptions {
            now_epoch_ms: effective_now_ms(&forecast),
            stale_after_hours: self.app_config.with(|c| c.stale_after_hours),
            post_window_buffer_hours: self.app_config.with(|c| c.post_window_buffer_hours),
            default_working_hours: Some(self.app_config.with(|c| c.working_hours)),
        };
        plan_week(
            &forecast,
            &manager_tasks,
            crew_size,
            start_date,
            7,
            eval_opts,
        )
    }

    pub fn select_task(&self, task: TaskId) {
        batch(|| {
            self.task_id.set(task);
            self.selected_hour_index.set(None);
        });
        self.recompute();
    }

    pub fn select_site(&self, site_id: String) {
        self.site_id.set(site_id.clone());
        self.selected_hour_index.set(None);
        let site = self.current_site_untracked();
        if let Some(cached) = store::load_forecast(&site.id) {
            let source = ForecastSource::retained(&cached);
            self.apply_forecast(cached, source, false);
        } else {
            let fallback = load_fixture_forecast(&site);
            self.apply_forecast(fallback, ForecastSource::Fixture, false);
        }
        if !self.offline_mode.get_untracked()
            && self.weather_provider.get_untracked() != WeatherProviderKind::Fixture
        {
            self.refresh_forecast();
        }
    }

    pub fn apply_custom_coordinates(&self, name: String, lat: f64, lon: f64, timezone: String) {
        let clean_name = if name.trim().is_empty() {
            format!("Custom ({lat:.2}, {lon:.2})")
        } else {
            name.trim().to_owned()
        };
        let clean_tz = if timezone.trim().is_empty() {
            "Europe/Berlin".to_owned()
        } else {
            timezone.trim().to_owned()
        };
        let custom = Site {
            id: "custom".to_owned(),
            name: clean_name,
            lat,
            lon,
            timezone: clean_tz,
        };
        self.sites.update(|list| {
            if let Some(existing) = list.iter_mut().find(|s| s.id == "custom") {
                *existing = custom.clone();
            } else {
                list.push(custom.clone());
            }
        });
        self.select_site("custom".to_owned());
    }

    pub fn set_planned_window(&self, day_offset: i64, start_hour: u32, duration_hours: u32) {
        batch(|| {
            self.planned_day_offset.set(day_offset.clamp(0, 6));
            self.planned_start_hour.set(start_hour.min(23));
            self.planned_duration_hours.set(duration_hours.clamp(1, 16));
        });
        self.recompute();
    }

    pub fn set_locale_code(&self, code: LocaleCode) {
        self.set_language_preference(LanguagePreference::Manual(code));
    }

    pub fn set_language_preference(&self, pref: LanguagePreference) {
        store::save_language_preference(pref.as_str());
        let resolved = match pref {
            LanguagePreference::Manual(code) => code,
            LanguagePreference::FollowSystem => resolve_system_locale(&locale_settings().languages),
        };
        batch(|| {
            self.language_pref.set(pref);
            self.locale.set(resolved);
        });
        set_locale(Locale::parse(resolved.as_str()));
        self.recompute();
    }

    pub fn system_language_display(&self) -> SharedString {
        let resolved = resolve_system_locale(&locale_settings().languages);
        SharedString::from(language_native_name(resolved))
    }

    pub fn updated_at_label(&self) -> String {
        self.forecast.with(|forecast| {
            if let Some(first) = forecast.hours.first() {
                let offset_ms = forecast.fetched_at_epoch_ms.saturating_sub(first.epoch_ms);
                let local_updated = first.local_time + Duration::milliseconds(offset_ms);
                local_updated.format("%H:%M").to_string()
            } else {
                "--:--".to_owned()
            }
        })
    }

    pub fn has_pending_alerts(&self) -> bool {
        let role = self.role.get();
        self.alerts_timeline.with(|list| {
            list.iter().any(|alert| {
                alert.role == role
                    && matches!(
                        alert.channel,
                        hackstem_core::AlertChannel::InApp
                            | hackstem_core::AlertChannel::PreArmedOffline
                    )
            })
        })
    }

    pub fn toggle_offline(&self, offline: bool) {
        if offline {
            if let Some(previous) = self.running_fetch.replace(None) {
                previous.cancel();
            }
            self.loading_forecast.set(false);
            self.forecast_source
                .set(self.forecast.with_untracked(ForecastSource::retained));
        }
        self.offline_mode.set(offline);
        store::save_offline_mode(offline);
        self.status_notice.set(None);
        self.recompute();
    }

    pub fn set_weather_provider(&self, kind: WeatherProviderKind) {
        self.weather_provider.set(kind);
        store::save_weather_provider(kind.as_str());
        self.refresh_forecast();
    }

    pub fn update_ai_config(&self, config: AiConfig) {
        self.set_ai_config(config);
        self.refresh_ai_explanation();
    }

    pub fn set_ai_config(&self, config: AiConfig) {
        store::save_ai_config(&config);
        self.set_session_ai_config(config);
    }

    pub(crate) fn configured_ai(&self) -> AiConfig {
        self.app_config.with(|app| {
            store::load_ai_config()
                .map(|saved| with_central_ai_settings(saved, app))
                .unwrap_or_else(|| default_ai_config(app))
        })
    }

    pub fn set_session_ai_config(&self, config: AiConfig) {
        self.ai_config.set(config);
        self.ai_test_status.set(SharedString::from(""));
    }

    pub fn update_mwe_config(&self, config: MyWeatherEnergyConfig) {
        store::save_mwe_config(&config);
        self.providers_config
            .with(|providers| providers.my_weather_energy = config.clone());
        self.mwe_config.set(config);
        self.config_import_status.set(t!("settings_saved").into());
        if self.weather_provider.get_untracked() == WeatherProviderKind::MyWeatherEnergy
            && !self.offline_mode.get_untracked()
        {
            self.refresh_forecast();
        }
    }

    pub fn update_tasks_config(&self, config: TasksConfig) {
        store::save_tasks_config(&config);
        let role = self.role.get_untracked();
        let current_task = self.task_id.get_untracked();
        let next_task = if config.find(&current_task).is_some() {
            current_task
        } else {
            config
                .tasks
                .iter()
                .find(|task| task.role == role)
                .or_else(|| config.tasks.first())
                .expect("tasks config must not be empty")
                .id
                .clone()
        };
        batch(|| {
            self.tasks_config.set(config);
            self.task_id.set(next_task);
        });
        self.config_import_status.set(t!("settings_saved").into());
        self.recompute();
    }

    pub fn recompute(&self) {
        let forecast = self.forecast.get_untracked();
        let role = self.role.get_untracked();
        let task = self.task_id.get_untracked();
        let day_offset = self.planned_day_offset.get_untracked();
        let start_hour = self.planned_start_hour.get_untracked();
        let duration = self.planned_duration_hours.get_untracked();
        let locale = self.locale.get_untracked();
        let stale_after = self.app_config.with(|c| c.stale_after_hours);
        let buffer_hours = self.app_config.with(|c| c.post_window_buffer_hours);
        let default_working_hours = Some(self.app_config.with(|c| c.working_hours));

        let now_ms = effective_now_ms(&forecast);
        let planned = compute_planned_period(&forecast, day_offset, start_hour, duration);
        let spec = self.task_spec(&task);
        let eval_opts = EvalOptions {
            now_epoch_ms: now_ms,
            stale_after_hours: stale_after,
            post_window_buffer_hours: buffer_hours,
            default_working_hours,
        };
        let report = evaluator::evaluate(&forecast, role, &spec, planned, eval_opts);
        let c_status = cache::compute_cache_status(&forecast, now_ms, stale_after);
        let crew_size = self.weekly_plan_crew_size.get_untracked().max(1);
        let timeline = alerts::generate_role_aware_alert_timeline(&report, locale, crew_size);
        let tasks = self.tasks_config.get_untracked();
        let briefings = briefing::build_daily_briefing_schedule(
            &forecast, &tasks, &task, role, locale, crew_size, eval_opts,
        );
        let sms_text = SharedString::from(sms::format_merged_alerts_sms(&report, &timeline));
        let offline_advice = offline_advisor::explain_assessment(&report, locale);

        let prev_ids = self.scheduled_ios_ids.with(|v| v.clone());
        let pre_armed: Vec<_> = timeline
            .iter()
            .filter(|a| a.channel == hackstem_core::AlertChannel::PreArmedOffline)
            .cloned()
            .collect();
        if ios_notif::sync_scheduled_alerts(&prev_ids, &pre_armed, &forecast.site.timezone).is_ok()
        {
            let next_ids = pre_armed.iter().map(|a| a.id.clone()).collect();
            self.scheduled_ios_ids.with(|v| *v = next_ids);
        }
        let previous_briefing_ids = self.scheduled_briefing_ids.with(|ids| ids.clone());
        if ios_notif::sync_daily_briefing_notifications(
            &previous_briefing_ids,
            &briefings,
            &forecast.site.timezone,
        )
        .is_ok()
        {
            let next_ids = briefings
                .iter()
                .map(|briefing| briefing.id.clone())
                .collect();
            self.scheduled_briefing_ids.with(|ids| *ids = next_ids);
        }
        self.daily_briefings.set(briefings);
        self.alert_polish_note.set(None);

        batch(|| {
            self.cache_status.set(c_status);
            self.report.set(report);
            self.alerts_timeline.set(timeline.clone());
            self.sms_preview.set(sms_text);
            self.advice.set(offline_advice);
        });
        self.refresh_alert_polish(&timeline, role, locale, crew_size);
        self.refresh_ai_explanation();
    }

    fn refresh_alert_polish(
        &self,
        timeline: &[ScheduledAlert],
        role: Role,
        locale: LocaleCode,
        crew_size: usize,
    ) {
        if let Some(previous) = self.running_alert_polish.replace(None) {
            previous.cancel();
        }
        let cfg = self.ai_config.get_untracked();
        if self.offline_mode.get_untracked()
            || cfg.protocol == AiProtocolKind::Offline
            || timeline.is_empty()
        {
            return;
        }
        let Some(proto) = protocol_for(cfg.protocol) else {
            return;
        };
        let first_alert = timeline[0].clone();
        let copy = alerts::format_role_alert_copy(&first_alert, role, locale, crew_size);
        let prompt = build_alert_polish_prompt(&copy, &first_alert, role, locale);
        let Ok(request) = proto.build_request(&cfg, &prompt) else {
            return;
        };
        let store = *self;
        let timeout_secs = cfg.timeout_secs.max(1);
        let task = store.spawn_kept(async move {
            let polished = net::execute_http_with_timeout(request, timeout_secs)
                .await
                .and_then(|response| {
                    proto
                        .parse_response(&response)
                        .map_err(|error| error.to_string())
                });
            if let Ok(candidate) = polished {
                let candidate = candidate.trim();
                if !candidate.is_empty() && alert_polish_is_grounded(candidate, &copy, &first_alert)
                {
                    store
                        .alert_polish_note
                        .set(Some(candidate.to_owned().into()));
                }
            }
        });
        self.running_alert_polish.replace(Some(task));
    }

    pub fn using_cached_forecast(&self) -> bool {
        self.forecast_source.get() == ForecastSource::Cached
    }

    pub fn forecast_source_label(&self) -> String {
        match self.forecast_source.get() {
            ForecastSource::Fixture => t!("header_source_fixture"),
            ForecastSource::OpenMeteo => "Open-Meteo".into(),
            ForecastSource::OpenMeteoFallback => t!("header_source_open_meteo_fallback"),
            ForecastSource::MyWeatherEnergy => "MyWeather&Energy".into(),
            ForecastSource::Cached => t!("header_source_cache"),
        }
    }

    fn apply_forecast(&self, forecast: ForecastSeries, source: ForecastSource, persist: bool) {
        let bytes = if persist {
            store::save_forecast(&forecast.site.id, &forecast).unwrap_or_else(|_| {
                serde_json::to_string(&forecast)
                    .map(|s| s.len())
                    .unwrap_or(0)
            })
        } else {
            serde_json::to_string(&forecast)
                .map(|s| s.len())
                .unwrap_or(0)
        };
        batch(|| {
            self.forecast.set(forecast);
            self.forecast_source.set(source);
            self.cache_bytes.set(bytes);
        });
        self.recompute();
    }

    /// Runs `future` under the app's owner rather than the page or sheet
    /// that started it.
    fn spawn_kept<T: 'static>(
        &self,
        future: impl std::future::Future<Output = T> + 'static,
    ) -> Spawned<T> {
        self.owner.run(|| spawn(future))
    }

    /// Pull to refresh: the native spinner shows for at least a moment (a
    /// demo forecast reloads instantly, and a spinner that vanishes under the
    /// finger reads as a stutter), then until the fetch ends.
    pub fn pull_to_refresh(&self) {
        let store = *self;
        store.pulling_to_refresh.set(true);
        store.refresh_forecast();
        store.spawn_kept(async move {
            timer(std::time::Duration::from_millis(600)).await;
            while store.loading_forecast.get_untracked() {
                timer(std::time::Duration::from_millis(100)).await;
            }
            store.pulling_to_refresh.set(false);
        });
    }

    pub fn refresh_forecast(&self) {
        let store = *self;
        if let Some(prev) = store.running_fetch.replace(None) {
            prev.cancel();
        }
        store.loading_forecast.set(false);
        if store.offline_mode.get_untracked() {
            let source = store.forecast.with_untracked(ForecastSource::retained);
            batch(|| {
                store.forecast_source.set(source);
                store
                    .status_notice
                    .set(Some(if source == ForecastSource::Fixture {
                        t!("header_offline_demo").into()
                    } else {
                        t!("header_offline_cache").into()
                    }));
            });
            store.recompute();
            return;
        }
        let kind = store.weather_provider.get_untracked();
        let site = store.current_site_untracked();
        let now_ms = nsh_core::time::unix_ms() as i64;
        let days: u8 = match store.role.get_untracked() {
            Role::SiteManager => 7,
            Role::SiteTechnician => 2,
        };
        let spec = WeatherFetchSpec {
            site: site.clone(),
            from_epoch_ms: now_ms,
            to_epoch_ms: now_ms + i64::from(days) * 24 * 3_600_000,
            forecast_days: days,
        };

        if kind == WeatherProviderKind::Fixture {
            let fixture = FixtureProvider;
            if let Ok(series) = fixture.parse_responses(&spec, &[], 0) {
                store.status_notice.set(None);
                store.apply_forecast(series, ForecastSource::Fixture, true);
            }
            return;
        }

        let mut providers_cfg = store.providers_config.with(|c| c.clone());
        providers_cfg.my_weather_energy = store.mwe_config.get_untracked();
        store.loading_forecast.set(true);
        store.status_notice.set(None);

        let task = store.spawn_kept(async move {
            let result = fetch_forecast(kind, &providers_cfg, &spec, now_ms).await;

            store.loading_forecast.set(false);
            match result {
                Ok((series, source)) => {
                    store.status_notice.set(None);
                    store.apply_forecast(series, source, true);
                    let report = store.report.get_untracked();
                    if report.action != Action::Go || report.risk_level != RiskLevel::Low {
                        let task_name = store.task_spec(&report.task).name;
                        let (title, body) = format_safety_notification(
                            &report,
                            store.locale.get_untracked(),
                            &task_name,
                        );
                        let _ = show_notification(Notification::new(
                            format!("forecast:{}:{}", report.site.id, report.task.slug()),
                            title,
                            body,
                        ))
                        .await;
                    }
                }
                Err(error) => {
                    let source = store.forecast.with_untracked(ForecastSource::retained);
                    batch(|| {
                        store.forecast_source.set(source);
                        store.status_notice.set(Some(error.notice(source)));
                    });
                }
            }
        });
        store.running_fetch.replace(Some(task));
    }

    pub fn refresh_ai_explanation(&self) {
        let store = *self;
        let cfg = store.ai_config.get_untracked();
        if store.offline_mode.get_untracked() || cfg.protocol == AiProtocolKind::Offline {
            return;
        }
        let Some(proto) = protocol_for(cfg.protocol) else {
            return;
        };
        if let Some(prev) = store.running_ai.replace(None) {
            prev.cancel();
        }
        let report = store.report.get_untracked();
        let locale = store.locale.get_untracked();
        let prompt = build_assessment_explanation_prompt(&report, locale);
        let req = match proto.build_request(&cfg, &prompt) {
            Ok(r) => r,
            Err(_) => return,
        };
        // The decision page's explanation: its own work, not the assistant's,
        // so it never shows "evaluating" there or blocks a question.
        let model_label = SharedString::from(if cfg.model.trim().is_empty() {
            ai_protocol_display_name(cfg.protocol, locale).to_owned()
        } else {
            cfg.model.clone()
        });
        let timeout_secs = cfg.timeout_secs.max(1);
        let task = store.spawn_kept(async move {
            let reply = net::execute_http_with_timeout(req, timeout_secs)
                .await
                .and_then(|resp| proto.parse_response(&resp).map_err(|e| e.to_string()));
            if let Ok(text) = reply {
                let mut base = offline_advisor::explain_assessment(&report, locale);
                base.why = text.trim().to_owned();
                base.source_label = model_label.to_string();
                store.advice.set(base);
            }
        });
        store.running_ai.replace(Some(task));
    }

    pub fn test_ai_connection(&self) {
        let store = *self;
        let cfg = store.ai_config.get_untracked();
        if store.offline_mode.get_untracked() {
            store
                .ai_test_status
                .set("Offline mode active: disable offline mode to test cloud AI".into());
            return;
        }
        let Some(proto) = protocol_for(cfg.protocol) else {
            store
                .ai_test_status
                .set("Offline advisor active (no network needed)".into());
            return;
        };
        let prompt = AiPrompt {
            system: "Respond with OK only.".into(),
            user: "Ping".into(),
            expect_json: false,
            max_tokens: 16,
        };
        let req = match proto.build_request(&cfg, &prompt) {
            Ok(r) => r,
            Err(e) => {
                store
                    .ai_test_status
                    .set(format!("Config error: {e}").into());
                return;
            }
        };
        store.ai_test_status.set("Testing connection...".into());
        let timeout_secs = cfg.timeout_secs.max(1);
        store.spawn_kept(async move {
            match net::execute_http_with_timeout(req, timeout_secs).await {
                Ok(resp) => match proto.parse_response(&resp) {
                    Ok(text) => store
                        .ai_test_status
                        .set(format!("Connected: {}", text.trim()).into()),
                    Err(e) => store.ai_test_status.set(format!("Parse error: {e}").into()),
                },
                Err(e) => store
                    .ai_test_status
                    .set(format!("Network error: {e}").into()),
            }
        });
    }

    pub fn ask_what_if_chip(&self, kind: WhatIfIntentKind, display_question: String) {
        let store = *self;
        store.push_chat(true, display_question.clone(), "User".into(), None);
        let forecast = store.forecast.get_untracked();
        let role = store.role.get_untracked();
        let task = store.task_id.get_untracked();
        let site = store.current_site_untracked();
        let base_day = compute_planned_period(
            &forecast,
            store.planned_day_offset.get_untracked(),
            store.planned_start_hour.get_untracked(),
            store.planned_duration_hours.get_untracked(),
        )
        .start
        .date();
        let tomorrow = base_day + Duration::days(1);
        let second_task = match task {
            TaskId::TowerNacelleInspection => Some(TaskId::BladeDelaminationRepair),
            _ => Some(TaskId::TowerNacelleInspection),
        };
        let parsed = ParsedIntent {
            intent: kind,
            task,
            site: site.id,
            target_day: match kind {
                WhatIfIntentKind::Reschedule | WhatIfIntentKind::ChainTasks => Some(tomorrow),
                WhatIfIntentKind::EarliestWindow | WhatIfIntentKind::Explain => None,
            },
            second_task: if kind == WhatIfIntentKind::ChainTasks {
                second_task
            } else {
                None
            },
        };
        store.execute_solved_what_if(parsed, display_question, role);
    }

    pub fn ask_copilot_from_view(&self, question: String) {
        self.active_tab.set(2);
        self.ask_what_if_freeform(question);
    }

    pub fn ask_weekly_plan_why(&self) {
        if self.role.get_untracked() != Role::SiteManager {
            self.select_role(Role::SiteManager);
        } else if !self.windows_range_7d.get_untracked() {
            self.set_windows_range_7d(true);
        }
        self.active_tab.set(2);
        let site = self.current_site_untracked().name;
        let crews = self.weekly_plan_crew_size.get_untracked();
        let question = match (self.locale.get_untracked(), crews) {
            (LocaleCode::En, 1) => format!("Explain this week's plan for {site} with 1 crew."),
            (LocaleCode::En, _) => {
                format!("Explain this week's plan for {site} with {crews} crews.")
            }
            (LocaleCode::De, 1) => format!("Erkläre den Wochenplan für {site} mit 1 Team."),
            (LocaleCode::De, _) => {
                format!("Erkläre den Wochenplan für {site} mit {crews} Teams.")
            }
            (LocaleCode::Es, 1) => format!("Explica el plan semanal para {site} con 1 equipo."),
            (LocaleCode::Es, _) => {
                format!("Explica el plan semanal para {site} con {crews} equipos.")
            }
        };
        self.ask_what_if_freeform(question);
    }

    pub fn reset_copilot_conversation(&self) {
        self.copilot_generation.with(|generation| *generation += 1);
        self.chat_messages.set(Vec::new());
        self.copilot_history
            .with(|history| *history = AgentConversation::new());
        self.pending_deeplink_asks.with(|pending| pending.clear());
        self.loading_ai.set(false);
    }

    pub fn ask_deeplink_questions(&self, questions: Vec<String>) {
        self.pending_deeplink_asks.with(|pending| {
            pending.extend(
                questions
                    .into_iter()
                    .map(|question| question.trim().to_owned())
                    .filter(|question| !question.is_empty()),
            );
        });
        self.run_next_deeplink_question();
    }

    fn run_next_deeplink_question(&self) {
        if self.loading_ai.get_untracked() {
            return;
        }
        let next = self
            .pending_deeplink_asks
            .with(|pending| pending.pop_front());
        if let Some(question) = next {
            self.ask_what_if_freeform(question);
        }
    }

    fn build_forecasts_map(&self) -> BTreeMap<String, ForecastSeries> {
        let mut map = BTreeMap::new();
        let current_forecast = self.forecast.get_untracked();
        let current_site_id = current_forecast.site.id.clone();
        map.insert(current_site_id.clone(), current_forecast);
        for site in self.sites.get_untracked() {
            if map.contains_key(&site.id) {
                continue;
            }
            let series =
                store::load_forecast(&site.id).unwrap_or_else(|| load_fixture_forecast(&site));
            map.insert(site.id.clone(), series);
        }
        map
    }

    pub fn ask_what_if_freeform(&self, question: String) {
        let trimmed = question.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        let store = *self;
        store.push_chat(true, trimmed.clone(), "User".into(), None);
        let cfg = store.ai_config.get_untracked();
        let role = store.role.get_untracked();
        let locale = store.locale.get_untracked();
        let site = store.current_site_untracked();
        let known_sites = store.sites.get_untracked();
        let tasks = store.tasks_config.get_untracked();
        let forecast = store.forecast.get_untracked();
        let forecasts_map = store.build_forecasts_map();
        let today = compute_planned_period(
            &forecast,
            store.planned_day_offset.get_untracked(),
            store.planned_start_hour.get_untracked(),
            store.planned_duration_hours.get_untracked(),
        )
        .start
        .date();
        let current_task = store.task_id.get_untracked();
        let current_task_spec = store.task_spec(&current_task);
        let eval_opts = EvalOptions {
            now_epoch_ms: effective_now_ms(&forecast),
            stale_after_hours: store.app_config.with(|c| c.stale_after_hours),
            post_window_buffer_hours: store.app_config.with(|c| c.post_window_buffer_hours),
            default_working_hours: Some(store.app_config.with(|c| c.working_hours)),
        };
        let extra_metrics: Vec<String> = forecast
            .hours
            .iter()
            .flat_map(|h| h.extra.keys().cloned())
            .chain(
                tasks
                    .tasks
                    .iter()
                    .flat_map(|task| task.thresholds.extra.keys().cloned()),
            )
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let history_snapshot = store.copilot_history.with(|history| history.clone());
        let generation = store.copilot_generation.with(|generation| *generation);

        let recorded_question = trimmed.clone();
        let deliver_reply = move |reply: CopilotReply, is_degraded_from_cloud: bool| {
            if store.copilot_generation.with(|current| *current) != generation {
                return;
            }
            store.copilot_history.with(|history| {
                history.record_turn(ConversationTurn {
                    user_question: recorded_question.clone(),
                    assistant_reply: reply.text.clone(),
                    verdict: reply.verdict,
                    tool_calls: reply.tool_calls.clone(),
                });
            });
            let cards: Vec<ToolCardEntry> = reply
                .tool_calls
                .iter()
                .enumerate()
                .map(|(index, record)| ToolCardEntry {
                    id: SharedString::from(format!(
                        "{}-{index}",
                        record.id.replace([':', ' ', '/'], "-")
                    )),
                    title: SharedString::from(record.title.clone()),
                    summary: SharedString::from(record.summary.clone()),
                    ok: record.ok,
                })
                .collect();
            let notice = if is_degraded_from_cloud && reply.fell_back_offline {
                let reason = reply.fallback_reason.as_deref().unwrap_or("");
                if reason.starts_with("grounding_check_failed")
                    || reason.starts_with("max_tool_rounds")
                {
                    Some(SharedString::from(t!("assistant_guardrail_fallback")))
                } else {
                    Some(SharedString::from(t!("assistant_offline_fallback")))
                }
            } else {
                None
            };
            store.push_chat_with_verdict_lines(
                false,
                reply.text,
                SharedString::from(reply.source_label),
                reply.verdict,
                ChatMessageDetails {
                    verdict_lines: reply.verdict_lines,
                    verdict_cards: reply.verdict_cards,
                    tool_cards: cards,
                    fallback_notice: notice,
                },
            );
        };

        let run_offline = || {
            let ctx = build_tool_context(
                &known_sites,
                &forecasts_map,
                &site.id,
                &current_task,
                &tasks,
                role,
                locale,
                today,
                eval_opts,
            );
            offline_copilot_answer(&trimmed, &ctx, &history_snapshot, &[], None)
        };

        if store.offline_mode.get_untracked() || cfg.protocol == AiProtocolKind::Offline {
            let reply = run_offline();
            deliver_reply(reply, false);
            store.run_next_deeplink_question();
            return;
        }
        let Some(proto) = protocol_for(cfg.protocol) else {
            let reply = run_offline();
            deliver_reply(reply, false);
            store.run_next_deeplink_question();
            return;
        };

        let model_label = if cfg.model.trim().is_empty() {
            ai_protocol_display_name(cfg.protocol, locale).to_owned()
        } else {
            cfg.model.trim().to_owned()
        };
        let context = preload_copilot_context(&build_tool_context(
            &known_sites,
            &forecasts_map,
            &site.id,
            &current_task,
            &tasks,
            role,
            locale,
            today,
            eval_opts,
        ));
        let system = build_copilot_system_prompt(
            role,
            locale,
            &site,
            &current_task_spec,
            today,
            &extra_metrics,
            &context,
            history_snapshot.last_context_summary().as_deref(),
        );
        let descriptors = tool_descriptors(&tasks, &known_sites, &extra_metrics);
        let (driver, mut step) = CopilotTurnDriver::start(
            trimmed.clone(),
            system,
            descriptors,
            &history_snapshot,
            model_label,
            locale,
        );
        let mut driver = driver.with_context(context);

        store.loading_ai.set(true);
        store.spawn_kept(async move {
            let final_reply = loop {
                match step {
                    AgentStep::Finished(reply) => break reply,
                    AgentStep::CallModel {
                        system,
                        messages,
                        tools,
                        ..
                    } => {
                        let turn_req = AgentTurnRequest {
                            system,
                            messages: messages.iter().map(to_provider_message).collect(),
                            tools: tools.iter().map(ProviderToolDefinition::from).collect(),
                            max_tokens: 480,
                        };
                        let http_req = match proto.build_tool_request(&cfg, &turn_req) {
                            Ok(req) => req,
                            Err(err) => {
                                let ctx = build_tool_context(
                                    &known_sites,
                                    &forecasts_map,
                                    &site.id,
                                    &current_task,
                                    &tasks,
                                    role,
                                    locale,
                                    today,
                                    eval_opts,
                                );
                                break driver.fail_offline(&err.to_string(), |reason, recs, q| {
                                    offline_copilot_answer(
                                        q,
                                        &ctx,
                                        &history_snapshot,
                                        recs,
                                        Some(reason.to_owned()),
                                    )
                                });
                            }
                        };
                        let parsed =
                            net::execute_http_with_timeout(http_req, cfg.timeout_secs.max(1))
                                .await
                                .and_then(|resp| {
                                    proto.parse_tool_response(&resp).map_err(|e| e.to_string())
                                });
                        match parsed {
                            Ok(model_turn) => {
                                let ctx = build_tool_context(
                                    &known_sites,
                                    &forecasts_map,
                                    &site.id,
                                    &current_task,
                                    &tasks,
                                    role,
                                    locale,
                                    today,
                                    eval_opts,
                                );
                                let calls: Vec<CopilotToolCall> = model_turn
                                    .tool_calls
                                    .into_iter()
                                    .map(|call| CopilotToolCall {
                                        id: call.id,
                                        name: call.name,
                                        arguments: call.arguments,
                                    })
                                    .collect();
                                step = driver.step(
                                    model_turn.text,
                                    calls,
                                    |name, args| execute_tool(name, args, &ctx),
                                    |reason, recs, q| {
                                        offline_copilot_answer(
                                            q,
                                            &ctx,
                                            &history_snapshot,
                                            recs,
                                            Some(reason.to_owned()),
                                        )
                                    },
                                );
                            }
                            Err(err) => {
                                let ctx = build_tool_context(
                                    &known_sites,
                                    &forecasts_map,
                                    &site.id,
                                    &current_task,
                                    &tasks,
                                    role,
                                    locale,
                                    today,
                                    eval_opts,
                                );
                                break driver.fail_offline(&err, |reason, recs, q| {
                                    offline_copilot_answer(
                                        q,
                                        &ctx,
                                        &history_snapshot,
                                        recs,
                                        Some(reason.to_owned()),
                                    )
                                });
                            }
                        }
                    }
                }
            };
            if store.copilot_generation.with(|current| *current) == generation {
                store.loading_ai.set(false);
                deliver_reply(final_reply, true);
            }
            store.run_next_deeplink_question();
        });
    }

    fn execute_solved_what_if(&self, parsed: ParsedIntent, question: String, role: Role) {
        let store = *self;
        let forecast = store.forecast.get_untracked();
        let tasks = store.tasks_config.with(|c| c.clone());
        let locale = store.locale.get_untracked();
        let planned = compute_planned_period(
            &forecast,
            store.planned_day_offset.get_untracked(),
            store.planned_start_hour.get_untracked(),
            store.planned_duration_hours.get_untracked(),
        );
        let eval_opts = EvalOptions {
            now_epoch_ms: effective_now_ms(&forecast),
            stale_after_hours: store.app_config.with(|c| c.stale_after_hours),
            post_window_buffer_hours: store.app_config.with(|c| c.post_window_buffer_hours),
            default_working_hours: Some(store.app_config.with(|c| c.working_hours)),
        };
        match what_if::solve(&parsed, &forecast, role, &tasks, planned, eval_opts) {
            Ok(result) => {
                let verdict = Some(result.primary_report.action);
                let offline = offline_advisor::explain_what_if(&result, locale);
                let known_sites = store.sites.get_untracked();
                let forecasts_map = store.build_forecasts_map();
                let ctx = build_tool_context(
                    &known_sites,
                    &forecasts_map,
                    &parsed.site,
                    &parsed.task,
                    &tasks,
                    role,
                    locale,
                    planned.start.date(),
                    eval_opts,
                );
                let (tool_name, tool_args) = match parsed.intent {
                    WhatIfIntentKind::EarliestWindow => (
                        "find_windows",
                        serde_json::json!({
                            "task": parsed.task.slug(),
                            "site": parsed.site,
                            "from_date": planned.start.date().to_string(),
                            "days": 7,
                        }),
                    ),
                    WhatIfIntentKind::ChainTasks => {
                        let mut slugs = vec![parsed.task.slug().to_owned()];
                        if let Some(second) = &parsed.second_task {
                            slugs.push(second.slug().to_owned());
                        }
                        (
                            "plan_week",
                            serde_json::json!({
                                "tasks": slugs,
                                "site": parsed.site,
                                "crew_size": 1,
                                "from_date": parsed.target_day.unwrap_or(planned.start.date()).to_string(),
                                "days": 1,
                            }),
                        )
                    }
                    WhatIfIntentKind::Reschedule | WhatIfIntentKind::Explain => (
                        "assess_task",
                        serde_json::json!({
                            "task": parsed.task.slug(),
                            "site": parsed.site,
                            "date": parsed.target_day.unwrap_or(planned.start.date()).to_string(),
                            "start": 8,
                            "end": 16,
                        }),
                    ),
                };
                let tool_output = execute_tool(tool_name, &tool_args, &ctx);
                let tool_record = record_tool_output(
                    format!("chip-{tool_name}-{}", store.next_id()),
                    tool_args,
                    tool_output,
                    locale,
                );
                let chip_cards = vec![ToolCardEntry {
                    id: SharedString::from(tool_record.id.clone()),
                    title: SharedString::from(tool_record.title.clone()),
                    summary: SharedString::from(tool_record.summary.clone()),
                    ok: tool_record.ok,
                }];
                let chip_records = vec![tool_record];
                let cfg = store.ai_config.get_untracked();
                if !store.offline_mode.get_untracked()
                    && let Some(proto) = protocol_for(cfg.protocol)
                {
                    let prompt = build_what_if_explanation_prompt(&result, &question, locale);
                    if let Ok(req) = proto.build_request(&cfg, &prompt) {
                        store.loading_ai.set(true);
                        let source = SharedString::from(if cfg.model.trim().is_empty() {
                            ai_protocol_display_name(cfg.protocol, locale).to_owned()
                        } else {
                            cfg.model.clone()
                        });
                        let timeout_secs = cfg.timeout_secs.max(1);
                        store.spawn_kept(async move {
                            let text = net::execute_http_with_timeout(req, timeout_secs)
                                .await
                                .and_then(|resp| {
                                    proto.parse_response(&resp).map_err(|e| e.to_string())
                                })
                                .unwrap_or_else(|_| {
                                    format!("{}\n{}", offline.headline, offline.why)
                                });
                            store.loading_ai.set(false);
                            store.copilot_history.with(|history| {
                                history.record_turn(ConversationTurn {
                                    user_question: question,
                                    assistant_reply: text.clone(),
                                    verdict,
                                    tool_calls: chip_records,
                                });
                            });
                            store.push_chat_with_tools(
                                false, text, source, verdict, chip_cards, None,
                            );
                        });
                        return;
                    }
                }
                let reply = format!(
                    "{}\n{} {}",
                    offline.headline, offline.action_text, offline.why
                );
                store.copilot_history.with(|history| {
                    history.record_turn(ConversationTurn {
                        user_question: question,
                        assistant_reply: reply.clone(),
                        verdict,
                        tool_calls: chip_records,
                    });
                });
                store.push_chat_with_tools(
                    false,
                    reply,
                    ai_protocol_display_name(AiProtocolKind::Offline, locale).into(),
                    verdict,
                    chip_cards,
                    None,
                );
            }
            Err(err) => {
                store.push_chat(
                    false,
                    format!("Could not evaluate scenario: {err}"),
                    ai_protocol_display_name(AiProtocolKind::Offline, locale).into(),
                    None,
                );
            }
        }
    }

    pub fn simulate_emergency_sms(&self) {
        let payload = self.sms_preview.get_untracked();
        let char_count = payload.chars().count();
        let id = self.next_id();
        let report = self.report.get_untracked();
        let ts = report
            .planned
            .start
            .format("%Y-%m-%d %H:%M")
            .to_string()
            .into();
        self.sms_outbox.update(|list| {
            list.insert(
                0,
                SmsOutboxEntry {
                    id,
                    timestamp_label: ts,
                    payload,
                    char_count,
                },
            );
        });
    }

    pub fn send_test_notification(&self) {
        let store = *self;
        let report = store.report.get_untracked();
        let task_name = store.task_spec(&report.task).name;
        let (title, body) =
            format_safety_notification(&report, store.locale.get_untracked(), &task_name);
        store.spawn_kept(async move {
            let perm = request_notification_permission().await;
            let shown = show_notification(Notification::new(
                format!("manual:{}", report.task.slug()),
                title,
                body,
            ))
            .await;
            store
                .notif_status
                .set(format!("Permission: {perm:?} · Dispatched: {shown}").into());
        });
    }

    fn push_chat(
        &self,
        is_user: bool,
        text: String,
        source: SharedString,
        verdict: Option<Action>,
    ) {
        self.push_chat_with_tools(is_user, text, source, verdict, Vec::new(), None);
    }

    pub fn push_chat_with_tools(
        &self,
        is_user: bool,
        text: String,
        source: SharedString,
        verdict: Option<Action>,
        tool_cards: Vec<ToolCardEntry>,
        fallback_notice: Option<SharedString>,
    ) {
        self.push_chat_with_verdict_lines(
            is_user,
            text,
            source,
            verdict,
            ChatMessageDetails {
                tool_cards,
                fallback_notice,
                ..ChatMessageDetails::default()
            },
        );
    }

    pub fn push_chat_with_verdict_lines(
        &self,
        is_user: bool,
        text: String,
        source: SharedString,
        verdict: Option<Action>,
        details: ChatMessageDetails,
    ) {
        let id = self.next_id();
        self.chat_messages.update(|list| {
            list.push(ChatMessage {
                id,
                is_user,
                text: text.into(),
                source,
                verdict,
                verdict_lines: details.verdict_lines,
                verdict_cards: details.verdict_cards,
                tool_cards: details.tool_cards,
                fallback_notice: details.fallback_notice,
            });
        });
    }

    fn next_id(&self) -> u64 {
        self.next_id.with(|n| {
            let cur = *n;
            *n += 1;
            cur
        })
    }
}

impl Default for AppStore {
    fn default() -> Self {
        Self::new()
    }
}

// Keep only safe error categories: transport messages, payloads and configuration
// details may contain credentials and must never become user-facing notices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ForecastFetchError {
    NetworkOffline,
    ConnectionFailed,
    HttpStatus(u16),
    Parse,
    Configuration,
}

impl From<ProviderError> for ForecastFetchError {
    fn from(error: ProviderError) -> Self {
        match error {
            ProviderError::HttpStatus { status, .. } => Self::HttpStatus(status),
            ProviderError::Parse(_) => Self::Parse,
            ProviderError::Config(_) | ProviderError::Unavailable(_) => Self::Configuration,
        }
    }
}

impl ForecastFetchError {
    fn notice(self, source: ForecastSource) -> SharedString {
        let demo = source == ForecastSource::Fixture;
        match (self, demo) {
            (Self::NetworkOffline, true) => t!("header_update_network_demo"),
            (Self::NetworkOffline, false) => t!("header_update_network_cache"),
            (Self::ConnectionFailed, true) => t!("header_update_unreachable_demo"),
            (Self::ConnectionFailed, false) => t!("header_update_unreachable_cache"),
            (Self::HttpStatus(status), true) => {
                t!("header_update_http_demo", status = status.to_string())
            }
            (Self::HttpStatus(status), false) => {
                t!("header_update_http_cache", status = status.to_string())
            }
            (Self::Parse, true) => t!("header_update_parse_demo"),
            (Self::Parse, false) => t!("header_update_parse_cache"),
            (Self::Configuration, true) => t!("header_update_config_demo"),
            (Self::Configuration, false) => t!("header_update_config_cache"),
        }
        .into()
    }
}

async fn fetch_forecast(
    kind: WeatherProviderKind,
    config: &ProvidersConfig,
    spec: &WeatherFetchSpec,
    now_ms: i64,
) -> Result<(ForecastSeries, ForecastSource), ForecastFetchError> {
    let primary_error = match kind {
        WeatherProviderKind::Fixture => {
            return FixtureProvider
                .parse_responses(spec, &[], 0)
                .map(|series| (series, ForecastSource::Fixture))
                .map_err(ForecastFetchError::from);
        }
        WeatherProviderKind::MyWeatherEnergy => {
            let primary = MyWeatherEnergyProvider::new(config.my_weather_energy.clone());
            match fetch_provider(&primary, spec, now_ms).await {
                Ok(series) => return Ok((series, ForecastSource::MyWeatherEnergy)),
                Err(error) => Some(error),
            }
        }
        WeatherProviderKind::OpenMeteo => None,
    };
    let provider = OpenMeteoProvider::new(config.open_meteo.clone());
    let series = fetch_provider(&provider, spec, now_ms)
        .await
        .map_err(|error| merge_fetch_errors(primary_error, error))?;
    let source = if kind == WeatherProviderKind::MyWeatherEnergy {
        ForecastSource::OpenMeteoFallback
    } else {
        ForecastSource::OpenMeteo
    };
    Ok((series, source))
}

async fn fetch_provider(
    provider: &impl WeatherProvider,
    spec: &WeatherFetchSpec,
    now_ms: i64,
) -> Result<ForecastSeries, ForecastFetchError> {
    let requests = provider
        .build_requests(spec)
        .map_err(|_| ForecastFetchError::Configuration)?;
    let mut results = net::execute_batch(requests).await.into_iter();
    let primary = results.next().ok_or(ForecastFetchError::Configuration)?;
    let optional: Vec<_> = results.collect();
    let primary = match primary {
        Ok(response) => response,
        Err(primary_error) => {
            // An optional HTTP response proves reachability, but cannot
            // replace the missing primary forecast data.
            if let Some(response) = optional.iter().find_map(|result| result.as_ref().ok()) {
                return Err(if response.is_success() {
                    ForecastFetchError::ConnectionFailed
                } else {
                    ForecastFetchError::HttpStatus(response.status)
                });
            }
            return Err(classify_transport_errors(
                std::iter::once(primary_error.as_str()).chain(
                    optional
                        .iter()
                        .filter_map(|result| result.as_ref().err().map(String::as_str)),
                ),
            ));
        }
    };
    let mut responses = vec![primary];
    // Open-Meteo's second request is optional ICON-D2 lightning data.
    responses.extend(optional.into_iter().filter_map(Result::ok));
    provider
        .parse_responses(spec, &responses, now_ms)
        .map_err(ForecastFetchError::from)
}

fn merge_fetch_errors(
    primary: Option<ForecastFetchError>,
    fallback: ForecastFetchError,
) -> ForecastFetchError {
    match (primary, fallback) {
        (_, ForecastFetchError::HttpStatus(_) | ForecastFetchError::Parse) => fallback,
        (Some(primary @ (ForecastFetchError::HttpStatus(_) | ForecastFetchError::Parse)), _) => {
            primary
        }
        (Some(ForecastFetchError::ConnectionFailed), _)
        | (_, ForecastFetchError::ConnectionFailed) => ForecastFetchError::ConnectionFailed,
        (Some(ForecastFetchError::NetworkOffline), _) | (_, ForecastFetchError::NetworkOffline) => {
            ForecastFetchError::NetworkOffline
        }
        (_, fallback) => fallback,
    }
}

fn classify_transport_errors<'a>(errors: impl IntoIterator<Item = &'a str>) -> ForecastFetchError {
    let mut saw_error = false;
    for error in errors {
        saw_error = true;
        if classify_transport_error(error) == ForecastFetchError::ConnectionFailed {
            return ForecastFetchError::ConnectionFailed;
        }
    }
    if saw_error {
        ForecastFetchError::NetworkOffline
    } else {
        ForecastFetchError::Configuration
    }
}

fn classify_transport_error(error: &str) -> ForecastFetchError {
    let error = error.to_ascii_lowercase();
    const EXCLUSIONS: &[&str] = &[
        "tls",
        "ssl",
        "certificate",
        "connection refused",
        "econnrefused",
        "timed out",
        "timeout",
        "dns",
        "access_denied",
        "invalid url",
    ];
    const OFFLINE_MARKERS: &[&str] = &[
        "not connected to the internet",
        "internet connection appears to be offline",
        "network is unreachable",
        "enetunreach",
        "network connection was lost",
        "data not allowed",
        "network offline",
        "no network",
    ];

    if EXCLUSIONS.iter().any(|marker| error.contains(marker)) {
        return ForecastFetchError::ConnectionFailed;
    }
    if OFFLINE_MARKERS.iter().any(|marker| error.contains(marker)) {
        return ForecastFetchError::NetworkOffline;
    }
    ForecastFetchError::ConnectionFailed
}

fn load_fixture_forecast(site: &Site) -> ForecastSeries {
    let spec = WeatherFetchSpec {
        site: site.clone(),
        from_epoch_ms: 0,
        to_epoch_ms: 0,
        forecast_days: 2,
    };
    FixtureProvider
        .parse_responses(&spec, &[], 0)
        .expect("embedded Hardegsen fixture is valid")
}

pub(crate) fn effective_now_ms(forecast: &ForecastSeries) -> i64 {
    if forecast.source == "fixture" {
        forecast.fetched_at_epoch_ms
    } else {
        let now = nsh_core::time::unix_ms() as i64;
        if now > 0 {
            now
        } else {
            forecast.fetched_at_epoch_ms
        }
    }
}

fn compute_planned_period(
    forecast: &ForecastSeries,
    day_offset: i64,
    start_hour: u32,
    duration_hours: u32,
) -> PlannedPeriod {
    compute_planned_period_at(
        forecast,
        effective_now_ms(forecast),
        day_offset,
        start_hour,
        duration_hours,
    )
}

fn compute_planned_period_at(
    forecast: &ForecastSeries,
    now_ms: i64,
    day_offset: i64,
    start_hour: u32,
    duration_hours: u32,
) -> PlannedPeriod {
    let base_date = forecast
        .hours
        .iter()
        .find(|hour| hour.epoch_ms >= now_ms)
        .or_else(|| forecast.hours.last())
        .map(|h| h.local_time.date())
        .unwrap_or_else(|| chrono::NaiveDate::from_ymd_opt(2026, 12, 3).expect("valid date"));
    let target_date = base_date + Duration::days(day_offset);
    let start = NaiveDateTime::new(
        target_date,
        NaiveTime::from_hms_opt(start_hour.min(23), 0, 0).expect("valid hour"),
    );
    let end = start + Duration::hours(i64::from(duration_hours.max(1)));
    PlannedPeriod { start, end }
}

pub(crate) fn format_safety_notification(
    report: &AssessmentReport,
    locale: LocaleCode,
    configured_task_name: &str,
) -> (String, String) {
    let advice = offline_advisor::explain_assessment(report, locale);
    let (localized_task, what_details) = advice
        .what
        .split_once(" — ")
        .map_or((report.task.short_label(), None), |(task, details)| {
            (task, Some(details))
        });
    let task = match &report.task {
        TaskId::Custom(_) if !configured_task_name.trim().is_empty() => {
            configured_task_name.trim().to_owned()
        }
        TaskId::Custom(slug) => slug.replace('_', " "),
        _ => localized_task.to_owned(),
    };
    let what = what_details.map_or_else(|| task.clone(), |details| format!("{task} — {details}"));
    let action = match (locale, report.action) {
        (LocaleCode::En, Action::Go) => "Go",
        (LocaleCode::De, Action::Go) => "Freigabe",
        (LocaleCode::Es, Action::Go) => "Adelante",
        (LocaleCode::En, Action::Delay) => "Wait",
        (LocaleCode::De, Action::Delay) => "Warten",
        (LocaleCode::Es, Action::Delay) => "Esperar",
        (LocaleCode::En, Action::NoGo) => "No-go",
        (LocaleCode::De, Action::NoGo) => "Stopp",
        (LocaleCode::Es, Action::NoGo) => "Detener",
    };
    let body = [
        what,
        advice.why,
        advice.who,
        advice.action_text,
        advice.when_improves.unwrap_or_default(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    (format!("{task} — {action}"), body)
}

fn to_provider_message(message: &CopilotMessage) -> ProviderAgentMessage {
    match message {
        CopilotMessage::User { content } => ProviderAgentMessage::User {
            content: content.clone(),
        },
        CopilotMessage::Assistant { text, tool_calls } => ProviderAgentMessage::Assistant {
            text: text.clone(),
            tool_calls: tool_calls
                .iter()
                .map(|call| ProviderToolCall {
                    id: call.id.clone(),
                    name: call.name.clone(),
                    arguments: call.arguments.clone(),
                })
                .collect(),
        },
        CopilotMessage::ToolResult {
            tool_call_id,
            name,
            content,
        } => ProviderAgentMessage::ToolResult {
            tool_call_id: tool_call_id.clone(),
            name: name.clone(),
            content: content.clone(),
        },
    }
}

fn alert_polish_is_grounded(
    candidate: &str,
    copy: &alerts::RoleAlertCopy,
    alert: &ScheduledAlert,
) -> bool {
    let grounded_facts = format!(
        "{} {} {} {} {}",
        copy.headline, copy.detail, copy.action_line, alert.headline, alert.detail
    );
    let record = CopilotToolRecord {
        id: "alert_facts".to_owned(),
        tool_name: "alert_facts".to_owned(),
        arguments: serde_json::Value::Null,
        title: grounded_facts.clone(),
        summary: grounded_facts,
        verdict: (alert.severity == AlertSeverity::Critical).then_some(Action::NoGo),
        ok: true,
        data: serde_json::Value::Null,
    };
    if validate_grounding(candidate, &[record]).is_err() {
        return false;
    }
    alert.severity != AlertSeverity::Critical || critical_alert_copy_is_preserved(candidate, copy)
}

fn critical_alert_copy_is_preserved(candidate: &str, copy: &alerts::RoleAlertCopy) -> bool {
    let text = candidate.to_lowercase();
    let has_directive = match (copy.headline.as_str(), copy.action_line.as_str()) {
        (headline, _) if headline.contains("Descend immediately") => text.contains("descend"),
        (headline, _) if headline.contains("Sofort absteigen") => text.contains("absteig"),
        (headline, _) if headline.contains("Desciende de inmediato") => text.contains("desciend"),
        (headline, _) if headline.starts_with("Reschedule ") => ["reschedule", "safety"]
            .iter()
            .all(|term| text.contains(term)),
        (headline, _) if headline.contains("verschieben") => {
            text.contains("verschieb") && text.contains("sicher")
        }
        (headline, _) if headline.starts_with("Reprogramar ") => {
            text.contains("reprogram") && text.contains("salvo")
        }
        (_, action_line) => text.contains(&action_line.to_lowercase()),
    };
    if !has_directive {
        return false;
    }
    ![
        "safe to proceed",
        "continue work",
        "continue working",
        "go ahead",
        "resume work",
        "all clear",
        "sicher weiterarbeiten",
        "weiterarbeiten",
        "freigegeben",
        "todo despejado",
        "seguro continuar",
        "continuar trabajando",
        "reanuda el trabajo",
    ]
    .iter()
    .any(|contradiction| text.contains(contradiction))
}

#[cfg(test)]
mod forecast_fetch_error_tests {
    use super::{
        ForecastFetchError, classify_transport_error, classify_transport_errors, merge_fetch_errors,
    };
    use hackstem_providers::ProviderError;

    #[test]
    fn upstream_errors_keep_their_category_and_discard_private_details() {
        for (error, expected) in [
            (
                ProviderError::Config("private configuration detail".into()),
                ForecastFetchError::Configuration,
            ),
            (
                ProviderError::Parse("private payload detail".into()),
                ForecastFetchError::Parse,
            ),
            (
                ProviderError::Unavailable("private provider detail".into()),
                ForecastFetchError::Configuration,
            ),
            (
                ProviderError::HttpStatus {
                    status: 401,
                    body: "private response detail".into(),
                },
                ForecastFetchError::HttpStatus(401),
            ),
        ] {
            let classified = ForecastFetchError::from(error);
            assert_eq!(classified, expected);
            assert!(!format!("{classified:?}").contains("private"));
        }
    }

    #[test]
    fn transport_classification_only_calls_explicit_device_offline_errors_network_offline() {
        for error in [
            "not connected to the internet",
            "The Internet connection appears to be offline",
            "network is unreachable",
            "ENETUNREACH",
            "network connection was lost",
            "data not allowed",
            "network offline",
            "no network",
        ] {
            assert_eq!(
                classify_transport_error(error),
                ForecastFetchError::NetworkOffline,
                "{error}"
            );
        }

        for error in [
            "connection refused",
            "ECONNREFUSED",
            "TLS handshake failed",
            "SSL error",
            "certificate expired",
            "request timed out",
            "timeout",
            "DNS lookup failed",
            "access_denied",
            "invalid URL",
            "unexpected socket error",
            "EHOSTUNREACH",
            "no route to host",
            "TLS failed: network is unreachable",
        ] {
            assert_eq!(
                classify_transport_error(error),
                ForecastFetchError::ConnectionFailed,
                "{error}"
            );
        }
    }

    #[test]
    fn any_service_or_host_response_evidence_rules_out_network_offline() {
        assert_eq!(
            classify_transport_errors(["network is unreachable", "connection refused",]),
            ForecastFetchError::ConnectionFailed
        );
        assert_eq!(
            merge_fetch_errors(
                Some(ForecastFetchError::ConnectionFailed),
                ForecastFetchError::NetworkOffline,
            ),
            ForecastFetchError::ConnectionFailed
        );
        assert_eq!(
            merge_fetch_errors(
                Some(ForecastFetchError::Configuration),
                ForecastFetchError::ConnectionFailed,
            ),
            ForecastFetchError::ConnectionFailed
        );
        assert_eq!(
            merge_fetch_errors(
                Some(ForecastFetchError::Configuration),
                ForecastFetchError::NetworkOffline,
            ),
            ForecastFetchError::NetworkOffline
        );
    }
}

#[cfg(test)]
mod w2_regression_tests {
    use super::*;
    use chrono::Timelike;

    fn fixture_forecast() -> ForecastSeries {
        let site = config::load_embedded_sites_config()
            .expect("embedded sites")
            .sites
            .into_iter()
            .find(|site| site.id == "hardegsen")
            .expect("Hardegsen site");
        let spec = WeatherFetchSpec {
            site,
            from_epoch_ms: 0,
            to_epoch_ms: 0,
            forecast_days: 2,
        };
        FixtureProvider
            .parse_responses(&spec, &[], 0)
            .expect("embedded forecast")
    }

    fn delay_report() -> AssessmentReport {
        let forecast = fixture_forecast();
        let task_id = TaskId::SiteAccess;
        let tasks = config::load_embedded_tasks_config().expect("embedded tasks");
        let task = tasks.find(&task_id).expect("site access task");
        let date = forecast.hours[0].local_time.date();
        let planned = PlannedPeriod {
            start: date.and_hms_opt(8, 0, 0).expect("valid start"),
            end: date.and_hms_opt(16, 0, 0).expect("valid end"),
        };
        let mut report = evaluator::evaluate(
            &forecast,
            Role::SiteManager,
            task,
            planned,
            EvalOptions::new(forecast.fetched_at_epoch_ms),
        );
        report.action = Action::Delay;
        report.risk_level = RiskLevel::Caution;
        report
    }

    #[test]
    fn safety_notification_localizes_task_action_and_summary_in_german_and_spanish() {
        let report = delay_report();
        let (title, body) = format_safety_notification(&report, LocaleCode::De, "");
        assert_eq!(title, "Standortzugang — Warten");
        assert!(body.contains("Standortzugang"));
        assert!(body.contains("Beginn auf das empfohlene Zeitfenster verschieben"));
        assert!(!title.contains("Delay"));
        assert!(!title.contains("NoGo"));
        assert!(!body.contains("Delay"));
        assert!(!body.contains("NoGo"));
        assert!(!body.contains("[SAFE-ALERT]"));
        assert!(!body.split_whitespace().any(|word| word == "12-03"));

        let (title, body) = format_safety_notification(&report, LocaleCode::Es, "");
        assert_eq!(title, "Acceso al emplazamiento — Esperar");
        assert!(body.contains("Acceso al emplazamiento"));
        assert!(body.contains("Aplace el inicio hasta la ventana recomendada"));
        assert!(!title.contains("Delay"));
        assert!(!title.contains("NoGo"));
        assert!(!body.contains("Delay"));
        assert!(!body.contains("NoGo"));
        assert!(!body.contains("[SAFE-ALERT]"));
        assert!(!body.split_whitespace().any(|word| word == "12-03"));
    }

    #[test]
    fn safety_notification_uses_custom_task_spec_name() {
        let mut task = config::load_embedded_tasks_config()
            .expect("embedded tasks")
            .find(&TaskId::SiteAccess)
            .expect("site access task")
            .clone();
        task.id = TaskId::Custom("custom_electrical_inspection".into());
        task.name = "Electrical inspection".into();

        let mut report = delay_report();
        report.task = task.id.clone();
        let (title, body) = format_safety_notification(&report, LocaleCode::En, &task.name);

        assert!(title.contains(&task.name), "{title}");
        assert!(!title.contains("custom electrical inspection"), "{title}");
        assert!(body.contains(&task.name), "{body}");
        assert!(!body.contains("custom electrical inspection"), "{body}");

        let (fallback_title, fallback_body) =
            format_safety_notification(&report, LocaleCode::En, "");
        assert!(fallback_title.contains("custom electrical inspection"));
        assert!(fallback_body.contains("custom electrical inspection"));
    }

    #[test]
    fn planned_period_uses_upcoming_local_day_but_keeps_fixture_day() {
        let mut forecast = fixture_forecast();
        let first_day = forecast.hours[0].local_time.date();
        let today = forecast
            .hours
            .iter()
            .find(|hour| hour.local_time.date() > first_day && hour.local_time.hour() == 10)
            .expect("second-day 10:00 hour");
        forecast.source = "open_meteo".into();

        let planned = compute_planned_period_at(&forecast, today.epoch_ms, 0, 8, 8);
        assert_eq!(planned.start.date(), today.local_time.date());
        assert_ne!(planned.start.date(), first_day);

        forecast.source = "fixture".into();
        let fixture_planned =
            compute_planned_period_at(&forecast, effective_now_ms(&forecast), 0, 8, 8);
        assert_eq!(fixture_planned.start.date(), first_day);
    }
}
