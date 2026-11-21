use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;

use chrono::{Duration, NaiveDateTime};
use hackstem_core::config::{
    decode_base64_flexible, load_embedded_providers_config, load_embedded_sites_config,
    load_embedded_tasks_config, parse_mwe_config, parse_tasks_config,
};
use hackstem_core::{
    Action, EvalOptions, PlannedPeriod, Role, TaskId, evaluator,
};
use hackstem_devtools::mwe_mock::{Fault, MockConfig, MockServerHandle, ResponseShape, TimeFormat};
use hackstem_devtools::mwe_probe;
use hackstem_devtools::thresholds_import;
use hackstem_providers::weather::fixture::FixtureProvider;
use hackstem_providers::weather::my_weather_energy::MyWeatherEnergyProvider;
use hackstem_providers::{HttpResponse, ProviderError, WeatherFetchSpec, WeatherProvider};

fn hardegsen_spec() -> WeatherFetchSpec {
    let sites = load_embedded_sites_config().expect("sites.toml");
    let site = sites.find("hardegsen").expect("hardegsen").clone();
    WeatherFetchSpec {
        site,
        from_epoch_ms: 1_796_274_000_000,
        to_epoch_ms: 1_796_886_000_000,
        forecast_days: 7,
    }
}

fn post_provider_request(provider: &MyWeatherEnergyProvider, spec: &WeatherFetchSpec) -> HttpResponse {
    let requests = provider.build_requests(spec).expect("build MWE request");
    let req = &requests[0];
    let url = req.url.strip_prefix("http://").expect("http endpoint");
    let (authority, path) = url
        .split_once('/')
        .map(|(host, path)| (host, format!("/{path}")))
        .unwrap_or((url, "/".into()));
    let payload = req.body.as_deref().unwrap_or(&[]);
    let mut stream = TcpStream::connect(authority).expect("connect to mwe-mock");
    let mut raw_req = format!(
        "POST {path} HTTP/1.1\r\nHost: {authority}\r\nContent-Length: {}\r\nConnection: close\r\n",
        payload.len()
    );
    for (name, value) in &req.headers {
        raw_req.push_str(&format!("{name}: {value}\r\n"));
    }
    raw_req.push_str("\r\n");
    stream.write_all(raw_req.as_bytes()).expect("write headers");
    stream.write_all(payload).expect("write body");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("read response");
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("HTTP separator")
        + 4;
    let status_line = std::str::from_utf8(&response[..split])
        .expect("utf8 headers")
        .lines()
        .next()
        .expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("u16 status");
    HttpResponse {
        status,
        body: response[split..].to_vec(),
    }
}

