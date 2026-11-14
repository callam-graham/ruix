//! Assemble a development Rust sysroot from three declared component trees.
use std::{
    env, fs,
    os::unix::fs::symlink,
    path::{Component, Path, PathBuf},
    process::ExitCode,
};
fn input(label: &str) -> Result<PathBuf, String> {
    let encoded: String = label
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    env::var_os(format!("RUIX_INPUT_{encoded}"))
        .map(PathBuf::from)
        .ok_or_else(|| format!("missing input {label}"))
}
fn component(base: PathBuf, relative: &str) -> Result<PathBuf, String> {
    if relative.is_empty()
        || !Path::new(relative)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("component paths must be relative normal components".into());
    }
    Ok(base.join(relative))
}
fn link(source: impl AsRef<Path>, target: impl AsRef<Path>) -> Result<(), String> {
    if !source.as_ref().exists() {
        return Err(format!("missing component {}", source.as_ref().display()));
    }
    symlink(source, target).map_err(|e| e.to_string())
}
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.len() != 3 {
        return Err(
            "usage: ruix-sysroot <compiler-component> <host-std-component> <musl-std-component>"
                .into(),
        );
    }
    let compiler = component(input("compiler")?, &args[0])?;
    let host = component(input("hoststd")?, &args[1])?;
    let target = component(input("targetstd")?, &args[2])?;
    let out = env::var_os("RUIX_OUTPUT_6F7574").ok_or("missing out output")?;
    let out = Path::new(&out);
    fs::create_dir(out).map_err(|e| e.to_string())?;
    link(compiler.join("bin"), out.join("bin"))?;
    let lib = out.join("lib");
    fs::create_dir(&lib).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(compiler.join("lib")).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name() == "rustlib" {
            continue;
        }
        link(entry.path(), lib.join(entry.file_name()))?;
    }
    let rustlib = lib.join("rustlib");
    fs::create_dir(&rustlib).map_err(|e| e.to_string())?;
    let hostdir = rustlib.join("x86_64-unknown-linux-gnu");
    fs::create_dir(&hostdir).map_err(|e| e.to_string())?;
    link(
        compiler.join("lib/rustlib/x86_64-unknown-linux-gnu/bin"),
        hostdir.join("bin"),
    )?;
    link(
        host.join("lib/rustlib/x86_64-unknown-linux-gnu/lib"),
        hostdir.join("lib"),
    )?;
    let targetdir = rustlib.join("x86_64-unknown-linux-musl");
    fs::create_dir(&targetdir).map_err(|e| e.to_string())?;
    link(
        target.join("lib/rustlib/x86_64-unknown-linux-musl/lib"),
        targetdir.join("lib"),
    )?;
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-sysroot: {e}");
            ExitCode::FAILURE
        }
    }
}
