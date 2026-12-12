use super::*;
use ruix_common::{AccountSpec, ActivationAction};
use std::{
    collections::BTreeSet,
    os::unix::fs::symlink,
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
        ..Default::default()
    }
}

fn sh(script: &str, requires: &[&str], restart_limit: u32) -> ServiceSpec {
    spec(&["/bin/sh", "-c", script], requires, restart_limit)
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
        ..Default::default()
    }
}

fn fast() -> SupervisorConfig {
    SupervisorConfig {
        reap: ReapMode::ManagedOnly,
        startup_observation: Duration::from_millis(20),
        stop_grace: Duration::from_millis(300),
        group_cleanup_grace: Duration::from_millis(50),
        restart_backoff_initial: Duration::from_millis(20),
        restart_backoff_max: Duration::from_millis(200),
        stability_window: Duration::from_secs(60),
    }
}

fn supervisor(services: &[(&str, ServiceSpec)], root: &Path) -> Supervisor {
    Supervisor::from_manifest(&manifest(services), root.join("logs"))
        .unwrap()
        .with_config(fast())
}

fn tick_until(sup: &mut Supervisor, limit: Duration, mut done: impl FnMut(&Supervisor) -> bool) {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        sup.tick();
        if done(sup) {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("condition not reached; snapshot {:?}", sup.snapshot());
}

fn wait_for_file(path: &Path) -> String {
    for _ in 0..400 {
        if let Ok(s) = fs::read_to_string(path)
            && s.ends_with('\n')
        {
            return s;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("{} never appeared", path.display());
}

fn assert_not_running(pid: i32) {
    // A killed process can briefly remain a zombie until its reaper runs.
    for _ in 0..200 {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        if stat.is_empty()
            || stat.rsplit(')').next().unwrap().split_whitespace().next() == Some("Z")
        {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("process {pid} survived");
}

#[test]
fn starts_in_dependency_order_and_captures_logs() {
    let root = tempfile::tempdir().unwrap();
    let seq = root.path().join("sequence");
    let script = format!("echo $ID >> {}; echo captured-$ID; sleep 1", seq.display());
    let mut a = sh(&script, &[], 0);
    a.environment.insert("ID".into(), "a".into());
    let mut b = sh(&script, &["a"], 0);
    b.environment.insert("ID".into(), "b".into());
    let mut sup = supervisor(&[("b", b), ("a", a)], root.path());
    sup.start_all().into_result().unwrap();
    sup.shutdown().unwrap();
    assert_eq!(fs::read_to_string(seq).unwrap(), "a\nb\n");
    for id in ["a", "b"] {
        let log = fs::read_to_string(root.path().join(format!("logs/{id}.log"))).unwrap();
        assert!(log.contains(&format!("captured-{id}")));
    }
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
    let mut sup = supervisor(
        &[
            ("bad", spec(&["/bin/false"], &[], 0)),
            ("dependent", sh(&dependent, &["bad"], 0)),
        ],
        root.path(),
    );
    assert!(!sup.start_all().is_success());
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
fn start_all_continues_past_an_independent_failure() {
    let root = tempfile::tempdir().unwrap();
    let mut sup = supervisor(
        &[
            ("bad", spec(&["/bin/false"], &[], 0)),
            ("dependent", spec(&["/bin/sleep", "5"], &["bad"], 0)),
            ("independent", spec(&["/bin/sleep", "5"], &[], 0)),
        ],
        root.path(),
    );
    let report = sup.start_all();
    assert_eq!(report.started, vec!["independent".to_string()]);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].0, "bad");
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].0, "dependent");
    assert_eq!(sup.snapshot()["independent"].state, ServiceState::Running);
    sup.shutdown().unwrap();
}

#[test]
fn control_socket_serves_status_start_stop_and_rejects_bad_commands() {
    let root = tempfile::tempdir().unwrap();
    let socket = root.path().join("control.sock");
    let sup = supervisor(
        &[("worker", spec(&["/bin/sleep", "10"], &[], 0))],
        root.path(),
    );
    let shared = Arc::new(Mutex::new(sup));
    let server_path = socket.clone();
    let server_sup = shared.clone();
    thread::spawn(move || serve_control(server_path, server_sup).unwrap());
    for _ in 0..200 {
        if socket.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        fs::metadata(&socket).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // The private staging directory is gone once the socket is published.
    let leftovers: Vec<_> = fs::read_dir(root.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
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
    // Oversized, newline-free input is rejected without unbounded buffering.
    let mut stream = UnixStream::connect(&socket).unwrap();
    let _ = stream.write_all(&vec![b'a'; MAX_CONTROL_LINE + 1000]);
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    assert_eq!(response, "error: command too long\n");
    // The server keeps serving after the rejected client.
    assert!(control(&socket, "status").unwrap().contains("worker"));
}

#[test]
fn control_socket_refuses_to_replace_a_non_socket() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("ctl.sock");
    fs::write(&path, "data").unwrap();
    let sup = Arc::new(Mutex::new(supervisor(&[], root.path())));
    assert!(serve_control(&path, sup).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "data");
}

#[derive(Clone)]
struct Recorder(Arc<Mutex<Vec<String>>>);
struct Fake {
    seen: Arc<Mutex<Vec<String>>>,
    id: String,
    exited: bool,
}
impl ManagedProcess for Fake {
    fn pid(&self) -> Option<libc::pid_t> {
        None
    }
    fn poll_exit(&mut self) -> io::Result<Option<ExitStatus>> {
        Ok(self.exited.then(|| ExitStatus::from_raw(0)))
    }
    fn signal_group(&mut self, _: libc::c_int) -> io::Result<()> {
        if !self.exited {
            self.seen.lock().unwrap().push(self.id.clone());
            self.exited = true;
        }
        Ok(())
    }
}
impl ProcessSpawner for Recorder {
    fn spawn(
        &mut self,
        id: &str,
        _: &ServiceSpec,
        _: &crate::Credentials,
        _: &Path,
    ) -> io::Result<Box<dyn ManagedProcess>> {
        Ok(Box::new(Fake {
            seen: self.0.clone(),
            id: id.to_string(),
            exited: false,
        }))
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
    .unwrap()
    .with_config(fast());
    sup.start_all().into_result().unwrap();
    sup.shutdown().unwrap();
    assert_eq!(*seen.lock().unwrap(), vec!["c", "b", "a"]);
}

#[test]
fn crashed_process_restarts_to_limit_then_gives_up() {
    let root = tempfile::tempdir().unwrap();
    let mut sup = supervisor(&[("crash", sh("sleep 0.05; exit 1", &[], 2))], root.path());
    sup.start_all().into_result().unwrap();
    tick_until(&mut sup, Duration::from_secs(3), |s| {
        s.snapshot()["crash"].state == ServiceState::GaveUp
    });
    assert_eq!(sup.snapshot()["crash"].restart_count, 2);
}

#[test]
fn failed_restart_is_retried_with_backoff_instead_of_stranded() {
    let root = tempfile::tempdir().unwrap();
    let counter = root.path().join("count");
    // The first run survives startup and crashes; every restart then fails
    // inside the startup observation window.
    let script = format!(
        "n=$(cat {c} 2>/dev/null || echo 0); echo $((n+1)) > {c}; \
         if [ \"$n\" -ge 1 ]; then exit 1; fi; sleep 0.1; exit 1",
        c = counter.display()
    );
    let mut sup = Supervisor::from_manifest(
        &manifest(&[("flaky", sh(&script, &[], 3))]),
        root.path().join("logs"),
    )
    .unwrap()
    .with_config(SupervisorConfig {
        restart_backoff_initial: Duration::from_millis(30),
        restart_backoff_max: Duration::from_secs(1),
        ..fast()
    });
    let started = Instant::now();
    sup.start_all().into_result().unwrap();
    tick_until(&mut sup, Duration::from_secs(5), |s| {
        s.snapshot()["flaky"].state == ServiceState::GaveUp
    });
    let elapsed = started.elapsed();
    let snap = &sup.snapshot()["flaky"];
    assert_eq!(snap.restart_count, 3);
    assert!(
        snap.failure
            .as_deref()
            .unwrap()
            .contains("exited during startup")
    );
    assert_eq!(fs::read_to_string(&counter).unwrap().trim(), "4");
    // 100 ms first run, then 30 + 60 + 120 ms of backoff.
    assert!(elapsed >= Duration::from_millis(300), "{elapsed:?}");
}

#[test]
fn restart_budget_resets_after_stability_window() {
    let root = tempfile::tempdir().unwrap();
    let counter = root.path().join("count");
    let script = format!(
        "n=$(cat {c} 2>/dev/null || echo 0); echo $((n+1)) > {c}; \
         if [ \"$n\" -eq 0 ]; then sleep 0.05; exit 1; fi; exec sleep 5",
        c = counter.display()
    );
    let mut sup = Supervisor::from_manifest(
        &manifest(&[("svc", sh(&script, &[], 1))]),
        root.path().join("logs"),
    )
    .unwrap()
    .with_config(SupervisorConfig {
        stability_window: Duration::from_millis(150),
        ..fast()
    });
    sup.start_all().into_result().unwrap();
    tick_until(&mut sup, Duration::from_secs(3), |s| {
        let snap = &s.snapshot()["svc"];
        snap.state == ServiceState::Running && snap.restart_count == 1
    });
    thread::sleep(Duration::from_millis(200));
    sup.tick();
    assert_eq!(sup.snapshot()["svc"].restart_count, 0);
    sup.shutdown().unwrap();
}

#[test]
fn leader_crash_kills_its_process_group() {
    let root = tempfile::tempdir().unwrap();
    let pid_file = root.path().join("worker.pid");
    let script = format!(
        "sleep 30 & echo $! > {}; sleep 0.1; exit 1",
        pid_file.display()
    );
    let mut sup = supervisor(&[("tree", sh(&script, &[], 0))], root.path());
    sup.start_all().into_result().unwrap();
    let worker: i32 = wait_for_file(&pid_file).trim().parse().unwrap();
    tick_until(&mut sup, Duration::from_secs(3), |s| {
        s.snapshot()["tree"].state == ServiceState::GaveUp
    });
    assert_not_running(worker);
}

#[test]
fn stealing_a_managed_status_is_recorded_not_fatal() {
    let root = tempfile::tempdir().unwrap();
    let mut sup = supervisor(&[("svc", spec(&["/bin/sleep", "5"], &[], 0))], root.path());
    sup.start_all().into_result().unwrap();
    let pid = sup.snapshot()["svc"].pid.unwrap();
    unsafe {
        libc::kill(pid, libc::SIGKILL);
        let mut status = 0;
        assert_eq!(libc::waitpid(pid, &mut status, 0), pid);
    }
    sup.tick();
    let snap = &sup.snapshot()["svc"];
    assert_eq!(snap.state, ServiceState::GaveUp);
    assert!(
        snap.failure
            .as_deref()
            .unwrap()
            .contains("status unavailable")
    );
    assert_eq!(snap.pid, None);
    sup.tick();
}

#[test]
fn logs_append_across_restarts() {
    let root = tempfile::tempdir().unwrap();
    let mut sup = supervisor(
        &[("svc", sh("echo run; exec sleep 5", &[], 0))],
        root.path(),
    );
    sup.start_all().into_result().unwrap();
    sup.stop("svc").unwrap();
    sup.start("svc").unwrap();
    sup.stop("svc").unwrap();
    let log = fs::read_to_string(root.path().join("logs/svc.log")).unwrap();
    assert_eq!(log, "run\nrun\n");
}

#[test]
fn children_get_default_signals_and_null_stdin() {
    let root = tempfile::tempdir().unwrap();
    let mut sup = supervisor(
        &[(
            "svc",
            sh(
                "grep -E '^Sig(Ign|Blk)' /proc/self/status; readlink /proc/self/fd/0; exec sleep 5",
                &[],
                0,
            ),
        )],
        root.path(),
    );
    // PID 1 ignores SIGINT; a service must not inherit that disposition.
    let previous = unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
    let report = sup.start_all();
    unsafe { libc::signal(libc::SIGINT, previous) };
    report.into_result().unwrap();
    let log = wait_for_file(&root.path().join("logs/svc.log"));
    sup.shutdown().unwrap();
    assert!(log.contains("SigIgn:\t0000000000000000"), "{log}");
    assert!(log.contains("SigBlk:\t0000000000000000"), "{log}");
    assert!(log.contains("/dev/null"), "{log}");
}

#[test]
fn stop_escalates_to_sigkill_after_grace() {
    let root = tempfile::tempdir().unwrap();
    let mut sup = supervisor(
        &[(
            "stubborn",
            sh("trap '' TERM; while :; do sleep 0.01; done", &[], 0),
        )],
        root.path(),
    );
    sup.start_all().into_result().unwrap();
    let started = Instant::now();
    sup.stop("stubborn").unwrap();
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(300), "{elapsed:?}");
    assert_eq!(sup.snapshot()["stubborn"].state, ServiceState::Stopped);
}

#[test]
fn stop_kills_descendants_in_the_service_process_group() {
    let root = tempfile::tempdir().unwrap();
    let pid_file = root.path().join("worker.pid");
    let command = format!("sleep 30 & echo $! > {}; wait", pid_file.display());
    let mut sup = supervisor(&[("tree", sh(&command, &[], 0))], root.path());
    sup.start_all().into_result().unwrap();
    let pid: i32 = wait_for_file(&pid_file).trim().parse().unwrap();
    sup.stop("tree").unwrap();
    assert_not_running(pid);
}

/// Runs `all_children_reaper_body` in a dedicated process: `waitpid(-1)`
/// would otherwise reap children belonging to concurrently running tests.
#[test]
fn single_reaper_dispatches_managed_exits_and_records_adopted_orphans() {
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::all_children_reaper_body",
            "--ignored",
            "--test-threads=1",
        ])
        .env("RUIX_SUPERVISOR_REAPER_CHILD", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
#[ignore = "run in its own process by single_reaper_dispatches_managed_exits_and_records_adopted_orphans"]
fn all_children_reaper_body() {
    assert!(std::env::var_os("RUIX_SUPERVISOR_REAPER_CHILD").is_some());
    // Become a subreaper so orphans are re-parented here, as with PID 1.
    assert_eq!(
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) },
        0
    );
    let root = tempfile::tempdir().unwrap();
    let mut sup = Supervisor::from_manifest(
        &manifest(&[
            ("quick", sh("sleep 0.1; exit 3", &[], 0)),
            ("orphaner", sh("(sleep 0.2 &); exec sleep 5", &[], 0)),
        ]),
        root.path().join("logs"),
    )
    .unwrap()
    .with_config(SupervisorConfig {
        reap: ReapMode::AllChildren,
        ..fast()
    });
    sup.start_all().into_result().unwrap();
    let quick = sup.snapshot()["quick"].pid.unwrap();
    let orphaner = sup.snapshot()["orphaner"].pid.unwrap();
    let mut adopted = Vec::new();
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        adopted.extend(sup.tick().adopted);
        if sup.snapshot()["quick"].state == ServiceState::GaveUp && !adopted.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let snap = sup.snapshot();
    assert_eq!(snap["quick"].state, ServiceState::GaveUp);
    // The real status reached the managed service: it was not stolen.
    assert!(
        snap["quick"]
            .failure
            .as_deref()
            .unwrap()
            .contains("exit status: 3"),
        "{snap:?}"
    );
    assert!(!adopted.is_empty());
    assert!(!adopted.contains(&quick) && !adopted.contains(&orphaner));
    assert_eq!(snap["orphaner"].state, ServiceState::Running);
    sup.shutdown().unwrap();
    assert_eq!(sup.snapshot()["orphaner"].state, ServiceState::Stopped);
}

#[test]
fn static_files_are_written_atomically_without_following_symlinks() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    write_static_file(root.path(), "/etc/ruix/hosts", b"one").unwrap();
    write_static_file(root.path(), "/etc/ruix/hosts", b"two").unwrap();
    let target = root.path().join("etc/ruix/hosts");
    assert_eq!(fs::read_to_string(&target).unwrap(), "two");
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o644
    );
    let names: Vec<_> = fs::read_dir(root.path().join("etc/ruix"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("hosts")]);

    // A symlinked directory component is refused.
    symlink(outside.path(), root.path().join("link")).unwrap();
    assert!(write_static_file(root.path(), "/link/file", b"x").is_err());
    assert!(!outside.path().join("file").exists());

    // A symlink at the final name is replaced, not followed.
    let victim = outside.path().join("victim");
    fs::write(&victim, "keep").unwrap();
    symlink(&victim, root.path().join("etc/target")).unwrap();
    write_static_file(root.path(), "/etc/target", b"new").unwrap();
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
    assert!(
        fs::symlink_metadata(root.path().join("etc/target"))
            .unwrap()
            .is_file()
    );

    for bad in ["relative", "/", "/etc/../x"] {
        assert!(write_static_file(root.path(), bad, b"x").is_err(), "{bad}");
    }
    let errors = apply_static_files(
        root.path(),
        &BTreeMap::from([
            ("/link/a".to_string(), "x".to_string()),
            ("/ok".to_string(), "y".to_string()),
        ]),
    );
    assert_eq!(errors.len(), 1);
    assert_eq!(fs::read_to_string(root.path().join("ok")).unwrap(), "y");
}

