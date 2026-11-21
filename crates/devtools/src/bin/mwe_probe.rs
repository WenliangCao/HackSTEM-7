use hackstem_devtools::mwe_probe::{print_report, probe};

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
            option => return Err(format!("unknown option {option}")),
        }
        index += 1;
    }
    if site != "hardegsen" {
        return Err("only built-in site hardegsen is supported; pass --lat and --lon".into());
    }
    let endpoint = endpoint.ok_or("--endpoint is required")?;
    let report = probe(&endpoint, &auth_header, &auth_value, lat, lon, days)?;
    print_report(&report);
    Ok(())
}
