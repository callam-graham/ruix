//! The shared store (roadmap Phase 11): `ruix daemon`, run by root, owns
//! a system store (`/ruix`), and every user of the machine builds into it
//! through a Unix socket instead of keeping a store of their own.
//!
//! A client sends one JSON request per connection and reads one JSON
//! response. The daemon knows the client's user from the socket
//! (`SO_PEERCRED`), and:
//!
//! - `build`: builds a client's plan, substituting only from root's
//!   `/etc/ruix/substitutes` with root's trusted keys. Clients cannot name
//!   substitute servers or keys, and nothing they send becomes a store
//!   object except what the daemon builds from the plan (in the build
//!   sandbox) or downloads and verifies itself: declared sources by their
//!   SHA-256, substitutes by a trusted signature and their content hash.
//!   So one user cannot place an output another user will run.
//! - `add-root` / `remove-root`: GC roots for a user's profile
//!   generations, named `user-<uid>-<name>`; a user can only remove their
//!   own.
//! - `profile-dir`: creates `/ruix/var/profiles/per-user/<user>`, owned by
//!   the user, where their profiles live.
//!
//! Reading the store needs no daemon: the store is world-readable, and
//! clients open it read-only. Builds run in the existing sandbox; separate
//! build accounts (Guix's `guixbuild` users) are future work.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const DEFAULT_SOCKET: &str = "/ruix/var/daemon.sock";
pub const SYSTEM_STORE: &str = "/ruix";

/// The daemon's socket: `$RUIX_DAEMON_SOCKET`, else the default.
pub fn socket_path() -> PathBuf {
    std::env::var_os("RUIX_DAEMON_SOCKET")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SOCKET))
}

/// A connection to the daemon, if one is listening.
pub struct Client {
    socket: PathBuf,
}

impl Client {
    pub fn find() -> Option<Self> {
        let socket = socket_path();
        UnixStream::connect(&socket).ok()?;
        Some(Self { socket })
    }

    /// The daemon's store directory.
    pub fn store_dir(&self) -> Result<String, String> {
        self.request(serde_json::json!({"op": "info"}))?["store"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "daemon: no store directory".into())
    }

    pub fn request(&self, request: serde_json::Value) -> Result<serde_json::Value, String> {
        let mut stream = UnixStream::connect(&self.socket)
            .map_err(|e| format!("connect to the daemon {}: {e}", self.socket.display()))?;
        let mut line = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
        line.push(b'\n');
        stream
            .write_all(&line)
            .map_err(|e| format!("daemon: {e}"))?;
        let mut response = String::new();
        BufReader::new(stream)
            .read_line(&mut response)
            .map_err(|e| format!("daemon: {e}"))?;
        let value: serde_json::Value =
            serde_json::from_str(&response).map_err(|e| format!("daemon response: {e}"))?;
        match value.get("error").and_then(|e| e.as_str()) {
            Some(error) => Err(format!("daemon: {error}")),
            None => Ok(value),
        }
    }
}

fn peer_uid(stream: &UnixStream) -> Result<u32, String> {
    use std::os::fd::AsRawFd;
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
    Ok(cred.uid)
}

/// The name of `uid` in `/etc/passwd`, else the number.
fn user_name(uid: u32) -> String {
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                let fields: Vec<&str> = line.split(':').collect();
                (fields.get(2) == Some(&uid.to_string().as_str())).then(|| fields[0].to_owned())
            })
        })
        .filter(|name| crate::profile::check_profile_name(name).is_ok())
        .unwrap_or_else(|| uid.to_string())
}

struct Daemon {
    store_dir: String,
    bwrap: PathBuf,
    substituter: Option<ruix_store::Substituter>,
    per_user: PathBuf,
}

impl Daemon {
    /// The store, opened (and locked) for one request, so root's own
    /// commands (`ruix gc`) can run between requests.
    fn store(&self) -> Result<ruix_store::Store, String> {
        ruix_store::Store::open(&self.store_dir).map_err(|e| format!("open store: {e}"))
    }