fn pid_of(sup: &Supervisor, id: &str) -> Option<i32> {
    sup.snapshot().get(id).and_then(|s| s.pid)
}

#[test]
fn reconfigure_keeps_unchanged_services_and_replaces_the_rest() {
    let root = tempfile::tempdir().unwrap();
    let sleeper = |tag: &str, requires: &[&str]| sh(&format!(": {tag}; sleep 30"), requires, 0);
    let mut sup = supervisor(
        &[
            ("a", sleeper("a", &[])),
            ("b", sleeper("b-old", &[])),
            ("c", sleeper("c", &[])),
            ("x", sleeper("x", &["b"])),
        ],
        root.path(),
    );
    sup.start_all().into_result().unwrap();
    let (a, b, x) = (pid_of(&sup, "a"), pid_of(&sup, "b"), pid_of(&sup, "x"));
    let report = sup
        .reconfigure(&manifest(&[
            ("a", sleeper("a", &[])),
            ("b", sleeper("b-new", &[])),
            ("x", sleeper("x", &["b"])),
            ("d", sleeper("d", &["a"])),
        ]))
        .unwrap();
    assert_eq!(report.kept, vec!["a"]);
    assert_eq!(report.stopped, vec!["x", "c", "b"]);
    assert_eq!(report.started, vec!["b", "d", "x"]);
    assert_eq!(pid_of(&sup, "a"), a, "unchanged service kept running");
    assert_ne!(pid_of(&sup, "b"), b);
    // x is unchanged but requires the changed b, so it was restarted.
    assert_ne!(pid_of(&sup, "x"), x);
    assert!(pid_of(&sup, "d").is_some());
    assert!(!sup.snapshot().contains_key("c"));
    sup.shutdown().unwrap();
}

