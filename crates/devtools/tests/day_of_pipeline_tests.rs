use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hackstem_core::ForecastSeries;
use hackstem_core::config::{decode_base64_flexible, parse_mwe_config, parse_tasks_config};
use hackstem_devtools::day_of_surprise::Surprise;

struct MockProcess(Child);

impl Drop for MockProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn temp_dir(seed: u64) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "hackstem-day-of-{seed}-{}-{nonce}",
        std::process::id()
    ))
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("reserve free port")
        .local_addr()
        .expect("local address")
        .port()
}

fn wait_for_mock(endpoint: &str) {
    let authority = endpoint
        .strip_prefix("http://")
        .and_then(|value| value.split('/').next())
        .expect("mock endpoint authority");
    for _ in 0..100 {
        if TcpStream::connect(authority).is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("mwe-mock did not start at {endpoint}");
}

fn run_success(binary: &str, args: &[&str]) -> String {
    let output = Command::new(binary)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("run {binary}: {error}"));
    assert!(
        output.status.success(),
        "{binary} failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
}

#[test]
fn seeded_day_of_pipeline_runs_probe_provider_import_and_cases_for_every_extra() {
    let seeds = [1, 5, 8];
    let mut exercised_extras = std::collections::BTreeSet::new();

    for seed in seeds {
        let surprise = Surprise::generate(seed);
        exercised_extras.insert(surprise.extra_variable.clone());
        let directory = temp_dir(seed);
        std::fs::create_dir_all(&directory).expect("create rehearsal directory");
        surprise
            .write_package(&directory)
            .expect("write surprise package");

        let endpoint = format!("http://127.0.0.1:{}/forecast", free_port());
        let mapping_path = directory.join("probe-mapping.toml");
        let mock_config = directory.join("mwe-mock.toml");
        write(
            &mock_config,
            &surprise.config_toml().expect("serialize mock config"),
        );
        let bind = endpoint
            .strip_prefix("http://")
            .unwrap()
            .strip_suffix("/forecast")
            .unwrap();
        let mut mock = MockProcess(
            Command::new(env!("CARGO_BIN_EXE_mwe-mock"))
                .args(["--config", mock_config.to_str().unwrap(), "--bind", bind])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("start mwe-mock process"),
        );
        wait_for_mock(&endpoint);

        let probe_output = run_success(
            env!("CARGO_BIN_EXE_mwe-probe"),
            &[
                "--endpoint",
                &endpoint,
                "--site",
                "hardegsen",
                "--out-toml",
                mapping_path.to_str().unwrap(),
            ],
        );
        assert!(probe_output.contains("MWE probe:"), "{probe_output}");
        assert!(mapping_path.exists(), "mwe-probe did not emit TOML");
        let verified_mapping_path = directory.join("verified-mwe.toml");
        run_success(
            env!("CARGO_BIN_EXE_day-of-surprise"),
            &[
                "--seed",
                &seed.to_string(),
                "--out",
                directory.to_str().unwrap(),
                "--apply-probe",
                mapping_path.to_str().unwrap(),
                "--mapping-out",
                verified_mapping_path.to_str().unwrap(),
            ],
        );
        assert!(
            verified_mapping_path.exists(),
            "catalog overlay omitted mapping"
        );

        let forecast_path = directory.join("forecast-series.json");
        let deeplink_path = directory.join("mwe.deeplink");
        let export_output = run_success(
            env!("CARGO_BIN_EXE_mwe-probe"),
            &[
                "--mwe-config",
                verified_mapping_path.to_str().unwrap(),
                "--out-forecast",
                forecast_path.to_str().unwrap(),
                "--out-deeplink",
                deeplink_path.to_str().unwrap(),
            ],
        );
        assert!(
            export_output.contains("Parsed 162 forecast hours"),
            "{export_output}"
        );
        let mwe_link = std::fs::read_to_string(deeplink_path).expect("MWE deeplink output");
        let mwe_toml = String::from_utf8(
            decode_base64_flexible(mwe_link.split_once("?mwe=").unwrap().1).unwrap(),
        )
        .unwrap();
        let parsed_mapping = parse_mwe_config(&mwe_toml).expect("parse emitted MWE deeplink");
        assert_eq!(
            parsed_mapping.variables.extra[&surprise.extra_variable],
            surprise.config.variable_ids[&surprise.extra_variable]
        );

        let forecast_text = std::fs::read_to_string(&forecast_path).expect("forecast output");
        let forecast: ForecastSeries =
            serde_json::from_str(&forecast_text).expect("ForecastSeries");
        assert!(forecast.hours.iter().any(|hour| {
            hour.extra
                .get(&surprise.extra_variable)
                .is_some_and(|value| *value > 0.0)
        }));
        assert!(forecast.hours.iter().all(|hour| {
            hour.extra.contains_key(&surprise.extra_variable)
                && hour.extra.keys().all(|key| key == &surprise.extra_variable)
        }));

        let threshold_path = directory.join("thresholds.csv");
        let tasks_path = directory.join("tasks.toml");
        let import_output = run_success(
            env!("CARGO_BIN_EXE_thresholds-import"),
            &[
                threshold_path.to_str().unwrap(),
                "--out",
                tasks_path.to_str().unwrap(),
                "--deeplink",
            ],
        );
        let tasks_link = import_output
            .lines()
            .find(|line| line.starts_with("fieldsafety://config?tasks="))
            .expect("threshold importer deeplink");
        let tasks_toml = String::from_utf8(
            decode_base64_flexible(tasks_link.split_once("?tasks=").unwrap().1).unwrap(),
        )
        .unwrap();
        let tasks = parse_tasks_config(&tasks_toml).expect("parse emitted tasks deeplink");
        assert!(
            tasks.tasks[0]
                .thresholds
                .extra
                .contains_key(&surprise.extra_variable)
        );

        let case_path = directory.join("cases.json");
        let check_output = run_success(
            env!("CARGO_BIN_EXE_check-cases"),
            &[
                case_path.to_str().unwrap(),
                "--tasks",
                tasks_path.to_str().unwrap(),
                "--forecast",
                forecast_path.to_str().unwrap(),
            ],
        );
        assert!(check_output.contains("3/3 passed"), "{check_output}");

        mock.0.kill().expect("stop mwe-mock process");
        mock.0.wait().expect("reap mwe-mock process");
        std::fs::remove_dir_all(directory).expect("remove rehearsal directory");
    }

    assert_eq!(
        exercised_extras,
        [
            "icing_idx".to_owned(),
            "wave_h".to_owned(),
            "wind_shear".to_owned()
        ]
        .into()
    );
}
