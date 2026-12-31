// Test-only ordered stream framing. Bodies and tags are opaque synthetic bytes.
// A successful parse confers no authority. Discard the stream on any error.
use super::{Event, Session, fits, flight};
use std::io::{self, Read, Write};

const MAX: usize = 16_384;
const BAD: io::ErrorKind = io::ErrorKind::InvalidData;

#[derive(Debug, PartialEq)]
pub(crate) enum Message<'a> {
    Flight {
        kind: u8,
        body: &'a [u8],
    },
    Record {
        seq: u64,
        close: bool,
        ciphertext: &'a [u8],
        tag: [u8; 16],
    },
}

include!("wire/codec.rs");
macro_rules! execute_codec {
    ($(fn $name:ident($($arg:ident:$ty:ty),*) -> ($out:ident:$result:ty)
       [$($contract:tt)*] $body:block)*) => {
        $(fn $name($($arg:$ty),*) -> $result $body)*
    };
}
codec!(execute_codec);

impl Message<'_> {
    fn write(&self, mut dst: impl Write) -> io::Result<()> {
        let (kind, body) = match self {
            Self::Flight {
                kind: kind @ 1..=4,
                body,
            } => (*kind, *body),
            Self::Flight { .. } => return Err(BAD.into()),
            Self::Record {
                seq,
                close,
                ciphertext,
                ..
            } => {
                if !fits(*seq, 0, ciphertext.len() as u64, *close) {
                    return Err(BAD.into());
                }
                (if *close { 6 } else { 5 }, *ciphertext)
            }
        };
        dst.write_all(&prefix(kind, body.len()).ok_or(BAD)?)?;
        if let Self::Record { seq, .. } = self {
            dst.write_all(&counter(*seq))?;
        }
        dst.write_all(body)?;
        if let Self::Record { tag, .. } = self {
            dst.write_all(tag)?;
        }
        Ok(())
    }

    fn event(&self, send: bool) -> Event {
        match self {
            Self::Flight { kind, body } => Event::Flight {
                send,
                kind: *kind,
                len: body.len() as u64,
            },
            Self::Record {
                seq,
                close,
                ciphertext,
                ..
            } => Event::Record {
                send,
                seq: *seq,
                close: *close,
                len: ciphertext.len() as u64,
            },
        }
    }
}

// Read one incoming message. Validate the header against the current phase
// before consuming the body. Only the caller can supply a provider verdict.
fn read<'a>(
    s: &Session,
    mut src: impl Read,
    scratch: &'a mut [u8; MAX],
) -> io::Result<Message<'a>> {
    if s.failed || s.rx.closed {
        return Err(BAD.into());
    }
    let mut prefix = [0; 3];
    src.read_exact(&mut prefix)?;
    let (kind, n) = parse_prefix(prefix).ok_or(BAD)?;
    let body = &mut scratch[..n];
    if kind <= 4 {
        if !flight(s.completed, s.client, false, kind, n as u64) {
            return Err(BAD.into());
        }
        src.read_exact(body)?;
        return Ok(Message::Flight { kind, body });
    }
    if s.completed != 4 {
        return Err(BAD.into());
    }
    let mut counter = [0; 8];
    src.read_exact(&mut counter)?;
    let seq = parse_counter(counter);
    let close = kind == 6;
    if seq != s.rx.next || !fits(seq, s.rx.bytes, n as u64, close) {
        return Err(BAD.into());
    }
    src.read_exact(body)?;
    let mut tag = [0; 16];
    src.read_exact(&mut tag)?;
    Ok(Message::Record {
        seq,
        close,
        ciphertext: body,
        tag,
    })
}