#[test]
fn a_failed_reconfigure_restores_the_previous_services() {
    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join("b-runs");
    let b_old = sh(
        &format!("echo old >> {}; sleep 30", marker.display()),
        &[],
        0,
    );
    let mut sup = supervisor(
        &[("a", sh("sleep 30", &[], 0)), ("b", b_old.clone())],
        root.path(),
    );
    sup.start_all().into_result().unwrap();
    let a = pid_of(&sup, "a");
    wait_for_file(&marker);
    let error = sup
        .reconfigure(&manifest(&[
            ("a", sh("sleep 30", &[], 0)),
            ("b", sh("exit 3", &[], 0)),
            ("e", sh("sleep 30", &[], 0)),
        ]))
        .unwrap_err();
    assert!(error.to_string().contains("failed to start"), "{error}");
    let snapshot = sup.snapshot();
    assert_eq!(snapshot.keys().collect::<Vec<_>>(), vec!["a", "b"]);
    assert_eq!(pid_of(&sup, "a"), a);
    assert_eq!(snapshot["b"].state, ServiceState::Running);
    // The old b was started again.
    for _ in 0..400 {
        if fs::read_to_string(&marker).unwrap() == "old\nold\n" {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fs::read_to_string(&marker).unwrap(), "old\nold\n");
    sup.shutdown().unwrap();
}

#[test]
fn the_control_socket_reloads_a_manifest() {
    let root = tempfile::tempdir().unwrap();
    let socket = root.path().join("control.sock");
    let files = root.path().join("files");
    fs::create_dir(&files).unwrap();
    let mut sup =
        supervisor(&[("worker", sh("sleep 30", &[], 0))], root.path()).with_static_root(&files);
    sup.start_all().into_result().unwrap();
    let shared = Arc::new(Mutex::new(sup));
    let (server_path, server_sup) = (socket.clone(), shared.clone());
    thread::spawn(move || serve_control(server_path, server_sup).unwrap());
    for _ in 0..200 {
        if socket.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    let mut next = manifest(&[
        ("worker", sh("sleep 30", &[], 0)),
        ("helper", sh("sleep 31", &[], 0)),
    ]);
    next.static_files
        .insert("/srv/motd".into(), "second\n".into());
    let path = root.path().join("next.json");
    fs::write(&path, serde_json::to_vec(&next).unwrap()).unwrap();
    let response = control(&socket, &format!("reload {}", path.display())).unwrap();
    assert_eq!(response, "ok kept=worker stopped= started=helper\n");
    assert_eq!(
        fs::read_to_string(files.join("srv/motd")).unwrap(),
        "second\n"
    );
    let missing = control(&socket, "reload /nonexistent/system.json").unwrap();
    assert!(missing.starts_with("error: read /nonexistent"), "{missing}");
    shared.lock().unwrap().shutdown().unwrap();
}

/// A directory outside /tmp: a sandboxed service gets its own /tmp.
fn outside_tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("sandbox-test-")
        .tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target"))
        .unwrap()
}

fn user_namespaces() -> bool {
    let ok = Command::new("unshare")
        .args(["-Ur", "true"])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("skipped: this host does not allow unprivileged user namespaces");
    }
    ok
}

