#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

pub mod adapter;
mod registry;

pub use registry::{Identity, Registry};
use std::io;
use zeroize::Zeroizing;

/// Opaque offline selector. Knowledge of this value never grants access.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Installation(pub [u8; 16]);

/// Provision a different credential for every installation of every service.
/// No Debug, Clone or serialization. The source of key material must protect
/// and erase its own copies too.
pub struct Credential {
    installation: Installation,
    service: String,
    secret: Zeroizing<[u8; 32]>,
}

impl Credential {
    /// Import a uniformly random offline PSK. Service names compare exactly.
    pub fn new(installation: Installation, service: String, secret: [u8; 32]) -> io::Result<Self> {
        let secret = Zeroizing::new(secret);
        if service.trim().is_empty() || *secret == [0; 32] {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            installation,
            service,
            secret,
        })
    }

    pub fn installation(&self) -> Installation {
        self.installation
    }

    pub fn service(&self) -> &str {
        &self.service
    }
}

/// A client is scoped to one service. Each call requests a full new connection.
/// The application may use any framing on the returned ordered byte stream.
pub struct Client {
    credential: Credential,
}

impl Client {
    pub fn new(credential: Credential) -> Self {
        Self { credential }
    }

    pub async fn connect<A: adapter::Adapter>(&self, adapter: A) -> io::Result<A::Stream> {
        adapter::open(adapter, &self.credential).await
    }
}

#[cfg(feature = "private-tls")]
pub mod private_tls;

// No network adapter until the wire profile and key schedule have been reviewed.
#[cfg(test)]
mod fixed;

#[cfg(test)]
mod draft;
