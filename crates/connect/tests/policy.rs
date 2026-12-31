//! The witness stands in for a separately current, exclusively owned store.
use ruix_connect::{Authority, Credential, Installation, Policy, PolicyHead, Registry};
use sha2::{Digest, Sha256};
use std::{
    io,
    sync::{Arc, Mutex},
};

const SERVER: [u8; 16] = [7; 16];
const PHONE: Installation = Installation([1; 16]);

#[derive(Clone)]
struct Witness(Arc<Mutex<Option<PolicyHead>>>);

impl Authority for Witness {
    fn current(&self) -> io::Result<PolicyHead> {
        self.0.lock().unwrap().ok_or(io::ErrorKind::NotFound.into())
    }
    fn advance(&self, previous: PolicyHead, next: PolicyHead) -> io::Result<()> {
        let mut head = self.0.lock().unwrap();
        if *head != Some(previous) || next.revision != previous.revision + 1 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        *head = Some(next);
        Ok(())
    }
}

fn phone() -> Credential {
    Credential::new(SERVER, 1, PHONE, "selah".into(), [42; 32]).unwrap()
}

fn snapshot(revision: u64, user: &str) -> Policy {
    let mut p = Policy::new(SERVER, revision);
    p.insert(phone(), user.into()).unwrap();
    p
}

fn restore(p: Policy, w: &Witness) -> io::Result<Registry> {
    Registry::restore(SERVER, 1.try_into().unwrap(), p, Box::new(w.clone()))
}

#[tokio::test]
async fn require_current_complete_policy_and_preserve_retirements_on_restart() {
    let first = snapshot(10, "alice");
    let w = Witness(Arc::new(Mutex::new(Some(first.head()))));
    assert!(restore(snapshot(9, "alice"), &w).is_err());
    assert!(restore(snapshot(10, "bob"), &w).is_err());
    assert!(restore(Policy::new(SERVER, 10), &w).is_err());
    assert!(
        Registry::restore(
            [3; 16],
            1.try_into().unwrap(),
            snapshot(10, "alice"),
            Box::new(w.clone())
        )
        .is_err()
    );
    let registry = restore(first, &w).unwrap();
    registry.revoke(PHONE).await.unwrap();
    drop(registry);
    assert!(restore(snapshot(10, "alice"), &w).is_err());
    assert!(restore(Policy::new(SERVER, 11), &w).is_err());
    let mut current = Policy::new(SERVER, 11);
    current
        .retire(PHONE, Sha256::digest([42; 32]).into())
        .unwrap();
    let restored = restore(current, &w).unwrap();
    assert!(restored.grant(phone(), "bob".into()).is_err());
    let recycled =
        Credential::new(SERVER, 2, Installation([2; 16]), "selah".into(), [42; 32]).unwrap();
    assert!(restored.grant(recycled, "bob".into()).is_err());
    let unrelated =
        Credential::new(SERVER, 1, Installation([3; 16]), "imago".into(), [3; 32]).unwrap();
    restored.grant(unrelated, "alice".into()).unwrap();
    assert_eq!(w.current().unwrap().revision, 12);
}

#[tokio::test]
async fn missing_or_uncertain_authority_fails_closed() {
    let first = snapshot(10, "alice");
    let w = Witness(Arc::new(Mutex::new(None)));
    assert!(restore(snapshot(10, "alice"), &w).is_err());
    *w.0.lock().unwrap() = Some(first.head());
    let r = restore(first, &w).unwrap();
    *w.0.lock().unwrap() = None;
    assert!(r.revoke(PHONE).await.is_err());
    *w.0.lock().unwrap() = Some(snapshot(10, "alice").head());
    assert!(r.grant(phone(), "alice".into()).is_err());
    assert!(r.revoke(PHONE).await.is_err());
}

#[test]
fn duplicate_and_partial_imports_are_rejected() {
    let mut p = snapshot(10, "alice");
    assert!(p.insert(phone(), "bob".into()).is_err());
    assert!(p.retire(PHONE, [1; 32]).is_err());
    let other = Installation([2; 16]);
    assert!(p.retire(other, Sha256::digest([42; 32]).into()).is_err());
    assert!(p.head() == snapshot(10, "alice").head());
}

#[tokio::test]
async fn losing_the_current_head_invalidates_even_if_storage_recovers() {
    let first = snapshot(10, "alice");
    let w = Witness(Arc::new(Mutex::new(Some(first.head()))));
    let r = restore(first, &w).unwrap();
    r.check_authority().await.unwrap();
    *w.0.lock().unwrap() = Some(snapshot(11, "bob").head());
    assert!(r.check_authority().await.is_err());
    *w.0.lock().unwrap() = Some(snapshot(10, "alice").head());
    assert!(r.check_authority().await.is_err());
    assert!(r.revoke(PHONE).await.is_err());
}

#[tokio::test]
async fn exhausted_revision_closes_the_registry() {
    let first = snapshot(u64::MAX, "alice");
    let w = Witness(Arc::new(Mutex::new(Some(first.head()))));
    let r = restore(first, &w).unwrap();
    assert_eq!(
        r.revoke(PHONE).await.unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(
        r.check_authority().await.unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
}