fn v2(services: &[(&str, ServiceSpec)]) -> SystemManifest {
    SystemManifest {
        ir_version: 2,
        ..manifest(services)
    }
}

#[test]
fn isolated_services_get_a_read_only_system_private_tmp_and_no_privileges() {
    if !user_namespaces() {
        return;
    }
    let dir = outside_tmp();
    let base = fs::canonicalize(dir.path()).unwrap();
    let state = base.join("state");
    let other = base.join("other");
    fs::create_dir_all(&state).unwrap();
    fs::create_dir_all(&other).unwrap();
    let mut service = sh(
        &format!(
            "r={s}/report
             echo hi > /tmp/private && echo tmp-ok >> $r
             if echo x > {o}/forbidden 2>/dev/null; then echo other-writable >> $r; else echo other-read-only >> $r; fi
             grep '^NoNewPrivs:' /proc/self/status >> $r
             grep '^CapBnd:' /proc/self/status >> $r
             grep '^CapAmb:' /proc/self/status >> $r
             echo done >> $r
             sleep 30",
            s = state.display(),
            o = other.display()
        ),
        &[],
        0,
    );
    service.isolated = true;
    service.writable.insert(state.display().to_string());
    service.capabilities.insert("net_bind_service".into());
    let manifest = v2(&[("svc", service)]);
    manifest.validate().unwrap();
    let mut sup = Supervisor::from_manifest(&manifest, dir.path().join("logs"))
        .unwrap()
        .with_config(fast());
    sup.start_all().into_result().unwrap();
    let report = state.join("report");
    for _ in 0..400 {
        if fs::read_to_string(&report).is_ok_and(|r| r.contains("done")) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let report = fs::read_to_string(&report).unwrap();
    sup.shutdown().unwrap();
    assert!(report.contains("tmp-ok"), "{report}");
    assert!(report.contains("other-read-only"), "{report}");
    assert!(!other.join("forbidden").exists());
    assert!(report.contains("NoNewPrivs:\t1"), "{report}");
    // Only CAP_NET_BIND_SERVICE (bit 10) is left.
    assert!(report.contains("CapBnd:\t0000000000000400"), "{report}");
    assert!(report.contains("CapAmb:\t0000000000000400"), "{report}");
}

#[test]
fn a_service_waits_for_its_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let mut service = sh("sleep 30", &[], 0);
    service.secrets.insert("/run/secrets/svc/token".into());
    let mut manifest = v2(&[("svc", service), ("after", sh("sleep 30", &["svc"], 0))]);
    manifest.secrets.insert(
        "/run/secrets/svc/token".into(),
        ruix_common::SecretSpec {
            owner: "root".into(),
            group: "root".into(),
            mode: 0o400,
        },
    );
    manifest.validate().unwrap();
    let mut sup = Supervisor::from_manifest(&manifest, dir.path().join("logs"))
        .unwrap()
        .with_config(fast())
        .with_static_root(dir.path());
    let report = sup.start_all();
    assert!(
        report.failed[0]
            .1
            .contains("secret /run/secrets/svc/token is missing"),
        "{report:?}"
    );
    assert_eq!(report.skipped[0].0, "after");
    fs::create_dir_all(dir.path().join("run/secrets")).unwrap();
    crate::system::install_secret(
        dir.path(),
        "/run/secrets/svc/token",
        unsafe { libc::geteuid() },
        unsafe { libc::getegid() },
        0o400,
        b"t",
    )
    .unwrap();
    sup.start("svc").unwrap();
    assert!(matches!(
        sup.snapshot()["after"].state,
        ServiceState::Running
    ));
    sup.shutdown().unwrap();
}

