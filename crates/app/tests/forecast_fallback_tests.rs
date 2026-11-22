use std::sync::{Arc, Mutex};
use std::time::Duration;

use hackstem_app::state::{AppStore, WeatherProviderKind, embedded_translations};
use hackstem_app::ui::controls::{ButtonVariant, app_button};
use hackstem_app::ui::theme::embedded_theme_tokens;
use hackstem_app::views::top_bar::top_bar;
use hackstem_core::{ForecastSeries, LocaleCode, config};
use hackstem_providers::weather::{fixture::FixtureProvider, open_meteo::OpenMeteoProvider};
use hackstem_providers::{HttpResponse, WeatherFetchSpec, WeatherProvider};
use nsh_core::platform::Os;
use nsh_core::prelude::*;
use nsh_core::storage::{StorageBackend, StorageChange};
use nsh_engine::{EngineConfig, Environment, Root};
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubReply, StubResponse, StubRoute};
use serde_json::{Value, json};

const CACHE_KEY: &str = "hackstem.forecast.v1.hardegsen";
const MWE_URL: &str = "http://127.0.0.1:8787/forecast";

#[component]
fn ForecastHarness() -> impl IntoElement {
    let store = AppStore::new();
    provide_context(store);
    view()
        .flex_1()
        .child(top_bar())
        .child(
            text(move || format!("Notice: {}", store.status_notice.get().unwrap_or_default()))
                .test_id("forecast-notice"),
        )
        .child(
            text(move || store.forecast.with(|forecast| forecast.source.clone()))
                .test_id("forecast-provider"),
        )
        .child(text(move || {
            store
                .forecast
                .with(|forecast| format!("Wind: {}", forecast.hours[0].wind_speed_ms))
        }))
        .child(text(move || {
            format!("Loading: {}", store.loading_forecast.get())
        }))
        .child(text(move || {
            format!("Source: {:?}", store.forecast_source.get())
        }))
        .child(app_button("Refresh", ButtonVariant::Secondary, move || {
            store.refresh_forecast();
        }))
        .children(
            [
                ("Use MWE", WeatherProviderKind::MyWeatherEnergy),
                ("Use Open-Meteo", WeatherProviderKind::OpenMeteo),
                ("Use fixture", WeatherProviderKind::Fixture),
            ]
            .into_iter()
            .map(move |(label, provider)| {
                app_button(label, ButtonVariant::Secondary, move || {
                    store.set_weather_provider(provider);
                })
            }),
        )
        .children(
            [
                ("EN", LocaleCode::En),
                ("DE", LocaleCode::De),
                ("ES", LocaleCode::Es),
            ]
            .into_iter()
            .map(move |(label, locale)| {
                app_button(label, ButtonVariant::Secondary, move || {
                    store.set_locale_code(locale);
                })
            }),
        )
        .child(app_button("Offline", ButtonVariant::Secondary, move || {
            store.toggle_offline(true);
        }))
}

fn start<C: Component<Props = ()>>(
    storage: Arc<MemoryStorage>,
    network: Arc<StubNetwork>,
) -> Result<Headless, String> {
    start_with_motion::<C>(storage, network, true)
}

fn start_with_motion<C: Component<Props = ()>>(
    storage: Arc<MemoryStorage>,
    network: Arc<StubNetwork>,
    reduce_motion: bool,
) -> Result<Headless, String> {
    let mut app = Headless::start(EngineConfig {
        environment: Environment {
            os: Os::MacOs,
            reduce_motion,
            ..Environment::default()
        },
        storage: Some(storage),
        network: Some(network),
        ..EngineConfig::new(
            Root::of::<C>()
                .tokens(embedded_theme_tokens())
                .translations(embedded_translations()),
        )
    })
    .map_err(|error| error.to_string())?;
    app.first_render()?;
    Ok(app)
}

fn storage(provider: &str) -> Arc<MemoryStorage> {
    MemoryStorage::new([
        ("hackstem.weather_provider.v1".into(), provider.into()),
        ("hackstem.language_pref.v1".into(), "en".into()),
    ])
}

fn response(status: u16, body: Value) -> StubResponse {
    let mut response = StubResponse::default();
    response.status = status;
    response.body = body.to_string().into_bytes();
    response
}

