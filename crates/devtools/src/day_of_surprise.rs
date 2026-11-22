//! Deterministic generator for organizer-style day-of rehearsal packages.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::mwe_mock::{MockConfig, ResponseShape, TimeFormat};

const SHAPES: [ResponseShape; 4] = [
    ResponseShape::Rows,
    ResponseShape::Columns,
    ResponseShape::Nested,
    ResponseShape::Csv,
];
const TIMES: [TimeFormat; 4] = [
    TimeFormat::EpochMs,
    TimeFormat::EpochS,
    TimeFormat::Iso,
    TimeFormat::IsoOffset,
];
const WIND: [&str; 3] = ["m/s", "km/h", "knots"];
const TEMP: [&str; 2] = ["C", "K"];
const LIGHTNING: [&str; 2] = ["%", "0-1"];
const EXTRA: [(&str, &str, &str, &str); 3] = [
    ("wave_h", "Wave height", "m", "max"),
    ("wind_shear", "Wind shear", "m/s", "max"),
    ("icing_idx", "Icing index", "index", "max"),
];
const STANDARD: [&str; 8] = [
    "wind_speed_ms",
    "wind_gust_ms",
    "lightning_probability_pct",
    "precipitation_mm_h",
    "temperature_2m_c",
    "relative_humidity_pct",
    "visibility_m",
    "snowfall_cm_h",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Surprise {
    pub seed: u64,
    pub config: MockConfig,
    pub extra_variable: String,
    pub extra_label: String,
    pub extra_unit: String,
    pub shape_name: String,
    pub time_name: String,
}

impl Surprise {
    pub fn generate(seed: u64) -> Self {
        let mut rng = SplitMix64(seed);
        let shape = SHAPES[rng.index(SHAPES.len())];
        let time = TIMES[rng.index(TIMES.len())];
        let extra_index = rng.index(EXTRA.len());
        let (extra_variable, extra_label, extra_unit, _) = EXTRA[extra_index];
        let numeric_ids = rng.next() & 1 == 1;
        let mut variable_ids = BTreeMap::new();
        for (index, canonical) in STANDARD.into_iter().chain([extra_variable]).enumerate() {
            let id = if numeric_ids {
                format!("{}", 300 + (rng.next() % 700) + index as u64 * 1000)
            } else {
                format!(
                    "q{:04x}{}",
                    rng.next() & 0xffff,
                    (b'a' + (index % 26) as u8) as char
                )
            };
            variable_ids.insert(canonical.to_owned(), id);
        }
        let mut config = MockConfig {
            shape,
            time_format: time,
            timestamp_field: format!("valid_at_{:x}", rng.next() & 0xfff),
            wind_unit: WIND[rng.index(WIND.len())].into(),
            temp_unit: TEMP[rng.index(TEMP.len())].into(),
            lightning_unit: LIGHTNING[rng.index(LIGHTNING.len())].into(),
            numeric_ids,
            variable_ids,
            ..MockConfig::default()
        };
        let (limit, warn): (f64, f64) = match extra_variable {
            "icing_idx" => (0.5, 0.3),
            "wave_h" => (1.8, 1.5),
            _ => (2.5, 2.0),
        };
        config.extra_hourly_values.insert(
            extra_variable.into(),
            BTreeMap::from([
                ("12".into(), warn),
                ("13".into(), warn),
                ("14".into(), limit + (limit * 0.2).max(0.1)),
                ("15".into(), limit + (limit * 0.2).max(0.1)),
            ]),
        );
        config.bind = "127.0.0.1:8787".into();
        Self {
            seed,
            shape_name: shape_name(shape).into(),
            time_name: time_name(time).into(),
            config,
            extra_variable: extra_variable.into(),
            extra_label: extra_label.into(),
            extra_unit: extra_unit.into(),
        }
    }

    pub fn write_package(&self, directory: &Path) -> Result<(), String> {
        std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        let mock = toml::to_string(&self.config).map_err(|error| error.to_string())?;
        std::fs::write(directory.join("mwe-mock.toml"), mock).map_err(|error| error.to_string())?;
        std::fs::write(
            directory.join("mwe-mapping.toml"),
            self.provider_mapping_toml("http://127.0.0.1:8787/forecast"),
        )
        .map_err(|error| error.to_string())?;
        std::fs::write(directory.join("thresholds.csv"), self.threshold_csv())
            .map_err(|error| error.to_string())?;
        std::fs::write(directory.join("cases.json"), self.cases_json())
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    pub fn threshold_csv(&self) -> String {
        let (limit, warn) = match self.extra_variable.as_str() {
            "icing_idx" => ("0.5", "0.3"),
            "wave_h" => ("1.8", "1.5"),
            _ => ("2.5", "2.0"),
        };
        let headers = [
            "id",
            "name",
            "role",
            "priority",
            "min_consecutive_hours",
            "working_start_hour",
            "working_end_hour",
            "wind_unit",
            "temp_unit",
            "wind_speed_ms_limit",
            "wind_speed_ms_warn",
            "wind_gust_ms_limit",
            "wind_gust_ms_warn",
            "lightning_probability_pct_limit",
            "lightning_probability_pct_warn",
            "precipitation_mm_h_limit",
            "precipitation_mm_h_warn",
            "temperature_min_c_limit",
            "temperature_min_c_warn",
            "temperature_max_c_limit",
            "temperature_max_c_warn",
            "relative_humidity_pct_limit",
            "relative_humidity_pct_warn",
            "visibility_min_m_limit",
            "visibility_min_m_warn",
            "snowfall_cm_h_limit",
            "snowfall_cm_h_warn",
        ];
        let mut row = vec![String::new(); headers.len() + 5];
        for (column, value) in [
            ("id", "rehearsal_task"),
            ("name", "Temporary organizer task"),
            ("role", "technician"),
            ("priority", "high"),
            ("min_consecutive_hours", "2"),
            ("working_start_hour", "6"),
            ("working_end_hour", "20"),
            ("wind_unit", "m/s"),
            ("temp_unit", "C"),
        ] {
            let index = headers.iter().position(|header| *header == column).unwrap();
            row[index] = value.to_owned();
        }
        row[headers.len()] = limit.to_owned();
        row[headers.len() + 1] = warn.to_owned();
        row[headers.len() + 2] = "max".to_owned();
        row[headers.len() + 3] = self.extra_unit.clone();
        row[headers.len() + 4] = self.extra_label.clone();
        let extra_headers = [
            format!("extra.{}.limit", self.extra_variable),
            format!("extra.{}.warn", self.extra_variable),
            format!("extra.{}.direction", self.extra_variable),
            format!("extra.{}.unit", self.extra_variable),
            format!("extra.{}.label", self.extra_variable),
        ];
        let mut output = headers.join(",");
        output.push(',');
        output.push_str(&extra_headers.join(","));
        output.push('\n');
        output.push_str(&row.join(","));
        output.push('\n');
        output
    }

    pub fn cases_json(&self) -> String {
        serde_json::to_string_pretty(&serde_json::json!({ "cases": [
            {"id":"normal-period","task":"rehearsal_task","site":"hardegsen","date":"2026-12-04","start":"08:00","end":"10:00","expected_action":"Go"},
            {"id":"extra-warning-period","task":"rehearsal_task","site":"hardegsen","date":"2026-12-03","start":"12:00","end":"14:00","expected_action":"Go","expected_risk":"Caution"},
            {"id":"extra-over-limit-period","task":"rehearsal_task","site":"hardegsen","date":"2026-12-03","start":"14:00","end":"16:00","expected_action":"Delay","expected_hazards":[self.extra_variable]}
        ] })).expect("JSON serialization cannot fail")
    }

    pub fn config_toml(&self) -> Result<String, String> {
        toml::to_string(&self.config).map_err(|error| error.to_string())
    }

    pub fn provider_mapping_toml(&self, endpoint: &str) -> String {
        let time_unit = if self.config.time_format == TimeFormat::EpochS {
            "epoch_s"
        } else {
            "epoch_ms"
        };
        let mut output = format!(
            "[my_weather_energy]\nendpoint = {}\nauth_header = \"\"\nauth_value = \"\"\ntime_unit = {}\ntimestamp_field = {}\n\n[my_weather_energy.variables]\n",
            toml_string(endpoint),
            toml_string(time_unit),
            toml_string(&self.config.timestamp_field),
        );
        for canonical in STANDARD {
            output.push_str(&format!(
                "{canonical} = {}\n",
                toml_string(
                    self.config
                        .variable_ids
                        .get(canonical)
                        .map(String::as_str)
                        .unwrap_or("")
                )
            ));
        }
        output.push_str("\n[my_weather_energy.variables.extra]\n");
        output.push_str(&format!(
            "{} = {}\n",
            toml_string(&self.extra_variable),
            toml_string(
                self.config
                    .variable_ids
                    .get(&self.extra_variable)
                    .map(String::as_str)
                    .unwrap_or("")
            )
        ));
        output.push_str(&format!(
            "\n[my_weather_energy.units]\nwind = {}\ntemperature = {}\nlightning = {}\nprecipitation = \"mm/h\"\nprecipitation_interval_hours = 1.0\nvisibility = \"m\"\nsnowfall = \"cm/h\"\n",
            toml_string(&self.config.wind_unit),
            toml_string(&self.config.temp_unit),
            toml_string(&self.config.lightning_unit),
        ));
        output
    }

    pub fn apply_organizer_catalog(&self, probe_toml: &str) -> Result<String, String> {
        use hackstem_core::config::parse_mwe_config;

        #[derive(Serialize)]
        struct Wrapped<'a> {
            my_weather_energy: &'a hackstem_core::MyWeatherEnergyConfig,
        }

        let mut config = parse_mwe_config(probe_toml).map_err(|error| error.to_string())?;
        config.variables.wind_speed_ms = self.config.variable_ids["wind_speed_ms"].clone();
        config.variables.wind_gust_ms = self.config.variable_ids["wind_gust_ms"].clone();
        config.variables.lightning_probability_pct =
            self.config.variable_ids["lightning_probability_pct"].clone();
        config.variables.precipitation_mm_h =
            self.config.variable_ids["precipitation_mm_h"].clone();
        config.variables.temperature_2m_c = self.config.variable_ids["temperature_2m_c"].clone();
        config.variables.relative_humidity_pct =
            self.config.variable_ids["relative_humidity_pct"].clone();
        config.variables.visibility_m = self.config.variable_ids["visibility_m"].clone();
        config.variables.snowfall_cm_h = self.config.variable_ids["snowfall_cm_h"].clone();
        config.variables.extra.clear();
        config.variables.extra.insert(
            self.extra_variable.clone(),
            self.config.variable_ids[&self.extra_variable].clone(),
        );
        config.units.wind = self.config.wind_unit.clone();
        config.units.temperature = self.config.temp_unit.clone();
        config.units.lightning = self.config.lightning_unit.clone();
        toml::to_string(&Wrapped {
            my_weather_energy: &config,
        })
        .map_err(|error| error.to_string())
    }
}

fn toml_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn write_forecast_from_endpoint(
    config_toml: &str,
    endpoint: &str,
    output: &Path,
) -> Result<usize, String> {
    use chrono::{Duration, Utc};
    use hackstem_core::{Site, config::parse_mwe_config};
    use hackstem_providers::{
        HttpResponse, WeatherFetchSpec, WeatherProvider,
        weather::my_weather_energy::MyWeatherEnergyProvider,
    };

    let mut config = parse_mwe_config(config_toml).map_err(|error| error.to_string())?;
    config.endpoint = endpoint.to_owned();
    let provider = MyWeatherEnergyProvider::new(config.clone());
    let site = Site {
        id: "hardegsen".into(),
        name: "Hardegsen Wind Farm".into(),
        lat: 51.65,
        lon: 9.83,
        timezone: "Europe/Berlin".into(),
    };
    let now = Utc::now();
    let spec = WeatherFetchSpec {
        site,
        from_epoch_ms: now.timestamp_millis(),
        to_epoch_ms: (now + Duration::days(7)).timestamp_millis(),
        forecast_days: 7,
    };
    let request = provider
        .build_requests(&spec)
        .map_err(|error| error.to_string())?
        .into_iter()
        .next()
        .ok_or("provider built no request")?;
    let response = crate::mwe_probe::request(
        endpoint,
        &serde_json::from_slice(
            request
                .body
                .as_deref()
                .ok_or("provider request has no body")?,
        )
        .map_err(|error| error.to_string())?,
        &config.auth_header,
        &config.auth_value,
    )?;
    let forecast = provider
        .parse_responses(
            &spec,
            &[HttpResponse {
                status: 200,
                body: response,
            }],
            now.timestamp_millis(),
        )
        .map_err(|error| error.to_string())?;
    let count = forecast.hours.len();
    let bytes = serde_json::to_vec_pretty(&forecast).map_err(|error| error.to_string())?;
    std::fs::write(output, bytes).map_err(|error| error.to_string())?;
    Ok(count)
}

fn shape_name(shape: ResponseShape) -> &'static str {
    match shape {
        ResponseShape::Rows => "rows",
        ResponseShape::Columns => "columns",
        ResponseShape::Nested => "nested",
        ResponseShape::Csv => "csv",
    }
}

