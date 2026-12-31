use crate::{
    Credential, Installation, SessionStream,
    adapter::{self, Adapter, Enrollment},
    stream,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    num::NonZeroUsize,
    sync::{Arc, RwLock},
};
use tokio::{
    sync::{Semaphore, watch},
    time::Instant,
};

/// Trusted server-side identity. No username or role is accepted from the peer.
#[derive(Debug, Eq, PartialEq)]
pub struct Identity {
    pub server: [u8; 16],
    pub generation: u64,
    pub installation: Installation,
    pub service: String,
    pub user: String,
}

struct Grant {
    credential: Credential,
    identity: Identity,
    slot: Semaphore,
}

type Entry = (Arc<Grant>, watch::Sender<bool>);

/// Pin this value independently of the restorable policy. The digest covers
/// the server, revision, active bindings and retired identifiers and key hashes.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct PolicyHead {
    pub revision: u64,
    pub digest: [u8; 32],
}

/// A single administrative owner must hold exclusive authority for this server.
/// Compare and durably advance atomically, or return an error. Never call back
/// into the registry. Loss of the authority requires immediate invalidation.
pub trait Authority: Send + Sync {
    fn current(&self) -> io::Result<PolicyHead>;

    /// Compare the complete policy head and insert a fresh session ID in one
    /// durable transaction. False means a definite refusal. An error means
    /// the caller must stop serving until reconciliation.
    fn consume(
        &self,
        _head: PolicyHead,
        _identity: &Identity,
        _session: [u8; 32],
    ) -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn advance(&self, previous: PolicyHead, next: PolicyHead) -> io::Result<()>;
}

/// Build a complete candidate off-line before checking it against the authority.
pub struct Policy {
    server: [u8; 16],
    revision: u64,
    grants: BTreeMap<Installation, Entry>,
    retired: BTreeMap<Installation, [u8; 32]>,
    keys: BTreeSet<[u8; 32]>,
}

fn fingerprint(c: &Credential) -> [u8; 32] {
    Sha256::digest(c.secret.as_slice()).into()
}

impl Policy {
    pub fn new(server: [u8; 16], revision: u64) -> Self {
        Self {
            server,
            revision,
            grants: BTreeMap::new(),
            retired: BTreeMap::new(),
            keys: BTreeSet::new(),
        }
    }