fn mwe_success() -> StubResponse {
    response(
        200,
        json!({
            "data": [{"timestamp": 1796281200000_i64, "ws100": 6.0, "gust": 8.0,
                "lpi": 0.0, "precip": 0.0, "t2m": 12.0, "rh2m": 60.0}]
        }),
    )
}

fn open_meteo_success() -> StubResponse {
    response(
        200,
        json!({
            "utc_offset_seconds": 3600,
            "hourly": {
                "time": ["2026-12-03T08:00"], "wind_speed_10m": [3.0],
                "wind_gusts_10m": [4.0], "precipitation": [0.0],
                "temperature_2m": [12.0], "relative_humidity_2m": [70.0]
            }
        }),
    )
}

fn network(mwe: StubResponse, open_meteo: StubResponse) -> Arc<StubNetwork> {
    Arc::new(StubNetwork::new([
        (format!("POST {MWE_URL}"), StubRoute::Response(mwe)),
        (
            "GET https://api.open-meteo.com/*".into(),
            StubRoute::Response(open_meteo),
        ),
    ]))
}

fn transport_error() -> StubResponse {
    transport_error_with("connection refused")
}

fn transport_error_with(message: &str) -> StubResponse {
    let mut response = StubResponse::default();
    response.error = Some(message.into());
    response
}

fn malformed_forecast() -> StubResponse {
    let mut response = StubResponse::default();
    response.status = 200;
    response.body = b"{invalid JSON".to_vec();
    response
}

fn assert_no_notice(app: &Headless) -> Result<(), String> {
    if app.screen().matches("id:forecast-notice")? {
        assert!(app.shows("Notice:"));
    } else {
        assert!(!app.screen().matches("id:forecast-status-notice")?);
    }
    assert!(
        !app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("Network unavailable"))
    );
    Ok(())
}

fn fixture_forecast() -> ForecastSeries {
    let site = config::load_embedded_sites_config().expect("sites").sites[0].clone();
    FixtureProvider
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
        .expect("fixture")
}

fn cached_forecast() -> ForecastSeries {
    OpenMeteoProvider::new(config::load_embedded_providers_config().unwrap().open_meteo)
        .parse_responses(
            &WeatherFetchSpec {
                site: config::load_embedded_sites_config().unwrap().sites[0].clone(),
                from_epoch_ms: 0,
                to_epoch_ms: 0,
                forecast_days: 2,
            },
            &[HttpResponse {
                status: 200,
                body: open_meteo_success().body,
            }],
            1_796_281_200_000,
        )
        .expect("cached Open-Meteo forecast")
}

#[test]
fn mwe_success_applies_primary_without_requesting_fallback() -> Result<(), String> {
    let storage = storage("my_weather_energy");
    let network = network(mwe_success(), open_meteo_success());
    let mut app = start::<ForecastHarness>(storage.clone(), network.clone())?;
    app.press("Refresh")?;
    app.wait_for("id:top-bar >> text:MyWeather&Energy")?;
    assert!(app.shows("Wind: 6"));
    assert_no_notice(&app)?;
    let cached: ForecastSeries = serde_json::from_str(&storage.entries()[CACHE_KEY]).unwrap();
    assert_eq!(cached.source, "my_weather_energy");
    assert_eq!(network.requests().len(), 1);
    Ok(())
}

#[test]
fn mwe_build_http_transport_and_parse_failures_use_open_meteo() -> Result<(), String> {
    for (bad_endpoint, primary) in [
        (true, mwe_success()),
        (false, response(500, json!({"error": "unavailable"}))),
        (false, transport_error()),
        (false, response(200, json!({"data": "invalid"}))),
    ] {
        let storage = storage("my_weather_energy");
        if bad_endpoint {
            let mut config = config::load_embedded_providers_config()
                .unwrap()
                .my_weather_energy;
            config.endpoint.clear();
            storage.write(StorageChange::Set(
                "hackstem.mwe_config.v1".into(),
                serde_json::to_string(&config).unwrap(),
            ));
        }
        let network = network(primary, open_meteo_success());
        let mut app = start::<ForecastHarness>(storage.clone(), network.clone())?;
        app.press("Refresh")?;
        app.wait_for("id:top-bar >> text:Open-Meteo (fallback)")?;
        app.wait_for("Loading: false")?;
        assert!(app.shows("Wind: 3"));
        assert_no_notice(&app)?;
        let cached: ForecastSeries = serde_json::from_str(&storage.entries()[CACHE_KEY]).unwrap();
        assert_eq!(cached.source, "open_meteo");
        assert_eq!(cached.hours[0].wind_speed_ms, 3.0);
        assert_eq!(
            storage.entries()["hackstem.weather_provider.v1"],
            "my_weather_energy"
        );
        let requests = network.requests();
        assert_eq!(requests.len(), if bad_endpoint { 2 } else { 3 });
        if !bad_endpoint {
            assert_eq!(requests[0].url, MWE_URL);
        }
    }
    Ok(())
}

