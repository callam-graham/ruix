//! Just enough DER to read a certificate's expiry (its notAfter), so the
//! client knows when to renew without an X.509 library.

/// One DER element at the start of `input`: (tag, contents, rest).
fn element(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (first as usize, rest)
    } else {
        let count = (first & 0x7f) as usize;
        if count == 0 || count > 4 || rest.len() < count {
            return None;
        }
        let length = rest[..count]
            .iter()
            .fold(0usize, |n, &b| (n << 8) | b as usize);
        (length, &rest[count..])
    };
    (rest.len() >= length).then(|| (tag, &rest[..length], &rest[length..]))
}

/// Seconds since the epoch of a civil date (UTC).
fn epoch(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> i64 {
    // Howard Hinnant's days_from_civil.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    days * 86400 + hour * 3600 + minute * 60 + second
}

/// A UTCTime (tag 0x17) or GeneralizedTime (0x18) in seconds.
fn time(tag: u8, text: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(text).ok()?.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 if text.len() == 12 => {
            let yy: i64 = text[..2].parse().ok()?;
            (if yy >= 50 { 1900 + yy } else { 2000 + yy }, &text[2..])
        }
        0x18 if text.len() == 14 => (text[..4].parse().ok()?, &text[4..]),
        _ => return None,
    };
    let field = |i: usize| -> Option<i64> { rest.get(i..i + 2)?.parse().ok() };
    let seconds = epoch(year, field(0)?, field(2)?, field(4)?, field(6)?, field(8)?);
    u64::try_from(seconds).ok()
}

/// The notAfter of a DER certificate.
pub fn not_after(certificate: &[u8]) -> Option<u64> {
    let (0x30, certificate, _) = element(certificate)? else {
        return None;
    };
    let (0x30, tbs, _) = element(certificate)? else {
        return None;
    };
    let mut rest = tbs;
    // [0] version, if present.
    if rest.first() == Some(&0xa0) {
        rest = element(rest)?.2;
    }
    // serialNumber, signature, issuer, then validity.
    for _ in 0..3 {
        rest = element(rest)?.2;
    }
    let (0x30, validity, _) = element(rest)? else {
        return None;
    };
    let (_, _, after) = element(validity)?;
    let (tag, text, _) = element(after)?;
    time(tag, text)
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buffer, mut bits) = (0u32, 0);
    for c in text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// The notAfter of the first certificate of a PEM chain.
pub fn first_certificate_not_after(pem: &str) -> Option<u64> {
    let start = pem.find("-----BEGIN CERTIFICATE-----")? + "-----BEGIN CERTIFICATE-----".len();
    let end = start + pem[start..].find("-----END CERTIFICATE-----")?;
    not_after(&base64(&pem[start..end])?)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A self-signed certificate valid until 2036-12-09 13:23:25 UTC.
    pub(crate) const PEM: &str = "-----BEGIN CERTIFICATE-----
MIIBmTCCAT+gAwIBAgIUebDzsvDsldu8RAJbbgpPqaw9ZewwCgYIKoZIzj0EAwIw
FjEUMBIGA1UEAwwLZXhhbXBsZS5vcmcwHhcNMjYxMjEyMTMyMzI1WhcNMzYxMjA5
MTMyMzI1WjAWMRQwEgYDVQQDDAtleGFtcGxlLm9yZzBZMBMGByqGSM49AgEGCCqG
SM49AwEHA0IABPMggTraIbwq0Sw9da6GYwENfDj8rcvNs+P2N2X9Ol0maFkWPisi
0jA5lPtvdwsxN5JBmpHsb7K92djUGo4TonKjazBpMB0GA1UdDgQWBBSRSqVx1GOc
oFqUyoPUYDJoFJdxoDAfBgNVHSMEGDAWgBSRSqVx1GOcoFqUyoPUYDJoFJdxoDAP
BgNVHRMBAf8EBTADAQH/MBYGA1UdEQQPMA2CC2V4YW1wbGUub3JnMAoGCCqGSM49
BAMCA0gAMEUCIQC5AyLHPVUjcR2fVOaCmQguNHVXFqplpkvYKcdushtRKAIgHtjd
g6Wv1HuQkEdA/nQ3lY3DuZpla5vL3SNfhVRAXR4=
-----END CERTIFICATE-----
";

    #[test]
    fn the_expiry_is_read() {
        assert_eq!(first_certificate_not_after(PEM), Some(2112441805));
        assert_eq!(epoch(1970, 1, 1, 0, 0, 0), 0);
        assert_eq!(time(0x17, b"491231235959Z"), Some(2524607999));
        assert_eq!(first_certificate_not_after("no certificate"), None);
    }
}