#[test]
fn mwe_mock_all_shapes_match_fixture_evaluation_exactly() {
    let spec = hardegsen_spec();
    let tasks = load_embedded_tasks_config().expect("tasks.toml");
    let task = tasks
        .find(TaskId::BladeDelaminationRepair)
        .expect("blade repair");
    let baseline_forecast = FixtureProvider
        .parse_responses(&spec, &[], 0)
        .expect("fixture");
    let planned = PlannedPeriod {
        start: NaiveDateTime::parse_from_str("2026-12-03T08:00:00", "%Y-%m-%dT%H:%M:%S")
            .expect("start"),
        end: NaiveDateTime::parse_from_str("2026-12-03T16:00:00", "%Y-%m-%dT%H:%M:%S")
            .expect("end"),
    };
    let eval_opts = EvalOptions::new(baseline_forecast.fetched_at_epoch_ms);
    let baseline_report = evaluator::evaluate(
        &baseline_forecast,
        Role::SiteTechnician,
        task,
        planned,
        eval_opts,
    );

    let embedded_mwe = load_embedded_providers_config()
        .expect("providers.toml")
        .my_weather_energy;

    for (shape, time_format) in [
        (ResponseShape::Rows, TimeFormat::EpochMs),
        (ResponseShape::Columns, TimeFormat::EpochS),
        (ResponseShape::Nested, TimeFormat::Iso),
        (ResponseShape::Csv, TimeFormat::IsoOffset),
    ] {
        let cfg = MockConfig {
            bind: "127.0.0.1:0".into(),
            shape,
            time_format,
            ..MockConfig::default()
        };
        let server = MockServerHandle::spawn(cfg).expect("spawn mock");
        let mut mwe_cfg = embedded_mwe.clone();
        mwe_cfg.endpoint = server.endpoint();
        mwe_cfg.time_unit = match time_format {
            TimeFormat::EpochS => "epoch_s".into(),
            _ => "epoch_ms".into(),
        };
        let provider = MyWeatherEnergyProvider::new(mwe_cfg);
        let response = post_provider_request(&provider, &spec);
        let forecast = provider
            .parse_responses(&spec, &[response], baseline_forecast.fetched_at_epoch_ms)
            .unwrap_or_else(|e| panic!("shape {shape:?} failed: {e}"));
        let report =
            evaluator::evaluate(&forecast, Role::SiteTechnician, task, planned, eval_opts);
        assert_eq!(report.action, baseline_report.action, "shape={shape:?}");
        assert_eq!(
            report.risk_level, baseline_report.risk_level,
            "shape={shape:?}"
        );
        assert_eq!(
            report.recommended_window, baseline_report.recommended_window,
            "shape={shape:?}"
        );
        assert_eq!(
            report.primary_hazards, baseline_report.primary_hazards,
            "shape={shape:?}"
        );
        assert!(!report.has_data_gaps, "shape={shape:?}");
    }
}

#[test]
fn mwe_mock_fault_injections_behave_safely_in_adapter_and_evaluator() {
    let spec = hardegsen_spec();
    let tasks = load_embedded_tasks_config().expect("tasks.toml");
    let task = tasks
        .find(TaskId::BladeDelaminationRepair)
        .expect("blade repair");
    let embedded_mwe = load_embedded_providers_config()
        .expect("providers.toml")
        .my_weather_energy;

    for (fault, expected_status) in [(Fault::Unauthorized, 401), (Fault::Internal, 500)] {
        let server = MockServerHandle::spawn(MockConfig {
            bind: "127.0.0.1:0".into(),
            fault,
            ..MockConfig::default()
        })
        .expect("spawn mock");
        let mut mwe_cfg = embedded_mwe.clone();
        mwe_cfg.endpoint = server.endpoint();
        let provider = MyWeatherEnergyProvider::new(mwe_cfg);
        let response = post_provider_request(&provider, &spec);
        assert!(matches!(
            provider.parse_responses(&spec, &[response], 1_796_281_200_000),
            Err(ProviderError::HttpStatus { status, .. }) if status == expected_status
        ));
    }

    let server = MockServerHandle::spawn(MockConfig {
        bind: "127.0.0.1:0".into(),
        fault: Fault::MissingHour,
        ..MockConfig::default()
    })
    .expect("spawn missing_hour mock");
    let mut mwe_cfg = embedded_mwe.clone();
    mwe_cfg.endpoint = server.endpoint();
    let provider = MyWeatherEnergyProvider::new(mwe_cfg);
    let response = post_provider_request(&provider, &spec);
    let forecast = provider
        .parse_responses(&spec, &[response], 1_796_281_200_000)
        .expect("missing hour should parse as data gap");
    assert!(forecast.hours.iter().any(|h| !h.missing_fields.is_empty()));
    let planned = PlannedPeriod {
        start: forecast.hours[0].local_time,
        end: forecast.hours[0].local_time + Duration::hours(8),
    };
    let report = evaluator::evaluate(
        &forecast,
        Role::SiteTechnician,
        task,
        planned,
        EvalOptions::new(1_796_281_200_000),
    );
    assert!(report.has_data_gaps);
    assert!(report.hourly.iter().any(|h| !h.missing_data.is_empty() && !h.suitable));
}

