use chrono::Timelike;
use hackstem_core::config::{
    load_embedded_providers_config, load_embedded_sites_config, load_embedded_tasks_config,
    parse_mwe_config,
};
use hackstem_core::evaluator::evaluate_hour;
use hackstem_core::{
    ExtraThresholdBound, LpiBreakpoint, MyWeatherEnergyConfig, MyWeatherEnergyVariables, TaskId,
    TaskThresholds, ThresholdBound, ThresholdDirection,
};
use hackstem_providers::weather::fixture::{EMBEDDED_HARDEGSEN_FIXTURE, FixtureProvider};
use hackstem_providers::weather::my_weather_energy::MyWeatherEnergyProvider;
use hackstem_providers::weather::open_meteo::{
    OpenMeteoProvider, estimate_lightning_from_wmo_cape, map_lpi_to_probability,
};
use hackstem_providers::{
    HttpMethod, HttpResponse, ProviderError, WeatherFetchSpec, WeatherProvider,
};
use serde_json::{Value, json};

const OPEN_METEO_FORECAST: &str = r#"{
    "latitude": 51.65,
    "longitude": 9.83,
    "timezone": "Europe/Berlin",
    "utc_offset_seconds": 3600,
    "hourly": {
        "time": ["2026-12-03T08:00", "2026-12-03T09:00:00", "2026-12-03T14:00", "2026-12-05T14:00"],
        "wind_speed_10m": [6.2, 6.5, 11.5, 8.0],
        "wind_gusts_10m": [8.0, 8.4, 14.8, 10.0],
        "precipitation": [0.0, 0.1, 2.4, 0.5],
        "temperature_2m": [8.5, 9.2, 9.6, 7.0],
        "relative_humidity_2m": [80.0, 78.0, 93.0, 85.0],
        "visibility": [12000.0, null, 4000.0, 8000.0],
        "snowfall": [0.0, null, 0.2, 0.0],
        "weather_code": [0, 95, 99, 96],
        "cape": [300.0, 1500.0, 2500.0, 750.0]
    }
}"#;

const ICON_D2_FORECAST: &str = r#"{
    "utc_offset_seconds": 3600,
    "hourly": {
        "time": ["2026-12-03T09:00", "2026-12-03T08:00", "2026-12-03T14:00"],
        "lightning_potential": [8.0, 0.5, null]
    }
}"#;

fn spec() -> WeatherFetchSpec {
    WeatherFetchSpec {
        site: load_embedded_sites_config()
            .expect("embedded sites")
            .find("hardegsen")
            .expect("Hardegsen site")
            .clone(),
        from_epoch_ms: 1_796_281_200_000,
        to_epoch_ms: 1_796_886_000_000,
        forecast_days: 7,
    }
}

fn open_meteo() -> OpenMeteoProvider {
    OpenMeteoProvider::new(
        load_embedded_providers_config()
            .expect("providers")
            .open_meteo,
    )
}

fn response(text: &str) -> HttpResponse {
    HttpResponse {
        status: 200,
        body: text.as_bytes().to_vec(),
    }
}

fn json_response(payload: &Value) -> HttpResponse {
    response(&payload.to_string())
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

fn query_parameter<'a>(url: &'a str, name: &str) -> &'a str {
    url.split_once('?')
        .expect("URL query")
        .1
        .split('&')
        .filter_map(|parameter| parameter.split_once('='))
        .find(|(key, _)| *key == name)
        .expect("query parameter")
        .1
}

fn mwe_config() -> MyWeatherEnergyConfig {
    let mut config = load_embedded_providers_config()
        .expect("providers")
        .my_weather_energy;
    config.endpoint = "https://weather.example.invalid/forecast".into();
    config.auth_header = "x-api-key".into();
    config.auth_value = "test-token".into();
    config.variables = MyWeatherEnergyVariables {
        wind_speed_ms: "wind".into(),
        wind_gust_ms: "gust".into(),
        lightning_probability_pct: "lightning".into(),
        precipitation_mm_h: "rain".into(),
        temperature_2m_c: "temperature".into(),
        relative_humidity_pct: "humidity".into(),
        visibility_m: "visibility".into(),
        snowfall_cm_h: "snow".into(),
        extra: std::collections::BTreeMap::new(),
    };
    config
}

fn mwe_columns() -> Value {
    json!({
        "utc_offset_seconds": 3600,
        "timestamps": [1_796_281_200_000_i64, 1_796_284_800_000_i64],
        "variables": {
            "wind": [36.0, 18.0],
            "gust": [54.0, 36.0],
            "lightning": [2.0, 0.0],
            "rain": [0.1, 0.0],
            "temperature": [8.5, 9.2],
            "humidity": [80.0, 78.0],
            "visibility": [12000.0, null],
            "snow": [0.0, null]
        }
    })
}

fn mwe_row() -> Value {
    json!({
        "timestamp": "2026-12-03T08:00:00+01:00",
        "wind": 36.0,
        "gust": 54.0,
        "lightning": 2.0,
        "rain": 0.1,
        "temperature": 8.5,
        "humidity": 80.0,
        "visibility": 12000.0,
        "snow": 0.0
    })
}

#[test]
fn lpi_mapping_covers_boundaries_and_interpolates_each_band() {
    let breakpoints = open_meteo().config.lpi_breakpoints;
    for (lpi, expected) in [
        (f64::NEG_INFINITY, 0.0),
        (-1.0, 0.0),
        (0.0, 0.0),
        (f64::MIN_POSITIVE, 1.0),
        (0.5, 2.5),
        (1.0, 4.0),
        (2.0, 10.0),
        (3.0, 15.0),
        (5.5, 25.0),
        (8.0, 35.0),
        (11.5, 47.5),
        (15.0, 60.0),
        (22.5, 72.5),
        (30.0, 85.0),
        (40.0, 90.0),
        (50.0, 95.0),
        (60.0, 95.0),
        (100.0, 95.0),
        (f64::INFINITY, 95.0),
        (f64::NAN, 0.0),
    ] {
        assert_close(map_lpi_to_probability(lpi, &breakpoints), expected);
    }
    assert!(map_lpi_to_probability(1.000001, &breakpoints) >= 5.0);
    let mut previous = 0.0;
    for step in 0..=10_000 {
        let probability = map_lpi_to_probability(f64::from(step) / 100.0, &breakpoints);
        assert!(probability >= previous && probability <= 95.0);
        previous = probability;
    }
}

