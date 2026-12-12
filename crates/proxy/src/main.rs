//! `ruix-proxy`: see the library documentation.

use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", ruix_proxy::USAGE);
        return ExitCode::SUCCESS;
    }
    let config = match ruix_proxy::Config::from_args(&args) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("ruix-proxy: {e}");
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("ruix-proxy: start: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(ruix_proxy::run(config, Duration::from_secs(30))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-proxy: {e}");
            ExitCode::FAILURE
        }
    }
}
