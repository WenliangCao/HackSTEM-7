use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use hackstem_core::config::{decode_base64_flexible, parse_mwe_config, parse_tasks_config};
use hackstem_devtools::mwe_mock::{Fault, MockConfig, MockServerHandle, ResponseShape, TimeFormat};
use hackstem_devtools::mwe_probe::{probe_payload, request};
use hackstem_devtools::thresholds_import::import_text;
use serde_json::{Value, json};

fn post(server: &MockServerHandle, variables: Value) -> Result<Vec<u8>, String> {
    request(
        &server.endpoint(),
        &json!({"from":0,"to":4102444800000_i64,"coordinates":[{"lat":51.65,"lon":9.83}],"variables":variables}),
        "",
        "",
    )
}

#[test]
fn mock_serves_all_shapes_and_time_encodings() {
    for (shape, expected_shape) in [
        (ResponseShape::Rows, "rows"),
        (ResponseShape::Columns, "columns"),
        (ResponseShape::Nested, "nested"),
        (ResponseShape::Csv, "csv"),
    ] {
        for (format, expected_time) in [
            (TimeFormat::EpochMs, "epoch_ms"),
            (TimeFormat::EpochS, "epoch_s"),
            (TimeFormat::Iso, "iso"),
            (TimeFormat::IsoOffset, "iso_offset"),
        ] {
            let config = MockConfig {
                shape,
                time_format: format,
                ..MockConfig::default()
            };
            let server = MockServerHandle::spawn(config).unwrap();
            let response = post(&server, json!([])).unwrap();
            let report = probe_payload(&response, &server.endpoint(), "", "").unwrap();
            assert_eq!(report.shape, expected_shape);
            assert_eq!(report.time_format, expected_time);
            assert!(report.hour_count > 10);
            assert!(
                report
                    .variables
                    .iter()
                    .any(|variable| variable.id == "ws100")
            );
        }
    }
}

#[test]
fn mock_filters_numeric_ids_supports_coordinates_and_alternate_units() {
    let config = MockConfig {
        shape: ResponseShape::Nested,
        numeric_ids: true,
        wind_unit: "km/h".into(),
        temp_unit: "K".into(),
        lightning_unit: "0-1".into(),
        precip_interval_hours: 3.0,
        ..MockConfig::default()
    };
    let server = MockServerHandle::spawn(config).unwrap();
    let body = json!({"coordinates":[{"lat":51.65,"lon":9.83},{"lat":54.45,"lon":6.6}],"variables":[101,105,103,104]});
    let response = post(&server, body["variables"].clone()).unwrap();
    let parsed: Value = serde_json::from_slice(&response).unwrap();
    assert_eq!(parsed["locations"].as_array().unwrap().len(), 1);
    assert_eq!(
        parsed["locations"][0]["data"][0].as_object().unwrap().len(),
        5
    );
    let first = &parsed["locations"][0]["data"][0];
    assert!(first["101"].as_f64().unwrap() > 20.0);
    assert!(first["105"].as_f64().unwrap() > 273.0);
    assert!(first["103"].as_f64().unwrap() <= 1.0);
    assert_eq!(first["104"].as_f64().unwrap(), 0.0);
    assert!((parsed["locations"][0]["data"][8]["104"].as_f64().unwrap() - 7.2).abs() < 1e-9);

    let full_body =
        json!({"coordinates":[{"lat":51.65,"lon":9.83},{"lat":54.45,"lon":6.6}],"variables":[]});
    let response = request(&server.endpoint(), &full_body, "", "").unwrap();
    let parsed: Value = serde_json::from_slice(&response).unwrap();
    assert_eq!(parsed["locations"].as_array().unwrap().len(), 2);
}

