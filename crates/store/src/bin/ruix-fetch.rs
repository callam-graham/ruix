//! Network-enabled fixed-output fetch builder; the store verifies the resulting digest.
use std::{
    env,
    fs::OpenOptions,
    io::{self, Read},
    process::ExitCode,
    time::Duration,
};
const LIMIT: u64 = 2 * 1024 * 1024 * 1024;
fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let url = args.next().ok_or("expected one source URL")?;
    if args.next().is_some() {
        return Err("expected one source URL".into());
    }
    let url = reqwest::Url::parse(&url).map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("source URL must be HTTP(S) without credentials".into());
    }
    let out = env::var("RUIX_OUTPUT_6F7574").map_err(|_| "missing output")?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    if response.content_length().is_some_and(|n| n > LIMIT) {
        return Err("source exceeds download limit".into());
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| e.to_string())?;
    if io::copy(&mut response.take(LIMIT + 1), &mut file).map_err(|e| e.to_string())? > LIMIT {
        return Err("source exceeds download limit".into());
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-fetch: {e}");
            ExitCode::FAILURE
        }
    }
}
