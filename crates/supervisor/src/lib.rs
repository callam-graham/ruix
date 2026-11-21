//! Runtime service supervision. The runtime graph below is lowered from the
//! `ServiceSpec::requires` edges in a manifest; it is distinct from Steel's
//! composition graph, which merges packages, accounts, files, and services.

use ruix_common::{ServiceSpec, SystemManifest};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::process::CommandExt,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};
use thiserror::Error;

static SIGCHLD_PENDING: AtomicBool = AtomicBool::new(false);
static SHUTDOWN_PENDING: AtomicBool = AtomicBool::new(false);

extern "C" fn sigchld_handler(_: libc::c_int) {
    SIGCHLD_PENDING.store(true, Ordering::Release);
}

extern "C" fn sigterm_handler(_: libc::c_int) {
    SHUTDOWN_PENDING.store(true, Ordering::Release);
}

/// Configure init-style signals: SIGINT is ignored and SIGTERM requests orderly shutdown.
pub fn install_pid1_signal_handlers() -> io::Result<()> {
    unsafe {
        if libc::signal(libc::SIGINT, libc::SIG_IGN) == libc::SIG_ERR {
            return Err(io::Error::last_os_error());
        }
        if libc::signal(
            libc::SIGTERM,
            sigterm_handler as *const () as libc::sighandler_t,
        ) == libc::SIG_ERR
        {
            return Err(io::Error::last_os_error());
        }
    }
    install_sigchld_handler()
}

pub fn shutdown_requested() -> bool {
    SHUTDOWN_PENDING.load(Ordering::Acquire)
}

pub fn children_changed() -> bool {
    SIGCHLD_PENDING.load(Ordering::Acquire)
}

/// Drain children adopted by PID 1 after managed service leaders have been
/// polled. Returns every PID reaped in this pass.
pub fn reap_adopted_children() -> io::Result<Vec<libc::pid_t>> {
    let mut reaped = Vec::new();
    loop {
        let mut status = 0;
        let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        if pid > 0 {
            reaped.push(pid);
        } else if pid == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD) {
            break;
        } else {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
    }
    Ok(reaped)
}

/// Install the minimal SIGCHLD notification used by a PID 1 event loop.
/// The handler only sets an atomic flag; waitpid/reaping remains in Rust code.
pub fn install_sigchld_handler() -> io::Result<()> {
    let handler = sigchld_handler as *const () as libc::sighandler_t;
    let result = unsafe { libc::signal(libc::SIGCHLD, handler) };
    if result == libc::SIG_ERR {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum SupervisorError {
    #[error("invalid manifest: {0}")]
    Manifest(String),
    #[error("service {service} failed to start: {reason}")]
    Startup { service: String, reason: String },
    #[error("service graph contains a cycle")]
    Cycle,
    #[error("process operation failed: {0}")]
    Io(#[from] io::Error),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceState {
    Stopped,
    Starting,
    Running,
    StoppedFailed { reason: String },
    GaveUp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceSnapshot {
    pub state: ServiceState,
    pub restart_count: u32,
    pub failure: Option<String>,
}
pub type StateSnapshot = BTreeMap<String, ServiceSnapshot>;

/// Implementations own process handles and must reap a child when `try_wait`
/// returns its exit status.
pub trait ManagedProcess: Send {
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>>;
    fn terminate(&mut self) -> io::Result<()>;
    fn wait(&mut self) -> io::Result<ExitStatus>;
}

/// Injectable process boundary used to exercise the engine outside PID 1.
pub trait ProcessSpawner: Send {
    fn spawn(
        &mut self,
        id: &str,
        service: &ServiceSpec,
        log_path: &Path,
    ) -> io::Result<Box<dyn ManagedProcess>>;
}

#[derive(Default)]
pub struct CommandSpawner;
impl ProcessSpawner for CommandSpawner {
    fn spawn(
        &mut self,
        _id: &str,
        spec: &ServiceSpec,
        log_path: &Path,
    ) -> io::Result<Box<dyn ManagedProcess>> {
        if let Some(parent) = log_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let stdout = File::create(log_path)?;
        let stderr = stdout.try_clone()?;
        let mut cmd = Command::new(&spec.command[0]);
        cmd.args(&spec.command[1..])
            .envs(&spec.environment)
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr));
        // Each service owns a process group. Descendants inherit the group, so
        // stop/failure cleanup cannot leave daemonized workers behind.
        cmd.process_group(0);
        let child = cmd.spawn()?;
        let pgid = child.id() as libc::pid_t;
        Ok(Box::new(ChildProcess { child, pgid }))
    }
}
struct ChildProcess {
    child: Child,
    pgid: libc::pid_t,
}
impl ManagedProcess for ChildProcess {
    fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }
    fn terminate(&mut self) -> io::Result<()> {
        // Give an init-style stop hook a short bounded window, then kill the
        // whole group even when a service ignores SIGTERM.
        if unsafe { libc::kill(-self.pgid, libc::SIGTERM) } == -1 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(error);
            }
        }
        thread::sleep(Duration::from_millis(30));
        if unsafe { libc::kill(-self.pgid, libc::SIGKILL) } == -1 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(error);
            }
        }
        Ok(())
    }
    fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child.wait()
    }
}