#[test]
fn day_of_rehearsal_1_surprise_nested_alt_units_and_custom_csv_thresholds() {
    let mut surprise_vars = BTreeMap::new();
    surprise_vars.insert("wind_speed_ms".into(), "wind_spd_kmh".into());
    surprise_vars.insert("wind_gust_ms".into(), "wind_gust_kmh".into());
    surprise_vars.insert("lightning_probability_pct".into(), "lightning_prob".into());
    surprise_vars.insert("precipitation_mm_h".into(), "precip_mm".into());
    surprise_vars.insert("temperature_2m_c".into(), "temp_kelvin".into());
    surprise_vars.insert("relative_humidity_pct".into(), "rel_hum".into());
    surprise_vars.insert("visibility_m".into(), "vis_m".into());
    surprise_vars.insert("snowfall_cm_h".into(), "snow_cm".into());
    surprise_vars.insert("icing_idx".into(), "icing_idx".into());

    let server = MockServerHandle::spawn(MockConfig {
        bind: "127.0.0.1:0".into(),
        shape: ResponseShape::Nested,
        time_format: TimeFormat::EpochS,
        timestamp_field: "ts".into(),
        wind_unit: "km/h".into(),
        temp_unit: "K".into(),
        lightning_unit: "0-1".into(),
        auth_header: "X-HackSTEM-Key".into(),
        auth_value: "day-of-secret-1".into(),
        variable_ids: surprise_vars,
        ..MockConfig::default()
    })
    .expect("spawn rehearsal 1 mock");

    let spec = hardegsen_spec();
    let probe = mwe_probe::probe(
        &server.endpoint(),
        "X-HackSTEM-Key",
        "day-of-secret-1",
        spec.site.lat,
        spec.site.lon,
        7,
    )
    .expect("mwe-probe rehearsal 1");
    assert_eq!(probe.shape, "nested");
    assert_eq!(probe.timestamp_field, "ts");
    assert_eq!(probe.time_format, "epoch_s");

    let encoded_mwe = probe
        .deeplink
        .strip_prefix("fieldsafety://config?mwe=")
        .expect("mwe deeplink prefix");
    let mwe_toml = String::from_utf8(decode_base64_flexible(encoded_mwe).expect("b64"))
        .expect("utf8 toml");
    let mwe_cfg = parse_mwe_config(&mwe_toml).expect("parse probed MWE TOML");
    assert_eq!(mwe_cfg.units.wind, "km/h");
    assert_eq!(mwe_cfg.units.temperature, "K");
    assert_eq!(mwe_cfg.units.lightning, "0-1");

    let csv_table = "\
id,name,role,priority,min_consecutive_hours,working_start_hour,working_end_hour,wind_unit,temp_unit,wind_speed_ms_limit,wind_speed_ms_warn,wind_gust_ms_limit,wind_gust_ms_warn,lightning_probability_pct_limit,lightning_probability_pct_warn,precipitation_mm_h_limit,precipitation_mm_h_warn,temperature_min_c_limit,temperature_min_c_warn,extra.icing_idx.limit,extra.icing_idx.warn,extra.icing_idx.direction,extra.icing_idx.unit,extra.icing_idx.label
offshore_blade_coat,Offshore Blade Coating,technician,critical,3,6,20,km/h,C,36,30.6,43.2,37.8,5,2,1,0.5,5,7,0.5,0.3,max,idx,Icing Index
";
    let imported = thresholds_import::import_text(csv_table, false).expect("import CSV");
    let encoded_tasks = imported
        .deeplink
        .strip_prefix("fieldsafety://config?tasks=")
        .expect("tasks deeplink");
    let tasks_toml = String::from_utf8(decode_base64_flexible(encoded_tasks).expect("b64"))
        .expect("utf8 tasks toml");
    let tasks_cfg = parse_tasks_config(&tasks_toml).expect("parse imported tasks");
    let custom_task = tasks_cfg
        .find_by_slug("offshore_blade_coat")
        .expect("custom task present");
    assert!(custom_task.thresholds.extra.contains_key("icing_idx"));

    let provider = MyWeatherEnergyProvider::new(mwe_cfg);
    let response = post_provider_request(&provider, &spec);
    let forecast = provider
        .parse_responses(&spec, &[response], 1_796_281_200_000)
        .expect("parse rehearsal 1 forecast");
    let planned = PlannedPeriod {
        start: NaiveDateTime::parse_from_str("2026-12-03T08:00:00", "%Y-%m-%dT%H:%M:%S")
            .expect("start"),
        end: NaiveDateTime::parse_from_str("2026-12-03T16:00:00", "%Y-%m-%dT%H:%M:%S")
            .expect("end"),
    };
    let report = evaluator::evaluate(
        &forecast,
        Role::SiteTechnician,
        custom_task,
        planned,
        EvalOptions::new(1_796_281_200_000),
    );
    assert_eq!(report.action, Action::Go);
    assert_eq!(report.task, TaskId::Custom("offshore_blade_coat".into()));
    assert!(report.hourly.iter().all(|h| !h.extra_checks.is_empty()));
}

