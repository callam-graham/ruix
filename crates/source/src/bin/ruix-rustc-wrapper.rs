//! Experimental Cargo rustc wrapper for GNU host build scripts and proc macros.
use std::{
    env,
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, ExitCode},
};
fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let rustc = args.next().ok_or("missing rustc")?;
    let args: Vec<_> = args.collect();
    let is_target = args
        .iter()
        .any(|a| a == "--target" || a.to_string_lossy().starts_with("--target="));
    let sysroot = env::var("RUIX_RUST_SYSROOT").map_err(|_| "missing sysroot")?;
    let linkdir = env::var("RUIX_GNU_LINK_DIR").map_err(|_| "missing link directory")?;
    let mut command = Command::new(rustc);
    command.args(&args);
    if !is_target {
        let proc_macro = args.iter().enumerate().any(|(i, a)| {
            a == "--crate-type=proc-macro"
                || (a == "--crate-type" && args.get(i + 1).is_some_and(|v| v == "proc-macro"))
        });
        command
            .arg("--sysroot")
            .arg(&sysroot)
            .arg("-C")
            .arg("linker-flavor=ld.lld")
            .arg("-C")
            .arg(format!(
                "linker={sysroot}/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld"
            ))
            .arg("-L")
            .arg(format!("native={linkdir}"));
        if !proc_macro {
            for name in ["Scrt1.o", "crti.o", "crtbeginS.o", "crtendS.o", "crtn.o"] {
                command.arg("-C").arg(format!(
                    "link-arg={}",
                    Path::new(&linkdir).join(name).display()
                ));
            }
            command
                .arg("-C")
                .arg("link-arg=--dynamic-linker=/lib64/ld-linux-x86-64.so.2");
        }
    }
    Err(format!("cannot execute rustc: {}", command.exec()))
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-rustc-wrapper: {e}");
            ExitCode::FAILURE
        }
    }
}