#[test]
fn lpi_mapping_uses_configured_breakpoints_and_handles_empty_configuration() {
    let breakpoints = [
        LpiBreakpoint {
            lpi_j_kg: 0.0,
            probability_pct: 0.0,
        },
        LpiBreakpoint {
            lpi_j_kg: 2.0,
            probability_pct: 10.0,
        },
        LpiBreakpoint {
            lpi_j_kg: 4.0,
            probability_pct: 100.0,
        },
    ];
    assert_close(map_lpi_to_probability(3.0, &breakpoints), 55.0);
    assert_close(map_lpi_to_probability(4.0, &breakpoints), 95.0);
    assert_close(map_lpi_to_probability(1.0, &[]), 0.0);
}

#[test]
fn wmo_thunderstorm_codes_override_cape() {
    for (code, expected) in [(95, 60.0), (96, 75.0), (99, 85.0)] {
        for cape in [None, Some(0.0), Some(2500.0), Some(f64::NAN)] {
            assert_close(estimate_lightning_from_wmo_cape(Some(code), cape), expected);
        }
    }
}

#[test]
fn cape_fallback_covers_every_threshold_and_missing_values() {
    for (cape, expected) in [
        (None, 0.0),
        (Some(f64::NAN), 0.0),
        (Some(-1.0), 0.0),
        (Some(99.9), 0.0),
        (Some(100.0), 2.0),
        (Some(499.9), 2.0),
        (Some(500.0), 8.0),
        (Some(999.9), 8.0),
        (Some(1000.0), 25.0),
        (Some(1999.9), 25.0),
        (Some(2000.0), 50.0),
        (Some(10_000.0), 50.0),
    ] {
        assert_close(estimate_lightning_from_wmo_cape(None, cape), expected);
        assert_close(estimate_lightning_from_wmo_cape(Some(0), cape), expected);
    }
}

#[test]
fn open_meteo_requests_include_units_timezone_models_and_variables() {
    let provider = open_meteo();
    let requests = provider.build_requests(&spec()).expect("requests");
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(request.method, HttpMethod::Get);
        assert_eq!(request.body, None);
        assert_eq!(query_parameter(&request.url, "latitude"), "51.65");
        assert_eq!(query_parameter(&request.url, "longitude"), "9.83");
        assert_eq!(query_parameter(&request.url, "wind_speed_unit"), "ms");
        assert_eq!(query_parameter(&request.url, "timezone"), "Europe%2FBerlin");
        assert_eq!(query_parameter(&request.url, "timeformat"), "iso8601");
    }
    assert_eq!(query_parameter(&requests[0].url, "forecast_days"), "7");
    assert_eq!(
        query_parameter(&requests[0].url, "hourly"),
        "wind_speed_10m,wind_gusts_10m,precipitation,temperature_2m,relative_humidity_2m,visibility,snowfall,weather_code,cape"
    );
    assert_eq!(query_parameter(&requests[1].url, "models"), "icon_d2");
    assert_eq!(
        query_parameter(&requests[1].url, "hourly"),
        "lightning_potential"
    );
    assert_eq!(query_parameter(&requests[1].url, "forecast_days"), "2");
}

#[test]
fn open_meteo_requests_clamp_primary_horizon_and_keep_supplement_at_two_days() {
    for (days, expected) in [(0, "1"), (1, "1"), (7, "7"), (255, "7")] {
        let mut spec = spec();
        spec.forecast_days = days;
        let requests = open_meteo().build_requests(&spec).expect("requests");
        assert_eq!(query_parameter(&requests[0].url, "forecast_days"), expected);
        assert_eq!(query_parameter(&requests[1].url, "forecast_days"), "2");
    }
}

#[test]
fn open_meteo_preserves_existing_endpoint_query_and_encodes_timezone() {
    let mut provider = open_meteo();
    provider.config.base_url.push_str("?customer=demo");
    let mut spec = spec();
    spec.site.timezone = "Etc/GMT+1".into();
    let requests = provider.build_requests(&spec).expect("requests");
    assert_eq!(query_parameter(&requests[0].url, "customer"), "demo");
    assert_eq!(
        query_parameter(&requests[0].url, "timezone"),
        "Etc%2FGMT%2B1"
    );
}

#[test]
fn open_meteo_parses_local_times_units_and_merges_lpi_by_timestamp() {
    let spec = spec();
    let forecast = open_meteo()
        .parse_responses(
            &spec,
            &[response(OPEN_METEO_FORECAST), response(ICON_D2_FORECAST)],
            1234,
        )
        .expect("forecast");
    assert_eq!(forecast.source, "open_meteo");
    assert_eq!(forecast.site, spec.site);
    assert_eq!(forecast.fetched_at_epoch_ms, 1234);
    assert_eq!(forecast.hours.len(), 4);
    let first = &forecast.hours[0];
    assert_eq!(first.local_time.hour(), 8);
    assert_eq!(first.epoch_ms, 1_796_281_200_000);
    assert_close(first.wind_speed_ms, 6.2);
    assert_close(first.wind_gust_ms, 8.0);
    assert_close(first.precipitation_mm_h, 0.0);
    assert_close(first.temperature_2m_c, 8.5);
    assert_close(first.relative_humidity_pct, 80.0);
    assert_eq!(first.visibility_m, Some(12000.0));
    assert_eq!(first.snowfall_cm_h, Some(0.0));
    assert_eq!(first.weather_code, Some(0));
    assert_eq!(first.cape_j_kg, Some(300.0));
    assert_eq!(first.lpi_j_kg, Some(0.5));
    assert_close(first.lightning_probability_pct, 2.5);
    assert_eq!(forecast.hours[1].lpi_j_kg, Some(8.0));
    assert_close(forecast.hours[1].lightning_probability_pct, 35.0);
    assert_eq!(forecast.hours[1].visibility_m, None);
    assert_eq!(forecast.hours[1].snowfall_cm_h, None);
    assert_eq!(forecast.hours[2].lpi_j_kg, None);
    assert_close(forecast.hours[2].lightning_probability_pct, 85.0);
    assert_eq!(forecast.hours[3].lpi_j_kg, None);
    assert_close(forecast.hours[3].lightning_probability_pct, 75.0);
    assert!(
        forecast
            .hours
            .iter()
            .all(|hour| hour.lightning_is_estimated)
    );
}