    pub fn insert(&mut self, c: Credential, user: String) -> io::Result<()> {
        let id = c.installation;
        if c.server != self.server || user.trim().is_empty() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if self.grants.contains_key(&id)
            || self.retired.contains_key(&id)
            || !self.keys.insert(fingerprint(&c))
        {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let identity = Identity {
            server: c.server,
            generation: c.generation,
            installation: id,
            service: c.service.clone(),
            user,
        };
        self.grants.insert(
            id,
            (
                Arc::new(Grant {
                    credential: c,
                    identity,
                    slot: Semaphore::new(1),
                }),
                watch::channel(false).0,
            ),
        );
        Ok(())
    }

    /// Load a tombstone without retaining a retired secret.
    pub fn retire(&mut self, id: Installation, key_hash: [u8; 32]) -> io::Result<()> {
        if self.grants.contains_key(&id)
            || self.retired.contains_key(&id)
            || !self.keys.insert(key_hash)
        {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.retired.insert(id, key_hash);
        Ok(())
    }

    pub fn head(&self) -> PolicyHead {
        let mut hash = Sha256::new();
        hash.update(b"ruix-connect/policy/v1");
        hash.update(self.server);
        hash.update(self.revision.to_be_bytes());
        for (id, (g, _)) in &self.grants {
            hash.update([1]);
            hash.update(id.0);
            hash.update(g.identity.generation.to_be_bytes());
            for field in [&g.identity.service, &g.identity.user] {
                hash.update((field.len() as u64).to_be_bytes());
                hash.update(field.as_bytes());
            }
            hash.update(fingerprint(&g.credential));
        }
        for (id, key) in &self.retired {
            hash.update([0]);
            hash.update(id.0);
            hash.update(key);
        }
        PolicyHead {
            revision: self.revision,
            digest: hash.finalize().into(),
        }
    }

    fn remove(&mut self, id: Installation) -> io::Result<watch::Sender<bool>> {
        let (grant, cancel) = self.grants.remove(&id).ok_or(io::ErrorKind::NotFound)?;
        self.retired.insert(id, fingerprint(&grant.credential));
        Ok(cancel)
    }
}

/// No queued attempts. A closed registry cannot be repopulated.
pub struct Registry {
    policy: RwLock<Option<Policy>>,
    authority: Option<Box<dyn Authority>>,
    slots: Semaphore,
    // Track even attempts already removed by another administrative operation.
    attempts: watch::Sender<()>,
}

async fn drain(cancel: watch::Sender<bool>) {
    cancel.send_replace(true);
    // Every serve call subscribes under the map lock and keeps its receiver
    // through destruction of the handshake, handler, stream and capacity guards.
    cancel.closed().await;
}

impl Registry {
    /// Synthetic fixtures only. No protection across process restarts.
    pub fn ephemeral(server: [u8; 16], limit: NonZeroUsize) -> Self {
        Self {
            policy: RwLock::new(Some(Policy::new(server, 0))),
            authority: None,
            slots: Semaphore::new(limit.get().min(32)),
            attempts: watch::channel(()).0,
        }
    }

    pub fn restore(
        server: [u8; 16],
        limit: NonZeroUsize,
        policy: Policy,
        authority: Box<dyn Authority>,
    ) -> io::Result<Self> {
        if server != policy.server || policy.head() != authority.current()? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self {
            policy: RwLock::new(Some(policy)),
            authority: Some(authority),
            slots: Semaphore::new(limit.get().min(32)),
            attempts: watch::channel(()).0,
        })
    }

    /// Recheck the independently current head on the administrative path.
    /// On mismatch or loss, close admission and drain every active attempt.
    /// Never make unauthenticated traffic trigger authority I/O.
    pub async fn check_authority(&self) -> io::Result<()> {
        let (error, old) = {
            let mut state = self.policy.write().unwrap();
            let policy = state.as_ref().ok_or(io::ErrorKind::PermissionDenied)?;
            let authority = self.authority.as_ref().ok_or(io::ErrorKind::Unsupported)?;
            let error: io::Error = match authority.current() {
                Ok(head) if head == policy.head() => return Ok(()),
                Ok(_) => io::ErrorKind::PermissionDenied.into(),
                Err(error) => error,
            };
            (error, state.take())
        };
        drop(old);
        self.attempts.closed().await;
        Err(error)
    }

    /// Trusted provider callback after authenticating the complete opening,
    /// before any response or key establishment. Use a dedicated serial owner.
    /// Admission spends an ID even when subsequent establishment fails.
    pub fn consume_authenticated(
        &self,
        server: [u8; 16],
        id: Installation,
        generation: u64,
        service: &str,
        session: [u8; 32],
    ) -> io::Result<bool> {
        let mut state = self.policy.write().unwrap();
        let policy = state.as_ref().ok_or(io::ErrorKind::PermissionDenied)?;
        let Some((grant, _)) = policy.grants.get(&id) else {
            return Ok(false);
        };
        let identity = &grant.identity;
        if server != identity.server
            || generation != identity.generation
            || service != identity.service
        {
            return Ok(false);
        }
        let authority = self.authority.as_ref().ok_or(io::ErrorKind::Unsupported)?;
        let result = authority.consume(policy.head(), identity, session);
        if result.is_err() {
            let old = state.take();
            drop(state);
            drop(old);
        }
        result
    }

    // Validate before mutation. An uncertain publication retires the entire map.
    fn edit<T>(&self, change: impl FnOnce(&mut Policy) -> io::Result<T>) -> io::Result<T> {
        let mut state = self.policy.write().unwrap();
        let policy = state.as_mut().ok_or(io::ErrorKind::PermissionDenied)?;
        let Some(revision) = policy.revision.checked_add(1) else {
            let old = state.take();
            drop(state);
            drop(old);
            return Err(io::ErrorKind::InvalidData.into());
        };
        let previous = self.authority.as_ref().map(|a| (a, policy.head()));
        let result = change(policy)?;
        policy.revision = revision;
        if let Some((authority, previous)) = previous
            && let Err(error) = authority.advance(previous, policy.head())
        {
            let old = state.take();
            drop(state);
            drop(old);
            return Err(error);
        }
        Ok(result)
    }

    pub fn grant(&self, credential: Credential, user: String) -> io::Result<()> {
        self.edit(|policy| policy.insert(credential, user))
    }

    /// Preserve the account and service. Await from a separate admin task.
    pub async fn rotate(&self, id: Installation, next: Credential) -> io::Result<()> {
        let cancel = self.edit(|policy| {
            let (old, _) = policy.grants.get(&id).ok_or(io::ErrorKind::NotFound)?;
            if next.generation <= old.identity.generation || next.service != old.identity.service {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            policy.insert(next, old.identity.user.clone())?;
            policy.remove(id)
        })?;
        drain(cancel).await;
        Ok(())
    }

    /// A successful acknowledgement means the old attempt has been dropped.
    pub async fn revoke(&self, id: Installation) -> io::Result<()> {
        drain(self.edit(|policy| policy.remove(id))?).await;
        Ok(())
    }

    /// Stop every attempt before waiting for any one handler to finish.
    pub async fn invalidate(&self) {
        let old = self.policy.write().unwrap().take();
        // Close the channels outside the lock. No subsequent subscriber can
        // join after the map has been taken, including on repeated invalidation.
        drop(old);
        self.attempts.closed().await;
    }

    /// No detached work. Hold backend operations within the handler's lifetime.
    /// Never serialize local errors as public responses.
    pub async fn serve<A: Adapter>(
        &self,
        id: Installation,
        service: &str,
        mut adapter: A,
        handler: impl AsyncFnOnce(&Identity, &mut SessionStream<A::Stream>) -> io::Result<()>,
    ) -> io::Result<()> {
        let start = Instant::now();
        let (_attempt, grant, mut revoked) = {
            // Never queue behind a policy write or storage operation.
            let state = self
                .policy
                .try_read()
                .map_err(|_| io::ErrorKind::WouldBlock)?;
            let (grant, cancel) = state
                .as_ref()
                .and_then(|p| p.grants.get(&id))
                .filter(|(g, _)| g.identity.service == service)
                .ok_or(io::ErrorKind::PermissionDenied)?;
            (
                self.attempts.subscribe(),
                Arc::clone(grant),
                cancel.subscribe(),
            )
        };
        if !adapter.admit(Enrollment(&grant.credential))? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let _local = grant
            .slot
            .try_acquire()
            .map_err(|_| io::ErrorKind::WouldBlock)?;
        let _global = self
            .slots
            .try_acquire()
            .map_err(|_| io::ErrorKind::WouldBlock)?;
        let stream = tokio::select! {
            biased;
            _ = revoked.changed() => return Err(io::ErrorKind::PermissionDenied.into()),
            result = adapter::open_until(adapter, &grant.credential,start) => result?,
        };
        let mut stream = SessionStream::new(stream, start, Some(revoked.clone()));
        let deadlines = stream.deadlines();
        let result = tokio::select! {
            biased;
            _ = revoked.changed() => return Err(io::ErrorKind::PermissionDenied.into()),
            _ = stream::expired(deadlines.clone()) => return Err(io::ErrorKind::TimedOut.into()),
            result = handler(&grant.identity,&mut stream) => result,
        };
        if revoked.has_changed().is_err() || *revoked.borrow() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if Instant::now() >= *deadlines.borrow() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        result
    }
}