#[test]
fn fallback_source_reacts_to_en_de_es_language_changes() -> Result<(), String> {
    for reduce_motion in [false, true] {
        let network = network(transport_error(), open_meteo_success());
        let mut app = start_with_motion::<ForecastHarness>(
            storage("my_weather_energy"),
            network.clone(),
            reduce_motion,
        )?;
        app.press("Refresh")?;
        for (locale, label, qualifier, update) in [
            (
                "EN",
                "Open-Meteo (fallback)",
                "fallback",
                "Online · updated",
            ),
            (
                "DE",
                "Open-Meteo (Ersatz)",
                "Ersatz",
                "Online · aktualisiert",
            ),
            (
                "ES",
                "Open-Meteo (respaldo)",
                "respaldo",
                "En línea · actualizado",
            ),
        ] {
            app.press(locale)?;
            app.wait_for(&format!("id:top-bar >> text:{label}"))?;
            app.wait_for(&format!(
                r"role:button[/^Hardegsen Wind Farm · Open-Meteo \({qualifier}\) · {update} \d{{2}}:\d{{2}}$/]",
            ))?;
            assert!(app.screen().matches("id:forecast-source-label")?);
            assert_no_notice(&app)?;
        }
        app.press("Use Open-Meteo")?;
        app.wait_for("id:top-bar >> text:Open-Meteo")?;
        assert_eq!(network.requests().len(), 5);
    }
    Ok(())
}

#[test]
fn explicit_device_offline_errors_keep_cache_and_report_network_unavailable() -> Result<(), String>
{
    let forecast = cached_forecast();
    let original = serde_json::to_string(&forecast).unwrap();
    for bad_endpoint in [false, true] {
        let storage = storage("my_weather_energy");
        storage.write(StorageChange::Set(CACHE_KEY.into(), original.clone()));
        if bad_endpoint {
            let mut config = config::load_embedded_providers_config()
                .unwrap()
                .my_weather_energy;
            config.endpoint.clear();
            storage.write(StorageChange::Set(
                "hackstem.mwe_config.v1".into(),
                serde_json::to_string(&config).unwrap(),
            ));
        }
        let offline = transport_error_with("network is unreachable");
        let network = network(offline.clone(), offline);
        let mut app = start::<ForecastHarness>(storage.clone(), network.clone())?;
        app.press("Refresh")?;
        app.wait_for("Notice: Network unavailable; using cached forecast")?;
        app.wait_for("id:top-bar >> text:Offline cache")?;
        assert!(app.shows(&format!("Wind: {}", forecast.hours[0].wind_speed_ms)));
        assert!(app.shows("open_meteo"));
        assert!(app.shows("Source: Cached"));
        assert_eq!(storage.entries()[CACHE_KEY], original);
        assert!(app.shows("Loading: false"));
        assert_eq!(network.requests().len(), if bad_endpoint { 2 } else { 3 });
        if bad_endpoint {
            assert!(
                network
                    .requests()
                    .iter()
                    .all(|request| request.url != MWE_URL)
            );
        }
    }
    Ok(())
}