#[test]
fn open_meteo_gracefully_falls_back_outside_germany_or_without_supplement() {
    let mut spec = spec();
    spec.site = load_embedded_sites_config()
        .expect("sites")
        .find("zaragoza")
        .expect("Spain site")
        .clone();
    for supplement in [
        None,
        Some(HttpResponse {
            status: 400,
            body: b"ICON-D2 domain error".to_vec(),
        }),
        Some(response("not JSON")),
        Some(response(
            r#"{"hourly":{"time":[],"lightning_potential":[8]}}"#,
        )),
        Some(response(
            r#"{"hourly":{"time":["bad time"],"lightning_potential":[8]}}"#,
        )),
    ] {
        let mut responses = vec![response(OPEN_METEO_FORECAST)];
        responses.extend(supplement);
        let forecast = open_meteo()
            .parse_responses(&spec, &responses, 0)
            .expect("fallback");
        assert_eq!(forecast.site.id, "zaragoza");
        for (hour, expected) in forecast.hours.iter().zip([2.0, 60.0, 85.0, 75.0]) {
            assert_close(hour.lightning_probability_pct, expected);
            assert_eq!(hour.lpi_j_kg, None);
            assert!(hour.lightning_is_estimated);
        }
    }
}

#[test]
fn open_meteo_handles_zero_lpi_and_supplement_offsets() {
    for supplement in [
        json!({"hourly": {"time": ["2026-12-03T08:00"], "lightning_potential": [0.0]}}),
        json!({"utc_offset_seconds": 7200, "hourly": {
            "time": ["2026-12-03T09:00"], "lightning_potential": [0.0]
        }}),
    ] {
        let forecast = open_meteo()
            .parse_responses(
                &spec(),
                &[response(OPEN_METEO_FORECAST), json_response(&supplement)],
                0,
            )
            .expect("merged forecast");
        assert_eq!(forecast.hours[0].lpi_j_kg, Some(0.0));
        assert_close(forecast.hours[0].lightning_probability_pct, 0.0);
    }
}

#[test]
fn open_meteo_allows_missing_optional_weather_columns() {
    let mut payload: Value = serde_json::from_str(OPEN_METEO_FORECAST).expect("sample");
    for name in ["visibility", "snowfall", "weather_code", "cape"] {
        payload["hourly"]
            .as_object_mut()
            .expect("hourly")
            .remove(name);
    }
    let forecast = open_meteo()
        .parse_responses(&spec(), &[json_response(&payload)], 0)
        .expect("forecast");
    assert!(forecast.hours.iter().all(|hour| {
        hour.visibility_m.is_none()
            && hour.snowfall_cm_h.is_none()
            && hour.weather_code.is_none()
            && hour.cape_j_kg.is_none()
            && hour.lightning_probability_pct == 0.0
            && hour.lightning_is_estimated
    }));
}

#[test]
fn open_meteo_rejects_primary_http_errors_and_invalid_required_data() {
    assert!(matches!(
        open_meteo().parse_responses(&spec(), &[], 0),
        Err(ProviderError::Parse(_))
    ));
    assert!(matches!(
        open_meteo().parse_responses(
            &spec(),
            &[HttpResponse {
                status: 503,
                body: b"down".to_vec()
            }],
            0
        ),
        Err(ProviderError::HttpStatus { status: 503, .. })
    ));
    assert!(matches!(
        open_meteo().parse_responses(&spec(), &[response("not JSON")], 0),
        Err(ProviderError::Parse(_))
    ));
    for change in ["null", "length", "time", "offset", "empty"] {
        let mut payload: Value = serde_json::from_str(OPEN_METEO_FORECAST).expect("sample");
        match change {
            "null" => payload["hourly"]["wind_speed_10m"][0] = Value::Null,
            "length" => payload["hourly"]["wind_speed_10m"] = json!([6.2]),
            "time" => payload["hourly"]["time"][0] = json!("invalid time"),
            "offset" => payload["utc_offset_seconds"] = json!(i64::MIN),
            "empty" => payload["hourly"]["time"] = json!([]),
            _ => unreachable!(),
        }
        assert!(
            matches!(
                open_meteo().parse_responses(&spec(), &[json_response(&payload)], 0),
                Err(ProviderError::Parse(_))
            ),
            "accepted invalid {change}"
        );
    }
}

