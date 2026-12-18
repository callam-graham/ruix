//! WireGuard keys (`ruix wireguard`): X25519 key pairs and preshared
//! keys, in WireGuard's base64 form, as `wg genkey`, `wg pubkey` and `wg
//! genpsk` make them. X25519 is classical; ruix requires a post-quantum
//! preshared key on every WireGuard peer (Rosenpass's or one of these).

use crate::{Result, random};
use curve25519_dalek::montgomery::MontgomeryPoint;

/// A clamped X25519 secret key, as `wg genkey` writes it.
pub fn generate_secret() -> Result<[u8; 32]> {
    let mut key = random::<32>()?;
    key[0] &= 248;
    key[31] &= 127;
    key[31] |= 64;
    Ok(key)
}

/// The public key of `secret` (clamped before use, as WireGuard does).
pub fn public_key(secret: &[u8; 32]) -> [u8; 32] {
    MontgomeryPoint::mul_base_clamped(*secret).to_bytes()
}

/// 32 random bytes for a preshared key (`wg genpsk`).
pub fn generate_preshared() -> Result<[u8; 32]> {
    random::<32>()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
        }
        out
    }

    #[test]
    fn public_key_matches_rfc7748() {
        // RFC 7748 section 6.1, Alice's key pair.
        let secret = hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let public = hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a");
        assert_eq!(public_key(&secret), public);
    }

    #[test]
    fn generated_secrets_are_clamped() {
        let key = generate_secret().unwrap();
        assert_eq!(key[0] & 7, 0);
        assert_eq!(key[31] & 128, 0);
        assert_eq!(key[31] & 64, 64);
        assert_ne!(generate_preshared().unwrap(), generate_preshared().unwrap());
    }
}