#[test]
fn service_transport_failures_keep_the_retained_source_without_claiming_network_offline()
-> Result<(), String> {
    for cached in [true, false] {
        for (primary_message, fallback_message) in [
            (
                "connection refused: private-token",
                "network is unreachable",
            ),
            (
                "network is unreachable",
                "connection refused: private-token",
            ),
            (
                "TLS handshake failed: private-token",
                "TLS handshake failed",
            ),
            ("request timed out: private-token", "request timed out"),
        ] {
            let storage = storage("my_weather_energy");
            let forecast = if cached {
                cached_forecast()
            } else {
                fixture_forecast()
            };
            let original = serde_json::to_string(&forecast).unwrap();
            if cached {
                storage.write(StorageChange::Set(CACHE_KEY.into(), original.clone()));
            }
            let primary_failure = transport_error_with(primary_message);
            let fallback_failure = transport_error_with(fallback_message);
            let mut app = start::<ForecastHarness>(
                storage.clone(),
                network(primary_failure, fallback_failure),
            )?;
            app.press("Refresh")?;
            let retained = if cached { "cached" } else { "demo" };
            app.wait_for(&format!(
                "Notice: Forecast service unreachable; using {retained} forecast"
            ))?;
            app.wait_for("Loading: false")?;
            assert!(app.shows(if cached {
                "Source: Cached"
            } else {
                "Source: Fixture"
            }));
            assert!(!app.screen().texts().iter().any(|text| {
                text.contains("Network unavailable") || text.contains("private-token")
            }));
            assert!(app.shows(&forecast.source));
            assert!(app.shows(&format!("Wind: {}", forecast.hours[0].wind_speed_ms)));
            if cached {
                assert_eq!(storage.entries()[CACHE_KEY], original);
            } else {
                assert!(!storage.entries().contains_key(CACHE_KEY));
            }
        }
    }
    Ok(())
}

#[test]
fn invalid_mwe_config_and_open_meteo_dns_or_refusal_are_service_failures() -> Result<(), String> {
    for cached in [true, false] {
        for message in ["connection refused", "DNS lookup failed: private-token"] {
            let storage = storage("my_weather_energy");
            let forecast = if cached {
                cached_forecast()
            } else {
                fixture_forecast()
            };
            let original = serde_json::to_string(&forecast).unwrap();
            if cached {
                storage.write(StorageChange::Set(CACHE_KEY.into(), original.clone()));
            }
            let mut config = config::load_embedded_providers_config()
                .unwrap()
                .my_weather_energy;
            config.endpoint.clear();
            storage.write(StorageChange::Set(
                "hackstem.mwe_config.v1".into(),
                serde_json::to_string(&config).unwrap(),
            ));
            let failure = transport_error_with(message);
            let network = network(mwe_success(), failure);
            let mut app = start::<ForecastHarness>(storage.clone(), network.clone())?;
            app.press("Refresh")?;
            let retained = if cached { "cached" } else { "demo" };
            app.wait_for(&format!(
                "Notice: Forecast service unreachable; using {retained} forecast"
            ))?;
            assert!(!app.screen().texts().iter().any(|text| {
                text.contains("Network unavailable") || text.contains("private-token")
            }));
            assert!(app.shows(if cached {
                "Source: Cached"
            } else {
                "Source: Fixture"
            }));
            assert_eq!(network.requests().len(), 2);
            assert!(
                network
                    .requests()
                    .iter()
                    .all(|request| request.url != MWE_URL)
            );
            if cached {
                assert_eq!(storage.entries()[CACHE_KEY], original);
            } else {
                assert!(!storage.entries().contains_key(CACHE_KEY));
            }
        }
    }
    Ok(())
}

#[test]
fn service_unreachable_notice_is_localized_without_exposing_transport_details() -> Result<(), String>
{
    for (locale, notice) in [
        ("EN", "Forecast service unreachable; using demo forecast"),
        (
            "DE",
            "Vorhersagedienst nicht erreichbar; Demo-Vorhersage wird verwendet",
        ),
        (
            "ES",
            "Servicio de pronóstico inaccesible; se usa el pronóstico de demostración",
        ),
    ] {
        let mut app = start::<ForecastHarness>(
            storage("my_weather_energy"),
            network(
                transport_error_with("connection refused: private-token"),
                transport_error_with("DNS lookup failed: private-token"),
            ),
        )?;
        app.press(locale)?;
        app.press("Refresh")?;
        app.wait_for(&format!("Notice: {notice}"))?;
        assert!(!app.screen().texts().iter().any(|text| {
            text.contains("Network unavailable") || text.contains("private-token")
        }));
    }
    Ok(())
}