#[test]
fn fixture_requires_no_http_and_preserves_the_calm_window_and_lightning_spike() {
    let provider = FixtureProvider;
    let spec = spec();
    assert!(provider.build_requests(&spec).expect("requests").is_empty());
    let fixture = provider.parse_responses(&spec, &[], 0).expect("fixture");
    let embedded: Value = serde_json::from_str(EMBEDDED_HARDEGSEN_FIXTURE).expect("embedded JSON");
    assert_eq!(fixture.source, "fixture");
    assert_eq!(fixture.site, spec.site);
    assert_eq!(fixture.fetched_at_epoch_ms, 1_796_281_200_000);
    assert_eq!(
        fixture.hours.len(),
        embedded["hours"].as_array().expect("hours").len()
    );
    assert_eq!(fixture.hours.len(), 162);
    for hour in &fixture.hours[2..6] {
        assert!((8..=11).contains(&hour.local_time.hour()));
        assert!(hour.wind_speed_ms < 8.5);
        assert!(hour.wind_gust_ms < 10.5);
        assert!(hour.lightning_probability_pct < 2.0);
        assert!(hour.precipitation_mm_h < 0.5);
        assert!(hour.temperature_2m_c > 7.0);
        assert!(hour.relative_humidity_pct < 88.0);
    }
    assert_eq!(fixture.hours[8].local_time.hour(), 14);
    assert_close(fixture.hours[8].lightning_probability_pct, 18.0);
}

#[test]
fn fixture_uses_requested_site_and_only_positive_fetch_time_overrides() {
    let mut spec = spec();
    spec.site.id = "requested-site".into();
    for (requested, expected) in [
        (0, 1_796_281_200_000),
        (-1, 1_796_281_200_000),
        (1234, 1234),
    ] {
        let forecast = FixtureProvider
            .parse_responses(&spec, &[], requested)
            .expect("fixture");
        assert_eq!(forecast.site, spec.site);
        assert_eq!(forecast.fetched_at_epoch_ms, expected);
    }
}

#[test]
fn mwe_request_matches_brief_shape_and_adds_authentication() {
    let provider = MyWeatherEnergyProvider::new(mwe_config());
    let spec = spec();
    let requests = provider.build_requests(&spec).expect("requests");
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method, HttpMethod::Post);
    assert_eq!(request.url, "https://weather.example.invalid/forecast");
    assert!(
        request
            .headers
            .contains(&("Content-Type".into(), "application/json".into()))
    );
    assert!(
        request
            .headers
            .contains(&("x-api-key".into(), "test-token".into()))
    );
    let body: Value = serde_json::from_slice(request.body.as_ref().expect("body")).expect("JSON");
    assert_eq!(
        body,
        json!({
            "from": spec.from_epoch_ms,
            "to": spec.to_epoch_ms,
            "coordinates": [{"lat": 51.65, "lon": 9.83}],
            "variables": ["wind", "gust", "lightning", "rain", "temperature", "humidity", "visibility", "snow"]
        })
    );
}

#[test]
fn mwe_request_skips_blank_variables_and_supports_all_variables() {
    for (variables, expected) in [
        (MyWeatherEnergyVariables::default(), json!([])),
        (
            MyWeatherEnergyVariables {
                wind_speed_ms: "wind".into(),
                wind_gust_ms: "  ".into(),
                ..Default::default()
            },
            json!(["wind"]),
        ),
    ] {
        let mut config = mwe_config();
        config.variables = variables;
        let requests = MyWeatherEnergyProvider::new(config)
            .build_requests(&spec())
            .expect("request");
        let body: Value =
            serde_json::from_slice(requests[0].body.as_ref().expect("body")).expect("JSON");
        assert_eq!(body["variables"], expected);
    }
}

#[test]
fn mwe_requires_endpoint_and_both_authentication_fields() {
    for endpoint in ["", " \t\n"] {
        let mut config = mwe_config();
        config.endpoint = endpoint.into();
        assert!(matches!(
            MyWeatherEnergyProvider::new(config).build_requests(&spec()),
            Err(ProviderError::Config(_))
        ));
    }
    for (header, value) in [
        ("", "token"),
        ("Authorization", ""),
        (" ", "token"),
        ("Authorization", " "),
    ] {
        let mut config = mwe_config();
        config.auth_header = header.into();
        config.auth_value = value.into();
        let requests = MyWeatherEnergyProvider::new(config)
            .build_requests(&spec())
            .expect("request");
        assert_eq!(requests[0].headers.len(), 1);
    }
}

#[test]
fn mwe_parses_columnar_json_and_converts_both_wind_fields() {
    let mut config = mwe_config();
    config.units.wind = "km/h".into();
    let spec = spec();
    let forecast = MyWeatherEnergyProvider::new(config)
        .parse_responses(&spec, &[json_response(&mwe_columns())], 1234)
        .expect("columnar forecast");
    assert_eq!(forecast.source, "my_weather_energy");
    assert_eq!(forecast.site, spec.site);
    assert_eq!(forecast.fetched_at_epoch_ms, 1234);
    assert_eq!(forecast.hours.len(), 2);
    let hour = &forecast.hours[0];
    assert_eq!(hour.epoch_ms, 1_796_281_200_000);
    assert_eq!(hour.local_time.hour(), 8);
    assert_close(hour.wind_speed_ms, 10.0);
    assert_close(hour.wind_gust_ms, 15.0);
    assert_close(hour.lightning_probability_pct, 2.0);
    assert!(!hour.lightning_is_estimated);
    assert_close(hour.precipitation_mm_h, 0.1);
    assert_close(hour.temperature_2m_c, 8.5);
    assert_close(hour.relative_humidity_pct, 80.0);
    assert_eq!(hour.visibility_m, Some(12000.0));
    assert_eq!(hour.snowfall_cm_h, Some(0.0));
    assert_eq!(forecast.hours[1].visibility_m, None);
    assert_eq!(forecast.hours[1].snowfall_cm_h, None);
    assert_close(forecast.hours[1].lightning_probability_pct, 0.0);
    assert!(!forecast.hours[1].lightning_is_estimated);
}

#[test]
fn mwe_parses_row_json_with_offset_timestamps_and_supported_wind_units() {
    for (unit, expected_wind, expected_gust) in [
        ("m/s", 36.0, 54.0),
        ("km/h", 10.0, 15.0),
        ("knots", 18.519984, 27.779976),
    ] {
        let mut config = mwe_config();
        config.units.wind = unit.into();
        let forecast = MyWeatherEnergyProvider::new(config)
            .parse_responses(&spec(), &[json_response(&json!({"data": [mwe_row()]}))], 0)
            .expect("row forecast");
        let hour = &forecast.hours[0];
        assert_eq!(hour.local_time.hour(), 8);
        assert_eq!(hour.epoch_ms, 1_796_281_200_000);
        assert_close(hour.wind_speed_ms, expected_wind);
        assert_close(hour.wind_gust_ms, expected_gust);
        assert!(!hour.lightning_is_estimated);
    }
}

