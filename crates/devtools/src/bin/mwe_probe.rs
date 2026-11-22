use std::path::PathBuf;

use hackstem_core::config::encode_base64_url;
use hackstem_devtools::mwe_probe::{export_forecast, print_report, probe};

fn main() {
    if let Err(error) = run() {
        eprintln!("mwe-probe: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut endpoint = None;
    let mut auth_header = String::new();
    let mut auth_value = String::new();
    let mut lat = 51.65;
    let mut lon = 9.83;
    let mut days = 7;
    let mut site = "hardegsen".to_owned();
    let mut out_toml = None;
    let mut mwe_config = None;
    let mut out_forecast = None;
    let mut out_deeplink = None;
    let mut index = 0;
    while index < args.len() {
        let value = |index: &mut usize| -> Result<&str, String> {
            *index += 1;
            args.get(*index)
                .map(String::as_str)
                .ok_or_else(|| format!("{} needs a value", args[*index - 1]))
        };
        match args[index].as_str() {
            "--endpoint" => endpoint = Some(value(&mut index)?.to_owned()),
            "--auth-header" => auth_header = value(&mut index)?.to_owned(),
            "--auth-value" => auth_value = value(&mut index)?.to_owned(),
            "--site" => site = value(&mut index)?.to_owned(),
            "--lat" => lat = value(&mut index)?.parse().map_err(|_| "invalid latitude")?,
            "--lon" => {
                lon = value(&mut index)?
                    .parse()
                    .map_err(|_| "invalid longitude")?
            }
            "--days" => days = value(&mut index)?.parse().map_err(|_| "invalid days")?,
            "--out-toml" => out_toml = Some(value(&mut index)?.to_owned()),
            "--mwe-config" => mwe_config = Some(value(&mut index)?.to_owned()),
            "--out-forecast" => out_forecast = Some(value(&mut index)?.to_owned()),
            "--out-deeplink" => out_deeplink = Some(value(&mut index)?.to_owned()),
            "--help" | "-h" => {
                println!(
                    "Usage: mwe-probe --endpoint <url> [--auth-header <name>] [--auth-value <value>] [--site hardegsen | --lat <n> --lon <n>] [--days <1..7>] [--out-toml <path>]"
                );
                println!(
                    "       mwe-probe --mwe-config <verified.toml> --out-forecast <forecast-series.json> [--out-deeplink <path>]"
                );
                return Ok(());
            }
            option => return Err(format!("unknown option {option}")),
        }
        index += 1;
    }
    if site != "hardegsen" {
        return Err("only built-in site hardegsen is supported; pass --lat and --lon".into());
    }
    if mwe_config.is_some() || out_forecast.is_some() {
        let config_path = mwe_config.ok_or("--out-forecast requires --mwe-config")?;
        let forecast_path = out_forecast.ok_or("--mwe-config requires --out-forecast")?;
        let config = std::fs::read_to_string(&config_path).map_err(|error| error.to_string())?;
        if let Some(path) = out_deeplink {
            let deeplink = format!(
                "fieldsafety://config?mwe={}",
                encode_base64_url(config.as_bytes())
            );
            std::fs::write(&path, deeplink).map_err(|error| error.to_string())?;
            println!("Wrote MWE config deeplink to {path}");
        }
        let count = export_forecast(&config, &PathBuf::from(&forecast_path))?;
        println!("Parsed {count} forecast hours into {forecast_path}");
        return Ok(());
    }
    let endpoint = endpoint.ok_or("--endpoint is required")?;
    let report = probe(&endpoint, &auth_header, &auth_value, lat, lon, days)?;
    print_report(&report);
    if let Some(path) = out_toml {
        std::fs::write(&path, &report.toml).map_err(|error| error.to_string())?;
        println!("Wrote mapping TOML to {path}");
    }
    Ok(())
}
