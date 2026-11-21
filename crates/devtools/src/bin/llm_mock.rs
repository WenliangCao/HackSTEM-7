use hackstem_devtools::llm_mock::{LlmMockConfig, serve};

fn main() {
    if let Err(error) = run() {
        eprintln!("llm-mock: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let mut config = LlmMockConfig::copilot_demo();
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--bind" => config.bind = arguments.next().ok_or("--bind needs an address")?,
            "--help" | "-h" => {
                println!(
                    "Usage: llm-mock [--bind ADDRESS]\nStarts the local Safety Copilot demo server (default: 127.0.0.1:8788).\nHealth check: GET /health"
                );
                return Ok(());
            }
            _ => return Err(format!("unknown option {argument}")),
        }
    }
    serve(config)
}
