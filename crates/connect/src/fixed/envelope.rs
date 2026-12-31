// Test-only candidate envelope for an already reserved session.
use openssl::{
    hash::MessageDigest,
    memcmp,
    pkey::{PKey, Private},
    sign::Signer,
};
include!("window.rs");
frame_decisions!(executable);

const HEADER: usize = 42;
const TAG: usize = 32;
struct Channel {
    key: PKey<Private>,
    prefix: [u8; 34],
}
impl Channel {
    fn new(key: &[u8; 32], from_server: bool, id: [u8; 16], epoch: u64, session: u64) -> Self {
        assert!(epoch != 0 && session != 0);
        let mut prefix = [0; 34];
        prefix[0] = 1;
        prefix[1] = from_server as u8;
        prefix[2..18].copy_from_slice(&id);
        prefix[18..26].copy_from_slice(&epoch.to_be_bytes());
        prefix[26..].copy_from_slice(&session.to_be_bytes());
        Self {
            key: PKey::hmac(key).unwrap(),
            prefix,
        }
    }
    fn tag(&self, body: &[u8]) -> Option<[u8; TAG]> {
        let mut signer = Signer::new(MessageDigest::sha256(), &self.key).ok()?;
        let mut tag = [0; TAG];
        let len = signer.sign_oneshot(&mut tag, body).ok()?;
        (len == TAG).then_some(tag)
    }
}
struct Sender {
    channel: Channel,
    last: u64,
}
impl Sender {
    fn seal(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
        let size = payload.len().checked_add(HEADER + TAG)?;
        if !bounded(size) {
            return None;
        }
        let next = self.last.checked_add(1)?;
        let mut out = Vec::with_capacity(size);
        out.extend(self.channel.prefix);
        out.extend(next.to_be_bytes());
        out.extend(payload);
        out.extend(self.channel.tag(&out)?);
        self.last = next;
        Some(out)
    }
}
struct Receiver {
    channel: Channel,
    high: u64,
    slots: [u64; 64],
}
impl Receiver {
    fn open<'a>(&mut self, packet: &'a [u8], current: bool) -> Option<&'a [u8]> {
        if !bounded(packet.len()) {
            return None;
        }
        let (body, tag) = packet.split_at(packet.len() - TAG);
        let auth = memcmp::eq(&self.channel.tag(body)?, tag);
        let bound = current && body[..34] == self.channel.prefix;
        let n = u64::from_be_bytes(body[34..HEADER].try_into().ok()?);
        let slot = &mut self.slots[(n % 64) as usize];
        if !accept(auth, bound, self.high, *slot, n) {
            return None;
        }
        *slot = n;
        self.high = self.high.max(n);
        Some(&body[HEADER..])
    }
}
