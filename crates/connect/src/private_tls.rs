//! In-process TLS experiment only. TLS can emit alerts before authentication.
//! Deliberately accepts no sockets or caller-supplied underlying streams.
use crate::adapter::{Adapter, Enrollment, Outcome};
use openssl::ssl::{
    Ssl, SslContextBuilder, SslMethod, SslOptions, SslSessionCacheMode, SslVerifyMode, SslVersion,
};
use std::{io, pin::Pin, sync::Arc};
use tokio::io::{DuplexStream, duplex};
use tokio_openssl::SslStream;
use zeroize::Zeroizing;

pub struct PrivateTls {
    io: DuplexStream,
    server: bool,
}

/// Returns the outbound and inbound adapters, in that order.
pub fn pair() -> (PrivateTls, PrivateTls) {
    let (a, b) = duplex(32768);
    (
        PrivateTls {
            io: a,
            server: false,
        },
        PrivateTls {
            io: b,
            server: true,
        },
    )
}

fn identity(grant: &Enrollment<'_>) -> String {
    use sha2::{Digest, Sha256};
    // Keep the C string bounded even at the 64-byte service limit.
    let mut hash = Sha256::new();
    hash.update(b"ruix-connect/private-tls/v2");
    hash.update(grant.server());
    hash.update(grant.generation().to_be_bytes());
    hash.update(grant.installation().0);
    hash.update(grant.service().as_bytes());
    format!("{:x}", hash.finalize())
}

impl Adapter for PrivateTls {
    type Stream = SslStream<DuplexStream>;

    fn admit(&mut self, _: Enrollment<'_>) -> io::Result<bool> {
        Ok(true)
    }

    async fn establish(self, grant: Enrollment<'_>) -> io::Result<Outcome<Self::Stream>> {
        let name = identity(&grant);
        let mut ctx = SslContextBuilder::new(SslMethod::tls())?;
        ctx.set_min_proto_version(Some(SslVersion::TLS1_3))?;
        ctx.set_max_proto_version(Some(SslVersion::TLS1_3))?;
        ctx.set_groups_list("X25519MLKEM768")?;
        ctx.set_ciphersuites("TLS_CHACHA20_POLY1305_SHA256")?;
        // SSL_OP_ALLOW_NO_DHE_KEX in OpenSSL ssl.h, unnamed in rust-openssl.
        ctx.clear_options(SslOptions::from_bits_retain(1 << 10));
        ctx.set_session_cache_mode(SslSessionCacheMode::OFF);
        ctx.set_num_tickets(0)?;
        ctx.set_max_early_data(0)?;

        // Callbacks live on the context beyond the handshake. They retain
        // only a weak reference, including on timeout or cancellation.
        let secret = Arc::new(Zeroizing::new(*grant.psk()));
        let key = Arc::downgrade(&secret);
        let provide = move |out: &mut [u8]| {
            let Some(psk) = key.upgrade() else { return 0 };
            let Some(dst) = out.get_mut(..psk.len()) else {
                return 0;
            };
            dst.copy_from_slice(psk.as_slice());
            dst.len()
        };
        if self.server {
            ctx.set_psk_server_callback(move |_, offered, out| {
                Ok(if offered == Some(name.as_bytes()) {
                    provide(out)
                } else {
                    0
                })
            });
        } else {
            ctx.set_verify(SslVerifyMode::PEER);
            ctx.set_psk_client_callback(move |_, _, id, out| {
                if id.len() <= name.len() {
                    return Ok(0);
                }
                id[..name.len()].copy_from_slice(name.as_bytes());
                id[name.len()] = 0;
                Ok(provide(out))
            });
        }
        let ssl = Ssl::new(&ctx.build())?;
        let mut stream = SslStream::new(ssl, self.io)?;
        let handshake = if self.server {
            Pin::new(&mut stream).accept().await
        } else {
            Pin::new(&mut stream).connect().await
        };
        drop(secret);
        // OpenSSL reports external PSK selection as reuse. Both contexts
        // are single-use and have neither a prior session nor a ticket.
        if handshake.is_err()
            || !stream.ssl().session_reused()
            || stream.ssl().peer_certificate().is_some()
        {
            return Ok(Outcome::Rejected);
        }
        // Require evidence of a key share in addition to restricting the
        // group list. Fail closed on providers that cannot report it.
        let share = if self.server {
            stream.ssl().peer_tmp_key()?.raw_public_key()?
        } else {
            stream.ssl().tmp_key()?.raw_public_key()?
        };
        if share.len() != 1184 + 32 {
            return Ok(Outcome::Rejected);
        }
        Ok(Outcome::ExternalPskWithFreshX25519MlKem768(stream))
    }
}

#[cfg(test)]
mod admission;

// Test relay owns the other end. No external I/O or network binding.
#[cfg(test)]
pub(crate) fn isolated(server: bool) -> (PrivateTls, DuplexStream) {
    let (io, relay) = duplex(32768);
    (PrivateTls { io, server }, relay)
}
