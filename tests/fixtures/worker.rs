//! A static builder for the Phase 14 QEMU gate: `chatty <seconds>` prints
//! a line every second, then writes its output; `silent <seconds>` says
//! nothing for that long, then writes its output. The output (`out`) is
//! a directory holding the file `done`, so it can be in a profile.
use std::{env, fs, thread, time::Duration};

fn main() {
    let args: Vec<String> = env::args().collect();
    let seconds: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    match args.get(1).map(String::as_str) {
        Some("chatty") => {
            for i in 0..seconds {
                println!("tick {i}");
                thread::sleep(Duration::from_secs(1));
            }
        }
        Some("silent") => thread::sleep(Duration::from_secs(seconds)),
        _ => {
            eprintln!("usage: worker chatty|silent <seconds>");
            std::process::exit(2);
        }
    }
    let out = std::path::PathBuf::from(env::var_os("RUIX_OUTPUT_6F7574").expect("output path"));
    fs::create_dir(&out).expect("create output");
    fs::write(out.join("done"), b"done").expect("write output");
}