fn time_name(time: TimeFormat) -> &'static str {
    match time {
        TimeFormat::EpochMs => "epoch_ms",
        TimeFormat::EpochS => "epoch_s",
        TimeFormat::Iso => "iso",
        TimeFormat::IsoOffset => "iso_offset",
    }
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        value ^ (value >> 31)
    }
    fn index(&mut self, length: usize) -> usize {
        (self.next() % length as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_reproduces_package_contents() {
        let left = Surprise::generate(41);
        let right = Surprise::generate(41);
        assert_eq!(left.config_toml().unwrap(), right.config_toml().unwrap());
        assert_eq!(left.shape_name, right.shape_name);
        assert_eq!(left.time_name, right.time_name);
        assert_eq!(left.extra_variable, right.extra_variable);
        assert_eq!(left.threshold_csv(), right.threshold_csv());
        assert_eq!(left.cases_json(), right.cases_json());
    }

    #[test]
    fn seeds_change_shape_time_units_ids_and_extra_variable() {
        let generated: Vec<_> = (0..64).map(Surprise::generate).collect();
        assert!(
            generated
                .iter()
                .map(|item| item.shape_name.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                > 1
        );
        assert!(
            generated
                .iter()
                .map(|item| item.time_name.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                > 1
        );
        assert!(
            generated
                .iter()
                .map(|item| item.config.wind_unit.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                > 1
        );
        assert!(
            generated
                .iter()
                .map(|item| item.extra_variable.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                > 1
        );
        assert_ne!(
            generated[0].config.variable_ids,
            generated[1].config.variable_ids
        );
        for item in &generated {
            for canonical in STANDARD.into_iter().chain([item.extra_variable.as_str()]) {
                assert_ne!(item.config.variable_ids.get(canonical).unwrap(), canonical);
            }
        }
    }

    #[test]
    fn generated_mapping_and_threshold_deeplinks_parse_back() {
        use hackstem_core::config::{decode_base64_flexible, parse_mwe_config, parse_tasks_config};

        for seed in [1, 8] {
            let generated = Surprise::generate(seed);
            let mapping = generated.provider_mapping_toml("http://127.0.0.1:8787/forecast");
            let mwe_link = format!(
                "fieldsafety://config?mwe={}",
                hackstem_core::config::encode_base64_url(mapping.as_bytes())
            );
            let mwe_encoded = mwe_link.split_once("?mwe=").unwrap().1;
            let mwe_text = String::from_utf8(decode_base64_flexible(mwe_encoded).unwrap()).unwrap();
            let mwe = parse_mwe_config(&mwe_text).unwrap();
            assert_eq!(mwe.timestamp_field, generated.config.timestamp_field);
            assert_eq!(
                mwe.variables.extra[&generated.extra_variable],
                generated.config.variable_ids[&generated.extra_variable]
            );

            let imported =
                crate::thresholds_import::import_text(&generated.threshold_csv(), false).unwrap();
            let tasks_encoded = imported.deeplink.split_once("?tasks=").unwrap().1;
            let tasks_text =
                String::from_utf8(decode_base64_flexible(tasks_encoded).unwrap()).unwrap();
            let tasks = parse_tasks_config(&tasks_text).unwrap();
            assert!(
                tasks.tasks[0]
                    .thresholds
                    .extra
                    .contains_key(&generated.extra_variable)
            );
        }
    }
}
