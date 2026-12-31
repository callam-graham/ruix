//! Trust boundary for an audited client or server transport implementation.
//! Never deserialize these decisions from a peer. The implementation owns
//! handshake verification, identity and service binding, retry/replay handling,
//! resource limits, key erasure and silent admission before any public reply.

use crate::{Credential, Installation};
use std::{io, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite};

/// Available only during the handshake. Do not keep a PSK in stream state.
pub struct Enrollment<'a>(pub(crate) &'a Credential);

impl Enrollment<'_> {
    pub fn installation(&self) -> Installation {
        self.0.installation()
    }
    pub fn service(&self) -> &str {
        self.0.service()
    }
    pub fn psk(&self) -> &[u8; 32] {
        &self.0.secret
    }
}

/// Local result after mutual key confirmation. Map missing, unsupported or
/// unverifiable properties to Rejected. No early data, tickets or PSK-only mode.
pub enum Outcome<S> {
    ExternalPskWithFreshX25519MlKem768(S),
    Rejected,
}

/// One outbound attempt or one incoming candidate. A server adapter must
/// remain silent on failure. Dropping the future or stream must cancel its
/// transport work, including any independent tasks and queued backend opens.
pub trait Adapter: Send {
    type Stream: AsyncRead + AsyncWrite + Unpin + Send;

    fn establish(
        self,
        enrollment: Enrollment<'_>,
    ) -> impl Future<Output = io::Result<Outcome<Self::Stream>>> + Send;
}

pub(crate) async fn open<A: Adapter>(adapter: A, credential: &Credential) -> io::Result<A::Stream> {
    // Bound the lifetime of a pending attempt, never the subsequent stream.
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        adapter.establish(Enrollment(credential)),
    )
    .await
    .map_err(|_| io::ErrorKind::TimedOut)??;
    match result {
        Outcome::ExternalPskWithFreshX25519MlKem768(stream) => Ok(stream),
        Outcome::Rejected => Err(io::ErrorKind::PermissionDenied.into()),
    }
}