#[test]
fn mock_auth_and_fault_injections() {
    let auth = MockConfig {
        auth_header: "X-Token".into(),
        auth_value: "secret".into(),
        ..MockConfig::default()
    };
    let server = MockServerHandle::spawn(auth).unwrap();
    let body = json!({"variables":[]});
    assert!(request(&server.endpoint(), &body, "", "").is_err());
    assert!(request(&server.endpoint(), &body, "X-Token", "secret").is_ok());

    for (fault, expected) in [(Fault::Unauthorized, "401"), (Fault::Internal, "500")] {
        let server = MockServerHandle::spawn(MockConfig {
            fault,
            ..MockConfig::default()
        })
        .unwrap();
        assert!(
            request(&server.endpoint(), &body, "", "")
                .unwrap_err()
                .contains(expected)
        );
    }
    let timeout_server = MockServerHandle::spawn(MockConfig {
        fault: Fault::Timeout,
        timeout_delay_ms: 150,
        ..MockConfig::default()
    })
    .unwrap();
    let started = Instant::now();
    assert!(request(&timeout_server.endpoint(), &body, "", "").is_ok());
    assert!(started.elapsed() >= Duration::from_millis(140));

    let missing_hour = MockServerHandle::spawn(MockConfig {
        fault: Fault::MissingHour,
        ..MockConfig::default()
    })
    .unwrap();
    let response = post(&missing_hour, json!([])).unwrap();
    let rows: Value = serde_json::from_slice(&response).unwrap();
    assert!(rows["data"][3]["ws100"].is_null());
    assert!(rows["data"][3]["t2m"].is_null());

    let missing_var = MockServerHandle::spawn(MockConfig {
        fault: Fault::MissingVar,
        ..MockConfig::default()
    })
    .unwrap();
    let response = post(&missing_var, json!([])).unwrap();
    let rows: Value = serde_json::from_slice(&response).unwrap();
    assert!(rows["data"][0].get("rh2m").is_none());

    let short = MockServerHandle::spawn(MockConfig {
        fault: Fault::ShortHorizon,
        ..MockConfig::default()
    })
    .unwrap();
    let report =
        probe_payload(&post(&short, json!([])).unwrap(), &short.endpoint(), "", "").unwrap();
    assert_eq!(report.hour_count, 6);
}

