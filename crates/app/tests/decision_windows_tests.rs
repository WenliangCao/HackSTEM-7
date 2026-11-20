use hackstem_app::state::embedded_translations;
use hackstem_app::ui::theme::embedded_theme_tokens;
use hackstem_core::TaskId;
use hackstem_providers::{WeatherFetchSpec, WeatherProvider, weather::fixture::FixtureProvider};
use nsh_core::{ViewKind, platform::Os};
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
    assert!(app.shows("Hardegsen Wind Farm · 51.65°N, 9.83°E"));
    assert!(
        app.screen()
            .matches("id:decision-risk-badge >> text:CAUTION")?
    );
    assert!(app.shows("08:00 – 14:00"));
    assert!(app.shows("Blade delamination repair"));
    assert!(app.screen().selected("id:task-blade_delamination_repair")?);
    assert!(app.screen().matches("id:estimated-lightning-note")?);
    assert!(app.screen().matches("id:guidance-what")?);
    assert!(app.screen().matches("id:guidance-why")?);
    assert!(app.screen().matches("id:guidance-who")?);
    assert!(app.shows("Offline Deterministic"));
    assert!(
        app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("Allow time to reach safety"))
    );
    assert!(!app.screen().matches("id:stale-cache-note")?);
    Ok(())
}

#[test]
fn afternoon_changes_the_decision_and_morning_restores_it() -> Result<(), String> {
    let mut app = start()?;
    app.press("id:plan-afternoon-13-18")?;
    app.wait_for("DELAY")?;
    assert!(!app.shows("GO"));
    assert!(app.screen().selected("id:plan-afternoon-13-18")?);
    assert!(app.shows("03 Dec 13:00 – 18:00"));
    assert!(app.screen().matches("id:guidance-when-improves")?);
    app.press("id:plan-morning-08-12")?;
    app.wait_for("GO")?;
    assert!(app.shows("08:00 – 12:00"));
    assert!(app.screen().selected("id:plan-morning-08-12")?);
    assert!(!app.screen().matches("id:guidance-when-improves")?);
    Ok(())
}

#[test]
fn task_factors_show_planned_peaks_and_lower_bound_troughs_only() -> Result<(), String> {
    let mut app = start()?;
    assert!(app.shows("Lightning: 32.0% (warn ≥ 2.0%; limit < 5.0%)"));
    assert!(app.shows("Minimum temperature: 8.5 °C (warn ≤ 7.0 °C; limit > 5.0 °C)"));
    assert_eq!(
        app.screen().count("id:task-risk-factors >> text:Unsafe")?,
        5
    );
    assert!(!app.screen().matches("id:planned-metric-VisibilityMinM")?);
    assert!(!app.screen().matches("id:planned-metric-SnowfallCmH")?);
    app.press("id:plan-morning-08-12")?;
    assert!(app.shows("Lightning: 1.8% (warn ≥ 2.0%; limit < 5.0%)"));
    assert_eq!(
        app.screen().count("id:task-risk-factors >> text:Unsafe")?,
        0
    );
    app.press("id:task-crane_operation")?;
    assert!(app.screen().matches("id:planned-metric-VisibilityMinM")?);
    assert!(app.screen().matches("id:planned-metric-SnowfallCmH")?);
    assert!(
        !app.screen()
            .matches("id:planned-metric-RelativeHumidityPct")?
    );
    Ok(())
}

#[test]
fn all_six_tasks_remain_selectable_and_role_priorities_reorder_live() -> Result<(), String> {
    let mut app = start()?;
    for task in TaskId::ALL {
        let selector = format!("id:task-{}", task.slug());
        app.press(&selector)?;
        assert!(app.screen().selected(&selector)?);
    }
    app.press("id:role-manager")?;
    assert!(app.screen().selected("id:role-manager")?);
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
fn role_switch_replaces_the_strip_with_a_calendar_matrix_and_day_selection() -> Result<(), String> {
    let mut app = start()?;
    app.press("id:nav-tab-windows")?;
    app.wait_for("Next 24 Hours Safety Strip")?;
    assert!(app.screen().matches("id:hour-safety-strip")?);
    app.press("id:role-manager")?;
    app.wait_for("7-Day Work Window Matrix")?;
    assert!(!app.screen().matches("id:hour-safety-strip")?);
    assert!(app.screen().matches("id:daily-schedule-matrix")?);
    assert!(
        app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("Blocking hazard: Lightning"))
    );
    assert_eq!(app.screen().count("text:Forecast unavailable")?, 5);
    assert!(app.screen().matches("id:day-2026-12-09")?);
    app.press("id:day-2026-12-04")?;
    assert!(app.screen().selected("id:day-2026-12-04")?);
    assert!(!app.screen().selected("id:day-2026-12-03")?);
    app.press("id:nav-tab-decision")?;
    assert!(app.shows("04 Dec 08:00 – 16:00"));
    assert!(app.screen().selected("id:plan-tomorrow-08-16")?);
    app.press("id:nav-tab-windows")?;
    app.press("id:role-technician")?;
    app.wait_for("Next 24 Hours Safety Strip")?;
    assert!(!app.screen().matches("id:daily-schedule-matrix")?);
    Ok(())
}

