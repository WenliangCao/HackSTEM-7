use std::time::Duration;

use hackstem_app::state::embedded_translations;
use hackstem_app::ui::theme::embedded_theme_tokens;
use hackstem_core::TaskId;
use hackstem_core::{ExtraThresholdBound, ThresholdDirection};
use hackstem_providers::{WeatherFetchSpec, WeatherProvider, weather::fixture::FixtureProvider};
use nsh_core::{
    ViewKind,
    platform::{Languages, Locale, LocaleSettings, Os},
};
use nsh_engine::{ColorScheme, EngineConfig, Environment, Root};
use nsh_testing::{Headless, MemoryStorage};

fn start_with(
    environment: Environment,
    entries: Vec<(String, String)>,
) -> Result<Headless, String> {
    let mut app = Headless::start(EngineConfig {
        environment,
        storage: Some(MemoryStorage::new(entries)),
        ..EngineConfig::new(
            Root::of::<hackstem_app::App>()
                .tokens(embedded_theme_tokens())
                .translations(embedded_translations()),
        )
    })
    .map_err(|error| error.to_string())?;
    app.wait_for("id:decision-action-badge")?;
    Ok(app)
}

fn start() -> Result<Headless, String> {
    start_with(
        Environment {
            os: Os::MacOs,
            ..Environment::default()
        },
        Vec::new(),
    )
}

fn start_windows(locale: &str, mut entries: Vec<(String, String)>) -> Result<Headless, String> {
    entries.push(("hackstem.language_pref.v1".into(), locale.into()));
    let mut app = start_with(
        Environment {
            os: Os::MacOs,
            ..Environment::default()
        },
        entries,
    )?;
    app.press("id:nav-tab-windows")?;
    app.wait_for("id:windows-24h")?;
    Ok(app)
}

fn manager_forecast(windy: bool) -> Result<String, String> {
    let site = hackstem_core::config::load_embedded_sites_config()
        .map_err(|error| error.to_string())?
        .find("hardegsen")
        .cloned()
        .ok_or("Hardegsen site missing")?;
    let mut forecast = FixtureProvider
        .parse_responses(
            &WeatherFetchSpec {
                site,
                from_epoch_ms: 0,
                to_epoch_ms: 0,
                forecast_days: 7,
            },
            &[],
            0,
        )
        .map_err(|error| error.to_string())?;
    for hour in &mut forecast.hours {
        hour.wind_speed_ms = if windy { 30.0 } else { 1.0 };
        hour.wind_gust_ms = if windy { 35.0 } else { 1.0 };
        hour.lightning_probability_pct = 0.0;
        hour.precipitation_mm_h = 0.0;
        hour.temperature_2m_c = 20.0;
        hour.relative_humidity_pct = 50.0;
        hour.visibility_m = Some(20_000.0);
        hour.snowfall_cm_h = Some(0.0);
    }
    serde_json::to_string(&forecast).map_err(|error| error.to_string())
}

