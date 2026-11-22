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
    let mut auth_env = None;
    let mut legacy_auth_value = None;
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
            "--auth-env" => auth_env = Some(value(&mut index)?.to_owned()),
            "--auth-value" => legacy_auth_value = Some(value(&mut index)?.to_owned()),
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
                    "Usage: mwe-probe --endpoint <url> [--auth-header <name>] [--auth-env <VAR>] [--site hardegsen | --lat <n> --lon <n>] [--days <1..7>] [--out-toml <path>]"
                );
                println!(
                    "Authentication: reads MWE_API_KEY by default when --auth-header is set; override with --auth-env. --auth-value is deprecated."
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
    let auth_value = resolve_auth_value(
        &auth_header,
        auth_env.as_deref(),
        legacy_auth_value.as_deref(),
    )?;
    let report = probe(&endpoint, &auth_header, &auth_value, lat, lon, days)?;
    print_report(&report);
    if let Some(path) = out_toml {
        std::fs::write(&path, &report.toml).map_err(|error| error.to_string())?;
        println!("Wrote mapping TOML to {path}");
    }
    Ok(())
}

fn resolve_auth_value(
    auth_header: &str,
    auth_env: Option<&str>,
    legacy_auth_value: Option<&str>,
) -> Result<String, String> {
    if auth_env.is_some() && legacy_auth_value.is_some() {
        return Err("--auth-env and deprecated --auth-value cannot be used together".into());
    }
    if let Some(value) = legacy_auth_value {
        eprintln!(
            "warning: --auth-value is deprecated and may expose credentials in shell history; use MWE_API_KEY or --auth-env instead"
        );
        return Ok(value.to_owned());
    }
    if auth_env.is_none() && auth_header.trim().is_empty() {
        return Ok(String::new());
    }
    let variable = auth_env.unwrap_or("MWE_API_KEY");
    std::env::var(variable)
        .map_err(|_| format!("authentication environment variable {variable} is not set"))
}

#[cfg(test)]
mod tests {
    use super::resolve_auth_value;

    #[test]
    fn auth_value_is_read_from_the_selected_environment_variable() {
        let expected = std::env::var("PATH").expect("test environment PATH");
        let actual = resolve_auth_value("Authorization", Some("PATH"), None)
            .expect("read selected environment variable");
        assert_eq!(actual, expected);
    }

    #[test]
    fn auth_value_remains_optional_without_an_auth_header() {
        assert_eq!(resolve_auth_value("", None, None).unwrap(), "");
    }
}