#[test]
fn actions_run_with_the_service_environment_and_restart_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let mut service = sh("sleep 30", &[], 0);
    service
        .environment
        .insert("GREETING".into(), "hello".into());
    service.actions.insert(
        "greet".into(),
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "echo $GREETING; exit 4".into(),
        ],
    );
    let manifest = v2(&[("svc", service)]);
    let mut sup = Supervisor::from_manifest(&manifest, dir.path().join("logs"))
        .unwrap()
        .with_config(fast());
    sup.start_all().into_result().unwrap();
    let output = sup.run_action("svc", "greet").unwrap();
    assert!(output.starts_with("exit status: 4\nhello\n"), "{output:?}");
    assert!(sup.run_action("svc", "missing").is_err());
    let before = pid_of(&sup, "svc").unwrap();
    sup.restart("svc").unwrap();
    let after = pid_of(&sup, "svc").unwrap();
    assert_ne!(before, after);
    assert_not_running(before);
    sup.shutdown().unwrap();
}

#[test]
fn one_shot_services_run_to_completion_and_their_stop_command_undoes_them() {
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("configured");
    let mut setup = sh(&format!("echo up > {}", mark.display()), &[], 0);
    setup.one_shot = true;
    setup.stop_command = vec![
        "/bin/sh".into(),
        "-c".into(),
        format!("rm {}", mark.display()),
    ];
    let mut failing = sh("exit 3", &[], 0);
    failing.one_shot = true;
    let manifest = v2(&[
        ("setup", setup),
        ("after", sh("sleep 30", &["setup"], 0)),
        ("failing", failing),
    ]);
    manifest.validate().unwrap();
    let mut sup = Supervisor::from_manifest(&manifest, dir.path().join("logs"))
        .unwrap()
        .with_config(fast());
    let report = sup.start_all();
    assert_eq!(report.failed.len(), 1, "{report:?}");
    assert!(report.failed[0].1.contains("one-shot failed"), "{report:?}");
    // Done before its dependent started, and up without a process.
    assert!(mark.exists());
    let snapshot = sup.snapshot();
    assert_eq!(snapshot["setup"].state, ServiceState::Running);
    assert_eq!(snapshot["setup"].pid, None);
    assert_eq!(snapshot["after"].state, ServiceState::Running);
    // Ticks leave a completed one-shot alone.
    for _ in 0..5 {
        sup.tick();
    }
    assert_eq!(sup.snapshot()["setup"].state, ServiceState::Running);
    sup.shutdown().unwrap();
    assert!(!mark.exists(), "the stop command did not run");
}