struct RuntimeService {
    spec: ServiceSpec,
    state: ServiceState,
    restart_count: u32,
    failure: Option<String>,
    process: Option<Box<dyn ManagedProcess>>,
}
pub struct Supervisor<S: ProcessSpawner = CommandSpawner> {
    services: BTreeMap<String, RuntimeService>,
    order: Vec<String>,
    log_root: PathBuf,
    spawner: S,
}

impl Supervisor<CommandSpawner> {
    pub fn from_manifest(
        manifest: &SystemManifest,
        log_root: impl Into<PathBuf>,
    ) -> Result<Self, SupervisorError> {
        Self::from_manifest_with_spawner(manifest, log_root, CommandSpawner)
    }
}
impl<S: ProcessSpawner> Supervisor<S> {
    pub fn from_manifest_with_spawner(
        manifest: &SystemManifest,
        log_root: impl Into<PathBuf>,
        spawner: S,
    ) -> Result<Self, SupervisorError> {
        manifest
            .validate()
            .map_err(|e| SupervisorError::Manifest(e.to_string()))?;
        // This graph contains only lowered runtime `requires` edges. Steel
        // composition has already produced the manifest and is not traversed here.
        let order = topological_order(&manifest.services)?;
        let services = manifest
            .services
            .iter()
            .map(|(id, spec)| {
                (
                    id.clone(),
                    RuntimeService {
                        spec: spec.clone(),
                        state: ServiceState::Stopped,
                        restart_count: 0,
                        failure: None,
                        process: None,
                    },
                )
            })
            .collect();
        Ok(Self {
            services,
            order,
            log_root: log_root.into(),
            spawner,
        })
    }
    pub fn start_all(&mut self) -> Result<(), SupervisorError> {
        for id in self.order.clone() {
            let blocked = self.services[&id]
                .spec
                .requires
                .iter()
                .find(|dep| !matches!(self.services[*dep].state, ServiceState::Running))
                .cloned();
            if let Some(dep) = blocked {
                let reason = format!("prerequisite {dep} did not start");
                let svc = self.services.get_mut(&id).unwrap();
                svc.state = ServiceState::Stopped;
                svc.failure = Some(reason.clone());
                return Err(SupervisorError::Startup {
                    service: id,
                    reason,
                });
            }
            if let Err(error) = self.start_one(&id) {
                return Err(error);
            }
        }
        Ok(())
    }
    fn start_one(&mut self, id: &str) -> Result<(), SupervisorError> {
        let svc = self.services.get_mut(id).unwrap();
        svc.state = ServiceState::Starting;
        svc.failure = None;
        let path = self.log_root.join(format!("{id}.log"));
        match self.spawner.spawn(id, &svc.spec, &path) {
            Ok(mut process) => match observe_startup(&mut *process) {
                Ok(None) => {
                    svc.process = Some(process);
                    svc.state = ServiceState::Running;
                    Ok(())
                }
                Ok(Some(status)) => {
                    // The leader may have exited after forking workers. Clean
                    // its process group even though startup itself failed.
                    let _ = process.terminate();
                    let _ = process.wait();
                    let reason = format!("exited during startup ({status})");
                    svc.state = ServiceState::StoppedFailed {
                        reason: reason.clone(),
                    };
                    svc.failure = Some(reason.clone());
                    Err(SupervisorError::Startup {
                        service: id.into(),
                        reason,
                    })
                }
                Err(e) => {
                    let _ = process.terminate();
                    let _ = process.wait();
                    let reason = e.to_string();
                    svc.state = ServiceState::StoppedFailed {
                        reason: reason.clone(),
                    };
                    svc.failure = Some(reason.clone());
                    Err(SupervisorError::Startup {
                        service: id.into(),
                        reason,
                    })
                }
            },
            Err(e) => {
                let reason = e.to_string();
                svc.state = ServiceState::StoppedFailed {
                    reason: reason.clone(),
                };
                svc.failure = Some(reason.clone());
                Err(SupervisorError::Startup {
                    service: id.into(),
                    reason,
                })
            }
        }
    }
    /// Poll every child (the PID 1 SIGCHLD path calls this after receiving the signal).
    /// `Child::try_wait` performs waitpid and reaps exited children.
    pub fn reap_children(&mut self) -> Result<(), SupervisorError> {
        SIGCHLD_PENDING.store(false, Ordering::Release);
        let ids = self.order.clone();
        for id in ids {
            let exited = if let Some(p) = self.services.get_mut(&id).unwrap().process.as_mut() {
                p.try_wait()?
            } else {
                None
            };
            if let Some(status) = exited {
                let svc = self.services.get_mut(&id).unwrap();
                svc.process = None;
                let reason = format!("process exited ({status})");
                svc.failure = Some(reason.clone());
                if svc.restart_count < svc.spec.restart_limit {
                    svc.restart_count += 1;
                    match self.start_one(&id) {
                        Ok(()) => {}
                        Err(SupervisorError::Startup { reason, .. }) => {
                            let svc = self.services.get_mut(&id).unwrap();
                            svc.failure = Some(reason);
                            if svc.restart_count >= svc.spec.restart_limit {
                                svc.state = ServiceState::GaveUp;
                            }
                        }
                        Err(e) => return Err(e),
                    }
                } else {
                    svc.state = ServiceState::GaveUp;
                }
            }
        }
        Ok(())
    }
    /// Wait for SIGCHLD notifications and reap all exited children. A finite
    /// timeout lets a surrounding PID 1 loop also process other events.
    pub fn wait_and_reap(&mut self, timeout: Duration) -> Result<(), SupervisorError> {
        let until = Instant::now() + timeout;
        while !SIGCHLD_PENDING.swap(false, Ordering::AcqRel) && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        self.reap_children()
    }
    pub fn shutdown(&mut self) -> Result<(), SupervisorError> {
        for id in self.order.clone().into_iter().rev() {
            let svc = self.services.get_mut(&id).unwrap();
            if let Some(mut p) = svc.process.take() {
                p.terminate()?;
                p.wait()?;
            }
            svc.state = ServiceState::Stopped;
        }
        Ok(())
    }
    pub fn start(&mut self, id: &str) -> Result<(), SupervisorError> {
        if !self.services.contains_key(id) {
            return Err(SupervisorError::Manifest(format!("unknown service {id}")));
        }
        let mut needed = BTreeSet::from([id.to_string()]);
        let mut changed = true;
        while changed {
            changed = false;
            for (name, service) in &self.services {
                if service.spec.requires.iter().any(|dep| needed.contains(dep)) {
                    changed |= needed.insert(name.clone());
                }
            }
        }
        for name in self.order.clone() {
            if needed.contains(&name)
                && !matches!(self.services[&name].state, ServiceState::Running)
            {
                if let Some(dep) = self.services[&name]
                    .spec
                    .requires
                    .iter()
                    .find(|dep| !matches!(self.services[*dep].state, ServiceState::Running))
                {
                    return Err(SupervisorError::Startup {
                        service: name,
                        reason: format!("prerequisite {dep} is not running"),
                    });
                }
                self.start_one(&name)?;
            }
        }
        Ok(())
    }
    pub fn stop(&mut self, id: &str) -> Result<(), SupervisorError> {
        if !self.services.contains_key(id) {
            return Err(SupervisorError::Manifest(format!("unknown service {id}")));
        }
        let mut affected = BTreeSet::from([id.to_string()]);
        let mut changed = true;
        while changed {
            changed = false;
            for (name, service) in &self.services {
                if service
                    .spec
                    .requires
                    .iter()
                    .any(|dep| affected.contains(dep))
                {
                    changed |= affected.insert(name.clone());
                }
            }
        }
        for name in self.order.clone().into_iter().rev() {
            if affected.contains(&name) {
                let svc = self.services.get_mut(&name).unwrap();
                if let Some(mut process) = svc.process.take() {
                    process.terminate()?;
                    process.wait()?;
                }
                svc.state = ServiceState::Stopped;
            }
        }
        Ok(())
    }
    pub fn snapshot(&self) -> StateSnapshot {
        self.services
            .iter()
            .map(|(id, s)| {
                (
                    id.clone(),
                    ServiceSnapshot {
                        state: s.state.clone(),
                        restart_count: s.restart_count,
                        failure: s.failure.clone(),
                    },
                )
            })
            .collect()
    }
}

