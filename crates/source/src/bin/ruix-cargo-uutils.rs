//! Experimental offline uutils bootstrap builder, not a general package builder.
use std::{
    env, fs,
    path::Path,
    process::{Command, ExitCode},
};

fn input(label: &str) -> Result<String, String> {
    let name: String = label
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    env::var(format!("RUIX_INPUT_{name}")).map_err(|_| format!("missing input {label}"))
}
fn run() -> Result<(), String> {
    let cargo = format!(
        "{}/cargo-1.98.1-x86_64-unknown-linux-gnu/cargo/bin/cargo",
        input("cargo")?
    );
    let compiler = format!(
        "{}/rustc-1.98.1-x86_64-unknown-linux-gnu/rustc",
        input("compiler")?
    );
    let sysroot = input("sysroot")?;
    let source = input("source")?;
    let vendor = input("vendor")?;
    let wrapper = input("rustc-wrapper")?;
    let linkdir = input("gnu-link")?;
    fs::create_dir_all("/tmp/cargo-home").map_err(|e| e.to_string())?;
    fs::write("/tmp/cargo-home/config.toml", format!("[source.crates-io]\nreplace-with = \"vendored-sources\"\n[source.vendored-sources]\ndirectory = \"{vendor}\"\n")).map_err(|e| e.to_string())?;
    let out = env::var("RUIX_OUTPUT_6F7574").map_err(|_| "missing output")?;
    let sysroot_for_wrapper = sysroot.clone();
    let linker = format!("{sysroot}/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld");
    let flags = [
        format!("--remap-path-prefix={vendor}=/vendor"),
        format!("--remap-path-prefix={source}=/source"),
        "--sysroot".to_owned(),
        sysroot,
        "-C".into(),
        "linker-flavor=ld.lld".into(),
        "-C".into(),
        format!("linker={linker}"),
        "-C".into(),
        "target-feature=+crt-static".into(),
    ]
    .join("\x1f");
    let result = Command::new(&cargo)
        .args([
            "build",
            "--offline",
            "--locked",
            "--release",
            "--no-default-features",
            "--features",
            "echo",
            "--target",
            "x86_64-unknown-linux-musl",
            "--manifest-path",
        ])
        .arg(Path::new(&source).join("coreutils-0.12.0/Cargo.toml"))
        .env("RUSTC", format!("{compiler}/bin/rustc"))
        .env("RUSTC_WRAPPER", wrapper)
        .env("RUIX_RUST_SYSROOT", &sysroot_for_wrapper)
        .env("RUIX_GNU_LINK_DIR", linkdir)
        .env("CARGO_BUILD_JOBS", "1")
        .env(
            "LD_LIBRARY_PATH",
            format!("{compiler}/lib:/lib/x86_64-linux-gnu"),
        )
        .env("CARGO_ENCODED_RUSTFLAGS", flags)
        .env("CARGO_HOME", "/tmp/cargo-home")
        .env("CARGO_TARGET_DIR", "/tmp/cargo-target")
        .env("HOME", "/tmp")
        .env("PATH", "/nonexistent")
        .output()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "cargo failed: {}: {}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    fs::copy(
        "/tmp/cargo-target/x86_64-unknown-linux-musl/release/coreutils",
        out,
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-cargo-uutils: {e}");
            ExitCode::FAILURE
        }
    }
}
