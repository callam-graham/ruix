//! Static test program for the Phase 10 profile, shell and pack tests.
//! `greet` prints `share/<program>/greeting` from its own package; `ls DIR` prints
//! the sorted names in DIR; `exists PATH` succeeds if PATH exists.
use std::{env, fs, process};

fn main() {
    let args: Vec<String> = env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("greet") if args.len() == 2 => env::current_exe().and_then(|exe| {
            let package = exe.parent().and_then(|p| p.parent()).unwrap();
            let program = exe.file_name().unwrap().to_string_lossy().into_owned();
            fs::read_to_string(package.join("share").join(program).join("greeting"))
                .map(|g| print!("{g}"))
        }),
        Some("ls") if args.len() == 3 => fs::read_dir(&args[2]).map(|entries| {
            let mut names: Vec<_> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            for name in names {
                println!("{name}");
            }
        }),
        Some("exists") if args.len() == 3 => {
            process::exit(if fs::symlink_metadata(&args[2]).is_ok() { 0 } else { 1 })
        }
        _ => {
            eprintln!("usage: probe greet | ls DIR | exists PATH");
            process::exit(2)
        }
    };
    if let Err(e) = result {
        eprintln!("probe: {e}");
        process::exit(1);
    }
}