#[test]
fn primary_service_error_survives_fallback_transport_failure() -> Result<(), String> {
    for cached in [true, false] {
        for (primary, reason) in [
            (
                response(500, json!({"detail": "private upstream detail"})),
                "Forecast update failed (HTTP 500)",
            ),
            (
                malformed_forecast(),
                "Forecast update failed: invalid forecast data",
            ),
        ] {
            let storage = storage("my_weather_energy");
            let forecast = if cached {
                cached_forecast()
            } else {
                fixture_forecast()
            };
            let original = serde_json::to_string(&forecast).unwrap();
            if cached {
                storage.write(StorageChange::Set(CACHE_KEY.into(), original.clone()));
            }
            let network = network(primary, transport_error());
            let mut app = start::<ForecastHarness>(storage.clone(), network.clone())?;
            app.press("Refresh")?;
            let retained = if cached { "cached" } else { "demo" };
            app.wait_for(&format!("Notice: {reason}; using {retained} forecast"))?;
            app.wait_for("Loading: false")?;
            assert!(app.shows(if cached {
                "Source: Cached"
            } else {
                "Source: Fixture"
            }));
            assert!(app.screen().matches(if cached {
                "id:top-bar >> text:Offline cache"
            } else {
                "id:top-bar >> text:Demo forecast"
            })?);
            assert!(app.shows(&forecast.source));
            assert!(app.shows(&format!("Wind: {}", forecast.hours[0].wind_speed_ms)));
            assert!(!app.screen().texts().iter().any(|text| {
                text.contains("Network unavailable") || text.contains("private upstream detail")
            }));
            if cached {
                assert_eq!(storage.entries()[CACHE_KEY], original);
            } else {
                assert!(!storage.entries().contains_key(CACHE_KEY));
            }
            assert_eq!(network.requests().len(), 3);
        }
    }
    Ok(())
}

#[test]
fn any_http_response_in_a_failed_batch_rules_out_network_unavailable() -> Result<(), String> {
    for provider in ["my_weather_energy", "open_meteo"] {
        for cached in [true, false] {
            for (optional, reason) in [
                (open_meteo_success(), "Forecast service unreachable"),
                (
                    response(503, json!({})),
                    "Forecast update failed (HTTP 503)",
                ),
            ] {
                let storage = storage(provider);
                let original = serde_json::to_string(&cached_forecast()).unwrap();
                if cached {
                    storage.write(StorageChange::Set(CACHE_KEY.into(), original.clone()));
                }
                let offline = transport_error_with("network is unreachable");
                let network = Arc::new(StubNetwork::new([
                    (
                        format!("POST {MWE_URL}"),
                        StubRoute::Response(offline.clone()),
                    ),
                    (
                        "GET https://api.open-meteo.com/*".into(),
                        StubRoute::Handler(Arc::new(move |request, reply| {
                            reply.send(if request.url.contains("lightning_potential") {
                                optional.clone()
                            } else {
                                offline.clone()
                            });
                        })),
                    ),
                ]));
                let mut app = start::<ForecastHarness>(storage.clone(), network.clone())?;
                app.press("Refresh")?;
                let retained = if cached { "cached" } else { "demo" };
                app.wait_for(&format!("Notice: {reason}; using {retained} forecast"))?;
                app.wait_for("Loading: false")?;
                assert!(app.shows(if cached {
                    "Source: Cached"
                } else {
                    "Source: Fixture"
                }));
                assert!(
                    !app.screen()
                        .texts()
                        .iter()
                        .any(|text| text.contains("Network unavailable"))
                );
                if cached {
                    assert_eq!(storage.entries()[CACHE_KEY], original);
                } else {
                    assert!(!storage.entries().contains_key(CACHE_KEY));
                }
                assert_eq!(
                    network.requests().len(),
                    if provider == "my_weather_energy" {
                        3
                    } else {
                        2
                    }
                );
            }
        }
    }
    Ok(())
}

