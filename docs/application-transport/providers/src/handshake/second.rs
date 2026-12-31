// Draft 1, synthetic single installation. Complete pair only, no negotiation.
use super::*;
type Id = [u8; 32];
pub(super) fn context(id: Id) -> Vec<u8> {
    let mut c = lp(b"ruix-connect/fixed/draft1");
    c.extend([3, 1]);
    c.extend([3; 16]);
    c.extend([4; 16]);
    c.extend(1u64.to_be_bytes());
    c.extend(id);
    c.extend(lp(b"selah"));
    c
}
fn key(secret: &Secret, id: Id) -> Secret {
    let h = Sha256::digest(context(id));
    expand(&extract_key(&h, &**secret), b"client envelope", &h)
}
fn header(id: Id, n: u64) -> Vec<u8> {
    let mut p = vec![3, 0];
    p.extend([4; 16]);
    p.extend(1u64.to_be_bytes());
    p.extend(id);
    p.extend(n.to_be_bytes());
    p
}
pub(super) fn packets(secret: &Secret, id: Id, flight: &[u8]) -> [Vec<u8>; 2] {
    let k = key(secret, id);
    let (first, last) = flight.split_at(1102);
    [(1, first), (2, last)].map(|(n, chunk)| {
        let mut p = header(id, n);
        p.extend(chunk);
        let mut mac = Hmac::<Sha256>::new_from_slice(&*k).unwrap();
        mac.update(&p);
        p.extend(mac.finalize().into_bytes());
        p
    })
}
pub(super) fn admit(
    secret: &Secret,
    p: &[Vec<u8>; 2],
    commit: impl FnOnce(Id) -> bool,
) -> Result<(Id, Vec<u8>)> {
    if p[0].len() != 1200 || p[1].len() != 247 {
        return Err(());
    }
    let id = p[0][26..58].try_into().map_err(|_| ())?;
    let k = key(secret, id);
    let mut message = Vec::with_capacity(1251);
    for (i, packet) in p.iter().enumerate() {
        if packet[..66] != header(id, i as u64 + 1) {
            return Err(());
        }
        let (body, tag) = packet.split_at(packet.len() - 32);
        let mut mac = Hmac::<Sha256>::new_from_slice(&*k).unwrap();
        mac.update(body);
        mac.verify_slice(tag).map_err(|_| ())?;
        message.extend_from_slice(&body[66..]);
    }
    if message[..3] != [1, 4, 224] || !commit(id) {
        return Err(());
    }
    Ok((id, message))
}
#[test]
fn only_authenticated_pairs_reach_commit() {
    let key = Zeroizing::new([1; 32]);
    let mut flight = [0; 1251];
    flight[..3].copy_from_slice(&[1, 4, 224]);
    let p = packets(&key, [8; 32], &flight);
    let deny = |_| panic!("unexpected write");
    for i in 0..2 {
        for j in [0, 1, 2, 18, 26, 58, 66, p[i].len() - 1] {
            let mut bad = p.clone();
            bad[i][j] ^= 1;
            assert!(admit(&key, &bad, deny).is_err());
        }
    }
    let mut mixed = p.clone();
    mixed[1] = packets(&key, [9; 32], &flight)[1].clone();
    assert!(admit(&key, &mixed, deny).is_err());
    assert!(admit(&key, &admission::packets(&key, 1, &flight), deny).is_err());
    assert!(admit(&key, &p, |_| false).is_err());
}
