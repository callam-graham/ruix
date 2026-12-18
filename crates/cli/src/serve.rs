//! `ruix serve <directory> --listen <address:port>` (Phase 25): serve the
//! files of a directory over HTTP/1.1, read-only, as the substitute server
//! (`substitute-server-service-type`) does with its published directory.
//!
//! Only `GET` and `HEAD` of files directly or below the directory, by
//! names of letters, digits and `-_.+~`, one path segment at a time (no
//! `..`, no hidden files, no symbolic links out of it); a directory path
//! serves its `index.html`. One thread per connection, one request per
//! connection (`Connection: close`). Nothing is logged but errors.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn serve(args: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(args, &["--listen"])?;
    let [dir] = pos.as_slice() else {
        return Err(crate::usage().into());
    };
    let listen = opts
        .get("--listen")
        .map(String::as_str)
        .unwrap_or("127.0.0.1:8080");
    let root = fs::canonicalize(dir).map_err(|e| format!("{dir}: {e}"))?;
    let listener = TcpListener::bind(listen).map_err(|e| format!("listen on {listen}: {e}"))?;
    eprintln!("ruix serve: {} on http://{listen}/", root.display());
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let root = root.clone();
        std::thread::spawn(move || {
            if let Err(e) = handle(stream, &root) {
                eprintln!("ruix serve: {e}");
            }
        });
    }
    Ok(())
}

/// The file a request path names, if it is a safe path inside `root`.
pub fn resolve(root: &Path, target: &str) -> Option<PathBuf> {
    let path = target.split(['?', '#']).next()?;
    let path = path.strip_prefix('/')?;
    let mut file = root.to_path_buf();
    for segment in path.split('/').filter(|s| !s.is_empty()) {
        let ok = !segment.starts_with('.')
            && segment
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.+~".contains(c));
        if !ok {
            return None;
        }
        file.push(segment);
    }
    if file.is_dir() {
        file.push("index.html");
    }
    // No symbolic link may lead out of the directory.
    let real = fs::canonicalize(&file).ok()?;
    (real.starts_with(root) && real.is_file()).then_some(real)
}

fn handle(stream: TcpStream, root: &Path) -> Result<(), String> {
    stream.set_read_timeout(Some(Duration::from_secs(30))).ok();
    stream
        .set_write_timeout(Some(Duration::from_secs(300)))
        .ok();
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
    let mut line = String::new();
    reader
        .by_ref()
        .take(8192)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    // Skip the headers (bounded).
    let mut total = 0usize;
    loop {
        let mut header = String::new();
        let n = reader
            .by_ref()
            .take(8192)
            .read_line(&mut header)
            .map_err(|e| e.to_string())?;
        total += n;
        if n == 0 || header == "\r\n" || header == "\n" || total > 65536 {
            break;
        }
    }
    let mut out = stream;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let respond = |out: &mut TcpStream, status: &str| -> Result<(), String> {
        write!(
            out,
            "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .map_err(|e| e.to_string())
    };
    if method != "GET" && method != "HEAD" {
        return respond(&mut out, "405 Method Not Allowed");
    }
    let Some(file) = resolve(root, target) else {
        return respond(&mut out, "404 Not Found");
    };
    let mut input = match fs::File::open(&file) {
        Ok(f) => f,
        Err(_) => return respond(&mut out, "404 Not Found"),
    };
    let length = input.metadata().map_err(|e| e.to_string())?.len();
    let kind = if file.extension().is_some_and(|e| e == "html") {
        "text/html; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    write!(
        out,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )
    .map_err(|e| e.to_string())?;
    if method == "GET" {
        std::io::copy(&mut input, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_only_files_inside_the_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        fs::write(root.join("a.info"), "x").unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        fs::write(root.join("sub/index.html"), "i").unwrap();
        fs::write(root.join(".hidden"), "h").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", root.join("out")).unwrap();
        assert_eq!(resolve(&root, "/a.info"), Some(root.join("a.info")));
        assert_eq!(resolve(&root, "/a.info?x=1"), Some(root.join("a.info")));
        assert_eq!(resolve(&root, "/sub/"), Some(root.join("sub/index.html")));
        assert_eq!(resolve(&root, "/../etc/passwd"), None);
        assert_eq!(resolve(&root, "/.hidden"), None);
        assert_eq!(resolve(&root, "/out"), None);
        assert_eq!(resolve(&root, "/missing"), None);
        assert_eq!(resolve(&root, "a.info"), None);
    }

    #[test]
    fn serves_files_over_http() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        fs::write(root.join("x.info"), "hello").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_root = root.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(3) {
                handle(stream.unwrap(), &server_root).unwrap();
            }
        });
        let get = |request: &str| {
            let mut s = TcpStream::connect(addr).unwrap();
            s.write_all(request.as_bytes()).unwrap();
            let mut response = String::new();
            s.read_to_string(&mut response).unwrap();
            response
        };
        let ok = get("GET /x.info HTTP/1.1\r\nHost: a\r\n\r\n");
        assert!(ok.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(ok.ends_with("\r\n\r\nhello"));
        assert!(get("GET /y HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        assert!(get("POST /x.info HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 405"));
    }
}