#[test]
fn extra_variables_and_missing_forecast_data_render_in_all_languages() -> Result<(), String> {
    let mut forecast = FixtureProvider
        .parse_responses(
            &WeatherFetchSpec {
                site: hackstem_core::config::load_embedded_sites_config()
                    .map_err(|error| error.to_string())?
                    .find("hardegsen")
                    .cloned()
                    .ok_or("Hardegsen site missing")?,
                from_epoch_ms: 0,
                to_epoch_ms: 0,
                forecast_days: 2,
            },
            &[],
            0,
        )
        .map_err(|error| error.to_string())?;
    for hour in &mut forecast.hours {
        hour.extra.insert("ice_thickness".into(), 2.0);
        hour.missing_fields.push("wind_gust_ms".into());
    }
    let mut tasks =
        hackstem_core::config::load_embedded_tasks_config().map_err(|error| error.to_string())?;
    let task = tasks
        .tasks
        .iter_mut()
        .find(|task| task.id == TaskId::BladeDelaminationRepair)
        .ok_or("repair task missing")?;
    task.thresholds.extra.insert(
        "ice_thickness".into(),
        ExtraThresholdBound {
            limit: 1.0,
            warn: Some(0.5),
            direction: ThresholdDirection::Max,
            unit: Some("mm".into()),
            label: Some("Ice layer".into()),
        },
    );
    let forecast_json = serde_json::to_string(&forecast).map_err(|error| error.to_string())?;
    let tasks_json = serde_json::to_string(&tasks).map_err(|error| error.to_string())?;

    for (locale, missing, gaps_note, extra_reading, extra_thresholds) in [
        (
            "en",
            "Data missing · Gusts",
            "Data missing in some forecast hours",
            "Ice layer 2.0 mm",
            "warn ≥ 0.5 mm · limit < 1.0 mm",
        ),
        (
            "de",
            "Daten fehlen · Böen",
            "Daten fehlen in einigen Prognosestunden",
            "Ice layer 2,0 mm",
            "Warnung ≥ 0,5 mm · Grenze < 1,0 mm",
        ),
        (
            "es",
            "Faltan datos · Ráfagas",
            "Faltan datos en algunas horas del pronóstico",
            "Ice layer 2,0 mm",
            "aviso ≥ 0,5 mm · límite < 1,0 mm",
        ),
    ] {
        let entries = vec![
            (
                "hackstem.forecast.v1.hardegsen".into(),
                forecast_json.clone(),
            ),
            ("hackstem.tasks_config.v1".into(), tasks_json.clone()),
        ];
        let mut app = start_windows(locale, entries)?;
        app.press("id:nav-tab-decision")?;
        assert!(app.shows(gaps_note));
        assert!(app.shows("Ice layer"));
        app.press("id:nav-tab-windows")?;
        app.press("id:hour-08")?;
        assert!(
            app.screen()
                .matches(&format!("id:hour-08 >> text:{missing}"))?
        );
        assert!(
            app.shows(extra_reading),
            "missing {extra_reading}: {:?}",
            app.screen().texts()
        );
        assert!(app.screen().matches(&format!(
            "id:hour-hazard-inspector >> text:{extra_thresholds}"
        ))?);
        assert!(
            app.screen()
                .matches(&format!("id:hour-hazard-inspector >> text:{missing}"))?
        );
    }
    Ok(())
}

#[test]
fn hardegsen_repair_separates_go_from_caution_and_explains_the_morning_window() -> Result<(), String>
{
    let site = hackstem_core::config::load_embedded_sites_config()
        .map_err(|error| error.to_string())?
        .find("hardegsen")
        .cloned()
        .ok_or("Hardegsen site is missing")?;
    let mut forecast = FixtureProvider
        .parse_responses(
            &WeatherFetchSpec {
                site,
                from_epoch_ms: 0,
                to_epoch_ms: 0,
                forecast_days: 2,
            },
            &[],
            0,
        )
        .map_err(|error| error.to_string())?;
    for hour in &mut forecast.hours {
        hour.lightning_is_estimated = true;
    }
    let mut app = start_with(
        Environment {
            os: Os::MacOs,
            ..Environment::default()
        },
        vec![(
            "hackstem.forecast.v1.hardegsen".into(),
            serde_json::to_string(&forecast).map_err(|error| error.to_string())?,
        )],
    )?;
    app.wait_for("GO")?;
    assert!(app.shows("Hardegsen Wind Farm"));
    assert!(app.shows("Demo · data from 08:00"));
    assert!(
        app.screen()
            .matches("id:decision-risk-badge >> text:With caution")?
    );
    assert!(app.shows("08:00 – 14:00"));
    assert!(app.shows("Blade delamination repair"));
    assert!(app.shows("Today · planned 08:00–16:00"));
    assert!(app.screen().matches("id:today-timeline")?);
    assert!(app.shows("Offline advisor · no network needed"));
    assert!(!app.shows("Offline Deterministic"));
    assert!(!app.screen().matches("id:guidance-what")?);
    assert_eq!(
        app.screen()
            .accessibility_state("id:explain-toggle-btn")?
            .expanded,
        Some(false)
    );

    app.press("id:explain-toggle-btn")?;
    assert!(app.screen().matches("id:guidance-what")?);
    assert_eq!(
        app.screen()
            .accessibility_state("id:explain-toggle-btn")?
            .expanded,
        Some(true)
    );
    assert!(app.screen().matches("id:guidance-why")?);
    assert!(app.screen().matches("id:guidance-who")?);
    assert!(
        app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("Allow time to reach safety"))
    );
    app.press("id:explain-toggle-btn")?;
    assert_eq!(
        app.screen()
            .accessibility_state("id:explain-toggle-btn")?
            .expanded,
        Some(false)
    );
    app.wait_for_gone("id:guidance-what", Duration::from_secs(2))?;
    Ok(())
}

