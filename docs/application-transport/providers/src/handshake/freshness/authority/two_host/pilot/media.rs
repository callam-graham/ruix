// Narrow adapter to one disposable Selah object. Never accept a caller URL.
use super::*;
use serde_json::{Value, json};
use std::os::unix::net::UnixStream;

fn http(path: &str, token: &str, range: &str, body: Option<Value>, status: u16) -> Vec<u8> {
    let mut socket = UnixStream::connect("../app/selah.sock").unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let method = if body.is_some() { "POST" } else { "GET" };
    let auth = if token.is_empty() {
        String::new()
    } else {
        format!("Authorization: Bearer {token}\r\n")
    };
    let data = Zeroizing::new(body.map(|v| v.to_string()).unwrap_or_default());
    write!(socket,"{method} {path} HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n{auth}{range}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",data.len(),data.as_str()).unwrap();
    let mut raw = Zeroizing::new(Vec::new());
    socket.take(65536).read_to_end(&mut raw).unwrap();
    let end = raw.windows(4).position(|s| s == b"\r\n\r\n").unwrap();
    let hdr = std::str::from_utf8(&raw[..end]).unwrap();
    assert_eq!(
        hdr.split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap(),
        status
    );
    raw[end + 4..].to_vec()
}
fn login(name: &str, password: &str) -> Zeroizing<String> {
    let v: Value = serde_json::from_slice(&http(
        "/api/login",
        "",
        "",
        Some(json!({"username":name,"password":password,"device":"connect"})),
        200,
    ))
    .unwrap();
    Zeroizing::new(v["token"].as_str().unwrap().to_owned())
}
#[test]
#[ignore = "one-time disposable Selah setup"]
fn enroll() {
    let bytes = read("admin");
    let admin = login("admin", std::str::from_utf8(&bytes).unwrap());
    let mut random = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *random).unwrap();
    let pw = Zeroizing::new(hex(&*random));
    http(
        "/api/users",
        &admin,
        "",
        Some(json!({"name":"alice","password":pw.as_str(),"admin":false})),
        200,
    );
    let token = login("alice", &pw);
    for _ in 0..30 {
        let v: Value =
            serde_json::from_slice(&http("/api/search?q=Connect", &token, "", None, 200)).unwrap();
        if let Some(id) = v[0]["id"].as_str() {
            save("item", id.as_bytes());
            save("token", token.as_bytes());
            return;
        }
        thread::sleep(Duration::from_millis(200));
    }
    panic!("Selah did not index the disposable library")
}

pub(super) fn block(n: u8) -> Vec<u8> {
    let id = String::from_utf8(read("item").to_vec()).unwrap();
    assert!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    );
    let secret = read("token");
    let token = std::str::from_utf8(&secret).unwrap();
    if n == 16 {
        http(
            &format!("/api/items/{id}/progress"),
            token,
            "",
            Some(json!({"position_ms":60000,"finished":false})),
            204,
        );
        verify_progress(token);
        return vec![1];
    }
    assert!(n < 16);
    let start = usize::from(n) * 512;
    let data = http(
        &format!("/media/{id}/file"),
        token,
        &format!("Range: bytes={start}-{}\r\n", start + 511),
        None,
        206,
    );
    assert_eq!(data.len(), 512);
    data
}

fn verify_progress(token: &str) {
    let page: Value =
        serde_json::from_slice(&http("/api/libraries/movies/items", token, "", None, 200)).unwrap();
    assert_eq!(page["items"][0]["progress"]["position_ms"], 60000);
}
#[test]
#[ignore = "read-only check after restarting the disposable Selah server"]
fn recovered() {
    let token = read("token");
    verify_progress(std::str::from_utf8(&token).unwrap());
    println!("PROGRESS-RECOVERED");
}