#[test]
fn mwe_parses_csv_with_quoted_headers_fields_crlf_and_optional_blanks() {
    let csv = "\u{feff}\"timestamp\",\"wind\",gust,lightning,rain,temperature,humidity,visibility,snow,description\r\n\
        \"2026-12-03T08:00:00+01:00\",36,54,2,0.1,8.5,80,12000,0,\"calm, morning\"\r\n\
        2026-12-03T09:00:00+01:00,18,36,0,0,9.2,78,,,\"say \"\"calm\"\"\"\r\n";
    let mut config = mwe_config();
    config.units.wind = "km/h".into();
    let forecast = MyWeatherEnergyProvider::new(config)
        .parse_responses(&spec(), &[response(csv)], 1234)
        .expect("CSV forecast");
    assert_eq!(forecast.hours.len(), 2);
    assert_eq!(forecast.fetched_at_epoch_ms, 1234);
    assert_eq!(forecast.hours[0].local_time.hour(), 8);
    assert_eq!(forecast.hours[0].epoch_ms, 1_796_281_200_000);
    assert_close(forecast.hours[0].wind_speed_ms, 10.0);
    assert_close(forecast.hours[0].wind_gust_ms, 15.0);
    assert_eq!(forecast.hours[0].visibility_m, Some(12000.0));
    assert_eq!(forecast.hours[1].visibility_m, None);
    assert_eq!(forecast.hours[1].snowfall_cm_h, None);
    assert!(
        forecast
            .hours
            .iter()
            .all(|hour| !hour.lightning_is_estimated)
    );
}

#[test]
fn mwe_supports_epoch_seconds_numeric_strings_and_naive_iso_times() {
    for timestamp in [
        json!(1_796_281_200_i64),
        json!("1796281200"),
        json!("2026-12-03T08:00"),
        json!("2026-12-03T08:00:00"),
    ] {
        let mut config = mwe_config();
        config.time_unit = "epoch_s".into();
        let mut row = mwe_row();
        row["timestamp"] = timestamp;
        let forecast = MyWeatherEnergyProvider::new(config)
            .parse_responses(
                &spec(),
                &[json_response(
                    &json!({"utc_offset_seconds": 3600, "data": [row]}),
                )],
                0,
            )
            .expect("timestamp");
        assert_eq!(forecast.hours[0].epoch_ms, 1_796_281_200_000);
        assert_eq!(forecast.hours[0].local_time.hour(), 8);
    }
}

#[test]
fn mwe_all_variables_response_accepts_canonical_names_and_utc_epochs() {
    let mut config = mwe_config();
    config.variables = MyWeatherEnergyVariables::default();
    let mut spec = spec();
    spec.site.timezone = "UTC".into();
    let payload = json!({"data": [{
        "timestamp": 1_796_281_200_000_i64,
        "wind_speed_ms": 6.2,
        "wind_gust_ms": 8.0,
        "lightning_probability_pct": 1.0,
        "precipitation_mm_h": 0.0,
        "temperature_2m_c": 8.5,
        "relative_humidity_pct": 80.0
    }]});
    let forecast = MyWeatherEnergyProvider::new(config)
        .parse_responses(&spec, &[json_response(&payload)], 0)
        .expect("canonical fields");
    assert_eq!(forecast.hours[0].local_time.hour(), 7);
    assert_close(forecast.hours[0].wind_speed_ms, 6.2);
    assert!(!forecast.hours[0].lightning_is_estimated);
}

#[test]
fn mwe_missing_official_lightning_uses_marked_fallback_instead_of_official_zero() {
    for lightning in [None, Some(Value::Null)] {
        let mut row = mwe_row();
        let fields = row.as_object_mut().expect("row");
        fields.remove("lightning");
        if let Some(lightning) = lightning {
            fields.insert("lightning".into(), lightning);
        }
        fields.insert("weather_code".into(), json!(95));
        let forecast = MyWeatherEnergyProvider::new(mwe_config())
            .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
            .expect("estimated lightning");
        assert_close(forecast.hours[0].lightning_probability_pct, 60.0);
        assert!(forecast.hours[0].lightning_is_estimated);
    }

    let mut row = mwe_row();
    row.as_object_mut().expect("row").remove("lightning");
    let forecast = MyWeatherEnergyProvider::new(mwe_config())
        .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
        .expect("lightning data gap");
    assert_eq!(forecast.hours[0].lightning_probability_pct, 0.0);
    assert!(!forecast.hours[0].lightning_is_estimated);
    assert!(
        forecast.hours[0]
            .missing_fields
            .contains(&"lightning_probability_pct".into())
    );
}

#[test]
fn mwe_rejects_http_errors_missing_responses_and_empty_data() {
    let provider = MyWeatherEnergyProvider::new(mwe_config());
    assert!(matches!(
        provider.parse_responses(&spec(), &[], 0),
        Err(ProviderError::Parse(_))
    ));
    assert!(matches!(
        provider.parse_responses(
            &spec(),
            &[HttpResponse {
                status: 401,
                body: b"unauthorized".to_vec()
            }],
            0
        ),
        Err(ProviderError::HttpStatus { status: 401, .. })
    ));
    for payload in [json!({"data": []}), json!({}), json!({"data": [null]})] {
        assert!(matches!(
            provider.parse_responses(&spec(), &[json_response(&payload)], 0),
            Err(ProviderError::Parse(_))
        ));
    }
}