#[test]
fn afternoon_changes_the_decision_and_morning_restores_it() -> Result<(), String> {
    let mut app = start()?;
    app.press("id:task-context-row")?;
    app.wait_for("id:task-sheet-close-btn")?;
    app.press("id:plan-afternoon-13-18")?;
    assert!(app.screen().selected("id:plan-afternoon-13-18")?);
    app.press("id:task-sheet-close-btn")?;
    app.wait_for_gone("id:task-sheet-close-btn", Duration::from_secs(2))?;
    app.wait_for("WAIT")?;
    assert!(!app.shows("GO"));
    assert!(app.shows("Today · planned 13:00–18:00"));
    assert!(
        app.screen()
            .matches("id:decision-risk-badge >> text:Starts later")?
    );

    app.press("id:task-context-row")?;
    app.wait_for("id:task-sheet-close-btn")?;
    app.press("id:plan-morning-08-12")?;
    assert!(app.screen().selected("id:plan-morning-08-12")?);
    app.press("id:task-sheet-close-btn")?;
    app.wait_for_gone("id:task-sheet-close-btn", Duration::from_secs(2))?;
    app.wait_for("GO")?;
    assert!(app.shows("08:00 – 12:00"));
    Ok(())
}

#[test]
fn task_factors_reflect_recommended_window_without_contradicting_go() -> Result<(), String> {
    let mut app = start()?;
    assert!(app.shows("GO"));
    assert!(app.shows("08:00 – 14:00"));
    assert_eq!(
        app.screen().count("id:task-risk-factors >> text:Unsafe")?,
        0
    );
    assert_eq!(
        app.screen()
            .count("id:task-risk-factors >> text:/Above limit/")?,
        0
    );
    assert!(app.shows("11.6 m/s"));
    assert!(app.shows("9.4 m/s"));
    assert!(
        app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("Finish by 14:00."))
    );
    assert!(!app.screen().matches("id:window-metric-VisibilityMinM")?);
    assert!(!app.screen().matches("id:window-metric-SnowfallCmH")?);
    assert_eq!(
        app.screen()
            .accessibility_state("id:factors-within-limits-row")?
            .expanded,
        Some(false)
    );

    app.press("id:factors-within-limits-row")?;
    app.wait_for("id:window-metric-TemperatureMinC")?;
    assert_eq!(
        app.screen()
            .accessibility_state("id:factors-within-limits-row")?
            .expanded,
        Some(true)
    );
    app.press("id:factors-within-limits-row")?;
    assert_eq!(
        app.screen()
            .accessibility_state("id:factors-within-limits-row")?
            .expanded,
        Some(false)
    );
    app.wait_for_gone("id:window-metric-TemperatureMinC", Duration::from_secs(2))?;

    app.press("id:task-context-row")?;
    app.wait_for("id:task-sheet-close-btn")?;
    app.press("id:plan-morning-08-12")?;
    app.press("id:task-crane_operation")?;
    app.press("id:task-sheet-close-btn")?;
    app.wait_for_gone("id:task-sheet-close-btn", Duration::from_secs(2))?;
    assert!(
        !app.screen()
            .matches("id:window-metric-RelativeHumidityPct")?
    );
    Ok(())
}

