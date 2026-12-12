//! `ruix-wasm`: see the library documentation.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", ruix_wasm::USAGE);
        return ExitCode::SUCCESS;
    }
    let config = match ruix_wasm::Config::from_args(&args) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("ruix-wasm: {e:#}");
            return ExitCode::from(2);
        }
    };
    // Outgoing HTTPS from components prefers post-quantum key exchange.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("ruix-wasm: start: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result = runtime.block_on(async {
        let engine = ruix_wasm::engine()?;
        match &config.mode {
            ruix_wasm::Mode::Run { args } => ruix_wasm::run(&engine, &config, args).await,
            ruix_wasm::Mode::Serve { .. } => ruix_wasm::serve(&engine, &config).await.map(|()| 0),
        }
    });
    match result {
        Ok(status) => ExitCode::from(status),
        Err(e) => {
            eprintln!("ruix-wasm: {e:#}");
            ExitCode::FAILURE
        }
    }
}
