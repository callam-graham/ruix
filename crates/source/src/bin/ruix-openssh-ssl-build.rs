//! Experimental OpenSSH source build using declared bootstrap tools.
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
    let source = format!("{}/openssh-9.9p2", input("source")?);
    let sdk = format!(
        "{}/x86_64-buildroot-linux-musl_sdk-buildroot",
        input("sdk")?
    );
    let zlib = format!("{}/usr", input("zlib")?);
    let ssl = format!("{}/usr", input("ssl")?);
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
    let libs = format!("{ssl}/lib:{sdk}/lib:/lib/x86_64-linux-gnu");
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
    let source = "/tmp/source";
    execute(
        "/bin/sh",
        &[
            &format!("{source}/configure"),
            "--prefix=/usr",
            "--sysconfdir=/etc/ssh",
            "--host=x86_64-buildroot-linux-musl",
            "--build=x86_64-pc-linux-gnu",
            &format!("--with-ssl-dir={ssl}"),
            "--without-pam",
            "--disable-strip",
            &format!("--with-zlib={zlib}"),
        ],
    )?;
    execute(&make, &["-j1", "ssh", "sshd", "sshd-session", "ssh-keygen"])?;
    execute(
        &format!("{sdk}/bin/x86_64-buildroot-linux-musl-strip"),
        &[
            "--strip-debug",
            "/tmp/build/ssh",
            "/tmp/build/sshd",
            "/tmp/build/sshd-session",
            "/tmp/build/ssh-keygen",
        ],
    )?;
    fs::create_dir_all(Path::new(&out).join("bin")).map_err(|e| e.to_string())?;
    fs::create_dir_all(Path::new(&out).join("sbin")).map_err(|e| e.to_string())?;
    fs::create_dir_all(Path::new(&out).join("libexec")).map_err(|e| e.to_string())?;
    for (name, directory) in [
        ("ssh", "bin"),
        ("ssh-keygen", "bin"),
        ("sshd", "sbin"),
        ("sshd-session", "libexec"),
    ] {
        fs::copy(
            format!("/tmp/build/{name}"),
            Path::new(&out).join(directory).join(name),
        )
        .map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(Path::new(&out).join("lib")).map_err(|e| e.to_string())?;
    fs::copy(
        Path::new(&ssl).join("lib/libcrypto.so.3"),
        Path::new(&out).join("lib/libcrypto.so.3"),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-openssh-ssl-build: {e}");
            ExitCode::FAILURE
        }
    }
}