#[test]
fn all_six_tasks_remain_selectable_and_role_priorities_reorder_live() -> Result<(), String> {
    let mut app = start()?;
    app.press("id:task-context-row")?;
    app.wait_for("id:task-sheet-close-btn")?;
    for task in TaskId::ALL {
        let selector = format!("id:task-{}", task.slug());
        app.press(&selector)?;
        assert!(app.screen().selected(&selector)?);
    }
    app.press("id:task-sheet-close-btn")?;
    app.wait_for_gone("id:task-sheet-close-btn", Duration::from_secs(2))?;

    app.press("id:open-settings-btn")?;
    app.wait_for("id:settings-close-btn")?;
    app.press("id:role-manager")?;
    assert!(app.screen().selected("id:role-manager")?);
    app.press("id:settings-close-btn")?;
    app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;

    app.press("id:task-context-row")?;
    app.wait_for("id:task-sheet-close-btn")?;
    assert!(app.screen().selected("id:task-site_access")?);
    let task_ids: Vec<_> = app
        .screen()
        .layout_nodes()
        .into_iter()
        .filter_map(|node| node.test_id)
        .filter(|id| {
            TaskId::ALL
                .iter()
                .any(|task| id.as_ref() == format!("task-{}", task.slug()))
        })
        .map(|id| id.to_string())
        .collect();
    assert_eq!(
        &task_ids[..3],
        &[
            "task-site_access",
            "task-major_corrective_maintenance",
            "task-crane_operation"
        ]
    );
    Ok(())
}

#[test]
fn windows_segmented_control_switches_between_24h_list_and_7d_grid() -> Result<(), String> {
    let mut app = start()?;
    app.press("id:nav-tab-windows")?;
    app.wait_for("HOUR BY HOUR")?;
    assert_eq!(
        app.screen()
            .count("role:radiogroup[Forecast range] >> role:radio")?,
        2
    );
    assert!(app.screen().selected("id:windows-seg-24h")?);
    assert!(app.screen().matches("id:hour-vertical-list")?);
    assert!(app.shows("Now"));
    assert!(app.shows("Today"));
    assert!(app.shows("Tomorrow"));

    app.press("id:windows-seg-7d")?;
    app.wait_for("7-DAY OUTLOOK · 6-HOUR BLOCKS")?;
    assert!(app.screen().selected("id:windows-seg-7d")?);
    assert!(!app.screen().selected("id:windows-seg-24h")?);
    assert!(!app.screen().matches("id:hour-vertical-list")?);
    assert!(app.screen().matches("id:daily-schedule-matrix")?);
    assert!(app.screen().matches("id:day-2026-12-09")?);
    app.press("id:day-2026-12-04")?;
    assert!(app.screen().selected("id:day-2026-12-04")?);
    app.press("id:nav-tab-decision")?;
    assert!(app.shows("Tomorrow · planned 08:00–16:00"));
    app.press("id:nav-tab-windows")?;
    app.press("id:windows-seg-24h")?;
    app.wait_for("HOUR BY HOUR")?;
    assert!(!app.screen().matches("id:daily-schedule-matrix")?);
    Ok(())
}