#[test]
fn mwe_rejects_misaligned_columns_and_invalid_or_missing_required_values() {
    let provider = MyWeatherEnergyProvider::new(mwe_config());
    let mut columns = mwe_columns();
    columns["variables"]["wind"] = json!([36.0]);
    assert!(matches!(
        provider.parse_responses(&spec(), &[json_response(&columns)], 0),
        Err(ProviderError::Parse(_))
    ));
    for value in [
        json!("NaN"),
        json!("infinity"),
        json!("bad number"),
        json!([1.0]),
        json!(false),
    ] {
        let mut row = mwe_row();
        row["wind"] = value;
        let error = provider
            .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
            .expect_err("invalid numeric value");
        let ProviderError::Parse(message) = error else {
            panic!("expected parse error, got {error:?}");
        };
        assert!(message.contains("row 1"), "{message}");
        assert!(
            message.contains("variable 'wind' (wind_speed_ms)"),
            "{message}"
        );
    }
    for (provider_id, canonical) in [
        ("wind", "wind_speed_ms"),
        ("gust", "wind_gust_ms"),
        ("rain", "precipitation_mm_h"),
        ("temperature", "temperature_2m_c"),
        ("humidity", "relative_humidity_pct"),
    ] {
        for absent_value in [None, Some(Value::Null), Some(json!(""))] {
            let mut row = mwe_row();
            if let Some(value) = absent_value {
                row[provider_id] = value;
            } else {
                row.as_object_mut().expect("row").remove(provider_id);
            }
            let forecast = provider
                .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
                .expect("missing required field is a data gap");
            assert!(forecast.hours[0].missing_fields.contains(&canonical.into()));
            match canonical {
                "wind_speed_ms" => assert_eq!(forecast.hours[0].wind_speed_ms, 0.0),
                "wind_gust_ms" => assert_eq!(forecast.hours[0].wind_gust_ms, 0.0),
                "precipitation_mm_h" => assert_eq!(forecast.hours[0].precipitation_mm_h, 0.0),
                "temperature_2m_c" => assert_eq!(forecast.hours[0].temperature_2m_c, 0.0),
                "relative_humidity_pct" => {
                    assert_eq!(forecast.hours[0].relative_humidity_pct, 0.0)
                }
                _ => unreachable!(),
            }
            let mut task = load_embedded_tasks_config()
                .expect("tasks")
                .find(TaskId::TowerNacelleInspection)
                .expect("task")
                .clone();
            task.thresholds = TaskThresholds {
                wind_speed_ms: Some(ThresholdBound::new(100.0, None)),
                wind_gust_ms: Some(ThresholdBound::new(100.0, None)),
                precipitation_mm_h: Some(ThresholdBound::new(100.0, None)),
                temperature_min_c: Some(ThresholdBound::new(-50.0, None)),
                relative_humidity_pct: Some(ThresholdBound::new(101.0, None)),
                ..TaskThresholds::default()
            };
            let evaluation = evaluate_hour(&forecast.hours[0], &task);
            assert!(!evaluation.suitable);
            assert_eq!(evaluation.missing_data, [canonical]);
        }
    }
}

#[test]
fn mwe_rejects_malformed_csv_and_invalid_timestamps() {
    let provider = MyWeatherEnergyProvider::new(mwe_config());
    for text in [
        "",
        "wind,gust\n36,54",
        "timestamp,wind\nnot-a-time,36",
        "timestamp,wind\n\"unclosed,36",
        "{invalid JSON",
    ] {
        assert!(
            matches!(
                provider.parse_responses(&spec(), &[response(text)], 0),
                Err(ProviderError::Parse(_))
            ),
            "accepted {text}"
        );
    }
    for timestamp in [json!(i64::MAX), json!("yesterday"), Value::Null] {
        let mut row = mwe_row();
        row["timestamp"] = timestamp;
        assert!(matches!(
            provider.parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0),
            Err(ProviderError::Parse(_))
        ));
    }
}

#[test]
fn mwe_rejects_unsupported_units_and_epoch_overflow() {
    let mut config = mwe_config();
    config.units.wind = "mph".into();
    assert!(matches!(
        MyWeatherEnergyProvider::new(config).parse_responses(
            &spec(),
            &[json_response(&json!({"data": [mwe_row()]}))],
            0
        ),
        Err(ProviderError::Config(_))
    ));
    let mut row = mwe_row();
    row["timestamp"] = json!(i64::MAX);
    let mut config = mwe_config();
    config.time_unit = "epoch_s".into();
    assert!(matches!(
        MyWeatherEnergyProvider::new(config).parse_responses(
            &spec(),
            &[json_response(&json!({"data": [row]}))],
            0
        ),
        Err(ProviderError::Parse(_))
    ));
}

#[test]
fn mwe_selects_matching_nested_location_and_uses_its_offset() {
    let payload = json!({
        "utc_offset_seconds": -18000,
        "locations": [
            {"lat": 40.0, "lon": -75.0, "utc_offset_seconds": 0, "data": [mwe_row()]},
            {"lat": 51.651, "lon": 9.831, "utc_offset_seconds": 7200, "data": [
                {"timestamp": "2026-12-03T08:00", "wind": 36, "gust": 54,
                 "lightning": 2, "rain": 0.1, "temperature": 8.5, "humidity": 80}
            ]}
        ]
    });
    let forecast = MyWeatherEnergyProvider::new(mwe_config())
        .parse_responses(&spec(), &[json_response(&payload)], 0)
        .expect("selected location");
    assert_eq!(forecast.hours.len(), 1);
    assert_eq!(forecast.hours[0].local_time.hour(), 8);
    assert_eq!(forecast.hours[0].epoch_ms, 1_796_277_600_000);

    let aliases = ["coordinates", "sites"];
    for alias in aliases {
        let aliased = json!({
            alias: [{"lat": 51.65, "lon": 9.83, "utc_offset_seconds": 3600,
                "timestamps": [1_796_281_200_000_i64],
                "variables": {
                    "wind": [36], "gust": [54], "lightning": [2], "rain": [0.1],
                    "temperature": [8.5], "humidity": [80]
                }}]
        });
        let forecast = MyWeatherEnergyProvider::new(mwe_config())
            .parse_responses(&spec(), &[json_response(&aliased)], 0)
            .expect("aliased nested columns");
        assert_eq!(forecast.hours[0].local_time.hour(), 8);
        assert_eq!(forecast.hours[0].epoch_ms, 1_796_281_200_000);
    }
}

