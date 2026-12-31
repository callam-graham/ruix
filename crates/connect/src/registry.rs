use crate::{
    Credential, Installation,
    adapter::{self, Adapter},
};
use std::{
    collections::BTreeMap,
    io,
    num::NonZeroUsize,
    sync::{Arc, RwLock},
};
use tokio::sync::{Semaphore, watch};

/// Trusted server-side identity. No username or role is accepted from the peer.
#[derive(Debug, Eq, PartialEq)]
pub struct Identity {
    pub installation: Installation,
    pub service: String,
    pub user: String,
}

struct Grant {
    credential: Credential,
    identity: Identity,
}

// Only the map owns the sender, so reinstatement cannot revive a session.
type Entry = (Arc<Grant>, watch::Sender<()>);

/// Starts empty. Only trusted local administration may change this registry.
/// Limits apply to handshakes and live handlers together. No waiting queue.
pub struct Registry {
    grants: RwLock<BTreeMap<Installation, Entry>>,
    slots: Semaphore,
}

impl Registry {
    pub fn new(limit: NonZeroUsize) -> Self {
        Self {
            grants: RwLock::new(BTreeMap::new()),
            slots: Semaphore::new(limit.get().min(Semaphore::MAX_PERMITS)),
        }
    }

    /// Replace a grant atomically. Existing users of the old entry are cancelled.
    pub fn grant(&self, credential: Credential, user: String) -> io::Result<()> {
        if user.trim().is_empty() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let id = credential.installation();
        let identity = Identity {
            installation: id,
            service: credential.service().to_owned(),
            user,
        };
        let entry = (
            Arc::new(Grant {
                credential,
                identity,
            }),
            watch::channel(()).0,
        );
        // Drop the sender outside the lock, as cancellation wakes tasks.
        let replaced = self.grants.write().unwrap().insert(id, entry);
        drop(replaced);
        Ok(())
    }

    pub fn revoke(&self, id: Installation) -> bool {
        let removed = self.grants.write().unwrap().remove(&id);
        removed.is_some()
    }

    /// Invalidate every grant if the administrative authority becomes unavailable.
    pub fn invalidate(&self) {
        let old = std::mem::take(&mut *self.grants.write().unwrap());
        drop(old);
    }

    /// Local errors must not be serialized as public responses. The selectors
    /// are untrusted. The handler borrows the stream only for this grant's life.
    /// Cancellation is cooperative: do not block the runtime or detach work.
    pub async fn serve<A: Adapter>(
        &self,
        id: Installation,
        service: &str,
        adapter: A,
        handler: impl AsyncFnOnce(&Identity, &mut A::Stream) -> io::Result<()>,
    ) -> io::Result<()> {
        let (grant, mut revoked) = {
            let grants = self.grants.read().unwrap();
            let (grant, cancel) = grants
                .get(&id)
                .filter(|(g, _)| g.identity.service == service)
                .ok_or(io::ErrorKind::PermissionDenied)?;
            (Arc::clone(grant), cancel.subscribe())
        };
        let _slot = self
            .slots
            .try_acquire()
            .map_err(|_| io::ErrorKind::WouldBlock)?;
        let mut stream = tokio::select! {
            biased;
            _ = revoked.changed() => return Err(io::ErrorKind::PermissionDenied.into()),
            result = adapter::open(adapter, &grant.credential) => result?,
        };
        tokio::select! {
            biased;
            _ = revoked.changed() => Err(io::ErrorKind::PermissionDenied.into()),
            result = handler(&grant.identity, &mut stream) => result,
        }
    }
}
