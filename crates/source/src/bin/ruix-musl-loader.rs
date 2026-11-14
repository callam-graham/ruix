//! Select the shared loader from the source-built musl output.
use std::{env, fs, path::Path, process::ExitCode};
fn run() -> Result<(), String> {
    let input = env::var("RUIX_INPUT_6D75736C").map_err(|_| "missing musl input")?;
    let output = env::var("RUIX_OUTPUT_6F7574").map_err(|_| "missing output")?;
    fs::copy(Path::new(&input).join("usr/lib/libc.so"), output).map_err(|e| e.to_string())?;
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-musl-loader: {e}");
            ExitCode::FAILURE
        }
    }
}
