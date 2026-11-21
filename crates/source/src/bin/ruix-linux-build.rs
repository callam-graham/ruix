//! Experimental Linux x86-64 kernel image build using declared bootstrap tools.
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
    let ktools = input("ktools")?;
    let config = input("config")?;
    let elf = input("elf")?;
    let perl = input("perl")?;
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
        if name != "ar" {
            symlink(&busybox, Path::new("/tmp/tools").join(name)).map_err(|e| e.to_string())?;
        }
    }
    symlink(
        format!("{sdk}/bin/x86_64-buildroot-linux-musl-ld"),
        "/tmp/tools/ld",
    )
    .map_err(|e| e.to_string())?;
    symlink(
        format!("{sdk}/bin/x86_64-buildroot-linux-musl-ar"),
        "/tmp/tools/ar",
    )
    .map_err(|e| e.to_string())?;
    symlink(
        format!("{sdk}/bin/x86_64-buildroot-linux-musl-ranlib"),
        "/tmp/tools/ranlib",
    )
    .map_err(|e| e.to_string())?;
    symlink(
        "/lib/ld-musl-x86_64.so.1",
        "/tmp/tools/libc.musl-x86_64.so.1",
    )
    .map_err(|e| e.to_string())?;
    let path = format!("{ktools}/bin:{perl}/bin:/tmp/tools:{sdk}/bin");
    let cc = format!("{sdk}/bin/x86_64-buildroot-linux-musl-gcc");
    let libs = format!("{elf}/usr/lib:{perl}/lib:/tmp/tools:{sdk}/lib:/lib/x86_64-linux-gnu");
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
            .env("BISON_PKGDATADIR", format!("{ktools}/share/bison"))
            .env("M4", format!("{sdk}/bin/m4"))
            .env("PERL5LIB", format!("{perl}/arch:{perl}/share"))
            .env("KBUILD_BUILD_TIMESTAMP", "1970-01-01 00:00:01 UTC")
            .env("KBUILD_BUILD_USER", "ruix")
            .env("KBUILD_BUILD_HOST", "ruix")
            .env("KBUILD_BUILD_VERSION", "1")
            .status()
            .map_err(|e| format!("{program}: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{program} failed: {status}"))
        }
    };
    fs::copy(config, "/tmp/build/.config").map_err(|e| e.to_string())?;
    execute("/tmp/tools/chmod", &["u+w", "/tmp/build/.config"])?;
    let hostcc = format!("HOSTCC={cc}");
    let cross = format!("CROSS_COMPILE={sdk}/bin/x86_64-buildroot-linux-musl-");
    let cflags = format!("HOSTCFLAGS=-I{elf}/usr/include");
    let ldflags = format!(
        "HOSTLDFLAGS=-L{elf}/usr/lib -Wl,-rpath-link,{elf}/usr/lib -Wl,-rpath-link,/tmp/tools"
    );
    for target in ["olddefconfig", "bzImage"] {
        execute(
            &make,
            &[
                "-C",
                &source,
                "O=/tmp/build",
                "ARCH=x86_64",
                &hostcc,
                &cross,
                &cflags,
                &ldflags,
                "-j1",
                target,
            ],
        )?;
    }
    fs::copy("/tmp/build/arch/x86/boot/bzImage", out).map_err(|e| e.to_string())?;
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-linux-build: {e}");
            ExitCode::FAILURE
        }
    }
}
