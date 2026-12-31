//! Single-writer, single-installation research fixture. No real credentials.
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};
include!("decision.rs");
macro_rules! executable { ($($i:item)*) => { $($i)* }; }
decisions!(executable);
include!("binding.rs");
binding!(executable);

pub const LIMIT: usize = 1200;
pub const HEADER: usize = 32; // selector, credential generation, session, packet
pub const OVERHEAD: usize = HEADER + 32;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Grant {
    pub epoch: u64,
    pub floor: u64,
    pub active: bool,
}
impl Grant {
    pub fn load(dir: &Path) -> io::Result<Self> {
        let data = fs::read(dir.join("grant"))?;
        if data.len() != 49 || data[16] > 1 || Sha256::digest(&data[..17])[..] != data[17..] {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            epoch: number(&data),
            floor: number(&data[8..]),
            active: data[16] == 1,
        })
    }
    // Caller holds exclusive ownership of a private directory. On any error
    // stop processing, including if rename succeeded but the directory sync failed.
    fn save(self, dir: &Path) -> io::Result<()> {
        let tmp = dir.join("pending");
        let mut f = File::create(&tmp)?;
        let record = [
            self.epoch.to_be_bytes().as_slice(),
            &self.floor.to_be_bytes(),
            &[self.active as u8],
        ]
        .concat();
        f.write_all(&record)?;
        f.write_all(&Sha256::digest(&record))?;
        f.sync_all()?;
        fs::rename(tmp, dir.join("grant"))?;
        File::open(dir)?.sync_all()
    }
    pub fn provision(dir: &Path) -> io::Result<()> {
        fs::create_dir(dir)?;
        Self {
            epoch: 1,
            floor: 0,
            active: true,
        }
        .save(dir)
    }
    // Separate sender state directory. Reserve before any client output.
    pub fn reserve(dir: &Path) -> io::Result<u64> {
        let mut g = Self::load(dir)?;
        if !g.active {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        g.floor = g.floor.checked_add(1).ok_or(io::ErrorKind::InvalidData)?;
        g.save(dir)?;
        Ok(g.floor)
    }
    fn revoke(dir: &Path) -> io::Result<()> {
        Self {
            active: false,
            ..Self::load(dir)?
        }
        .save(dir)
    }
    pub fn rotate(dir: &Path) -> io::Result<()> {
        let old = Self::load(dir)?;
        if old.active {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let epoch = old.epoch.checked_add(1).ok_or(io::ErrorKind::InvalidData)?;
        Self {
            epoch,
            floor: 0,
            active: true,
        }
        .save(dir)
    }
}
fn number(b: &[u8]) -> u64 {
    u64::from_be_bytes(b[..8].try_into().unwrap())
}
type Tag = Hmac<Sha256>;
pub fn wrap(key: u8, epoch: u64, session: u64, n: u64, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    for field in [5, epoch, session, n] {
        v.extend(field.to_be_bytes());
    }
    v.extend(payload);
    let mut mac = Tag::new_from_slice(&[key; 32]).unwrap();
    mac.update(&v);
    v.extend(mac.finalize().into_bytes());
    assert!(v.len() <= LIMIT);
    v
}

pub struct Receiver {
    grant: Grant,
    live: bool,
    high: u64,
    slots: [u64; 64],
}
impl Receiver {
    pub fn new(grant: Grant) -> Self {
        Self {
            grant,
            live: false,
            high: 0,
            slots: [0; 64],
        }
    }
    // Client pins the session it just initiated. Only the server can accept
    // a new session, and only after committing its identifier.
    pub fn client(epoch: u64, session: u64) -> Self {
        Self {
            live: true,
            ..Self::new(Grant {
                epoch,
                floor: session,
                active: true,
            })
        }
    }
    pub fn revoke(&mut self, dir: &Path) -> io::Result<()> {
        self.grant.active = false;
        Grant::revoke(dir)
    }
    pub fn check<'a>(
        &mut self,
        dir: Option<&Path>,
        key: u8,
        p: &'a [u8],
    ) -> io::Result<Option<&'a [u8]>> {
        if !(OVERHEAD + 24..=LIMIT).contains(&p.len()) || number(p) != 5 {
            return Ok(None);
        }
        let (data, tag) = p.split_at(p.len() - 32);
        let mut mac = Tag::new_from_slice(&[key; 32]).unwrap();
        mac.update(data);
        let ok = mac.verify_slice(tag).is_ok();
        let g = self.grant;
        let (epoch, s, n) = (number(&p[8..]), number(&p[16..]), number(&p[24..]));
        if !self.live {
            let Some(dir) = dir else { return Ok(None) };
            if !open(ok, g.active, g.epoch, epoch, g.floor, s) || n == 0 {
                return Ok(None);
            }
            let next = Grant { floor: s, ..g };
            next.save(dir)?;
            self.grant = next;
            self.live = true;
        }
        let slot = &mut self.slots[(n % 64) as usize];
        if !bound(
            self.grant.active,
            epoch == self.grant.epoch,
            s == self.grant.floor,
            fresh(ok, self.high, *slot, n),
        ) {
            return Ok(None);
        }
        *slot = n;
        self.high = self.high.max(n);
        Ok(Some(&data[HEADER..]))
    }
}

include!("policy.rs");
macro_rules! public {
    ($(fn $f:ident($($x:ident: $t:ty),*) -> $r:ty $b:block)*) => {
        $(pub fn $f($($x:$t),*) -> $r $b)*
    };
}
policy!(public);

// A disposable local snapshot and an independently retained, trusted record.
// Only the authority is consulted for recovery. Never seed it from a backup.
pub struct Anchored {
    cache: std::path::PathBuf,
    authority: std::path::PathBuf,
    _lock: File,
    receiver: Receiver,
    ready: bool,
}

impl Anchored {
    fn lock(cache: &Path, authority: &Path) -> io::Result<File> {
        if cache.canonicalize()? == authority.canonicalize()? {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let file = File::open(authority)?;
        file.try_lock()?;
        Ok(file)
    }

    pub fn start(cache: &Path, authority: &Path) -> io::Result<Self> {
        let lock = Self::lock(cache, authority)?;
        let trusted = Grant::load(authority)?;
        let local = Grant::load(cache)?;
        if !aligned(
            trusted.epoch,
            local.epoch,
            trusted.floor,
            local.floor,
            trusted.active,
            local.active,
        ) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            cache: cache.into(),
            authority: authority.into(),
            _lock: lock,
            receiver: Receiver::new(trusted),
            ready: true,
        })
    }

    pub fn check<'a>(&mut self, key: u8, p: &'a [u8]) -> io::Result<Option<&'a [u8]>> {
        if !self.ready {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let before = self.receiver.grant;
        self.ready = false;
        let result = self.receiver.check(Some(&self.authority), key, p)?;
        if self.receiver.grant != before {
            self.receiver.grant.save(&self.cache)?;
        }
        self.ready = true;
        Ok(result)
    }

    pub fn revoke(&mut self) -> io::Result<()> {
        self.ready = false;
        self.receiver.revoke(&self.authority)?;
        Grant::load(&self.authority)?.save(&self.cache)
    }

    // Administrative recovery burns the old generation. The new keys must
    // be distributed offline and installed before normal service restarts.
    pub fn recover(cache: &Path, authority: &Path) -> io::Result<u64> {
        let _lock = Self::lock(cache, authority)?;
        Grant::revoke(authority)?;
        Grant::rotate(authority)?;
        let new = Grant::load(authority)?;
        new.save(cache)?;
        Ok(new.epoch)
    }
}
