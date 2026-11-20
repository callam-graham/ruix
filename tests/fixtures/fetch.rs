//! Minimal loopback-only HTTP client used to exercise network derivations.
use std::{env, fs, io::{Read, Write}, net::TcpStream};
fn main() {
    let address = env::args().nth(1).unwrap();
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    let pos = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    fs::write(env::var("RUIX_OUTPUT_6F7574").unwrap(), &bytes[pos..]).unwrap();
}
