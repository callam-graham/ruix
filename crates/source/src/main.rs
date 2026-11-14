//! Builder for unpacking one declared source seed into the `out` output.
use std::{env, path::Path, process::ExitCode};
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.len() != 1 {
        return Err("usage: ruix-source <tar|tar.gz|tar.xz>".into());
    }
    let format = match args[0].as_str() {
        "tar" => ruix_source::ArchiveFormat::Tar,
        "tar.gz" => ruix_source::ArchiveFormat::TarGz,
        "tar.xz" => ruix_source::ArchiveFormat::TarXz,
        _ => return Err("unsupported source archive format".into()),
    };
    let source = env::var_os("RUIX_INPUT_736F75726365").ok_or("missing declared source input")?;
    let output = env::var_os("RUIX_OUTPUT_6F7574").ok_or("missing declared out output")?;
    ruix_source::unpack_archive(Path::new(&source), Path::new(&output), format)
        .map_err(|e| e.to_string())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-source: {e}");
            ExitCode::FAILURE
        }
    }
}
