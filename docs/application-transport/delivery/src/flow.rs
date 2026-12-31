// Only the synthetic point-to-point flow, no options at IP level or fragments.
fn allowed(p: &[u8], server: bool) -> bool {
    let (src, dst, sp, dp) = if server {
        (2, 1, 5000, 5001)
    } else {
        (1, 2, 5001, 5000)
    };
    p.len() >= 40
        && p[0] == 0x45
        && (20..=p.len() - 20).contains(&((p[32] >> 4) as usize * 4))
        && p[9] == 6
        && p[6] & 0xbf == 0
        && p[7] == 0
        && u16::from_be_bytes([p[2], p[3]]) as usize == p.len()
        && p[12..20] == [192, 0, 2, src, 192, 0, 2, dst]
        && u16::from_be_bytes([p[20], p[21]]) == sp
        && u16::from_be_bytes([p[22], p[23]]) == dp
}