#[test]
fn mock_health_endpoint_and_csv_missing_hour_are_supported() {
    let server = MockServerHandle::spawn(MockConfig {
        shape: ResponseShape::Csv,
        fault: Fault::MissingHour,
        ..MockConfig::default()
    })
    .unwrap();
    let mut stream = TcpStream::connect(server.addr()).unwrap();
    stream
        .write_all(
            format!(
                "GET /health HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
                server.addr()
            )
            .as_bytes(),
        )
        .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let response = String::from_utf8(response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK"));
    assert!(response.contains("{\"status\":\"ok\"}"));

    let response = post(&server, json!([])).unwrap();
    let csv = String::from_utf8(response).unwrap();
    let missing_hour = csv.lines().nth(4).unwrap();
    assert!(missing_hour.split(',').any(|cell| cell.is_empty()));
}

#[test]
fn probe_produces_roundtrippable_mwe_config_and_deeplink() {
    for shape in [
        ResponseShape::Rows,
        ResponseShape::Columns,
        ResponseShape::Nested,
        ResponseShape::Csv,
    ] {
        let config = MockConfig {
            shape,
            time_format: TimeFormat::EpochS,
            numeric_ids: true,
            wind_unit: "km/h".into(),
            temp_unit: "K".into(),
            lightning_unit: "0-1".into(),
            ..MockConfig::default()
        };
        let server = MockServerHandle::spawn(config).unwrap();
        let response = post(&server, json!([])).unwrap();
        let report = probe_payload(
            &response,
            &server.endpoint(),
            "Authorization",
            "Bearer demo",
        )
        .unwrap();
        assert!(report.toml.contains("[my_weather_energy.variables]"));
        let parsed = parse_mwe_config(&report.toml).unwrap();
        assert_eq!(parsed.endpoint, server.endpoint());
        assert_eq!(parsed.time_unit, "epoch_s");
        assert_eq!(parsed.variables.wind_speed_ms, "101");
        assert_eq!(parsed.units.wind, "km/h");
        assert_eq!(parsed.units.temperature, "K");
        assert_eq!(parsed.units.lightning, "0-1");
        assert_eq!(
            parsed.variables.extra.get("icing_idx"),
            Some(&"201".to_owned())
        );
        let encoded = report.deeplink.split("mwe=").nth(1).unwrap();
        assert_eq!(
            decode_base64_flexible(encoded).unwrap(),
            report.toml.as_bytes()
        );
        assert_eq!(
            report.shape,
            match shape {
                ResponseShape::Rows => "rows",
                ResponseShape::Columns => "columns",
                ResponseShape::Nested => "nested",
                ResponseShape::Csv => "csv",
            }
        );
    }
}

#[test]
fn thresholds_imports_csv_and_json_with_extras_and_conversions() {
    let csv = "id,name,role,priority,min_consecutive_hours,wind_unit,temp_unit,wind_speed_ms_limit,wind_speed_ms_warn,temperature_min_c_limit,temperature_min_c_warn,extra.icing_idx.limit,extra.icing_idx.warn,extra.icing_idx.direction,extra.icing_idx.unit,rationale.wind_speed_ms\ncrane_operation,Crane operation,manager,high,4,km/h,K,36,30,268.15,270.15,0.8,0.5,max,index,Keep crane lifts conservative\n";
    let result = import_text(csv, false).unwrap();
    let config = parse_tasks_config(&result.toml).unwrap();
    assert_eq!(config.tasks[0].id.slug(), "crane_operation");
    assert_eq!(
        config.tasks[0].thresholds.wind_speed_ms.unwrap().limit,
        10.0
    );
    assert_eq!(
        config.tasks[0].thresholds.temperature_min_c.unwrap().limit,
        -5.0
    );
    assert_eq!(
        config.tasks[0].thresholds.extra["icing_idx"]
            .unit
            .as_deref(),
        Some("index")
    );
    assert_eq!(
        config.tasks[0].rationales["wind_speed_ms"],
        "Keep crane lifts conservative"
    );

    let json = r#"{"tasks":[{"id":"wave_monitoring","name":"Wave monitoring","role":"technician","priority":"medium","min_consecutive_hours":2,"extra":{"wave_h":{"limit":2.0,"warn":1.5,"direction":"max","unit":"m","label":"Wave height"}},"rationale.wave_h":"Pause transfers in high waves"}]}"#;
    let result = import_text(json, true).unwrap();
    let config = parse_tasks_config(&result.toml).unwrap();
    assert!(config.tasks[0].id.is_custom());
    assert_eq!(config.tasks[0].thresholds.extra["wave_h"].limit, 2.0);
    assert_eq!(
        config.tasks[0].rationales["wave_h"],
        "Pause transfers in high waves"
    );
    let encoded = result.deeplink.split("tasks=").nth(1).unwrap();
    assert_eq!(
        decode_base64_flexible(encoded).unwrap(),
        result.toml.as_bytes()
    );
}

#[test]
fn thresholds_import_rejects_invalid_ids_roles_units_order_and_hours() {
    let input = |id: &str, role: &str, wind_unit: &str, hours: &str, limit: &str, warn: &str| {
        format!(
            "id,role,priority,min_consecutive_hours,wind_unit,wind_speed_ms_limit,wind_speed_ms_warn\n{id},{role},high,{hours},{wind_unit},{limit},{warn}\n"
        )
    };
    for invalid in [
        input("not Snake", "manager", "m/s", "4", "10", "8"),
        input("task", "operator", "m/s", "4", "10", "8"),
        input("task", "manager", "mph", "4", "10", "8"),
        input("task", "manager", "m/s", "25", "10", "8"),
        input("task", "manager", "m/s", "4", "10", "12"),
        "id,role,priority\ntask,manager,high\ntask,technician,medium\n".into(),
    ] {
        assert!(import_text(&invalid, false).is_err(), "accepted {invalid}");
    }
}

#[test]
fn mock_config_can_override_ids() {
    let config = MockConfig {
        variable_ids: BTreeMap::from([("wind_speed_ms".into(), "custom-wind".into())]),
        ..MockConfig::default()
    };
    assert_eq!(config.variable_id("wind_speed_ms"), "custom-wind");
}