#[test]
fn final_http_and_parse_failures_report_service_errors_with_the_actual_retained_source()
-> Result<(), String> {
    for cached in [true, false] {
        for (secondary, reason) in [
            (
                response(500, json!({"detail": "private upstream detail"})),
                "Forecast update failed (HTTP 500)",
            ),
            (
                response(401, json!({})),
                "Forecast update failed (HTTP 401)",
            ),
            (
                response(404, json!({})),
                "Forecast update failed (HTTP 404)",
            ),
            (
                response(200, json!({})),
                "Forecast update failed: invalid forecast data",
            ),
            (
                malformed_forecast(),
                "Forecast update failed: invalid forecast data",
            ),
        ] {
            let storage = storage("my_weather_energy");
            let original = serde_json::to_string(&cached_forecast()).unwrap();
            if cached {
                storage.write(StorageChange::Set(CACHE_KEY.into(), original.clone()));
            }
            let network = network(response(500, json!({})), secondary);
            let mut app = start::<ForecastHarness>(storage.clone(), network.clone())?;
            app.press("Refresh")?;
            let retained = if cached { "cached" } else { "demo" };
            app.wait_for(&format!("Notice: {reason}; using {retained} forecast"))?;
            app.wait_for("Loading: false")?;
            assert!(app.shows(if cached {
                "Source: Cached"
            } else {
                "Source: Fixture"
            }));
            assert!(app.screen().matches(if cached {
                "id:top-bar >> text:Offline cache"
            } else {
                "id:top-bar >> text:Demo forecast"
            })?);
            assert!(!app.screen().texts().iter().any(|text| {
                text.contains("Network unavailable")
                    || text.contains("private upstream detail")
                    || (!cached && text.to_lowercase().contains("cached"))
            }));
            if cached {
                assert_eq!(storage.entries()[CACHE_KEY], original);
            } else {
                assert!(!storage.entries().contains_key(CACHE_KEY));
            }
            assert_eq!(network.requests().len(), 3);
        }
    }
    Ok(())
}

#[test]
fn transport_failure_without_cache_keeps_fixture_and_reports_demo_data() -> Result<(), String> {
    let storage = storage("my_weather_energy");
    let offline = transport_error_with("The Internet connection appears to be offline");
    let mut app = start::<ForecastHarness>(storage.clone(), network(offline.clone(), offline))?;
    app.press("Refresh")?;
    app.wait_for("Notice: Network unavailable; using demo forecast")?;
    assert!(app.shows("Source: Fixture"));
    assert!(app.screen().matches("id:top-bar >> text:Demo forecast")?);
    assert!(
        !app.screen()
            .texts()
            .iter()
            .any(|text| text.to_lowercase().contains("cache"))
    );
    assert!(!storage.entries().contains_key(CACHE_KEY));
    Ok(())
}

#[test]
fn a_later_successful_fallback_clears_the_previous_service_notice() -> Result<(), String> {
    let attempts = Mutex::new(0);
    let network = Arc::new(StubNetwork::new([
        (
            format!("POST {MWE_URL}"),
            StubRoute::Response(transport_error()),
        ),
        (
            "GET https://api.open-meteo.com/*".into(),
            StubRoute::Handler(Arc::new(move |_, reply| {
                let mut attempts = attempts.lock().unwrap();
                let response = if *attempts < 2 {
                    transport_error()
                } else {
                    open_meteo_success()
                };
                *attempts += 1;
                reply.send(response);
            })),
        ),
    ]));
    let mut app = start::<ForecastHarness>(storage("my_weather_energy"), network)?;
    app.press("Refresh")?;
    app.wait_for("Notice: Forecast service unreachable; using demo forecast")?;
    app.press("Refresh")?;
    app.wait_for("id:top-bar >> text:Open-Meteo (fallback)")?;
    assert!(app.shows("Wind: 3"));
    assert_no_notice(&app)?;
    Ok(())
}

#[test]
fn refresh_retries_the_selected_primary_after_a_successful_fallback() -> Result<(), String> {
    let attempts = Mutex::new(0);
    let network = Arc::new(StubNetwork::new([
        (
            format!("POST {MWE_URL}"),
            StubRoute::Handler(Arc::new(move |_, reply| {
                let mut attempts = attempts.lock().unwrap();
                let response = if *attempts == 0 {
                    transport_error()
                } else {
                    mwe_success()
                };
                *attempts += 1;
                reply.send(response);
            })),
        ),
        (
            "GET https://api.open-meteo.com/*".into(),
            StubRoute::Response(open_meteo_success()),
        ),
    ]));
    let mut app = start::<ForecastHarness>(storage("my_weather_energy"), network.clone())?;
    app.press("Refresh")?;
    app.wait_for("id:top-bar >> text:Open-Meteo (fallback)")?;
    app.press("Refresh")?;
    app.wait_for("id:top-bar >> text:MyWeather&Energy")?;
    assert!(app.shows("Wind: 6"));
    assert_no_notice(&app)?;
    assert_eq!(network.requests().len(), 4);
    Ok(())
}

