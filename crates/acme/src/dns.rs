//! A minimal DNS client: TXT lookups over UDP, to see whether a challenge
//! record is visible before telling the CA to check it.

use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

/// A query for `name`'s records of `qtype` (16: TXT).
pub fn query(id: u16, name: &str, qtype: u16) -> Vec<u8> {
    let mut q = Vec::with_capacity(32 + name.len());
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]); // RD; one question
    for label in name.trim_end_matches('.').split('.') {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&qtype.to_be_bytes());
    q.extend_from_slice(&1u16.to_be_bytes()); // IN
    q
}

/// Skip a (possibly compressed) name at `at`; returns the offset after it.
pub fn skip_name(message: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let len = *message.get(at)?;
        match len {
            0 => return Some(at + 1),
            l if l & 0xc0 == 0xc0 => return Some(at + 2),
            l => at += 1 + l as usize,
        }
    }
}

/// The TXT strings answering query `id` in `message` (each record's
/// character strings joined).
pub fn txt_answers(message: &[u8], id: u16) -> Option<Vec<String>> {
    if message.len() < 12 || u16::from_be_bytes([message[0], message[1]]) != id {
        return None;
    }
    let questions = u16::from_be_bytes([message[4], message[5]]);
    let answers = u16::from_be_bytes([message[6], message[7]]);
    let mut at = 12;
    for _ in 0..questions {
        at = skip_name(message, at)? + 4;
    }
    let mut found = Vec::new();
    for _ in 0..answers {
        at = skip_name(message, at)?;
        let header = message.get(at..at + 10)?;
        let rtype = u16::from_be_bytes([header[0], header[1]]);
        let length = u16::from_be_bytes([header[8], header[9]]) as usize;
        let data = message.get(at + 10..at + 10 + length)?;
        at += 10 + length;
        if rtype != 16 {
            continue;
        }
        let mut text = Vec::new();
        let mut i = 0;
        while i < data.len() {
            let n = data[i] as usize;
            text.extend_from_slice(data.get(i + 1..i + 1 + n)?);
            i += 1 + n;
        }
        found.push(String::from_utf8_lossy(&text).into_owned());
    }
    Some(found)
}

/// `name`'s TXT records according to `resolver`.
pub async fn txt(resolver: SocketAddr, name: &str) -> std::io::Result<Vec<String>> {
    let bind: SocketAddr = if resolver.is_ipv4() {
        "0.0.0.0:0".parse().unwrap()
    } else {
        "[::]:0".parse().unwrap()
    };
    let socket = UdpSocket::bind(bind).await?;
    socket.connect(resolver).await?;
    let id = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0)
        & 0xffff) as u16;
    socket.send(&query(id, name, 16)).await?;
    let mut buf = [0u8; 4096];
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let n = tokio::time::timeout(left, socket.recv(&mut buf))
            .await
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "no answer"))??;
        if let Some(answers) = txt_answers(&buf[..n], id) {
            return Ok(answers);
        }
    }
}

/// Wait until every resolver sees `value` among `name`'s TXT records.
pub async fn wait_for_txt(
    resolvers: &[SocketAddr],
    name: &str,
    value: &str,
    limit: Duration,
) -> Result<(), String> {
    let deadline = Instant::now() + limit;
    for resolver in resolvers {
        loop {
            match txt(*resolver, name).await {
                Ok(records) if records.iter().any(|r| r == value) => break,
                _ if Instant::now() > deadline => {
                    return Err(format!(
                        "{resolver} did not see the TXT record {name} within {}s",
                        limit.as_secs()
                    ));
                }
                _ => tokio::time::sleep(Duration::from_secs(5)).await,
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txt_answers_are_read() {
        let q = query(0x1234, "_acme-challenge.example.org", 16);
        // The reply: the question, then one TXT answer pointing at it.
        let mut reply = q.clone();
        reply[2] = 0x81;
        reply[3] = 0x80;
        reply[7] = 1;
        reply.extend_from_slice(&[
            0xc0, 12, 0, 16, 0, 1, 0, 0, 0, 60, 0, 6, 2, b'a', b'b', 2, b'c', b'd',
        ]);
        assert_eq!(txt_answers(&reply, 0x1234), Some(vec!["abcd".to_owned()]));
        assert_eq!(txt_answers(&reply, 0x9999), None);
        assert_eq!(skip_name(&q, 12), Some(q.len() - 4));
    }
}