#[test]
fn locale_switches_update_decision_labels_without_remounting() -> Result<(), String> {
    let mut app = start()?;
    app.wait_for("GO")?;
    app.press("id:lang-de")?;
    app.wait_for("FREIGABE")?;
    assert!(app.shows("Empfohlenes Zeitfenster"));
    assert!(
        app.screen()
            .matches("id:decision-risk-badge >> text:VORSICHT")?
    );
    assert!(app.screen().selected("id:lang-de")?);
    assert!(!app.shows("GO"));
    app.press("id:lang-es")?;
    app.wait_for("ADELANTE")?;
    assert!(app.shows("Ventana recomendada"));
    assert!(
        app.screen()
            .matches("id:decision-risk-badge >> text:PRECAUCIÓN")?
    );
    assert!(!app.shows("FREIGABE"));
    app.press("id:nav-tab-windows")?;
    app.wait_for("Franja de seguridad 24 horas")?;
    app.press("id:lang-en")?;
    app.wait_for("Next 24 Hours Safety Strip")?;
    assert!(app.screen().selected("id:lang-en")?);
    Ok(())
}

#[test]
fn unsafe_1400_exposes_every_threshold_and_updates_when_another_hour_is_tapped()
-> Result<(), String> {
    let mut app = start()?;
    app.press("id:nav-tab-windows")?;
    app.press("id:hour-14")?;
    app.wait_for("id:hour-hazard-inspector")?;
    assert!(app.shows("2026-12-03 14:00 · Europe/Berlin"));
    assert!(app.shows("Lightning: 18.0% (warn ≥ 2.0%; limit < 5.0%)"));
    assert!(app.screen().matches("id:inspector-status >> text:Unsafe")?);
    assert!(app.screen().selected("id:hour-14")?);
    assert_eq!(
        app.screen()
            .count("id:hour-hazard-inspector >> text:/limit/")?,
        6
    );
    app.press("id:hour-08")?;
    assert!(app.shows("2026-12-03 08:00 · Europe/Berlin"));
    assert!(app.shows("Lightning: 1.0% (warn ≥ 2.0%; limit < 5.0%)"));
    assert!(
        app.screen()
            .matches("id:inspector-status >> text:Suitable")?
    );
    assert!(!app.screen().selected("id:hour-14")?);
    app.press("id:site-cycle-btn")?;
    assert!(!app.screen().matches("id:hour-hazard-inspector")?);
    Ok(())
}

#[test]
fn header_cycles_sites_refreshes_and_toggles_cached_offline() -> Result<(), String> {
    let mut app = start()?;
    app.press("id:site-cycle-btn")?;
    assert!(app.shows("North Sea Offshore · 54.45°N, 6.60°E"));
    app.press("id:site-cycle-btn")?;
    assert!(app.shows("Zaragoza Wind Park · 41.65°N, 0.88°W"));
    app.press("id:site-cycle-btn")?;
    assert!(app.shows("Hardegsen Wind Farm · 51.65°N, 9.83°E"));
    app.press("id:net-status-pill")?;
    assert!(app.shows("Cached Offline"));
    assert!(app.screen().matches("id:status-notice")?);
    app.press("id:refresh-btn")?;
    assert!(app.shows("Offline mode: showing cached forecast (no network call)"));
    app.press("id:net-status-pill")?;
    assert!(app.shows("Online"));
    assert!(!app.screen().matches("id:status-notice")?);
    app.press("id:refresh-btn")?;
    app.wait_for("GO")?;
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
    app.press("id:lang-de")?;
    app.wait_for("FREIGABE")?;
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
    for id in [
        "site-cycle-btn",
        "open-settings-btn",
        "refresh-btn",
        "role-technician",
        "role-manager",
        "lang-en",
        "lang-de",
        "lang-es",
    ] {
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
    app.press("id:plan-afternoon-13-18")?;
    app.wait_for("DELAY")?;
    Ok(())
}