#[test]
fn direct_open_meteo_uses_its_own_label_and_never_requests_mwe() -> Result<(), String> {
    let network = network(mwe_success(), open_meteo_success());
    let mut app = start::<ForecastHarness>(storage("open_meteo"), network.clone())?;
    app.press("Refresh")?;
    app.wait_for("id:top-bar >> text:Open-Meteo")?;
    assert_no_notice(&app)?;
    assert_eq!(network.requests().len(), 2);
    assert!(
        network
            .requests()
            .iter()
            .all(|request| request.url.contains("api.open-meteo.com"))
    );
    Ok(())
}

#[test]
fn direct_open_meteo_failure_keeps_cache() -> Result<(), String> {
    let storage = storage("open_meteo");
    let original = serde_json::to_string(&cached_forecast()).unwrap();
    storage.write(StorageChange::Set(CACHE_KEY.into(), original.clone()));
    let network = network(mwe_success(), transport_error());
    let mut app = start::<ForecastHarness>(storage.clone(), network.clone())?;
    app.press("Refresh")?;
    app.wait_for("Notice: Forecast service unreachable; using cached forecast")?;
    assert_eq!(storage.entries()[CACHE_KEY], original);
    assert!(
        network
            .requests()
            .iter()
            .all(|request| request.url != MWE_URL)
    );
    Ok(())
}

#[test]
fn fixture_cache_and_primary_source_labels_switch_in_three_languages() -> Result<(), String> {
    let network = network(mwe_success(), open_meteo_success());
    let mut app = start::<ForecastHarness>(storage("fixture"), network.clone())?;
    for (locale, fixture, data_time) in [
        ("EN", "Demo forecast", "Data from 08:00"),
        ("DE", "Demo-Vorhersage", "Daten von 08:00"),
        ("ES", "Pronóstico de demostración", "Datos de las 08:00"),
    ] {
        app.press(locale)?;
        app.wait_for(&format!("id:top-bar >> text:{fixture}"))?;
        app.wait_for(&format!("id:top-bar >> text:{data_time}"))?;
    }
    app.press("Use MWE")?;
    app.wait_for("id:top-bar >> text:MyWeather&Energy")?;
    app.press("Use Open-Meteo")?;
    app.wait_for("id:top-bar >> text:Open-Meteo")?;
    app.press("Offline")?;
    let requests = network.requests().len();
    for (locale, label, accessible_label) in [
        ("EN", "Offline cache", r"Offline cache.*Offline · data from"),
        ("DE", "Offline-Cache", r"Offline-Cache.*Offline · Daten von"),
        (
            "ES",
            "Caché sin conexión",
            r"Caché sin conexión.*Sin conexión · datos de",
        ),
    ] {
        app.press(locale)?;
        app.wait_for(&format!("id:top-bar >> text:{label}"))?;
        app.wait_for(&format!(
            r"role:button[/^Hardegsen Wind Farm · {accessible_label} \d{{2}}:\d{{2}}$/]",
        ))?;
    }
    app.press("Refresh")?;
    assert_eq!(network.requests().len(), requests);
    assert!(!app.shows("Network unavailable"));
    Ok(())
}

#[test]
fn successful_fallback_has_no_failure_strip_in_the_real_app() -> Result<(), String> {
    let mut app = start::<hackstem_app::App>(
        storage("my_weather_energy"),
        network(transport_error(), open_meteo_success()),
    )?;
    app.press_key("mod+r")?;
    app.wait_for("id:top-bar >> text:Open-Meteo (fallback)")?;
    assert_no_notice(&app)?;
    Ok(())
}