#[test]
fn mwe_honors_custom_timestamp_field_for_rows_nested_columns_and_csv() {
    let mut config = mwe_config();
    config.timestamp_field = "valid_at".into();
    let provider = MyWeatherEnergyProvider::new(config.clone());
    let mut row = mwe_row();
    row["valid_at"] = row["timestamp"].clone();
    row.as_object_mut().expect("row").remove("timestamp");
    let rows = provider
        .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
        .expect("custom row timestamp");
    assert_eq!(rows.hours[0].local_time.hour(), 8);

    let columns = json!({"timestamps": ["2026-12-03T08:00:00+01:00"], "variables": {
        "wind": [36], "gust": [54], "lightning": [2], "rain": [0.1],
        "temperature": [8.5], "humidity": [80]
    }});
    let columns = provider
        .parse_responses(&spec(), &[json_response(&columns)], 0)
        .expect("custom column timestamp");
    assert_eq!(columns.hours[0].local_time.hour(), 8);

    let nested = json!({"locations": [{"lat": 51.65, "lon": 9.83,
    "timestamps": ["2026-12-03T08:00:00+01:00"], "variables": {
        "wind": [36], "gust": [54], "lightning": [2], "rain": [0.1],
        "temperature": [8.5], "humidity": [80]
    }}]});
    let nested = provider
        .parse_responses(&spec(), &[json_response(&nested)], 0)
        .expect("custom nested timestamp");
    assert_eq!(nested.hours[0].local_time.hour(), 8);

    let csv = "valid_at,wind,gust,lightning,rain,temperature,humidity\n2026-12-03T08:00:00+01:00,36,54,2,0.1,8.5,80";
    let csv = provider
        .parse_responses(&spec(), &[response(csv)], 0)
        .expect("custom CSV timestamp");
    assert_eq!(csv.hours[0].local_time.hour(), 8);
}

#[test]
fn mwe_converts_all_configured_variable_units() {
    for (unit, expected) in [("m/s", 36.0), ("km/h", 10.0), ("knots", 36.0 * 0.514444)] {
        let mut config = mwe_config();
        config.units.wind = unit.into();
        let forecast = MyWeatherEnergyProvider::new(config)
            .parse_responses(&spec(), &[json_response(&json!({"data": [mwe_row()]}))], 0)
            .expect("wind unit");
        assert_close(forecast.hours[0].wind_speed_ms, expected);
    }
    for (unit, input, expected) in [("C", 20.0, 20.0), ("K", 293.15, 20.0), ("F", 68.0, 20.0)] {
        let mut config = mwe_config();
        config.units.temperature = unit.into();
        let mut row = mwe_row();
        row["temperature"] = json!(input);
        let forecast = MyWeatherEnergyProvider::new(config)
            .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
            .expect("temperature unit");
        assert_close(forecast.hours[0].temperature_2m_c, expected);
    }
    for (unit, input, expected) in [("%", 0.42, 0.42), ("0-1", 0.42, 42.0)] {
        let mut config = mwe_config();
        config.units.lightning = unit.into();
        let mut row = mwe_row();
        row["lightning"] = json!(input);
        let forecast = MyWeatherEnergyProvider::new(config)
            .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
            .expect("lightning unit");
        assert_close(forecast.hours[0].lightning_probability_pct, expected);
    }
    for (unit, interval, input, expected) in [
        ("mm/h", 1.0, 6.0, 6.0),
        ("mm", 3.0, 6.0, 2.0),
        ("mm/h", 3.0, 6.0, 2.0),
    ] {
        let mut config = mwe_config();
        config.units.precipitation = unit.into();
        config.units.precipitation_interval_hours = interval;
        let mut row = mwe_row();
        row["rain"] = json!(input);
        let forecast = MyWeatherEnergyProvider::new(config)
            .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
            .expect("precipitation unit");
        assert_close(forecast.hours[0].precipitation_mm_h, expected);
    }
    for (unit, input, expected) in [("m", 1000.0, 1000.0), ("km", 1.0, 1000.0)] {
        let mut config = mwe_config();
        config.units.visibility = unit.into();
        let mut row = mwe_row();
        row["visibility"] = json!(input);
        let forecast = MyWeatherEnergyProvider::new(config)
            .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
            .expect("visibility unit");
        assert_eq!(forecast.hours[0].visibility_m, Some(expected));
    }
    for (unit, input, expected) in [("cm/h", 2.0, 2.0), ("mm/h", 20.0, 2.0)] {
        let mut config = mwe_config();
        config.units.snowfall = unit.into();
        let mut row = mwe_row();
        row["snow"] = json!(input);
        let forecast = MyWeatherEnergyProvider::new(config)
            .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
            .expect("snowfall unit");
        assert_eq!(forecast.hours[0].snowfall_cm_h, Some(expected));
    }
}

