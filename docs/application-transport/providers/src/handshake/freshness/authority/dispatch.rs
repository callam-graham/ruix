// Durable, eight-grant fence for the isolated echo. No timeout unlock.
// A lost permit or release can strand the slot. Recovery must prove quiescence.
use super::super::{lanes, packed_end, recover_owner};
use super::{Request, Transaction, encode, invalid};
use std::io;

// Capability minted only for the replacement supervisor's live lock.
pub(super) struct Custody {
    pub(super) epoch: u64,
    pub(super) ticket: [u8; 72],
    pub(super) exclusive: bool,
}

pub(super) const SLOT: &[u8] = b"dispatch/v3";
// Phase, count, eight packed reservation keys, pending operation.
pub(super) const CAP: usize = 8;
const ADMIN: usize = 2 + CAP * 72;
pub(super) const EMPTY: [u8; ADMIN + 41] = [0; ADMIN + 41];

pub(super) fn reservation(owner: u64, head: super::PolicyHead) -> [u8; 48] {
    let mut out = [0; 48];
    out[..8].copy_from_slice(&owner.to_be_bytes());
    out[8..].copy_from_slice(&encode(head));
    out
}

// Returns true when the administrative operation must wait for a release.
// The caller commits that intent without advancing either epoch or policy.
pub(super) fn transition(
    tx: &mut Transaction,
    owner: u64,
    current: super::PolicyHead,
    request: &Request,
) -> io::Result<bool> {
    let raw = tx
        .get(SLOT)
        .map_err(io::Error::other)?
        .ok_or_else(invalid)?;
    let mut slot: [u8; ADMIN + 41] = raw.as_slice().try_into().map_err(|_| invalid())?;
    let state = slot[0];
    let count = slot[1];
    let end = packed_end(state, count, slot[ADMIN]);
    if end == 0
        || slot[end..ADMIN].iter().any(|v| *v != 0)
        || (state == 0 && slot != EMPTY)
        || (state == 1 && slot[ADMIN..] != [0; 41])
        || (slot[ADMIN] == 2 && slot[ADMIN + 1..] != [0; 40])
        || (slot[ADMIN] == 1
            && current.revision.checked_add(1)
                != Some(u64::from_be_bytes(
                    slot[ADMIN + 1..ADMIN + 9].try_into().unwrap(),
                )))
    {
        return Err(invalid());
    }
    let keys = &slot[2..end];
    // A live holder must have consumed its one-use reservation. Reject
    // missing or still-fresh backing rows, even on reopen and recovery.
    let holders = keys.as_chunks::<72>().0;
    let mut external = 0u8;
    for (i, key) in holders.iter().enumerate() {
        if holders[..i].iter().any(|other| other[..40] == key[..40]) {
            return Err(invalid());
        }
        let row = tx.get(key).map_err(io::Error::other)?.ok_or_else(invalid)?;
        match row.as_slice() {
            [1] => {}
            [2, id @ ..] if id.len() == 16 => {
                external += 1;
                match request {
                    Request::Transfer(proof) if proof.id != id => return Err(invalid()),
                    Request::End(k) | Request::Reaped(k) if k == key => return Err(invalid()),
                    _ => {}
                }
            }
            _ => return Err(invalid()),
        }
    }
    let mut index = 0;
    let mut admin = [0; 41];
    let (event, matched) = match request {
        Request::Transfer(proof) => {
            if !super::super::transfer(
                owner,
                proof.epoch,
                state == 2 && slot[ADMIN] == 2,
                external == count,
                count,
            ) {
                return Err(invalid());
            }
            tx.set(SLOT, &EMPTY).map_err(io::Error::other)?;
            return Ok(false);
        }
        Request::Recover(proof) => {
            if external != 0 {
                return Err(invalid());
            }
            let mut claim = [0u8; 41];
            claim[0] = 2;
            let pending = state == 2 && slot[ADMIN..] == claim;
            if recover_owner(
                owner,
                proof.epoch,
                count,
                pending,
                slot[2..74] == proof.ticket,
                proof.exclusive,
            ) == 0
            {
                return Err(invalid());
            }
            tx.set(SLOT, &EMPTY).map_err(io::Error::other)?;
            return Ok(false);
        }
        Request::Current => return Ok(false),
        Request::Consume(..) if state < 2 => return Ok(false),
        Request::Consume(..) => return Err(invalid()),
        Request::Begin(head, key) | Request::External(head, key, _) => {
            let expected = reservation(owner, current);
            let fresh = tx
                .get(key)
                .map_err(io::Error::other)?
                .is_some_and(|v| v.as_slice() == expected);
            let free = !keys
                .as_chunks::<72>()
                .0
                .iter()
                .any(|active| active[..40] == key[..40]);
            (1, *head == current && fresh && free)
        }
        Request::Settled(r) => {
            index = holders
                .iter()
                .position(|k| k == &r.key)
                .ok_or_else(invalid)?;
            let row = tx
                .get(&r.key)
                .map_err(io::Error::other)?
                .ok_or_else(invalid)?;
            (
                2,
                r.epoch == owner && row.as_slice().split_first() == Some((&2, r.id.as_slice())),
            )
        }
        Request::End(key) | Request::Reaped(key) => {
            index = keys
                .as_chunks::<72>()
                .0
                .iter()
                .position(|k| k == key)
                .ok_or_else(invalid)?;
            (
                if matches!(request, Request::End(_)) {
                    2
                } else {
                    4
                },
                true,
            )
        }
        Request::Advance(previous, next) => {
            if *previous != current || current.revision.checked_add(1) != Some(next.revision) {
                return Err(invalid());
            }
            admin[0] = 1;
            admin[1..].copy_from_slice(&encode(*next));
            (3, state != 3 || slot[ADMIN..] == admin)
        }
        Request::Claim => {
            admin[0] = 2;
            (3, state != 3 || slot[ADMIN..] == admin)
        }
    };
    let next = lanes(state, count, event, matched);
    if next == 4 {
        return Err(invalid());
    }
    slot[0] = next;
    match request {
        Request::Begin(_, key) | Request::External(_, key, _) => {
            slot[end..end + 72].copy_from_slice(key);
            slot[1] += 1;
            if let Request::External(_, _, id) = request {
                let mut marker = [2; 17];
                marker[1..].copy_from_slice(id);
                tx.set(key, &marker).map_err(io::Error::other)?;
            } else {
                tx.set(key, &[1]).map_err(io::Error::other)?;
            }
        }
        Request::Settled(_) | Request::End(_) | Request::Reaped(_) => {
            if index + 1 < usize::from(count) {
                slot.copy_within(end - 72..end, 2 + index * 72);
            }
            slot[end - 72..end].fill(0);
            slot[1] -= 1;
        }
        _ if next == 2 => slot[ADMIN..].copy_from_slice(&admin),
        _ => slot = EMPTY,
    }
    tx.set(SLOT, &slot).map_err(io::Error::other)?;
    Ok(event == 3 && next == 2)
}