#[test]
fn real_app_strip_renders_the_actual_network_http_and_parse_notice() -> Result<(), String> {
    for cached in [true, false] {
        for (primary, secondary, reason) in [
            (
                transport_error_with("network is unreachable"),
                transport_error_with("network is unreachable"),
                "Network unavailable",
            ),
            (
                transport_error(),
                transport_error(),
                "Forecast service unreachable",
            ),
            (
                response(500, json!({})),
                transport_error(),
                "Forecast update failed (HTTP 500)",
            ),
            (
                malformed_forecast(),
                transport_error(),
                "Forecast update failed: invalid forecast data",
            ),
            (
                response(500, json!({})),
                response(500, json!({})),
                "Forecast update failed (HTTP 500)",
            ),
            (
                response(500, json!({})),
                malformed_forecast(),
                "Forecast update failed: invalid forecast data",
            ),
        ] {
            let storage = storage("my_weather_energy");
            if cached {
                storage.write(StorageChange::Set(
                    CACHE_KEY.into(),
                    serde_json::to_string(&cached_forecast()).unwrap(),
                ));
            }
            let mut app = start::<hackstem_app::App>(storage, network(primary, secondary))?;
            app.press_key("mod+r")?;
            let retained = if cached { "cached" } else { "demo" };
            app.wait_for(&format!("{reason}; using {retained} forecast"))?;
            assert!(app.screen().matches("id:forecast-status-notice")?);
            assert_eq!(
                app.screen()
                    .texts()
                    .iter()
                    .any(|text| text.contains("Network unavailable")),
                reason == "Network unavailable",
            );
        }
    }
    Ok(())
}

#[test]
fn fixture_stays_demo_on_initialization_and_offline_toggle_even_when_saved() -> Result<(), String> {
    for saved in [true, false] {
        for initially_offline in [true, false] {
            let storage = storage("fixture");
            if saved {
                storage.write(StorageChange::Set(
                    CACHE_KEY.into(),
                    serde_json::to_string(&fixture_forecast()).unwrap(),
                ));
            }
            if initially_offline {
                storage.write(StorageChange::Set(
                    "hackstem.offline_mode.v1".into(),
                    "1".into(),
                ));
            }
            let network = network(mwe_success(), open_meteo_success());
            let mut app = start::<ForecastHarness>(storage, network.clone())?;
            assert!(app.shows("Source: Fixture"));
            assert!(app.screen().matches("id:top-bar >> text:Demo forecast")?);
            app.press("Offline")?;
            app.press("Refresh")?;
            app.wait_for("Notice: Offline mode: using demo forecast (no network call)")?;
            assert!(app.shows("Source: Fixture"));
            assert!(app.screen().matches("id:top-bar >> text:Demo forecast")?);
            assert!(!app.screen().texts().iter().any(|text| {
                text.to_lowercase().contains("cache") || text.contains("Network unavailable")
            }));
            assert!(network.requests().is_empty());
        }
    }
    Ok(())
}

#[test]
fn pending_fallback_keeps_demo_data_without_a_failure_notice() -> Result<(), String> {
    let held: Arc<Mutex<Vec<StubReply>>> = Arc::new(Mutex::new(Vec::new()));
    let replies = held.clone();
    let network = Arc::new(StubNetwork::new([
        (
            format!("POST {MWE_URL}"),
            StubRoute::Response(transport_error()),
        ),
        (
            "GET https://api.open-meteo.com/*".into(),
            StubRoute::Handler(Arc::new(move |request, reply| {
                if request.url.contains("lightning_potential") {
                    reply.send(transport_error());
                } else {
                    replies.lock().unwrap().push(reply);
                }
            })),
        ),
    ]));
    let mut app = start::<ForecastHarness>(storage("my_weather_energy"), network)?;
    app.press("Refresh")?;
    app.wait_until("fallback pending", Duration::from_secs(2), |_| {
        !held.lock().unwrap().is_empty()
    })?;
    assert!(app.shows("Loading: true"));
    assert!(app.shows("fixture"));
    assert_no_notice(&app)?;
    held.lock()
        .unwrap()
        .pop()
        .unwrap()
        .send(open_meteo_success());
    app.wait_for("id:top-bar >> text:Open-Meteo (fallback)")?;
    assert!(app.shows("Wind: 3"));
    assert_no_notice(&app)?;
    Ok(())
}
