//! The shared store (roadmap Phases 11 and 14): `ruix daemon` owns a
//! system store (`/ruix`), and every user of the machine builds into it
//! through a Unix socket instead of keeping a store of their own.
//!
//! **Accounts.** Started as root, the daemon takes ownership of the store
//! for an unprivileged account (`--user`, default `ruix-daemon`), binds its
//! socket, and forks. The child drops to that account and serves every
//! request, so builds and downloads never run as root. The parent stays
//! root for one job only: creating a user's per-user profile directory,
//! owned by that user, when the child asks. Started as another user, the
//! daemon serves a store that user owns. Root itself may not write a
//! store another account owns (`Store::open` refuses), so root's store
//! changes (GC, system roots, generations) go through the daemon too.
//!
//! **Protocol.** A client keeps one connection open and sends one JSON
//! request per line, reading one JSON response per line. The daemon knows
//! the client's user from the socket (`SO_PEERCRED`). Requests:
//!
//! - `build`: builds a client's plan, substituting only from the daemon's
//!   own substitute configuration. Clients cannot name substitute servers
//!   or keys, and nothing they send becomes a store object except what the
//!   daemon builds from the plan (in the build sandbox) or downloads and
//!   verifies itself: declared sources by their SHA-256, substitutes by a
//!   trusted signature and their content hash. So one user cannot place an
//!   output another user will run. The plan's root outputs become the
//!   connection's temporary roots: GC keeps them while the connection is
//!   open, so a client can build and then add a root without a race. A
//!   client may ask for tighter time limits than the daemon's and for
//!   `keep_going`. A client that disconnects cancels its build.
//! - `add-root` / `remove-root`: GC roots for a user's profile
//!   generations, named `user-<uid>-<name>`; a user can only remove their
//!   own.
//! - `profile-dir`: creates `/ruix/var/profiles/per-user/<user>`, owned by
//!   the user, where their profiles live.
//! - `processes`: the open connections, their users and what they do.
//! - `info`: the store directory and its owner.
//! - Root or the store's owner only: `gc`, `verify` (with `repair`), `system-root` (add or remove a
//!   named root), `create-generation` and `import` (add a deployment's
//!   signed paths from a directory and create its generation).
//!
//! Reading the store needs no daemon: the store is world-readable, and
//! clients open it read-only.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_SOCKET: &str = "/ruix/var/daemon.sock";
pub const SYSTEM_STORE: &str = "/ruix";
pub const DEFAULT_USER: &str = "ruix-daemon";
/// The daemon's default `--max-silent-time`, in seconds.
pub const DEFAULT_MAX_SILENT: u64 = 3600;

/// The daemon's socket: `$RUIX_DAEMON_SOCKET`, else the default.
pub fn socket_path() -> PathBuf {
    std::env::var_os("RUIX_DAEMON_SOCKET")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SOCKET))
}

/// A connection to the daemon, if one is listening. Requests share the
/// connection, so what it builds stays protected from GC until it closes.
pub struct Client {
    socket: PathBuf,
    conn: Mutex<(UnixStream, BufReader<UnixStream>)>,
}

impl Client {
    pub fn find() -> Option<Self> {
        Self::connect(&socket_path()).ok()
    }

    pub fn connect(socket: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket)
            .map_err(|e| format!("connect to the daemon {}: {e}", socket.display()))?;
        let reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        Ok(Self {
            socket: socket.to_owned(),
            conn: Mutex::new((stream, reader)),
        })
    }

    /// The daemon's store directory.
    pub fn store_dir(&self) -> Result<String, String> {
        self.request(serde_json::json!({"op": "info"}))?["store"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "daemon: no store directory".into())
    }

    /// Whether this daemon serves the store at `dir`.
    pub fn serves(&self, dir: &str) -> bool {
        let Ok(served) = self.store_dir() else {
            return false;
        };
        let canonical = |p: &str| std::fs::canonicalize(p).ok();
        canonical(&served).is_some() && canonical(&served) == canonical(dir)
    }

    pub fn request(&self, request: serde_json::Value) -> Result<serde_json::Value, String> {
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let (stream, reader) = &mut *conn;
        let mut line = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
        line.push(b'\n');
        stream
            .write_all(&line)
            .map_err(|e| format!("daemon {}: {e}", self.socket.display()))?;
        let mut response = String::new();
        reader
            .read_line(&mut response)
            .map_err(|e| format!("daemon: {e}"))?;
        if response.is_empty() {
            return Err("daemon closed the connection".into());
        }
        let value: serde_json::Value =
            serde_json::from_str(&response).map_err(|e| format!("daemon response: {e}"))?;
        match value.get("error").and_then(|e| e.as_str()) {
            Some(error) => Err(format!("daemon: {error}")),
            None => Ok(value),
        }
    }
}