#[test]
fn day_of_rehearsal_2_surprise_csv_3h_precip_missing_hour_and_json_thresholds() {
    let server = MockServerHandle::spawn(MockConfig {
        bind: "127.0.0.1:0".into(),
        shape: ResponseShape::Csv,
        time_format: TimeFormat::IsoOffset,
        precip_interval_hours: 3.0,
        fault: Fault::MissingHour,
        ..MockConfig::default()
    })
    .expect("spawn rehearsal 2 mock");

    let spec = hardegsen_spec();
    let probe = mwe_probe::probe(
        &server.endpoint(),
        "",
        "",
        spec.site.lat,
        spec.site.lon,
        7,
    )
    .expect("mwe-probe rehearsal 2");
    assert_eq!(probe.shape, "csv");
    assert_eq!(probe.time_format, "iso_offset");

    let mut mwe_cfg = parse_mwe_config(&probe.toml).expect("parse probed CSV MWE TOML");
    mwe_cfg.units.precipitation = "mm".into();
    mwe_cfg.units.precipitation_interval_hours = 3.0;

    let json_table = r#"{
        "tasks": [{
            "id": "jackup_transfer",
            "name": "Jack-up Vessel Transfer",
            "role": "site_manager",
            "priority": "critical",
            "min_consecutive_hours": 2,
            "thresholds": {
                "wind_speed_ms": {"limit": 12.0, "warn": 10.0},
                "wind_gust_ms": {"limit": 15.0, "warn": 13.0},
                "lightning_probability_pct": {"limit": 5.0, "warn": 2.0},
                "extra": {
                    "wave_h": {"limit": 1.8, "warn": 1.4, "direction": "max", "unit": "m", "label": "Wave height"}
                }
            }
        }]
    }"#;
    let imported = thresholds_import::import_text(json_table, true).expect("import JSON");
    let tasks_cfg = parse_tasks_config(&imported.toml).expect("parse imported JSON tasks");
    let task = tasks_cfg
        .find_by_slug("jackup_transfer")
        .expect("jackup task");

    let provider = MyWeatherEnergyProvider::new(mwe_cfg);
    let response = post_provider_request(&provider, &spec);
    let forecast = provider
        .parse_responses(&spec, &[response], 1_796_281_200_000)
        .expect("parse rehearsal 2 forecast");
    let planned = PlannedPeriod {
        start: NaiveDateTime::parse_from_str("2026-12-03T08:00:00", "%Y-%m-%dT%H:%M:%S")
            .expect("start"),
        end: NaiveDateTime::parse_from_str("2026-12-03T16:00:00", "%Y-%m-%dT%H:%M:%S")
            .expect("end"),
    };
    let report = evaluator::evaluate(
        &forecast,
        Role::SiteManager,
        task,
        planned,
        EvalOptions::new(1_796_281_200_000),
    );
    assert!(report.has_data_gaps);
    assert!(report.hourly.iter().any(|h| !h.extra_checks.is_empty()));
}