    fn handle(
        &mut self,
        uid: u32,
        request: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let op = request.get("op").and_then(|o| o.as_str()).unwrap_or("");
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
                let report = self
                    .store()?
                    .build_with(&plan, &self.bwrap, self.substituter.as_ref())
                    .map_err(|e| format!("build: {e}"))?;
                Ok(serde_json::json!({
                    "built": report.built.len(),
                    "substituted": report.substituted.len(),
                    "reused": report.reused.len(),
                }))
            }
            "add-root" | "remove-root" => {
                let name = request
                    .get("name")
                    .and_then(|n| n.as_str())
                    .ok_or("missing name")?;
                let root = format!("user-{uid}-{name}");
                if op == "add-root" {
                    let path = request
                        .get("path")
                        .and_then(|p| p.as_str())
                        .ok_or("missing path")?;
                    self.store()?
                        .add_root(&root, path)
                        .map_err(|e| format!("root {root}: {e}"))?;
                } else {
                    self.store()?
                        .remove_root(&root)
                        .map_err(|e| format!("root {root}: {e}"))?;
                }
                Ok(serde_json::json!({"root": root}))
            }
            "info" => Ok(serde_json::json!({"store": self.store_dir})),
            "profile-dir" => {
                let dir = self.per_user.join(user_name(uid));
                if !dir.exists() {
                    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    std::os::unix::fs::chown(&dir, Some(uid), None).map_err(|e| e.to_string())?;
                    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755))
                        .map_err(|e| e.to_string())?;
                }
                Ok(serde_json::json!({"dir": dir}))
            }
            other => Err(format!("unknown request {other:?}")),
        }
    }
}

fn serve_one(daemon: &Arc<Mutex<Daemon>>, stream: UnixStream) {
    let response = (|| {
        let uid = peer_uid(&stream)?;
        let mut line = String::new();
        BufReader::new(&stream)
            .take(64 << 20)
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        let request: serde_json::Value =
            serde_json::from_str(&line).map_err(|e| format!("request: {e}"))?;
        let mut daemon = daemon.lock().unwrap_or_else(|e| e.into_inner());
        daemon.handle(uid, &request)
    })()
    .unwrap_or_else(|error| serde_json::json!({"error": error}));
    let mut text = serde_json::to_vec(&response).unwrap_or_default();
    text.push(b'\n');
    let _ = (&stream).write_all(&text);
}

use std::io::Read;

/// `ruix daemon [--store DIR] [--socket PATH] [--substitutes FILE]
/// [--bwrap PATH]`, as root.
pub fn daemon(rest: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(rest, &["--store", "--socket", "--substitutes", "--bwrap"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let store_dir = opts
        .get("--store")
        .map(String::as_str)
        .unwrap_or(SYSTEM_STORE);
    // Create (or check) the store before serving.
    drop(ruix_store::Store::open(store_dir).map_err(|e| format!("open store {store_dir}: {e}"))?);
    let substitutes = opts.get("--substitutes").cloned().or_else(|| {
        Path::new("/etc/ruix/substitutes")
            .exists()
            .then(|| "/etc/ruix/substitutes".into())
    });
    let substituter = match substitutes {
        Some(file) => {
            let (urls, keys) = crate::channels::read_substitutes(Path::new(&file))?;
            let trusted = ruix_store::Substituter::parse_trusted_keys(&keys)
                .map_err(|e| format!("{file}: {e}"))?;
            Some(ruix_store::Substituter::new(urls, trusted).map_err(|e| e.to_string())?)
        }
        None => None,
    };
    let socket = opts
        .get("--socket")
        .map(PathBuf::from)
        .unwrap_or_else(socket_path);
    if let Some(parent) = socket.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(&socket);
    let listener =
        UnixListener::bind(&socket).map_err(|e| format!("bind {}: {e}", socket.display()))?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o666))
        .map_err(|e| e.to_string())?;
    let per_user = Path::new(store_dir).join("var/profiles/per-user");
    std::fs::create_dir_all(&per_user).map_err(|e| e.to_string())?;
    eprintln!("ruix-daemon: serving {store_dir} on {}", socket.display());
    let store_dir = std::fs::canonicalize(store_dir)
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    let daemon = Arc::new(Mutex::new(Daemon {
        store_dir,
        bwrap: PathBuf::from(
            opts.get("--bwrap")
                .map(String::as_str)
                .unwrap_or("/usr/bin/bwrap"),
        ),
        substituter,
        per_user,
    }));
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let daemon = daemon.clone();
                std::thread::spawn(move || serve_one(&daemon, stream));
            }
            Err(e) => eprintln!("ruix-daemon: accept: {e}"),
        }
    }
    Ok(())
}
