//! `ruix-acme`: see the library documentation.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", ruix_acme::USAGE);
        return ExitCode::SUCCESS;
    }
    let config = match ruix_acme::Config::from_args(&args) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("ruix-acme: {e}");
            return ExitCode::from(2);
        }
    };
    // Files are readable by the group the proxy shares, never by others.
    unsafe { libc_umask(0o027) };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("ruix-acme: start: {e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(ruix_acme::run(config)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-acme: {e}");
            ExitCode::FAILURE
        }
    }
}

unsafe extern "C" {
    #[link_name = "umask"]
    fn libc_umask(mask: u32) -> u32;
}