#[test]
fn weekly_plan_renders_priority_order_and_reassigns_work_when_crew_size_changes()
-> Result<(), String> {
    let forecast = manager_forecast(false)?;
    let mut app = start_windows(
        "en",
        vec![("hackstem.forecast.v1.hardegsen".into(), forecast)],
    )?;
    app.press("id:windows-seg-7d")?;
    app.wait_for("id:weekly-plan-card")?;
    app.wait_for("id:weekly-plan-slot-site_access")?;
    app.wait_for("id:weekly-plan-slot-major_corrective_maintenance")?;
    app.wait_for("id:weekly-plan-slot-crane_operation")?;

    assert_eq!(
        app.screen().count("role:radiogroup[Crews] >> role:radio")?,
        3
    );
    assert!(app.screen().matches("id:daily-schedule-matrix")?);
    for task in [
        "site_access",
        "major_corrective_maintenance",
        "crane_operation",
    ] {
        let selector = format!("id:weekly-plan-slot-{task}");
        assert!(app.screen().matches(&selector)?);
        assert!(app.screen().matches(&format!(
            r"{selector} >> text:/[0-9]{{2}}:[0-9]{{2}}–[0-9]{{2}}:[0-9]{{2}}/"
        ))?);
        assert!(
            app.screen()
                .matches(&format!("{selector} >> text:Crew 1"))?
        );
    }
    assert!(
        app.screen()
            .matches("id:weekly-plan-slot-site_access >> text:Critical")?
    );
    assert!(
        app.screen()
            .matches("id:weekly-plan-slot-major_corrective_maintenance >> text:High")?
    );
    assert!(
        app.screen()
            .matches("id:weekly-plan-slot-crane_operation >> text:Medium")?
    );
    assert!(app.screen().layout_nodes().iter().any(|node| {
        node.test_id
            .as_deref()
            .is_some_and(|id| id.starts_with("weekly-plan-day-"))
    }));
    assert!(
        app.screen()
            .matches("id:weekly-plan-day-2026-12-03 >> text:Thu 03")?
    );
    assert!(app.shows("3 scheduled · 1 crew"));

    let nodes = app.screen().layout_nodes();
    let slot_top = |task: &str| {
        nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some(task))
            .map(|node| node.bounds.origin.y.0)
            .ok_or_else(|| format!("Missing rendered row {task}"))
    };
    let critical_top = slot_top("weekly-plan-slot-site_access")?;
    let high_top = slot_top("weekly-plan-slot-major_corrective_maintenance")?;
    let medium_top = slot_top("weekly-plan-slot-crane_operation")?;
    assert!(critical_top <= high_top && high_top <= medium_top);

    app.press("id:weekly-plan-crew-2")?;
    assert!(app.screen().selected("id:weekly-plan-crew-2")?);
    app.wait_for("id:weekly-plan-slot-major_corrective_maintenance >> text:Crew 2")?;
    assert!(app.shows("3 scheduled · 2 crews"));
    Ok(())
}

#[test]
fn weekly_plan_why_opens_a_grounded_copilot_plan_week_card() -> Result<(), String> {
    let forecast = manager_forecast(false)?;
    let mut app = start_windows(
        "en",
        vec![("hackstem.forecast.v1.hardegsen".into(), forecast)],
    )?;
    app.press("id:windows-seg-7d")?;
    app.wait_for("id:weekly-plan-why-btn")?;
    app.press("id:weekly-plan-why-btn")?;
    app.wait_for("id:assistant-conversation")?;
    app.wait_for("id:tool-card-offline_plan_week_1-0")?;
    assert!(app.shows("Weekly crew plan"));
    assert!(app.shows("Scheduled 3 task(s); 0 unscheduled."));
    Ok(())
}

#[test]
fn weekly_plan_shows_weather_blocking_reasons_for_unscheduled_tasks() -> Result<(), String> {
    let forecast = manager_forecast(true)?;
    let mut app = start_windows(
        "en",
        vec![("hackstem.forecast.v1.hardegsen".into(), forecast)],
    )?;
    app.press("id:windows-seg-7d")?;
    app.wait_for("id:weekly-plan-unscheduled")?;
    assert!(
        app.screen()
            .matches("id:weekly-plan-unscheduled-site_access")?
    );
    assert!(app.screen().matches(
        "id:weekly-plan-unscheduled-site_access >> text:/No qualifying weather window/"
    )?);
    assert!(
        app.screen()
            .matches("id:weekly-plan-unscheduled-site_access >> text:/WindSpeedMs/")?
    );
    Ok(())
}

