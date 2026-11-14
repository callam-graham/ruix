//! Experimental BusyBox source build using declared bootstrap tools.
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
    let source = format!("{}/busybox-1.37.0", input("source")?);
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
    let bzip = format!("{}/bin/bzip2", input("bzip2")?);
    symlink(bzip, "/tmp/tools/bzip2").map_err(|e| e.to_string())?;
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
    execute("/tmp/tools/cp", &["-R", &source, "/tmp/source"])?;
    execute("/tmp/tools/chmod", &["-R", "u+w", "/tmp/source"])?;
    // BusyBox hardcodes /bin/pwd; use the explicitly declared PATH applet.
    let makefile = fs::read_to_string("/tmp/source/Makefile").map_err(|e| e.to_string())?;
    if makefile.matches("/bin/pwd").count() != 1 {
        return Err("unexpected BusyBox Makefile".into());
    }
    fs::write("/tmp/source/Makefile", makefile.replace("/bin/pwd", "pwd"))
        .map_err(|e| e.to_string())?;
    fs::copy(input("config")?, "/tmp/build/.config").map_err(|e| e.to_string())?;
    execute("/tmp/tools/chmod", &["u+w", "/tmp/build/.config"])?;
    let cross = format!("CROSS_COMPILE={sdk}/bin/x86_64-buildroot-linux-musl-");
    let hostcc = format!("HOSTCC={cc}");
    execute(
        &make,
        &[
            "-C",
            "/tmp/source",
            "O=/tmp/build",
            "ARCH=x86_64",
            &cross,
            &hostcc,
            "-j1",
            "oldconfig",
        ],
    )?;
    execute(
        &make,
        &[
            "-C",
            "/tmp/source",
            "O=/tmp/build",
            "ARCH=x86_64",
            &cross,
            &hostcc,
            "-j1",
            "busybox",
        ],
    )?;
    fs::copy("/tmp/build/busybox", out).map_err(|e| e.to_string())?;
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-busybox-build: {e}");
            ExitCode::FAILURE
        }
    }
}
