use std::path::PathBuf;

use hackstem_devtools::day_of_surprise::{Surprise, write_forecast_from_endpoint};

fn main() {
    if let Err(error) = run() {
        eprintln!("day-of-surprise: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut seed = None;
    let mut output = None;
    let mut fetch = None;
    let mut forecast = None;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--seed" => {
                seed = Some(
                    args.next()
                        .ok_or("--seed needs a u64")?
                        .parse::<u64>()
                        .map_err(|_| "invalid seed")?,
                )
            }
            "--out" => output = Some(PathBuf::from(args.next().ok_or("--out needs a directory")?)),
            "--fetch" => fetch = Some(args.next().ok_or("--fetch needs an endpoint")?),
            "--forecast-out" => {
                forecast = Some(PathBuf::from(
                    args.next().ok_or("--forecast-out needs a path")?,
                ))
            }
            "--help" | "-h" => {
                println!(
                    "Usage: day-of-surprise --seed <u64> --out <directory> [--fetch <endpoint> --forecast-out <path>]"
                );
                return Ok(());
            }
            option => return Err(format!("unknown option {option}")),
        }
    }
    let seed = seed.ok_or("--seed is required")?;
    let output = output.ok_or("--out is required")?;
    let surprise = Surprise::generate(seed);
    surprise.write_package(&output)?;
    println!(
        "seed={seed} shape={} time={} wind={} temp={} lightning={} ids={} extra={}",
        surprise.shape_name,
        surprise.time_name,
        surprise.config.wind_unit,
        surprise.config.temp_unit,
        surprise.config.lightning_unit,
        if surprise.config.numeric_ids {
            "numeric"
        } else {
            "alphanumeric"
        },
        surprise.extra_variable
    );
    println!("wrote {}", output.display());
    match (fetch, forecast) {
        (Some(endpoint), Some(path)) => {
            let toml = std::fs::read_to_string(output.join("mwe-mapping.toml"))
                .map_err(|error| error.to_string())?;
            let count = write_forecast_from_endpoint(&toml, &endpoint, &path)?;
            println!("parsed {count} hours into {}", path.display());
        }
        (None, None) => {}
        _ => return Err("--fetch and --forecast-out must be supplied together".into()),
    }
    Ok(())
}