#[test]
fn service_logs_rotate_at_their_size() {
    let dir = tempfile::tempdir().unwrap();
    // 40 lines of 1000 bytes: rotated at 8 KiB, keeping 2 old logs.
    let mut manifest = v2(&[(
        "chatty",
        sh(
            "i=0; while [ $i -lt 40 ]; do printf '%0999d\\n' $i; i=$((i+1)); done; echo done; sleep 30",
            &[],
            0,
        ),
    )]);
    manifest.log_rotation = Some(ruix_common::LogRotation {
        size: 8192,
        keep: 2,
    });
    manifest.validate().unwrap();
    let logs = dir.path().join("logs");
    let mut sup = Supervisor::from_manifest(&manifest, &logs)
        .unwrap()
        .with_config(fast());
    sup.start_all().into_result().unwrap();
    let current = logs.join("chatty.log");
    for _ in 0..400 {
        if fs::read_to_string(&current).is_ok_and(|s| s.contains("done")) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    sup.shutdown().unwrap();
    assert!(fs::read_to_string(&current).unwrap().ends_with("done\n"));
    for name in ["chatty.log", "chatty.log.1", "chatty.log.2"] {
        let size = fs::metadata(logs.join(name)).unwrap().len();
        assert!(size <= 8192, "{name}: {size}");
    }
    assert!(!logs.join("chatty.log.3").exists());
}

/// A container seeing the machine's programs (the tests have no store).
fn container_service(script: &str, state: &Path) -> ServiceSpec {
    let mut service = sh(script, &[], 0);
    service.isolated = true;
    service.writable.insert(state.display().to_string());
    let mut container = ruix_common::ContainerSpec::default();
    for dir in ["/usr", "/bin", "/lib", "/lib64"] {
        if Path::new(dir).exists() {
            container.readable.insert(dir.into());
        }
    }
    service.container = Some(container);
    service
}

fn wait_for_report(report: &Path) -> String {
    for _ in 0..500 {
        if fs::read_to_string(report).is_ok_and(|r| r.contains("done")) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    fs::read_to_string(report).unwrap_or_default()
}

#[test]
fn containers_see_only_their_paths_and_have_their_own_namespaces() {
    if !user_namespaces() {
        return;
    }
    let dir = outside_tmp();
    let base = fs::canonicalize(dir.path()).unwrap();
    let state = base.join("state");
    let other = base.join("other");
    fs::create_dir_all(&state).unwrap();
    fs::create_dir_all(&other).unwrap();
    let service = container_service(
        &format!(
            "r={s}/report
             echo pid=$$ >> $r
             echo root=$(ls / | tr '\\n' ' ') >> $r
             if test -e {o}; then echo other-visible >> $r; fi
             echo host=$(cat /proc/sys/kernel/hostname) >> $r
             echo interfaces=$(tail -n +3 /proc/net/dev | cut -d: -f1 | tr -d ' ') >> $r
             echo parent=$PPID >> $r
             grep '^Seccomp:' /proc/self/status >> $r
             if unshare -U true 2>/dev/null; then echo unshare-allowed >> $r; else echo unshare-refused >> $r; fi
             if touch /usr/forbidden 2>/dev/null; then echo usr-writable >> $r; fi
             echo hi > /tmp/private && echo tmp-ok >> $r
             grep -c '' /etc/passwd >> $r
             echo done >> $r
             sleep 30",
            s = state.display(),
            o = other.display()
        ),
        &state,
    );
    let manifest = v2(&[("svc", service)]);
    manifest.validate().unwrap();
    let mut sup = Supervisor::from_manifest(&manifest, dir.path().join("logs"))
        .unwrap()
        .with_config(fast());
    sup.start_all().into_result().unwrap();
    let report = wait_for_report(&state.join("report"));
    let pid = sup.snapshot()["svc"].pid.unwrap();
    sup.shutdown().unwrap();
    assert_not_running(pid);
    let log = fs::read_to_string(dir.path().join("logs/svc.log")).unwrap_or_default();
    assert!(report.contains("done"), "{report}\n{log}");
    // The service is PID 2, under the container's own PID 1.
    assert!(report.contains("pid=2\n"), "{report}");
    assert!(report.contains("parent=1\n"), "{report}");
    let root = report.lines().find(|l| l.starts_with("root=")).unwrap();
    let top = state.iter().nth(1).unwrap().to_string_lossy().into_owned();
    let mut expected: Vec<&str> = vec!["dev", "etc", "proc", "tmp", &top];
    for dir in ["usr", "bin", "lib", "lib64"] {
        if Path::new("/").join(dir).exists() {
            expected.push(dir);
        }
    }
    expected.sort();
    expected.dedup();
    assert_eq!(root.trim_end(), format!("root={}", expected.join(" ")));
    assert!(!report.contains("other-visible"), "{report}");
    assert!(report.contains("host=svc\n"), "{report}");
    assert!(report.contains("interfaces=lo\n"), "{report}");
    assert!(report.contains("Seccomp:\t2"), "{report}");
    assert!(report.contains("unshare-refused"), "{report}");
    assert!(!report.contains("usr-writable"), "{report}");
    assert!(report.contains("tmp-ok"), "{report}");
}

#[test]
fn a_container_exits_with_its_service_status() {
    if !user_namespaces() {
        return;
    }
    let dir = outside_tmp();
    let state = fs::canonicalize(dir.path()).unwrap().join("state");
    fs::create_dir_all(&state).unwrap();
    let mut service = container_service("sleep 0.2; exit 7", &state);
    service.restart_limit = 0;
    let mut sup = Supervisor::from_manifest(&v2(&[("svc", service)]), dir.path().join("logs"))
        .unwrap()
        .with_config(fast());
    sup.start_all().into_result().unwrap();
    tick_until(&mut sup, Duration::from_secs(5), |s| {
        s.snapshot()["svc"].failure.is_some()
    });
    let failure = sup.snapshot()["svc"].failure.clone().unwrap();
    assert!(failure.contains('7'), "{failure}");
}

#[test]
fn the_container_filter_refuses_what_it_lists() {
    let allowed: BTreeSet<String> = ["sethostname".to_string()].into();
    let filter = crate::container::seccomp_filter(&allowed).unwrap();
    for name in ruix_common::REFUSED_SYSTEM_CALLS {
        assert!(
            crate::container::system_call_number(name).is_some(),
            "{name}"
        );
    }
    // Every refused call but the allowed one is compared against.
    let compared: BTreeSet<u32> = filter
        .iter()
        .filter(|i| i.code == 0x15)
        .map(|i| i.k)
        .collect();
    assert!(compared.contains(&(libc::SYS_unshare as u32)));
    assert!(!compared.contains(&(libc::SYS_sethostname as u32)));
    // Install it in a child: personality is allowed, unshare refused.
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        unsafe {
            libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
            let program = libc::sock_fprog {
                len: filter.len() as u16,
                filter: filter.as_ptr() as *mut _,
            };
            if libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER as libc::c_ulong,
                &program as *const _ as libc::c_ulong,
                0,
                0,
            ) != 0
            {
                libc::_exit(10);
            }
            if libc::unshare(libc::CLONE_NEWUSER) == 0 || *libc::__errno_location() != libc::EPERM {
                libc::_exit(11);
            }
            if libc::getpid() <= 0 {
                libc::_exit(12);
            }
            libc::_exit(0);
        }
    }
    let mut status = 0;
    unsafe { libc::waitpid(pid, &mut status, 0) };
    assert!(libc::WIFEXITED(status), "{status}");
    assert_eq!(libc::WEXITSTATUS(status), 0);
}

