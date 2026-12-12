//! Static development-only builder for the Phase 1 sandbox demonstration.
use std::{env, fs, io, net::TcpStream, process};

fn run() -> io::Result<()> {
    let args: Vec<_> = env::args_os().collect();
    match args.get(1).and_then(|s| s.to_str()) {
        Some("write-ref") if args.len() == 2 => fs::write(env::var_os("RUIX_OUTPUT_6F7574").ok_or_else(|| io::Error::other("missing out"))?, env::var_os("RUIX_INPUT_61").ok_or_else(|| io::Error::other("missing input"))?.as_encoded_bytes()),
        Some("write-tree") if args.len() == 2 => {
            let out = std::path::PathBuf::from(env::var_os("RUIX_OUTPUT_6F7574").ok_or_else(|| io::Error::other("missing out"))?);
            fs::create_dir(&out)?;
            fs::write(out.join("file"), b"tree")?;
            std::os::unix::fs::symlink("file", out.join("link"))
        }
        Some("write-two") if args.len() == 2 => {
            fs::write(env::var_os("RUIX_OUTPUT_6F7574").ok_or_else(|| io::Error::other("missing out"))?, b"one")?;
            fs::write(env::var_os("RUIX_OUTPUT_646576").ok_or_else(|| io::Error::other("missing dev"))?, b"two")
        }
        Some("fail-after-output") if args.len() == 2 => {
            fs::write(env::var_os("RUIX_OUTPUT_6F7574").ok_or_else(|| io::Error::other("missing out"))?, b"partial")?;
            Err(io::Error::other("intentional failure"))
        }
        Some("check-env") if args.len() == 2 => {
            if env::var_os("RUIX_TEST_AMBIENT").is_some() || env::var("SOURCE_DATE_EPOCH").as_deref() != Ok("1") { return Err(io::Error::other("unexpected environment")); }
            fs::write(env::var_os("RUIX_OUTPUT_6F7574").ok_or_else(|| io::Error::other("missing out"))?, b"clean")
        }
        Some("write-out") if args.len() == 3 => fs::write(env::var_os("RUIX_OUTPUT_6F7574").ok_or_else(|| io::Error::other("missing out"))?, args[2].as_encoded_bytes()),
        Some("copy-in") if args.len() == 2 => fs::copy(env::var_os("RUIX_INPUT_61").ok_or_else(|| io::Error::other("missing input a"))?, env::var_os("RUIX_OUTPUT_6F7574").ok_or_else(|| io::Error::other("missing out"))?).map(|_| ()),
        Some("overwrite-in") if args.len() == 2 => fs::write(env::var_os("RUIX_INPUT_61").ok_or_else(|| io::Error::other("missing input a"))?, b"forbidden"),
        Some("write") if args.len() == 4 => fs::write(&args[2], args[3].as_encoded_bytes()),
        Some("copy-out") if args.len() == 3 => fs::copy(&args[2], env::var_os("RUIX_OUTPUT_6F7574").ok_or_else(|| io::Error::other("missing out"))?).map(|_| ()),
        Some("copy") if args.len() == 4 => fs::copy(&args[2], &args[3]).map(|_| ()),
        Some("read") if args.len() == 3 => fs::read(&args[2]).map(|_| ()),
        Some("connect") if args.len() == 3 => {
            let address = args[2].to_str().ok_or_else(|| io::Error::other("invalid address"))?;
            TcpStream::connect(address).map(|_| ())
        }
        _ => Err(io::Error::other("usage: seed write PATH TEXT | copy FROM TO | read PATH | connect ADDRESS")),
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("seed: {error}");
        process::exit(1);
    }
}