/// The peer's user and process.
fn peer(stream: &UnixStream) -> Result<(u32, i32), String> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(format!(
            "peer credentials: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok((cred.uid, cred.pid))
}

/// An `/etc/passwd` entry: name, uid, gid.
fn passwd_entries() -> Vec<(String, u32, u32)> {
    std::fs::read_to_string("/etc/passwd")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(':').collect();
            Some((
                f.first()?.to_string(),
                f.get(2)?.parse().ok()?,
                f.get(3)?.parse().ok()?,
            ))
        })
        .collect()
}

/// The name of `uid` in `/etc/passwd`, else the number.
fn user_name(uid: u32) -> String {
    passwd_entries()
        .into_iter()
        .find(|(_, u, _)| *u == uid)
        .map(|(name, _, _)| name)
        .filter(|name| crate::profile::check_profile_name(name).is_ok())
        .unwrap_or_else(|| uid.to_string())
}

/// Create `per_user/<name of uid>`, owned by `uid` when we are root.
fn make_profile_dir(per_user: &Path, uid: u32) -> Result<PathBuf, String> {
    let dir = per_user.join(user_name(uid));
    if !dir.exists() {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        if unsafe { libc::geteuid() } == 0 {
            std::os::unix::fs::chown(&dir, Some(uid), None).map_err(|e| e.to_string())?;
        }
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    Ok(dir)
}

/// The root helper's end of the channel to the unprivileged server: it
/// answers per-user directory requests (a uid, as 4 bytes) with a line,
/// the directory or `error: ...`.
fn helper_loop(channel: UnixStream, per_user: &Path) {
    let mut reader = BufReader::new(&channel);
    loop {
        let mut uid = [0u8; 4];
        if reader.read_exact(&mut uid).is_err() {
            return;
        }
        let answer = match make_profile_dir(per_user, u32::from_le_bytes(uid)) {
            Ok(dir) => format!("{}\n", dir.display()),
            Err(e) => format!("error: {e}\n"),
        };
        if (&channel).write_all(answer.as_bytes()).is_err() {
            return;
        }
    }
}

struct Session {
    uid: u32,
    pid: i32,
    since: Instant,
    /// The request being served, and since when.
    op: Option<(String, Instant)>,
    /// Paths this connection built: kept by GC while it is open.
    temp_roots: BTreeSet<String>,
}

struct Shared {
    store_dir: String,
    owner: u32,
    bwrap: PathBuf,
    substituter: Option<ruix_store::Substituter>,
    per_user: PathBuf,
    max_silent: Option<Duration>,
    timeout: Option<Duration>,
    /// From the daemon's substitutes file; clients cannot add mirrors.
    source_mirrors: Vec<String>,
    /// `ruix` itself, to unpack archives in the sandbox, if it works here.
    unpack_tool: Option<PathBuf>,
    /// The root helper, when the daemon dropped root.
    helper: Option<Mutex<UnixStream>>,
    /// Held while the store is open: one store operation at a time.
    store: Mutex<()>,
    sessions: Mutex<BTreeMap<u64, Session>>,
    next: AtomicU64,
}

impl Shared {
    fn open_store(&self) -> Result<ruix_store::Store, String> {
        ruix_store::Store::open(&self.store_dir).map_err(|e| format!("open store: {e}"))
    }

    fn privileged(&self, uid: u32) -> Result<(), String> {
        if uid == 0 || uid == self.owner {
            Ok(())
        } else {
            Err("only root or the store's owner may do this".into())
        }
    }

    fn temp_roots(&self) -> Vec<String> {
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions
            .values()
            .flat_map(|s| s.temp_roots.iter().cloned())
            .collect()
    }

    fn profile_dir(&self, uid: u32) -> Result<PathBuf, String> {
        match &self.helper {
            None => make_profile_dir(&self.per_user, uid),
            Some(helper) => {
                let channel = helper.lock().unwrap_or_else(|e| e.into_inner());
                (&*channel)
                    .write_all(&uid.to_le_bytes())
                    .map_err(|e| format!("profile helper: {e}"))?;
                let mut line = Vec::new();
                for byte in (&*channel).bytes() {
                    let byte = byte.map_err(|e| format!("profile helper: {e}"))?;
                    if byte == b'\n' {
                        break;
                    }
                    line.push(byte);
                }
                let line = String::from_utf8_lossy(&line).into_owned();
                match line.strip_prefix("error: ") {
                    Some(e) => Err(e.to_owned()),
                    None if line.is_empty() => Err("profile helper exited".into()),
                    None => Ok(PathBuf::from(line)),
                }
            }
        }
    }
}

/// Seconds from a request field, if present.
fn limit(request: &serde_json::Value, key: &str) -> Option<Duration> {
    request
        .get(key)
        .and_then(|v| v.as_u64())
        .filter(|n| *n > 0)
        .map(Duration::from_secs)
}

/// The tighter of the daemon's limit and the client's.
fn tighter(daemon: Option<Duration>, client: Option<Duration>) -> Option<Duration> {
    match (daemon, client) {
        (Some(d), Some(c)) => Some(d.min(c)),
        (d, c) => d.or(c),
    }
}

/// Watch `stream` while a build runs: when the client hangs up, set
/// `cancel`. Stops when `done` is set.
fn watch_hangup(stream: &UnixStream, cancel: Arc<AtomicBool>, done: Arc<AtomicBool>) {
    let fd = stream.as_raw_fd();
    std::thread::spawn(move || {
        while !done.load(Ordering::Relaxed) {
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLRDHUP,
                revents: 0,
            };
            let n = unsafe { libc::poll(&mut pfd, 1, 200) };
            if n > 0 && pfd.revents & (libc::POLLRDHUP | libc::POLLHUP | libc::POLLERR) != 0 {
                cancel.store(true, Ordering::Relaxed);
                return;
            }
        }
    });
}