#[test]
fn container_cgroups_get_their_limits() {
    let dir = tempfile::tempdir().unwrap();
    let mut container = ruix_common::ContainerSpec {
        memory_max: Some(64 << 20),
        pids_max: Some(32),
        ..Default::default()
    };
    let cgroup = crate::container::prepare_cgroup(dir.path(), "svc", &container).unwrap();
    assert_eq!(
        fs::read_to_string(cgroup.join("memory.max")).unwrap(),
        "67108864"
    );
    assert_eq!(fs::read_to_string(cgroup.join("pids.max")).unwrap(), "32");
    assert!(!cgroup.join("cpu.weight").exists());
    // A limit no longer declared is lifted.
    container.memory_max = None;
    crate::container::prepare_cgroup(dir.path(), "svc", &container).unwrap();
    assert_eq!(
        fs::read_to_string(cgroup.join("memory.max")).unwrap(),
        "max"
    );
    // Without cgroups, a container with limits does not start.
    let mut service = sh("sleep 30", &[], 0);
    service.isolated = true;
    service.container = Some(ruix_common::ContainerSpec {
        pids_max: Some(10),
        ..Default::default()
    });
    let mut sup = Supervisor::from_manifest(&v2(&[("svc", service)]), dir.path().join("logs"))
        .unwrap()
        .with_config(fast());
    let report = sup.start_all();
    assert!(report.failed[0].1.contains("cgroup v2"), "{report:?}");
}
