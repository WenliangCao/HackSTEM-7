use std::path::PathBuf;

use hackstem_devtools::thresholds_import::import_file;

fn main() {
    if let Err(error) = run() {
        eprintln!("thresholds-import: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let input = args
        .next()
        .ok_or("usage: thresholds-import <input.csv|input.json> [--out path.toml] [--deeplink]")?;
    let mut output: Option<PathBuf> = None;
    let mut print_deeplink = false;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--out" => output = Some(PathBuf::from(args.next().ok_or("--out needs a path")?)),
            "--deeplink" => print_deeplink = true,
            option => return Err(format!("unknown option {option}")),
        }
    }
    let result = import_file(&PathBuf::from(input))?;
    if let Some(path) = output {
        std::fs::write(&path, &result.toml).map_err(|error| error.to_string())?;
        println!("Wrote {} task(s) to {}", result.task_count, path.display());
    } else {
        print!("{}", result.toml);
    }
    if print_deeplink {
        println!("\n{}", result.deeplink);
    }
    Ok(())
}
