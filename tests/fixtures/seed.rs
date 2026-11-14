//! Static development-only builder for the Phase 1 sandbox demonstration.
use std::{env, fs, io, net::TcpStream, process};

fn run() -> io::Result<()> {
    let args: Vec<_> = env::args_os().collect();
    match args.get(1).and_then(|s| s.to_str()) {
        Some("write") if args.len() == 4 => fs::write(&args[2], args[3].as_encoded_bytes()),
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
