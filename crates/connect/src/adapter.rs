//! Trust boundary for an audited client or server transport implementation.
//! Never deserialize these decisions from a peer. The implementation owns
//! handshake verification, identity and service binding, retry/replay handling,
//! resource limits, key erasure and silent admission before any public reply.

use crate::{Credential, Installation};
use std::{io, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::Instant;

/// Available only during admission and the handshake. Do not keep a PSK in stream state.
pub struct Enrollment<'a>(pub(crate) &'a Credential);

impl Enrollment<'_> {
    pub fn server(&self) -> [u8; 16] {
        self.0.server
    }
    pub fn generation(&self) -> u64 {
        self.0.generation
    }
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

    /// Bounded synchronous check before reserving server capacity. Verify the
    /// opening here. Only isolated in-memory fixtures may unconditionally admit.
    /// No replies, blocking, expensive handshake work or retained tasks.
    fn admit(&mut self, enrollment: Enrollment<'_>) -> io::Result<bool>;

    fn establish(
        self,
        enrollment: Enrollment<'_>,
    ) -> impl Future<Output = io::Result<Outcome<Self::Stream>>> + Send;
}

#[cfg(all(test, feature = "private-tls"))]
pub(crate) async fn open<A: Adapter>(adapter: A, credential: &Credential) -> io::Result<A::Stream> {
    open_until(adapter, credential, Instant::now()).await
}

pub(crate) async fn open_until<A: Adapter>(
    adapter: A,
    credential: &Credential,
    start: Instant,
) -> io::Result<A::Stream> {
    let deadline = start + Duration::from_secs(10);
    if Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let result = tokio::time::timeout_at(deadline, adapter.establish(Enrollment(credential)))
        .await
        .map_err(|_| io::ErrorKind::TimedOut)??;
    // A ready future can win even after timeout if the executor was delayed.
    if Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    match result {
        Outcome::ExternalPskWithFreshX25519MlKem768(stream) => Ok(stream),
        Outcome::Rejected => Err(io::ErrorKind::PermissionDenied.into()),
    }
}