#[test]
fn language_follows_system_by_default_and_manual_settings_override() -> Result<(), String> {
    let mut de_locale_settings = LocaleSettings::default();
    de_locale_settings.languages = Languages::one(Locale::parse("de-DE").expect("de-DE"));
    let mut german_sys = start_with(
        Environment {
            os: Os::MacOs,
            locale_settings: de_locale_settings,
            ..Environment::default()
        },
        Vec::new(),
    )?;
    german_sys.wait_for("FREIGABE")?;
    assert!(german_sys.shows("SICHERES ZEITFENSTER"));

    let mut app = start()?;
    app.wait_for("GO")?;
    app.press("id:open-settings-btn")?;
    app.wait_for("id:settings-close-btn")?;
    assert!(app.screen().selected("id:lang-system")?);
    app.press("id:lang-de")?;
    assert!(app.screen().selected("id:lang-de")?);
    app.press("id:settings-close-btn")?;
    app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
    app.wait_for("FREIGABE")?;
    assert!(
        app.screen()
            .matches("id:decision-risk-badge >> text:Mit Vorsicht")?
    );
    assert!(!app.shows("GO"));

    app.press("id:open-settings-btn")?;
    app.wait_for("id:settings-close-btn")?;
    app.press("id:lang-es")?;
    app.press("id:settings-close-btn")?;
    app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
    app.wait_for("ADELANTE")?;
    assert!(
        app.screen()
            .matches("id:decision-risk-badge >> text:Con precaución")?
    );
    app.press("id:nav-tab-windows")?;
    app.wait_for("HORA A HORA")?;
    app.press("id:open-settings-btn")?;
    app.wait_for("id:settings-close-btn")?;
    app.press("id:lang-en")?;
    app.press("id:settings-close-btn")?;
    app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
    app.wait_for("HOUR BY HOUR")?;
    Ok(())
}

#[test]
fn unsafe_1400_exposes_every_threshold_and_updates_when_another_hour_is_tapped()
-> Result<(), String> {
    let mut app = start()?;
    app.press("id:nav-tab-windows")?;
    app.press("id:hour-14")?;
    app.wait_for("id:hour-hazard-inspector")?;
    assert!(
        app.screen()
            .matches("id:hour-hazard-inspector >> text:/18 %/")?
    );
    assert!(app.screen().selected("id:hour-14")?);
    app.press("id:hour-08")?;
    assert!(
        app.screen()
            .matches("id:hour-hazard-inspector >> text:/6\\.2 m\\/s/")?
    );
    assert!(!app.screen().selected("id:hour-14")?);
    app.press("id:site-picker-btn")?;
    app.wait_for("id:site-north_sea")?;
    app.press("id:site-north_sea")?;
    app.wait_for_gone("id:site-sheet-close-btn", Duration::from_secs(2))?;
    assert!(!app.screen().matches("id:hour-hazard-inspector")?);
    Ok(())
}

#[test]
fn header_opens_site_sheet_and_shows_offline_banner() -> Result<(), String> {
    let mut app = start()?;
    app.press("id:site-picker-btn")?;
    app.wait_for("text:54.45°N, 6.60°E · Europe/Berlin")?;
    app.press("id:site-north_sea")?;
    app.wait_for_gone("id:site-sheet-close-btn", Duration::from_secs(2))?;
    assert!(app.shows("North Sea Offshore"));

    app.press("id:open-settings-btn")?;
    app.wait_for("id:settings-offline-switch")?;
    app.press("id:settings-offline-switch")?;
    app.press("id:settings-close-btn")?;
    app.wait_for_gone("id:settings-close-btn", Duration::from_secs(2))?;
    app.wait_for("id:offline-banner")?;
    assert!(app.shows("Offline · data from 08:00"));
    Ok(())
}

#[test]
fn ios_mount_uses_the_native_tab_bar() -> Result<(), String> {
    let mut app = start_with(
        Environment {
            os: Os::Ios,
            ..Environment::default()
        },
        Vec::new(),
    )?;
    app.wait_for("GO")?;
    assert!(
        app.screen()
            .layout_nodes()
            .iter()
            .any(|node| node.kind == ViewKind::Native)
    );
    assert!(!app.screen().matches("id:nav-tab-windows")?);
    Ok(())
}

#[test]
fn dark_reduced_motion_mount_keeps_the_decision_and_touch_targets_accessible() -> Result<(), String>
{
    let mut app = start_with(
        Environment {
            os: Os::MacOs,
            color_scheme: ColorScheme::Dark,
            reduce_motion: true,
            ..Environment::default()
        },
        Vec::new(),
    )?;
    app.wait_for("GO")?;
    let nodes = app.screen().layout_nodes();
    for id in ["site-picker-btn", "open-settings-btn", "task-context-row"] {
        let node = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some(id))
            .ok_or_else(|| format!("Missing control {id}"))?;
        assert!(
            node.bounds.size.height.0 >= 44.0,
            "{id} height is {}",
            node.bounds.size.height.0
        );
    }
    Ok(())
}
