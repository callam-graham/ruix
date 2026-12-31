// Test profile only. All roles use the same scope encoding.
const ACK: &[u8] = b"ruix-connect/confirmed/v1";
struct Scope {
    server: [u8; 16],
    service: &'static str,
    epoch: u64,
    session: u64,
}
impl Scope {
    fn derive_into(&self, root: &[u8; 32], id: [u8; 16], purpose: u8, out: &mut [u8; 32]) {
        use openssl::{md::Md, pkey::Id, pkey_ctx::PkeyCtx};
        let mut ctx = PkeyCtx::new_id(Id::HKDF).unwrap();
        ctx.derive_init().unwrap();
        ctx.set_hkdf_md(Md::sha256()).unwrap();
        ctx.set_hkdf_salt(b"ruix-connect/test/hybrid-v1").unwrap();
        ctx.set_hkdf_key(root).unwrap();
        assert!((1..=64).contains(&self.service.len()));
        let mut info = vec![purpose];
        info.extend(self.server);
        info.extend(id);
        info.extend(self.epoch.to_be_bytes());
        info.extend(self.session.to_be_bytes());
        info.push(self.service.len() as u8);
        info.extend(self.service.as_bytes());
        ctx.add_hkdf_info(&info).unwrap();
        assert_eq!(ctx.derive(Some(out)).unwrap(), 32);
    }
}