// The fixture accepts only a complete stream operation. A real asynchronous
// driver must retain partial I/O and sample grant/time again on completion.
pub(crate) fn receive(
    s: &mut Session,
    now: u64,
    current: bool,
    src: impl Read,
    scratch: &mut [u8; MAX],
    verify: impl FnOnce(&Message<'_>) -> bool,
) -> bool {
    if !s.apply(now, current, true, Event::Tick) {
        return false;
    }
    match read(s, src, scratch) {
        Ok(message) => s.apply(now, current, verify(&message), message.event(false)),
        Err(_) => s.apply(now, current, false, Event::Abort),
    }
}

pub(crate) fn send(
    s: &mut Session,
    now: u64,
    current: bool,
    msg: &Message<'_>,
    dst: impl Write,
) -> bool {
    // Validate the event before emitting anything, commit only after write_all.
    let (next, accepted) = super::transition(*s, now, current, true, msg.event(true));
    if !accepted {
        *s = next;
        return false;
    }
    if msg.write(dst).is_err() {
        return s.apply(now, current, false, Event::Abort);
    }
    *s = next;
    true
}

#[cfg(test)]
mod tests {
    use super::super::{initial, tests::open};
    use super::*;
    #[test]
    fn counters_match_standard_encoding() {
        for n in [0, 1, 255, 256, 65536, 0x0102030405060708, u64::MAX] {
            assert_eq!(counter(n), n.to_be_bytes());
            assert_eq!(parse_counter(n.to_be_bytes()), n);
        }
    }

    struct Fragmented<'a>(&'a [u8]);
    impl Read for Fragmented<'_> {
        fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
            let n = dst.len().min(1);
            self.0.read(&mut dst[..n])
        }
    }

    #[test]
    fn io_failure_and_wrong_direction_are_final() {
        let mut scratch = [0; MAX];
        let first = Message::Flight {
            kind: 1,
            body: &[42; 1248],
        };
        let mut bytes = Vec::new();
        let mut client = initial(true);
        assert!(send(&mut client, 0, true, &first, &mut bytes));
        let mut server = initial(false);
        assert!(receive(
            &mut server,
            1,
            true,
            &bytes[..],
            &mut scratch,
            |m| m == &first
        ));
        let mut output = Vec::new();
        assert!(!send(&mut server, 2, true, &first, &mut output));
        assert!(server.failed && output.is_empty());
        let mut partial = [0; 4];
        let mut broken = initial(true);
        assert!(!send(&mut broken, 1, true, &first, &mut partial[..]));
        assert!(broken.failed && broken.completed == 0);
        for input in [&bytes[..4], &[7, 0, 0][..]] {
            let mut s = initial(false);
            assert!(!receive(&mut s, 1, true, input, &mut scratch, |_| panic!(
                "invalid frame reached verifier"
            )));
            assert!(s.failed);
            assert!(!receive(&mut s, 2, true, &bytes[..], &mut scratch, |_| {
                true
            }));
        }
        let mut s = initial(false);
        assert!(!receive(&mut s, 1, true, &bytes[..], &mut scratch, |_| {
            false
        }));
        assert!(s.failed);
    }

    #[test]
    fn fragmented_handshake_and_coalesced_records() {
        let mut peers = [initial(false), initial(true)];
        let mut buf = [0; MAX];
        for (kind, size) in [(1, 1248), (2, 1152), (3, 32), (4, 32)] {
            let from = kind as usize % 2;
            let body = [kind; 1248];
            let msg = Message::Flight {
                kind,
                body: &body[..size],
            };
            let mut bytes = Vec::new();
            msg.write(&mut bytes).unwrap();
            assert_eq!(bytes.len(), 3 + size);
            assert_eq!(&bytes[..3], &[kind, (size >> 8) as u8, size as u8]);
            for cut in 0..bytes.len() {
                assert!(read(&peers[1 - from], &bytes[..cut], &mut buf).is_err());
            }
            let fragmented = Fragmented(&bytes);
            let parsed = read(&peers[1 - from], fragmented, &mut buf).unwrap();
            assert_eq!(msg, parsed);
            assert!(peers[from].apply(1, true, true, msg.event(true)));
            assert!(peers[1 - from].apply(1, true, true, parsed.event(false)));
        }
        let data = Message::Record {
            seq: 0,
            close: false,
            ciphertext: &[7; MAX],
            tag: [8; 16],
        };
        let end = Message::Record {
            seq: 1,
            close: true,
            ciphertext: &[],
            tag: [9; 16],
        };
        let mut stream = Vec::new();
        data.write(&mut stream).unwrap();
        end.write(&mut stream).unwrap();
        assert_eq!(&stream[..11], &[5, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            &stream[MAX + 27..MAX + 38],
            &[6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        let mut input = stream.as_slice();
        for expected in [data, end] {
            let parsed = read(&peers[0], &mut input, &mut buf).unwrap();
            assert_eq!(parsed, expected);
            assert!(peers[0].apply(2, true, true, parsed.event(false)));
        }
        assert!(input.is_empty());
        assert!(read(&peers[0], stream.as_slice(), &mut buf).is_err());
    }

    #[test]
    fn invalid_headers_stop_before_body() {
        let mut buf = [0; MAX];
        for (kind, len) in [
            (0, 0u16),
            (255, 1),
            (1, 1247),
            (2, 1153),
            (3, 31),
            (4, 33),
            (5, 0),
            (5, 16385),
            (5, 65535),
            (6, 1),
            (2, 1152),
            (5, 1),
        ] {
            let [a, b] = len.to_be_bytes();
            let raw = [kind, a, b, 42];
            let mut input = raw.as_slice();
            assert_eq!(
                read(&initial(false), &mut input, &mut buf)
                    .unwrap_err()
                    .kind(),
                BAD
            );
            assert_eq!(input, &[42]);
        }
        let mut out = Vec::new();
        assert!(
            Message::Flight {
                kind: 5,
                body: &[0]
            }
            .write(&mut out)
            .is_err()
        );
        assert!(
            Message::Record {
                seq: 0,
                close: false,
                ciphertext: &[0; MAX + 1],
                tag: [0; 16]
            }
            .write(&mut out)
            .is_err()
        );
        assert!(out.is_empty());
    }

    #[test]
    fn truncation_sequence_and_provider_failure() {
        let mut buf = [0; MAX];
        let mut s = open(true);
        for close in [false, true] {
            let msg = Message::Record {
                seq: 0,
                close,
                ciphertext: if close { &[] } else { &[1, 2] },
                tag: [3; 16],
            };
            let mut bytes = Vec::new();
            msg.write(&mut bytes).unwrap();
            for cut in 0..bytes.len() {
                assert_eq!(
                    read(&s, &bytes[..cut], &mut buf).unwrap_err().kind(),
                    io::ErrorKind::UnexpectedEof
                );
            }
            bytes[10] = 1;
            let mut input = bytes.as_slice();
            assert_eq!(read(&s, &mut input, &mut buf).unwrap_err().kind(), BAD);
            assert_eq!(input.len(), bytes.len() - 11);
        }
        let bytes = [
            6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
        ];
        let parsed = read(&s, bytes.as_slice(), &mut buf).unwrap();
        assert!(!s.apply(1, true, false, parsed.event(false)));
        assert!(s.failed);
        assert!(read(&s, bytes.as_slice(), &mut buf).is_err());
    }
}
pub(crate) mod fuzz;
