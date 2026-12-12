//! A wasi:http handler for testing grants:
//!   /                  a greeting with the GREETING variable
//!   /read?/path        the file's contents, or the error
//!   /write?/path       writes "written" there
//!   /connect?ip:port   opens a TCP connection
//!   /fetch?url         an outgoing HTTP GET (wasi:http)
//!   /grow              allocates 512 MiB
//!   /spin              never returns

use std::io::{Read, Write};
use wasi::exports::http::incoming_handler::Guest;
use wasi::http::outgoing_handler;
use wasi::http::types::{
    Fields, IncomingRequest, OutgoingBody, OutgoingRequest, OutgoingResponse, ResponseOutparam,
    Scheme,
};

struct Component;
wasi::http::proxy::export!(Component);

fn fetch(url: &str) -> Result<String, String> {
    let (scheme, rest) = url.split_once("://").ok_or("not a URL")?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let request = OutgoingRequest::new(Fields::new());
    request
        .set_scheme(Some(&if scheme == "https" { Scheme::Https } else { Scheme::Http }))
        .map_err(|()| "scheme")?;
    request.set_authority(Some(authority)).map_err(|()| "authority")?;
    request
        .set_path_with_query(Some(if path.is_empty() { "/" } else { path }))
        .map_err(|()| "path")?;
    let future = outgoing_handler::handle(request, None).map_err(|e| format!("{e:?}"))?;
    future.subscribe().block();
    let response = future
        .get()
        .ok_or("no response")?
        .map_err(|()| "taken")?
        .map_err(|e| format!("{e:?}"))?;
    Ok(format!("status {}", response.status()))
}

fn answer(path: &str) -> String {
    let (what, argument) = path.split_once('?').unwrap_or((path, ""));
    match what {
        "/" => format!(
            "hello from wasm; GREETING={}",
            std::env::var("GREETING").unwrap_or_default()
        ),
        "/read" => match std::fs::read_to_string(argument) {
            Ok(text) => format!("read: {}", text.trim()),
            Err(e) => format!("error: {e}"),
        },
        "/write" => match std::fs::write(argument, "written") {
            Ok(()) => "wrote".into(),
            Err(e) => format!("error: {e}"),
        },
        "/connect" => match std::net::TcpStream::connect(argument) {
            Ok(mut stream) => {
                let _ = stream.write_all(b"ping");
                let mut buf = [0u8; 4];
                let n = stream.read(&mut buf).unwrap_or(0);
                format!("connected: {}", String::from_utf8_lossy(&buf[..n]))
            }
            Err(e) => format!("error: {e}"),
        },
        "/fetch" => match fetch(argument) {
            Ok(text) => text,
            Err(e) => format!("error: {e}"),
        },
        "/grow" => {
            let big = vec![1u8; 512 << 20];
            format!("grew {}", big.iter().map(|&b| b as usize).sum::<usize>())
        }
        "/spin" => loop {
            std::hint::spin_loop();
        },
        _ => "unknown".into(),
    }
}

impl Guest for Component {
    fn handle(request: IncomingRequest, out: ResponseOutparam) {
        let text = answer(&request.path_with_query().unwrap_or_default());
        let response = OutgoingResponse::new(Fields::new());
        let body = response.body().expect("body");
        ResponseOutparam::set(out, Ok(response));
        let stream = body.write().expect("stream");
        stream.blocking_write_and_flush(text.as_bytes()).expect("write");
        drop(stream);
        OutgoingBody::finish(body, None).expect("finish");
    }
}