fn handle(
    shared: &Shared,
    session: u64,
    uid: u32,
    stream: &UnixStream,
    request: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let op = request.get("op").and_then(|o| o.as_str()).unwrap_or("");
    let text = |key: &str| -> Result<String, String> {
        request
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .ok_or_else(|| format!("missing {key}"))
    };
    match op {
        "build" => {
            let plan: ruix_common::BuildPlan =
                serde_json::from_value(request.get("plan").cloned().unwrap_or_default())
                    .map_err(|e| format!("plan: {e}"))?;
            plan.validate().map_err(|e| format!("plan: {e}"))?;
            eprintln!(
                "ruix-daemon: user {uid}: build {} root(s)",
                plan.roots.len()
            );
            let cancel = Arc::new(AtomicBool::new(false));
            let done = Arc::new(AtomicBool::new(false));
            watch_hangup(stream, cancel.clone(), done.clone());
            let result = (|| {
                let _store = shared.store.lock().unwrap_or_else(|e| e.into_inner());
                let mut store = shared.open_store()?;
                store.set_build_settings(ruix_store::BuildSettings {
                    max_silent: tighter(shared.max_silent, limit(request, "max_silent_time")),
                    timeout: tighter(shared.timeout, limit(request, "timeout")),
                    cancel: Some(cancel.clone()),
                    keep_failed: false,
                    keep_going: request
                        .get("keep_going")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    source_mirrors: shared.source_mirrors.clone(),
                    unpack_tool: shared.unpack_tool.clone(),
                });
                let report = store
                    .build_with(&plan, &shared.bwrap, shared.substituter.as_ref())
                    .map_err(|e| format!("build: {e}"))?;
                let mut built = Vec::new();
                for root in &plan.roots {
                    if let Some(meta) = store
                        .output_metadata(&root.id, &root.output)
                        .map_err(|e| e.to_string())?
                    {
                        built.push(meta.path);
                    }
                }
                // Phase 17 replacements, applied here (the daemon's
                // account owns the store): every root but the
                // replacements themselves, grafted where its closure holds
                // a replaced output. Graft derivations are computed from
                // registered outputs, so a client cannot choose their
                // contents.
                let mut grafted = BTreeMap::new();
                if request.get("grafts").and_then(|v| v.as_bool()) == Some(true)
                    && report.failed.is_empty()
                {
                    let mut targets = Vec::new();
                    for root in plan
                        .roots
                        .iter()
                        .filter(|r| !plan.replacements.iter().any(|p| p.new == **r))
                    {
                        if let Some(meta) = store
                            .output_metadata(&root.id, &root.output)
                            .map_err(|e| e.to_string())?
                        {
                            targets.push(meta.path);
                        }
                    }
                    grafted = store
                        .apply_replacements(&plan, &targets, &shared.bwrap)
                        .map_err(|e| format!("graft: {e}"))?;
                    built.extend(grafted.values().cloned());
                }
                Ok::<_, String>((report, built, grafted))
            })();
            done.store(true, Ordering::Relaxed);
            let (report, built, grafted) = result?;
            let mut sessions = shared.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = sessions.get_mut(&session) {
                s.temp_roots.extend(built);
            }
            Ok(serde_json::json!({
                "grafted": grafted,
                "built": report.built.len(),
                "substituted": report.substituted.len(),
                "reused": report.reused.len(),
                "failed": report.failed.iter().map(|(id, error)| {
                    serde_json::json!({"id": id, "error": error})
                }).collect::<Vec<_>>(),
            }))
        }
        "add-root" | "remove-root" => {
            let root = format!("user-{uid}-{}", text("name")?);
            let _store = shared.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut store = shared.open_store()?;
            if op == "add-root" {
                store
                    .add_root(&root, &text("path")?)
                    .map_err(|e| format!("root {root}: {e}"))?;
            } else {
                store
                    .remove_root(&root)
                    .map_err(|e| format!("root {root}: {e}"))?;
            }
            Ok(serde_json::json!({"root": root}))
        }
        "info" => Ok(serde_json::json!({"store": shared.store_dir, "owner": shared.owner})),
        "profile-dir" => Ok(serde_json::json!({"dir": shared.profile_dir(uid)?})),
        "processes" => {
            let sessions = shared.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let list: Vec<_> = sessions
                .iter()
                .map(|(id, s)| {
                    serde_json::json!({
                        "session": id,
                        "uid": s.uid,
                        "pid": s.pid,
                        "seconds": s.since.elapsed().as_secs(),
                        "op": s.op.as_ref().map(|(op, _)| op.clone()),
                        "op_seconds": s.op.as_ref().map(|(_, t)| t.elapsed().as_secs()),
                        "temp_roots": s.temp_roots.len(),
                    })
                })
                .collect();
            Ok(serde_json::json!({"sessions": list}))
        }
        "gc" => {
            shared.privileged(uid)?;
            let keep = shared.temp_roots();
            let _store = shared.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut store = shared.open_store()?;
            let flag = |key: &str| request.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
            let collected = store
                .gc_keeping(
                    ruix_store::GcOptions {
                        dry_run: flag("dry_run"),
                        allow_no_roots: flag("allow_no_roots"),
                    },
                    &keep,
                )
                .map_err(|e| format!("gc: {e}"))?;
            Ok(serde_json::json!({"collected": collected}))
        }
        "verify" => {
            shared.privileged(uid)?;
            let repair = request
                .get("repair")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let _store = shared.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut store = shared.open_store()?;
            let report = store
                .verify_store(repair.then(|| ruix_store::Repair {
                    substituter: shared.substituter.as_ref(),
                    source_mirrors: &shared.source_mirrors,
                }))
                .map_err(|e| format!("verify: {e}"))?;
            Ok(serde_json::json!({
                "checked": report.checked,
                "corrupt": report.corrupt,
                "repaired": report.repaired,
            }))
        }
        "system-root" => {
            shared.privileged(uid)?;
            let name = text("name")?;
            let _store = shared.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut store = shared.open_store()?;
            match text("action")?.as_str() {
                "add" => {
                    let root = store
                        .add_root(&name, &text("path")?)
                        .map_err(|e| format!("root add: {e}"))?;
                    Ok(serde_json::json!({"name": root.name, "path": root.path}))
                }
                "remove" => {
                    store
                        .remove_root(&name)
                        .map_err(|e| format!("root remove: {e}"))?;
                    Ok(serde_json::json!({"name": name}))
                }
                // `name` is a generation ID (`ruix system delete-generations`).
                "unroot-generation" => {
                    store
                        .unroot_generation(&name)
                        .map_err(|e| format!("delete generation: {e}"))?;
                    Ok(serde_json::json!({"name": name}))
                }
                other => Err(format!("unknown root action {other:?}")),
            }
        }
        "create-generation" | "import" => {
            shared.privileged(uid)?;
            let manifest: ruix_common::SystemManifest =
                serde_json::from_value(request.get("manifest").cloned().unwrap_or_default())
                    .map_err(|e| format!("manifest: {e}"))?;
            let roots: BTreeMap<String, String> = match request.get("roots") {
                Some(v) if !v.is_null() => {
                    serde_json::from_value(v.clone()).map_err(|e| format!("roots: {e}"))?
                }
                _ => BTreeMap::new(),
            };
            let _store = shared.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut store = shared.open_store()?;
            let mut added = 0;
            if op == "import" {
                let closure: Vec<String> =
                    serde_json::from_value(request.get("closure").cloned().unwrap_or_default())
                        .map_err(|e| format!("closure: {e}"))?;
                let keys = ruix_store::Substituter::parse_trusted_keys(&text("keys")?)
                    .map_err(|e| format!("keys: {e}"))?;
                let substituter =
                    ruix_store::Substituter::new(vec![format!("file://{}", text("dir")?)], keys)
                        .map_err(|e| e.to_string())?;
                added = store
                    .add_paths(&closure, &substituter)
                    .map_err(|e| format!("add the deployment's store paths: {e}"))?
                    .len();
            }
            let generation = if roots.is_empty() && op == "create-generation" {
                store.create_generation(&manifest)
            } else {
                store.create_generation_with_roots(&manifest, &roots)
            }
            .map_err(|e| format!("create the generation: {e}"))?;
            Ok(serde_json::json!({
                "id": generation.id,
                "path": generation.path,
                "added": added,
            }))
        }
        other => Err(format!("unknown request {other:?}")),
    }
}

