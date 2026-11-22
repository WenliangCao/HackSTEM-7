use std::collections::BTreeMap;
use std::path::PathBuf;

use hackstem_core::config::{parse_app_config, parse_sites_config, parse_tasks_config};
use hackstem_devtools::check_cases::{
    EMBEDDED_DEMO_FORECAST_JSON, evaluate_cases, format_comparison_table, load_cases_from_str,
    load_forecast_json,
};

const USAGE: &str = "Usage: check-cases <cases.json> [--forecast <path|site_id=path>]... [--tasks <path>] [--sites <path>] [--app <path>] [--format table|json]";

#[derive(Default)]
struct Options {
    cases: Option<PathBuf>,
    forecasts: Vec<String>,
    tasks: Option<PathBuf>,
    sites: Option<PathBuf>,
    app: Option<PathBuf>,
    format: String,
    help: bool,
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("check-cases: {error}");
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

fn run() -> Result<i32, String> {
    let options = parse_args()?;
    if options.help {
        println!("{USAGE}");
        println!(
            "Defaults: embedded tasks.toml, sites.toml, app.toml and hardegsen_demo.json (mapped to each configured site)."
        );
        return Ok(0);
    }
    let cases_path = options
        .cases
        .ok_or_else(|| format!("missing cases file\n{USAGE}"))?;
    let case_text = std::fs::read_to_string(&cases_path)
        .map_err(|error| format!("could not read cases {}: {error}", cases_path.display()))?;
    let cases = load_cases_from_str(&case_text)
        .map_err(|error| format!("could not parse cases {}: {error}", cases_path.display()))?;

    let sites_text = match options.sites {
        Some(path) => std::fs::read_to_string(&path)
            .map_err(|error| format!("could not read sites {}: {error}", path.display()))?,
        None => hackstem_core::config::EMBEDDED_SITES_TOML.to_owned(),
    };
    let sites = parse_sites_config(&sites_text)
        .map_err(|error| format!("invalid sites configuration: {error}"))?;
    let tasks_text = match options.tasks {
        Some(path) => std::fs::read_to_string(&path)
            .map_err(|error| format!("could not read tasks {}: {error}", path.display()))?,
        None => hackstem_core::config::EMBEDDED_TASKS_TOML.to_owned(),
    };
    let tasks = parse_tasks_config(&tasks_text)
        .map_err(|error| format!("invalid tasks configuration: {error}"))?;
    let app_text = match options.app {
        Some(path) => std::fs::read_to_string(&path)
            .map_err(|error| format!("could not read app config {}: {error}", path.display()))?,
        None => hackstem_core::config::EMBEDDED_APP_TOML.to_owned(),
    };
    let app = parse_app_config(&app_text)
        .map_err(|error| format!("invalid app configuration: {error}"))?;

    let mut global_forecast = None;
    let mut site_forecasts = BTreeMap::new();
    for forecast_arg in options.forecasts {
        if let Some((site_id, path)) = forecast_arg.split_once('=') {
            if site_id.is_empty() || path.is_empty() {
                return Err(format!(
                    "invalid --forecast {forecast_arg:?}; expected site_id=path"
                ));
            }
            if sites.find(site_id).is_none() {
                return Err(format!("--forecast refers to unknown site {site_id:?}"));
            }
            site_forecasts.insert(site_id.to_owned(), PathBuf::from(path));
        } else {
            global_forecast = Some(PathBuf::from(forecast_arg));
        }
    }

    let mut forecasts = BTreeMap::new();
    for site in &sites.sites {
        let (text, label) = if let Some(path) = site_forecasts.get(&site.id) {
            let text = std::fs::read_to_string(path)
                .map_err(|error| format!("could not read forecast {}: {error}", path.display()))?;
            (text, path.display().to_string())
        } else if let Some(path) = &global_forecast {
            let text = std::fs::read_to_string(path)
                .map_err(|error| format!("could not read forecast {}: {error}", path.display()))?;
            (text, path.display().to_string())
        } else {
            (
                EMBEDDED_DEMO_FORECAST_JSON.to_owned(),
                "embedded fixture".to_owned(),
            )
        };
        let forecast = load_forecast_json(&text, site).map_err(|error| {
            format!(
                "invalid forecast for site {} from {label}: {error}",
                site.id
            )
        })?;
        forecasts.insert(site.id.clone(), forecast);
    }

    let summary = evaluate_cases(&cases, &sites, &tasks, &app, &forecasts);
    match options.format.as_str() {
        "table" => print!("{}", format_comparison_table(&summary)),
        "json" => println!(
            "{}",
            serde_json::to_string_pretty(&summary).map_err(|error| error.to_string())?
        ),
        other => return Err(format!("unsupported format {other:?}; use table or json")),
    }
    Ok(if summary.failed == 0 { 0 } else { 1 })
}

fn parse_args() -> Result<Options, String> {
    let mut result = Options {
        format: "table".to_owned(),
        ..Options::default()
    };
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => result.help = true,
            "--forecast" => result.forecasts.push(
                args.next()
                    .ok_or("--forecast needs a path or site_id=path")?,
            ),
            "--tasks" => {
                result.tasks = Some(PathBuf::from(
                    args.next().ok_or("--tasks needs a TOML path")?,
                ))
            }
            "--sites" => {
                result.sites = Some(PathBuf::from(
                    args.next().ok_or("--sites needs a TOML path")?,
                ))
            }
            "--app" => {
                result.app = Some(PathBuf::from(args.next().ok_or("--app needs a TOML path")?))
            }
            "--format" => result.format = args.next().ok_or("--format needs table or json")?,
            option if option.starts_with('-') => return Err(format!("unknown option {option}")),
            path => {
                if result.cases.replace(PathBuf::from(path)).is_some() {
                    return Err(format!("unexpected extra positional argument {path:?}"));
                }
            }
        }
    }
    if !matches!(result.format.as_str(), "table" | "json") {
        return Err(format!(
            "unsupported format {:?}; use table or json",
            result.format
        ));
    }
    Ok(result)
}