/// Start a mode-0600 Unix control socket. Each connection carries one newline-terminated command.
/// Commands are `status`, `start <name>`, and `stop <name>`; the server handles one line per connection.
pub fn serve_control<S: ProcessSpawner + 'static>(
    path: impl AsRef<Path>,
    supervisor: std::sync::Arc<std::sync::Mutex<Supervisor<S>>>,
) -> io::Result<()> {
    let path = path.as_ref();
    if path.exists() {
        fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => handle_control(stream, &supervisor),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn handle_control<S: ProcessSpawner>(
    mut stream: UnixStream,
    supervisor: &std::sync::Arc<std::sync::Mutex<Supervisor<S>>>,
) {
    let mut line = String::new();
    let result = BufReader::new(&stream)
        .read_line(&mut line)
        .map_err(|e| e.to_string())
        .and_then(|_| {
            let command = line.trim_end_matches(['\r', '\n']);
            let mut parts = command.split_whitespace();
            let verb = parts.next().unwrap_or("");
            let arg = parts.next();
            if parts.next().is_some() {
                return Err("malformed command".into());
            }
            let mut sup = supervisor
                .lock()
                .map_err(|_| "supervisor lock poisoned".to_string())?;
            match (verb, arg) {
                ("status", None) => {
                    let snapshot = sup.snapshot();
                    let rows = snapshot
                        .iter()
                        .map(|(name, s)| {
                            format!(
                                "{name} {:?} restarts={} failure={}",
                                s.state,
                                s.restart_count,
                                s.failure.as_deref().unwrap_or("-")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    Ok(format!("{rows}\n"))
                }
                ("start", Some(name)) => sup
                    .start(name)
                    .map(|_| "ok\n".into())
                    .map_err(|e| e.to_string()),
                ("stop", Some(name)) => sup
                    .stop(name)
                    .map(|_| "ok\n".into())
                    .map_err(|e| e.to_string()),
                _ => Err("malformed command".into()),
            }
        });
    let response = result.unwrap_or_else(|e| format!("error: {e}\n"));
    let _ = stream.write_all(response.as_bytes());
}

/// Small synchronous client used by `ruix ctl` and tests.
pub fn control(socket: impl AsRef<Path>, command: &str) -> io::Result<String> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(command.trim_end().as_bytes())?;
    stream.write_all(b"\n")?;
    let mut response = String::new();
    BufReader::new(stream).read_to_string(&mut response)?;
    Ok(response)
}

// IR v1 has no readiness protocol. Treat surviving a short, bounded observation
// period as startup success; an early exit is a recorded startup failure.
fn observe_startup(process: &mut dyn ManagedProcess) -> io::Result<Option<ExitStatus>> {
    let until = Instant::now() + Duration::from_millis(20);
    loop {
        if let Some(status) = process.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= until {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(1));
    }
}

fn topological_order(
    services: &BTreeMap<String, ServiceSpec>,
) -> Result<Vec<String>, SupervisorError> {
    fn visit(
        id: &str,
        services: &BTreeMap<String, ServiceSpec>,
        temporary: &mut BTreeSet<String>,
        permanent: &mut BTreeSet<String>,
        out: &mut Vec<String>,
    ) -> Result<(), SupervisorError> {
        if permanent.contains(id) {
            return Ok(());
        }
        if !temporary.insert(id.to_string()) {
            return Err(SupervisorError::Cycle);
        }
        for dep in &services[id].requires {
            visit(dep, services, temporary, permanent, out)?;
        }
        temporary.remove(id);
        permanent.insert(id.to_string());
        out.push(id.to_string());
        Ok(())
    }
    let (mut temporary, mut permanent, mut out) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
    for id in services.keys() {
        visit(id, services, &mut temporary, &mut permanent, &mut out)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruix_common::{AccountSpec, ActivationAction};
    use std::{
        collections::BTreeSet,
        sync::{Arc, Mutex},
        thread,
        time::Duration,
    };

    fn spec(command: &[&str], requires: &[&str], restart_limit: u32) -> ServiceSpec {
        ServiceSpec {
            command: command.iter().map(|s| s.to_string()).collect(),
            environment: BTreeMap::new(),
            requires: requires
                .iter()
                .map(|s| s.to_string())
                .collect::<BTreeSet<_>>(),
            user: "root".into(),
            group: "root".into(),
            restart_limit,
        }
    }
    fn manifest(services: &[(&str, ServiceSpec)]) -> SystemManifest {
        SystemManifest {
            ir_version: 1,
            name: "test".into(),
            packages: BTreeSet::new(),
            accounts: BTreeMap::<String, AccountSpec>::new(),
            static_files: BTreeMap::new(),
            activation: Vec::<ActivationAction>::new(),
            services: services
                .iter()
                .map(|(id, s)| ((*id).to_string(), s.clone()))
                .collect(),
            provenance: BTreeMap::new(),
        }
    }
    #[test]
    fn starts_in_dependency_order_and_captures_logs() {
        let root = tempfile::tempdir().unwrap();
        let seq = root.path().join("sequence");
        let script = format!("echo $ID >> {}; echo captured-$ID; sleep 1", seq.display());
        let mut a = spec(&["/bin/sh", "-c", &script], &[], 0);
        a.environment.insert("ID".into(), "a".into());
        let mut b = spec(&["/bin/sh", "-c", &script], &["a"], 0);
        b.environment.insert("ID".into(), "b".into());
        let mut sup =
            Supervisor::from_manifest(&manifest(&[("b", b), ("a", a)]), root.path().join("logs"))
                .unwrap();
        sup.start_all().unwrap();
        sup.shutdown().unwrap();
        assert_eq!(fs::read_to_string(seq).unwrap(), "a\nb\n");
        assert!(
            fs::read_to_string(root.path().join("logs/a.log"))
                .unwrap()
                .contains("captured-a")
        );
        assert!(
            fs::read_to_string(root.path().join("logs/b.log"))
                .unwrap()
                .contains("captured-b")
        );
        assert!(
            sup.snapshot()
                .values()
                .all(|s| s.state == ServiceState::Stopped)
        );
    }
    #[test]
    fn startup_failure_blocks_dependents_and_records_failure() {
        let root = tempfile::tempdir().unwrap();
        let marker = root.path().join("dependent");
        let dependent = format!("touch {}", marker.display());
        let mut sup = Supervisor::from_manifest(
            &manifest(&[
                ("bad", spec(&["/bin/false"], &[], 0)),
                (
                    "dependent",
                    spec(&["/bin/sh", "-c", &dependent], &["bad"], 0),
                ),
            ]),
            root.path(),
        )
        .unwrap();
        assert!(sup.start_all().is_err());
        assert!(!marker.exists());
        let snap = sup.snapshot();
        assert!(matches!(
            snap["bad"].state,
            ServiceState::StoppedFailed { .. }
        ));
        assert_eq!(snap["dependent"].state, ServiceState::Stopped);
        assert_eq!(snap["dependent"].restart_count, 0);
    }

    #[test]
    fn control_socket_serves_status_start_stop_and_rejects_bad_commands() {
        let root = tempfile::tempdir().unwrap();
        let socket = root.path().join("control.sock");
        let sup = Supervisor::from_manifest(
            &manifest(&[("worker", spec(&["/bin/sleep", "10"], &[], 0))]),
            root.path(),
        )
        .unwrap();
        let shared = Arc::new(Mutex::new(sup));
        let server_path = socket.clone();
        let server_sup = shared.clone();
        thread::spawn(move || serve_control(server_path, server_sup).unwrap());
        for _ in 0..100 {
            if socket.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            fs::metadata(&socket).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(
            control(&socket, "status")
                .unwrap()
                .contains("worker Stopped")
        );
        assert_eq!(control(&socket, "start worker").unwrap(), "ok\n");
        assert!(
            control(&socket, "status")
                .unwrap()
                .contains("worker Running")
        );
        assert_eq!(control(&socket, "stop worker").unwrap(), "ok\n");
        assert!(
            control(&socket, "start")
                .unwrap()
                .starts_with("error: malformed command")
        );
        assert!(
            control(&socket, "status extra")
                .unwrap()
                .starts_with("error: malformed command")
        );
    }
    #[derive(Clone)]
    struct Recorder(Arc<Mutex<Vec<String>>>);
    struct Fake(Arc<Mutex<Vec<String>>>, String);
    impl ManagedProcess for Fake {
        fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            Ok(None)
        }
        fn terminate(&mut self) -> io::Result<()> {
            self.0.lock().unwrap().push(self.1.clone());
            Ok(())
        }
        fn wait(&mut self) -> io::Result<ExitStatus> {
            Ok(Command::new("/bin/true").status()?)
        }
    }
    impl ProcessSpawner for Recorder {
        fn spawn(
            &mut self,
            id: &str,
            _: &ServiceSpec,
            _: &Path,
        ) -> io::Result<Box<dyn ManagedProcess>> {
            Ok(Box::new(Fake(self.0.clone(), id.to_string())))
        }
    }
    #[test]
    fn shutdown_is_reverse_dependency_order() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut sup = Supervisor::from_manifest_with_spawner(
            &manifest(&[
                ("a", spec(&["x"], &[], 0)),
                ("b", spec(&["x"], &["a"], 0)),
                ("c", spec(&["x"], &["b"], 0)),
            ]),
            "/tmp",
            Recorder(seen.clone()),
        )
        .unwrap();
        sup.start_all().unwrap();
        sup.shutdown().unwrap();
        assert_eq!(*seen.lock().unwrap(), vec!["c", "b", "a"]);
    }
    #[test]
    fn crashed_process_restarts_to_limit_then_gives_up() {
        let root = tempfile::tempdir().unwrap();
        let mut sup = Supervisor::from_manifest(
            &manifest(&[(
                "crash",
                spec(&["/bin/sh", "-c", "sleep 0.02; exit 1"], &[], 2),
            )]),
            root.path(),
        )
        .unwrap();
        sup.start_all().unwrap();
        for _ in 0..5 {
            thread::sleep(Duration::from_millis(35));
            sup.reap_children().unwrap();
            if sup.snapshot()["crash"].state == ServiceState::GaveUp {
                break;
            }
        }
        assert_eq!(sup.snapshot()["crash"].state, ServiceState::GaveUp);
        assert_eq!(sup.snapshot()["crash"].restart_count, 2);
    }

    #[test]
    fn stop_kills_descendants_in_the_service_process_group() {
        let root = tempfile::tempdir().unwrap();
        let pid_file = root.path().join("worker.pid");
        let command = format!("sleep 30 & echo $! > {}; wait", pid_file.display());
        let mut sup = Supervisor::from_manifest(
            &manifest(&[("tree", spec(&["/bin/sh", "-c", &command], &[], 0))]),
            root.path(),
        )
        .unwrap();
        sup.start_all().unwrap();
        let pid: i32 = fs::read_to_string(pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        sup.stop("tree").unwrap();
        // A killed descendant can briefly remain a zombie while the host
        // namespace's init adopts/reaps it. It must no longer be executing.
        for _ in 0..100 {
            let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            if stat.is_empty() || stat.split_whitespace().nth(2) == Some("Z") {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("service descendant {pid} survived process-group stop");
    }
}
