use std::path::PathBuf;

use hackstem_devtools::mwe_mock::{Fault, ResponseShape, TimeFormat, parse_config, serve};

fn main() {
    if let Err(error) = run() {
        eprintln!("mwe-mock: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_path: Option<PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--config" {
            config_path = Some(PathBuf::from(
                args.get(index + 1).ok_or("--config needs a path")?,
            ));
            index += 2;
        } else {
            index += 1;
        }
    }
    let mut config = parse_config(config_path.as_deref())?;
    let mut index = 0;
    while index < args.len() {
        let argument = &args[index];
        let next = |index: &mut usize| -> Result<&str, String> {
            *index += 1;
            args.get(*index)
                .map(String::as_str)
                .ok_or_else(|| format!("{argument} needs a value"))
        };
        match argument.as_str() {
            "--config" => {
                index += 2;
                continue;
            }
            "--bind" => config.bind = next(&mut index)?.to_owned(),
            "--fixture" => config.fixture = Some(PathBuf::from(next(&mut index)?)),
            "--source" => config.source = next(&mut index)?.to_owned(),
            "--shape" => {
                config.shape = match next(&mut index)? {
                    "rows" => ResponseShape::Rows,
                    "columns" => ResponseShape::Columns,
                    "nested" => ResponseShape::Nested,
                    "csv" => ResponseShape::Csv,
                    value => return Err(format!("unknown shape {value}")),
                }
            }
            "--time-format" => {
                config.time_format = match next(&mut index)? {
                    "epoch_ms" => TimeFormat::EpochMs,
                    "epoch_s" => TimeFormat::EpochS,
                    "iso" => TimeFormat::Iso,
                    "iso_offset" => TimeFormat::IsoOffset,
                    value => return Err(format!("unknown time format {value}")),
                }
            }
            "--timestamp-field" => config.timestamp_field = next(&mut index)?.to_owned(),
            "--wind-unit" => config.wind_unit = next(&mut index)?.to_owned(),
            "--temp-unit" => config.temp_unit = next(&mut index)?.to_owned(),
            "--lightning-unit" => config.lightning_unit = next(&mut index)?.to_owned(),
            "--precip-interval-hours" => {
                config.precip_interval_hours = next(&mut index)?
                    .parse()
                    .map_err(|_| "invalid precip interval")?
            }
            "--auth-header" => config.auth_header = next(&mut index)?.to_owned(),
            "--auth-value" => config.auth_value = next(&mut index)?.to_owned(),
            "--fault" => {
                config.fault = match next(&mut index)? {
                    "none" => Fault::None,
                    "401" => Fault::Unauthorized,
                    "500" => Fault::Internal,
                    "timeout" => Fault::Timeout,
                    "missing_hour" => Fault::MissingHour,
                    "missing_var" => Fault::MissingVar,
                    "short_horizon" => Fault::ShortHorizon,
                    value => return Err(format!("unknown fault {value}")),
                }
            }
            "--timeout-delay-ms" => {
                config.timeout_delay_ms = next(&mut index)?
                    .parse()
                    .map_err(|_| "invalid timeout delay")?
            }
            "--missing-var" => config.missing_var = next(&mut index)?.to_owned(),
            "--numeric-ids" => config.numeric_ids = true,
            value => return Err(format!("unknown option {value}")),
        }
        index += 1;
    }
    if config.source != "fixture" && config.source != "open-meteo" {
        return Err("--source must be fixture or open-meteo".into());
    }
    serve(config)
}