#[test]
fn mwe_rejects_invalid_units_and_precipitation_intervals() {
    for (name, unit) in [
        ("wind", "mph"),
        ("temperature", "rankine"),
        ("lightning", "volts"),
        ("precipitation", "inches"),
        ("visibility", "feet"),
        ("snowfall", "inches/hour"),
    ] {
        let mut config = mwe_config();
        match name {
            "wind" => config.units.wind = unit.into(),
            "temperature" => config.units.temperature = unit.into(),
            "lightning" => config.units.lightning = unit.into(),
            "precipitation" => config.units.precipitation = unit.into(),
            "visibility" => config.units.visibility = unit.into(),
            "snowfall" => config.units.snowfall = unit.into(),
            _ => unreachable!(),
        }
        assert!(matches!(
            MyWeatherEnergyProvider::new(config).parse_responses(
                &spec(),
                &[json_response(&json!({"data": [mwe_row()]}))],
                0
            ),
            Err(ProviderError::Config(_))
        ));
    }
    for interval in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let mut config = mwe_config();
        config.units.precipitation_interval_hours = interval;
        assert!(matches!(
            MyWeatherEnergyProvider::new(config).parse_responses(
                &spec(),
                &[json_response(&json!({"data": [mwe_row()]}))],
                0
            ),
            Err(ProviderError::Config(_))
        ));
    }
}

#[test]
fn mwe_sends_numeric_string_ids_and_reads_numeric_array_variable_ids() {
    let mut config = mwe_config();
    config.variables.wind_speed_ms = "101".into();
    config.variables.wind_gust_ms = "102".into();
    config
        .variables
        .extra
        .insert("soil_moisture".into(), "402".into());
    let provider = MyWeatherEnergyProvider::new(config.clone());
    let request = provider.build_requests(&spec()).expect("request");
    let body: Value =
        serde_json::from_slice(request[0].body.as_ref().expect("body")).expect("request JSON");
    assert_eq!(
        body["variables"],
        json!([
            "101",
            "102",
            "lightning",
            "rain",
            "temperature",
            "humidity",
            "visibility",
            "snow",
            "402"
        ])
    );

    let parsed = parse_mwe_config(
        r#"endpoint = "https://weather.example.invalid"
[variables]
wind_speed_ms = 101
wind_gust_ms = 102
[variables.extra]
soil_moisture = 402
"#,
    )
    .expect("integer IDs in TOML");
    assert_eq!(parsed.variables.wind_speed_ms, "101");
    assert_eq!(parsed.variables.extra["soil_moisture"], "402");

    let payload = json!({"timestamps": ["2026-12-03T08:00:00+01:00"], "variables": [
        {"id": 101, "values": [36]}, {"id": 102, "values": [54]},
        {"id": "lightning", "values": [2]}, {"id": "rain", "values": [0.1]},
        {"id": "temperature", "values": [8.5]}, {"id": "humidity", "values": [80]},
        {"id": "402", "values": [0.7]}
    ]});
    let forecast = provider
        .parse_responses(&spec(), &[json_response(&payload)], 0)
        .expect("numeric IDs in array variables");
    assert_close(forecast.hours[0].wind_speed_ms, 36.0);
    assert_close(forecast.hours[0].extra["soil_moisture"], 0.7);
}

#[test]
fn mwe_extracts_configured_and_unmapped_extras_for_threshold_evaluation() {
    let mut config = mwe_config();
    config
        .variables
        .extra
        .insert("soil_moisture".into(), "402".into());
    let mut row = mwe_row();
    row["402"] = json!(0.7);
    row["unmapped_index"] = json!(42.0);
    let forecast = MyWeatherEnergyProvider::new(config)
        .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
        .expect("extra fields");
    assert_eq!(forecast.hours[0].extra["soil_moisture"], 0.7);
    assert_eq!(forecast.hours[0].extra["unmapped_index"], 42.0);

    let mut task = load_embedded_tasks_config()
        .expect("tasks")
        .find(TaskId::TowerNacelleInspection)
        .expect("task")
        .clone();
    task.thresholds.extra.insert(
        "soil_moisture".into(),
        ExtraThresholdBound {
            limit: 0.5,
            warn: None,
            direction: ThresholdDirection::Max,
            unit: Some("ratio".into()),
            label: Some("Soil moisture".into()),
        },
    );
    let evaluation = evaluate_hour(&forecast.hours[0], &task);
    assert!(!evaluation.suitable);
    assert_eq!(evaluation.extra_checks[0].actual, Some(0.7));
}

#[test]
fn mwe_marks_only_incomplete_hours_unsuitable_and_reports_contextual_errors() {
    let mut missing = mwe_row();
    missing["timestamp"] = json!("2026-12-03T08:00:00+01:00");
    missing["wind"] = Value::Null;
    let mut valid = mwe_row();
    valid["timestamp"] = json!("2026-12-03T09:00:00+01:00");
    let forecast = MyWeatherEnergyProvider::new(mwe_config())
        .parse_responses(
            &spec(),
            &[json_response(&json!({"data": [missing, valid]}))],
            0,
        )
        .expect("partial data gaps");
    assert_eq!(forecast.hours.len(), 2);
    assert!(
        forecast.hours[0]
            .missing_fields
            .contains(&"wind_speed_ms".into())
    );
    assert!(forecast.hours[1].missing_fields.is_empty());
    let mut task = load_embedded_tasks_config()
        .expect("tasks")
        .find(TaskId::TowerNacelleInspection)
        .expect("task")
        .clone();
    task.thresholds = TaskThresholds {
        wind_speed_ms: Some(ThresholdBound::new(100.0, None)),
        ..TaskThresholds::default()
    };
    assert!(!evaluate_hour(&forecast.hours[0], &task).suitable);
    assert!(evaluate_hour(&forecast.hours[1], &task).suitable);

    for (row, expected) in [
        (
            {
                let mut row = mwe_row();
                row["wind"] = json!([1.0]);
                row
            },
            "variable 'wind'",
        ),
        (
            {
                let mut row = mwe_row();
                row["timestamp"] = json!("yesterday");
                row
            },
            "timestamp field 'timestamp'",
        ),
    ] {
        let error = MyWeatherEnergyProvider::new(mwe_config())
            .parse_responses(&spec(), &[json_response(&json!({"data": [row]}))], 0)
            .expect_err("contextual parse failure");
        let ProviderError::Parse(message) = error else {
            panic!("expected parse error, got {error:?}");
        };
        assert!(message.contains("row 1"), "{message}");
        assert!(message.contains(expected), "{message}");
    }
}
