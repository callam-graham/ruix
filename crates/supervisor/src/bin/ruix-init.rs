use ruix_common::SystemManifest;
use ruix_supervisor::{
    Supervisor, children_changed, install_pid1_signal_handlers, reap_adopted_children,
    serve_control, shutdown_requested,
};
use std::{
    env, fs,
    path::{Component, Path, PathBuf},
    process::ExitCode,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

fn apply_static_files(manifest: &SystemManifest) -> Result<(), String> {
    for (path, contents) in &manifest.static_files {
        let relative = Path::new(
            path.strip_prefix('/')
                .ok_or_else(|| format!("static configuration path is not absolute: {path}"))?,
        );
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(format!("unsafe static configuration path: {path}"));
        }
        let target = Path::new("/").join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                format!("create configuration parent {}: {error}", parent.display())
            })?;
        }
        fs::write(&target, contents)
            .map_err(|error| format!("write configuration {}: {error}", target.display()))?;
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let manifest_path = args
        .next()
        .ok_or("usage: ruix-init MANIFEST [--socket PATH] [--logs DIR]")?;
    let mut socket = PathBuf::from("/run/ruix/ctl.sock");
    let mut logs = PathBuf::from("/var/log/ruix");
    while let Some(arg) = args.next() {
        let value = args.next().ok_or("missing option value")?;
        match arg.to_str() {
            Some("--socket") => socket = value.into(),
            Some("--logs") => logs = value.into(),
            _ => return Err(format!("unknown option {:?}", arg)),
        }
    }
    let bytes = fs::read(&manifest_path).map_err(|e| format!("read manifest: {e}"))?;
    let manifest: SystemManifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("decode manifest JSON: {e}"))?;
    manifest
        .validate()
        .map_err(|e| format!("invalid manifest: {e}"))?;
    apply_static_files(&manifest)?;
    eprintln!(
        "ruix-init: PID 1 loaded manifest {}",
        PathBuf::from(&manifest_path).display()
    );
    install_pid1_signal_handlers().map_err(|e| format!("install PID 1 signals: {e}"))?;

    let supervisor = Arc::new(Mutex::new(
        Supervisor::from_manifest(&manifest, logs).map_err(|e| e.to_string())?,
    ));
    {
        let mut guard = supervisor.lock().map_err(|_| "supervisor lock poisoned")?;
        if let Err(error) = guard.start_all() {
            let _ = guard.shutdown();
            return Err(format!("start services: {error}"));
        }
    }
    eprintln!(
        "ruix-init: services started; control socket {}",
        socket.display()
    );
    if let Some(parent) = std::path::Path::new(&socket).parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create socket directory: {e}"))?;
    }
    let socket_path = socket.clone();
    let control_supervisor = supervisor.clone();
    thread::Builder::new()
        .name("ruix-control".into())
        .spawn(move || {
            if let Err(error) = serve_control(socket_path, control_supervisor) {
                eprintln!("ruix-init: control socket stopped: {error}");
            }
        })
        .map_err(|e| format!("start control socket: {e}"))?;

    while !shutdown_requested() {
        thread::sleep(Duration::from_millis(20));
        if children_changed() {
            supervisor
                .lock()
                .map_err(|_| "supervisor lock poisoned")?
                .reap_children()
                .map_err(|e| e.to_string())?;
        }
        // Managed service handles must consume their own statuses first;
        // then PID 1 drains any adopted grandchildren and records each PID.
        for pid in reap_adopted_children().map_err(|e| format!("reap adopted children: {e}"))? {
            eprintln!("ruix-init: reaped adopted child {pid}");
        }
    }
    supervisor
        .lock()
        .map_err(|_| "supervisor lock poisoned")?
        .shutdown()
        .map_err(|e| format!("shutdown services: {e}"))?;
    let _ = fs::remove_file(socket);
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ruix-init: {error}");
            ExitCode::FAILURE
        }
    }
}