fn serve_connection(shared: Arc<Shared>, stream: UnixStream) {
    let Ok((uid, pid)) = peer(&stream) else {
        return;
    };
    let id = shared.next.fetch_add(1, Ordering::Relaxed);
    shared
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            id,
            Session {
                uid,
                pid,
                since: Instant::now(),
                op: None,
                temp_roots: BTreeSet::new(),
            },
        );
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_half);
    loop {
        let mut line = String::new();
        match (&mut reader).take(64 << 20).read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let response = serde_json::from_str::<serde_json::Value>(&line)
            .map_err(|e| format!("request: {e}"))
            .and_then(|request| {
                let op = request["op"].as_str().unwrap_or("").to_owned();
                if let Some(s) = shared
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get_mut(&id)
                {
                    s.op = Some((op, Instant::now()));
                }
                let response = handle(&shared, id, uid, &stream, &request);
                if let Some(s) = shared
                    .sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get_mut(&id)
                {
                    s.op = None;
                }
                response
            })
            .unwrap_or_else(|error| serde_json::json!({"error": error}));
        let mut text = serde_json::to_vec(&response).unwrap_or_default();
        text.push(b'\n');
        if (&stream).write_all(&text).is_err() {
            break;
        }
    }
    shared
        .sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
}

/// Hand the store's own entries (not `var/`, which holds the socket and
/// users' profiles) to `uid`:`gid`.
fn take_ownership(store: &Path, uid: u32, gid: u32) -> Result<(), String> {
    fn walk(path: &Path, uid: u32, gid: u32) -> std::io::Result<()> {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.uid() != uid || meta.gid() != gid {
            std::os::unix::fs::lchown(path, Some(uid), Some(gid))?;
        }
        if meta.is_dir() {
            for entry in std::fs::read_dir(path)? {
                walk(&entry?.path(), uid, gid)?;
            }
        }
        Ok(())
    }
    std::os::unix::fs::lchown(store, Some(uid), Some(gid)).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(store).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name() != "var" {
            walk(&entry.path(), uid, gid)
                .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// Drop from root to `uid`:`gid` for good.
fn drop_privileges(uid: u32, gid: u32) -> Result<(), String> {
    unsafe {
        let groups = [gid];
        if libc::setgroups(1, groups.as_ptr()) != 0
            || libc::setresgid(gid, gid, gid) != 0
            || libc::setresuid(uid, uid, uid) != 0
        {
            return Err(format!(
                "drop to uid {uid}: {}",
                std::io::Error::last_os_error()
            ));
        }
        if libc::setresuid(0, 0, 0) == 0 {
            return Err("could regain root after dropping it".into());
        }
        // Credential changes clear the parent-death signal: set it now.
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
    }
    Ok(())
}

/// `ruix daemon [--store DIR] [--socket PATH] [--substitutes FILE]
/// [--bwrap PATH] [--user NAME] [--max-silent-time S] [--timeout S]`.
pub fn daemon(rest: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(
        rest,
        &[
            "--store",
            "--socket",
            "--substitutes",
            "--bwrap",
            "--user",
            "--max-silent-time",
            "--timeout",
        ],
    )?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let store_dir = opts
        .get("--store")
        .map(String::as_str)
        .unwrap_or(SYSTEM_STORE)
        .to_owned();
    let seconds = |name: &str, default: u64| -> Result<Option<Duration>, String> {
        let n = match opts.get(name) {
            Some(v) => v
                .parse::<u64>()
                .map_err(|_| format!("{name}: expected seconds, got {v:?}"))?,
            None => default,
        };
        Ok((n > 0).then(|| Duration::from_secs(n)))
    };
    let max_silent = seconds("--max-silent-time", DEFAULT_MAX_SILENT)?;
    let timeout = seconds("--timeout", 0)?;
    let socket = opts
        .get("--socket")
        .map(PathBuf::from)
        .unwrap_or_else(socket_path);
    std::fs::create_dir_all(&store_dir).map_err(|e| format!("{store_dir}: {e}"))?;
    // Create (or check and recover) the store first, while this process
    // may: root may only open a store it owns.
    let owner_now = std::fs::metadata(&store_dir)
        .map_err(|e| format!("{store_dir}: {e}"))?
        .uid();
    if unsafe { libc::geteuid() } != 0 || owner_now == 0 {
        drop(
            ruix_store::Store::open(&store_dir)
                .map_err(|e| format!("open store {store_dir}: {e}"))?,
        );
    }
    let per_user = Path::new(&store_dir).join("var/profiles/per-user");

    // As root, choose the account to serve as (before any thread exists:
    // the process forks below).
    let as_root = unsafe { libc::geteuid() } == 0;
    let account = if as_root {
        let name = opts
            .get("--user")
            .map(String::as_str)
            .unwrap_or(DEFAULT_USER);
        if name == "root" {
            eprintln!("ruix-daemon: warning: serving as root (--user root)");
            None
        } else {
            let (_, uid, gid) = passwd_entries()
                .into_iter()
                .find(|(n, _, _)| n == name)
                .ok_or_else(|| {
                    format!(
                        "no account {name:?} in /etc/passwd: create it, or pass --user (`--user root` serves as root)"
                    )
                })?;
            if uid == 0 {
                return Err(format!("account {name} has uid 0"));
            }
            Some((uid, gid))
        }
    } else {
        if opts.contains_key("--user") {
            return Err("--user needs the daemon to start as root".into());
        }
        None
    };
    if let Some((uid, gid)) = account {
        take_ownership(Path::new(&store_dir), uid, gid)?;
    }
    std::fs::create_dir_all(&per_user).map_err(|e| e.to_string())?;

    if let Some(parent) = socket.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(&socket);
    let listener =
        UnixListener::bind(&socket).map_err(|e| format!("bind {}: {e}", socket.display()))?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o666))
        .map_err(|e| e.to_string())?;

    let mut helper = None;
    if let Some((uid, gid)) = account {
        let (server_end, helper_end) = UnixStream::pair().map_err(|e| e.to_string())?;
        match unsafe { libc::fork() } {
            -1 => return Err(format!("fork: {}", std::io::Error::last_os_error())),
            0 => {
                drop(helper_end);
                drop_privileges(uid, gid)?;
                helper = Some(Mutex::new(server_end));
            }
            child => {
                // The root helper: per-user directories only.
                drop(server_end);
                drop(listener);
                helper_loop(helper_end, &per_user);
                let mut status = 0;
                unsafe { libc::waitpid(child, &mut status, 0) };
                std::process::exit(if libc::WIFEXITED(status) {
                    libc::WEXITSTATUS(status)
                } else {
                    1
                });
            }
        }
    }

    let owner = unsafe { libc::geteuid() };
    let substitutes = opts.get("--substitutes").cloned().or_else(|| {
        Path::new("/etc/ruix/substitutes")
            .exists()
            .then(|| "/etc/ruix/substitutes".into())
    });
    let source_mirrors = match &substitutes {
        Some(file) => crate::channels::read_source_mirrors(Path::new(file))?,
        None => Vec::new(),
    };
    let substituter = match substitutes {
        Some(file) => {
            let (urls, keys) = crate::channels::read_substitutes(Path::new(&file))?;
            let trusted = ruix_store::Substituter::parse_trusted_keys(&keys)
                .map_err(|e| format!("{file}: {e}"))?;
            Some(ruix_store::Substituter::new(urls, trusted).map_err(|e| e.to_string())?)
        }
        None => None,
    };
    // Create (or check) the store as its owner before serving.
    drop(ruix_store::Store::open(&store_dir).map_err(|e| format!("open store {store_dir}: {e}"))?);
    let store_dir = std::fs::canonicalize(&store_dir)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    eprintln!(
        "ruix-daemon: serving {store_dir} on {} as uid {owner}",
        socket.display()
    );
    let bwrap = PathBuf::from(
        opts.get("--bwrap")
            .map(String::as_str)
            .unwrap_or("/usr/bin/bwrap"),
    );
    let unpack_tool = crate::unpack_tool(&bwrap);
    let shared = Arc::new(Shared {
        store_dir,
        owner,
        bwrap,
        substituter,
        per_user,
        max_silent,
        timeout,
        source_mirrors,
        unpack_tool,
        helper,
        store: Mutex::new(()),
        sessions: Mutex::new(BTreeMap::new()),
        next: AtomicU64::new(1),
    });
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let shared = shared.clone();
                std::thread::spawn(move || serve_connection(shared, stream));
            }
            Err(e) => eprintln!("ruix-daemon: accept: {e}"),
        }
    }
    Ok(())
}

/// `ruix processes`: the daemon's open connections.
pub fn processes(rest: &[String]) -> Result<(), String> {
    if !rest.is_empty() {
        return Err(crate::usage().into());
    }
    let client = Client::find().ok_or("no daemon is listening")?;
    let response = client.request(serde_json::json!({"op": "processes"}))?;
    println!("SESSION\tUSER\tPID\tAGE\tREQUEST\tTEMP-ROOTS");
    for s in response["sessions"].as_array().into_iter().flatten() {
        let op = match (s["op"].as_str(), s["op_seconds"].as_u64()) {
            (Some(op), Some(secs)) => format!("{op} ({secs}s)"),
            _ => "idle".into(),
        };
        println!(
            "{}\t{}\t{}\t{}s\t{op}\t{}",
            s["session"],
            user_name(s["uid"].as_u64().unwrap_or(0) as u32),
            s["pid"],
            s["seconds"],
            s["temp_roots"],
        );
    }
    Ok(())
}
