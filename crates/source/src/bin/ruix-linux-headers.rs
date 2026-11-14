//! Experimental Linux userspace header build using declared bootstrap tools.
use std::{
    env, fs,
    os::unix::{fs::symlink, process::CommandExt},
    path::Path,
    process::{Command, ExitCode},
};
fn input(label: &str) -> Result<String, String> {
    let key: String = label
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    env::var(format!("RUIX_INPUT_{key}")).map_err(|_| format!("missing input {label}"))
}
fn run() -> Result<(), String> {
    let busybox = input("busybox")?;
    let make = input("make")?;
    let source = format!("{}/linux-6.12.73", input("source")?);
    let sdk = format!(
        "{}/x86_64-buildroot-linux-musl_sdk-buildroot",
        input("sdk")?
    );
    let out = env::var("RUIX_OUTPUT_6F7574").map_err(|_| "missing output")?;
    fs::create_dir("/tmp/tools").map_err(|e| e.to_string())?;
    fs::create_dir("/tmp/build").map_err(|e| e.to_string())?;
    let result = Command::new(&busybox)
        .arg0("busybox")
        .arg("--list")
        .output()
        .map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err("cannot list BusyBox applets".into());
    }
    for name in String::from_utf8(result.stdout)
        .map_err(|e| e.to_string())?
        .lines()
    {
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            return Err("invalid BusyBox applet".into());
        }
        symlink(&busybox, Path::new("/tmp/tools").join(name)).map_err(|e| e.to_string())?;
    }
    let path = format!("/tmp/tools:{sdk}/bin");
    let cc = format!("{sdk}/bin/x86_64-buildroot-linux-musl-gcc");
    let libs = format!("{sdk}/lib:/lib/x86_64-linux-gnu");
    let execute = |program: &str, args: &[&str]| -> Result<(), String> {
        let status = Command::new(program)
            .current_dir("/tmp/build")
            .args(args)
            .env("PATH", &path)
            .env("CC", &cc)
            .env("AR", format!("{sdk}/bin/x86_64-buildroot-linux-musl-ar"))
            .env(
                "RANLIB",
                format!("{sdk}/bin/x86_64-buildroot-linux-musl-ranlib"),
            )
            .env("LD_LIBRARY_PATH", &libs)
            .env("HOME", "/tmp")
            .status()
            .map_err(|e| format!("{program}: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{program} failed: {status}"))
        }
    };
    execute(
        &make,
        &[
            "-C",
            &source,
            "O=/tmp/build",
            "ARCH=x86_64",
            &format!("HOSTCC={cc}"),
            "-j1",
            "headers",
        ],
    )?;
    fn copy_headers(src: &Path, dst: &Path) -> Result<bool, String> {
        let mut copied = false;
        for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            let target = dst.join(entry.file_name());
            if kind.is_dir() {
                if copy_headers(&entry.path(), &target)? {
                    copied = true;
                }
            } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "h") {
                fs::create_dir_all(dst).map_err(|e| e.to_string())?;
                fs::copy(entry.path(), target).map_err(|e| e.to_string())?;
                copied = true;
            } else if kind.is_symlink() {
                return Err("unexpected symlink in generated headers".into());
            }
        }
        Ok(copied)
    }
    if !copy_headers(
        Path::new("/tmp/build/usr/include"),
        &Path::new(&out).join("include"),
    )? {
        return Err("kernel produced no headers".into());
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-linux-headers: {e}");
            ExitCode::FAILURE
        }
    }
}
