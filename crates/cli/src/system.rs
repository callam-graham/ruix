//! Live system operations (roadmap Phase 11).
//!
//! On a ruix machine `/ruix` is a store (`ruix image` writes one), `/sbin/ruix`
//! is this program and `ruix-init` serves its control socket. Then:
//!
//! - `ruix system switch <generation>` activates a retained generation in
//!   place: it writes the generation's root view under
//!   `/ruix/generations/<id>`, installs its `/etc` files as the initramfs
//!   does at boot, points `/ruix/current` at it and asks `ruix-init` to
//!   `reload` the manifest, which replaces only the changed services. If a
//!   service fails to start, `ruix-init` restores the previous services and
//!   this command restores the previous `/etc` and `/ruix/current`, so the
//!   old generation keeps running. On success the boot loader's default
//!   becomes the new generation (Syslinux on the boot partition). Kernel
//!   changes still need `ruix image` and a reboot.
//! - `ruix store missing` lists the store paths (from stdin) the machine
//!   lacks and cannot substitute itself.
//! - `ruix system receive` reads a deployment from stdin (a tar: the
//!   manifest, its package roots, the closure, and the missing objects as
//!   substitutes signed by the deploying machine), adds the objects with
//!   the same checks as substitution, trusting `/etc/ruix/authorized-keys`
//!   and `/etc/ruix/substitutes`, creates the generation and (with
//!   `--switch`) switches to it.
//! - `ruix deploy <generation> --target <user@host>` does all of that over
//!   SSH from the machine that built the generation, as `guix deploy`.

use crate::image;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const DEFAULT_STORE: &str = "/ruix";
const DEFAULT_SOCKET: &str = "/run/ruix/ctl.sock";
const AUTHORIZED_KEYS: &str = "/etc/ruix/authorized-keys";
const SYSTEM_SUBSTITUTES: &str = "/etc/ruix/substitutes";

fn open_store(opts: &BTreeMap<String, String>) -> Result<ruix_store::Store, String> {
    let path = opts
        .get("--store")
        .map(String::as_str)
        .unwrap_or(DEFAULT_STORE);
    ruix_store::Store::open(path).map_err(|e| format!("open store {path}: {e}"))
}

/// Install the root view of generation `id` (already written under
/// `<root>/ruix/generations/<id>`) as the current one, as the initramfs
/// does at boot: remove the `/etc` files the previous generation managed,
/// copy the view's `etc/`, record its managed files and point
/// `/ruix/current` at it.
pub fn install_view(root: &Path, id: &str) -> Result<(), String> {
    let view = root.join("ruix/generations").join(id);
    if !view.join("etc").is_dir() {
        return Err(format!("generation {id} has no root view"));
    }
    let managed = root.join("etc/ruix/managed-files");
    if let Ok(list) = fs::read_to_string(&managed) {
        for path in list.lines() {
            if let Some(rel) = path.strip_prefix("/etc/")
                && !rel.split('/').any(|c| c == ".." || c.is_empty())
            {
                let _ = fs::remove_file(root.join("etc").join(rel));
            }
        }
    }
    image::copy_tree(&view.join("etc"), &root.join("etc"))?;
    fs::copy(view.join("managed-files"), &managed)
        .map_err(|e| format!("install managed-files: {e}"))?;
    let tmp = root.join("ruix/.current.tmp");
    let _ = fs::remove_file(&tmp);
    std::os::unix::fs::symlink(format!("generations/{id}"), &tmp)
        .and_then(|_| fs::rename(&tmp, root.join("ruix/current")))
        .map_err(|e| format!("point /ruix/current at {id}: {e}"))?;
    unsafe { libc::sync() };
    Ok(())
}

/// The generation `/ruix/current` points at.
pub fn current_generation(root: &Path) -> Option<String> {
    fs::read_link(root.join("ruix/current"))
        .ok()?
        .file_name()?
        .to_str()
        .map(str::to_owned)
}

/// Create missing account homes, owned by their account.
fn create_homes(root: &Path, homes: &BTreeMap<String, (u32, u32)>) -> Result<(), String> {
    for (home, (uid, gid)) in homes {
        let dir = root.join(home.trim_start_matches('/'));
        if dir.exists() {
            continue;
        }
        fs::create_dir_all(&dir).map_err(|e| format!("create home {home}: {e}"))?;
        let mode = if *uid == 0 { 0o700 } else { 0o755 };
        fs::set_permissions(&dir, fs::Permissions::from_mode(mode))
            .map_err(|e| format!("chmod home {home}: {e}"))?;
        if unsafe { libc::geteuid() } == 0 {
            std::os::unix::fs::chown(&dir, Some(*uid), Some(*gid))
                .map_err(|e| format!("chown home {home}: {e}"))?;
        }
    }
    Ok(())
}

/// The boot partition: the first partition of the disk holding `/`.
fn boot_device() -> Result<String, String> {
    let info = fs::read_to_string("/proc/self/mountinfo").map_err(|e| e.to_string())?;
    let source = info
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let dash = fields.iter().position(|f| *f == "-")?;
            (fields.get(4) == Some(&"/")).then(|| fields.get(dash + 2).map(|s| s.to_string()))?
        })
        .next_back()
        .ok_or("cannot find the root file system's device")?;
    let disk = source.trim_end_matches(|c: char| c.is_ascii_digit());
    if disk == source || !disk.starts_with("/dev/") {
        return Err(format!(
            "the root file system is not on a partition: {source}"
        ));
    }
    Ok(format!("{disk}1"))
}

/// Make generation `id` the boot loader's default: add its Syslinux entry
/// if missing and set `DEFAULT`, on the mounted boot partition.
fn set_boot_default(id: &str) -> Result<(), String> {
    let device = boot_device()?;
    let mount = tempfile::Builder::new()
        .prefix("ruix-boot-")
        .tempdir_in("/run")
        .map_err(|e| e.to_string())?;
    let c = |p: &str| std::ffi::CString::new(p).unwrap();
    let target = mount.path().to_string_lossy().into_owned();
    let rc = unsafe {
        libc::mount(
            c(&device).as_ptr(),
            c(&target).as_ptr(),
            c("vfat").as_ptr(),
            0,
            std::ptr::null(),
        )
    };
    if rc != 0 {
        return Err(format!(
            "mount boot partition {device}: {}",
            std::io::Error::last_os_error()
        ));
    }
    let result = (|| {
        let config = mount.path().join("syslinux.cfg");
        let mut contents =
            fs::read_to_string(&config).map_err(|e| format!("read syslinux.cfg: {e}"))?;
        if !contents.lines().any(|l| l == format!("LABEL {id}")) {
            if !contents.ends_with('\n') {
                contents.push('\n');
            }
            contents.push_str(&image::label_entry(id));
        }
        let updated = image::select_in_config(&contents, id)?;
        let tmp = mount.path().join("syslinux.new");
        fs::write(&tmp, updated).map_err(|e| format!("write syslinux.cfg: {e}"))?;
        fs::rename(&tmp, &config).map_err(|e| format!("replace syslinux.cfg: {e}"))?;
        unsafe { libc::sync() };
        Ok(())
    })();
    unsafe { libc::umount(c(&target).as_ptr()) };
    result
}

fn reload(socket: &str) -> Result<String, String> {
    let response = ruix_supervisor::control(socket, "reload /etc/ruix/system.json")
        .map_err(|e| format!("ask ruix-init to reload ({socket}): {e}"))?;
    match response.strip_prefix("error: ") {
        Some(reason) => Err(reason.trim().to_owned()),
        None => Ok(response.trim().to_owned()),
    }
}

/// Switch the running system to generation `id` of `store`.
fn switch_to(
    store: &ruix_store::Store,
    id: &str,
    root: &Path,
    socket: Option<&str>,
    bootloader: bool,
) -> Result<String, String> {
    let generation = image::load_generation(store, id)?;
    let previous =
        current_generation(root).ok_or("no current generation: /ruix/current is missing")?;
    let views = root.join("ruix/generations");
    let view = views.join(&generation.id);
    if view.exists() && previous != generation.id {
        image::make_writable(&view);
        fs::remove_dir_all(&view).map_err(|e| format!("replace view {}: {e}", view.display()))?;
    }
    if !view.exists() {
        let stage = views.join(format!(".{}.tmp", generation.id));
        let _ = fs::remove_dir_all(&stage);
        fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
        let (_, homes) = image::write_view(store, &generation, &stage)?;
        fs::rename(stage.join(&generation.id), &view).map_err(|e| e.to_string())?;
        let _ = fs::remove_dir_all(&stage);
        create_homes(root, &homes)?;
    }
    install_view(root, &generation.id)?;
    let services = match socket.map(reload).transpose() {
        Ok(report) => report.unwrap_or_else(|| "services not reloaded".into()),
        Err(reason) => {
            // ruix-init has restored the previous services; restore the
            // previous /etc and /ruix/current, then its static files.
            install_view(root, &previous).map_err(|e| {
                format!("activation failed ({reason}); restoring {previous} also failed: {e}")
            })?;
            if let Some(socket) = socket
                && let Err(e) = reload(socket)
            {
                eprintln!("ruix: reloading {previous} after the failure: {e}");
            }
            return Err(format!(
                "activation of {} failed: {reason}; generation {previous} is still running",
                generation.id
            ));
        }
    };
    if bootloader {
        set_boot_default(&generation.id)?;
    }
    Ok(format!(
        "switched from {previous} to {} ({services})",
        generation.id
    ))
}

/// `ruix system switch <generation> [--store DIR] [--root DIR] [--socket
/// PATH] [--no-bootloader] [--no-reload]`.
pub fn switch(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = crate::take_flags(rest, &["--no-bootloader", "--no-reload"])?;
    let (pos, opts) = crate::options(&rest, &["--store", "--root", "--socket"])?;
    let [id] = pos.as_slice() else {
        return Err(crate::usage().into());
    };
    let store = open_store(&opts)?;
    let root = PathBuf::from(opts.get("--root").map(String::as_str).unwrap_or("/"));
    let socket = (!flags.contains("--no-reload")).then(|| {
        opts.get("--socket")
            .cloned()
            .unwrap_or(DEFAULT_SOCKET.into())
    });
    let message = switch_to(
        &store,
        id,
        &root,
        socket.as_deref(),
        !flags.contains("--no-bootloader"),
    )?;
    println!("{message}");
    Ok(())
}

/// The substitutes a machine trusts for received and missing paths:
/// `--substitutes` (default `/etc/ruix/substitutes`, if present), plus
/// `extra_urls` trusted with `--authorized-keys` (default
/// `/etc/ruix/authorized-keys`).
fn system_substituter(
    opts: &BTreeMap<String, String>,
    extra_urls: &[String],
) -> Result<Option<ruix_store::Substituter>, String> {
    let mut urls = Vec::new();
    let mut keys = String::new();
    let config = opts.get("--substitutes").cloned().or_else(|| {
        Path::new(SYSTEM_SUBSTITUTES)
            .exists()
            .then(|| SYSTEM_SUBSTITUTES.into())
    });
    if let Some(file) = config {
        let (u, k) = crate::channels::read_substitutes(Path::new(&file))?;
        urls.extend(u);
        keys.push_str(&k);
    }
    if !extra_urls.is_empty() {
        let file = opts
            .get("--authorized-keys")
            .map(String::as_str)
            .unwrap_or(AUTHORIZED_KEYS);
        let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        keys.push_str(&text);
        keys.push('\n');
        urls.extend(extra_urls.iter().cloned());
    }
    if urls.is_empty() {
        return Ok(None);
    }
    let trusted = ruix_store::Substituter::parse_trusted_keys(&keys).map_err(|e| e.to_string())?;
    ruix_store::Substituter::new(urls, trusted)
        .map(Some)
        .map_err(|e| e.to_string())
}

/// `ruix store missing [--store DIR] [--substitutes FILE]`: of the store
/// paths on stdin, print those this store lacks and cannot substitute.
pub fn missing(rest: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(rest, &["--store", "--substitutes"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let path = opts
        .get("--store")
        .map(String::as_str)
        .unwrap_or(DEFAULT_STORE);
    let store =
        ruix_store::Store::open_read_only(path).map_err(|e| format!("open store {path}: {e}"))?;
    let paths: Vec<String> = std::io::stdin()
        .lock()
        .lines()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|l| !l.is_empty())
        .collect();
    let substituter = system_substituter(&opts, &[])?;
    for path in store.missing(&paths).map_err(|e| e.to_string())? {
        if substituter.as_ref().is_some_and(|s| s.has(&path)) {
            continue;
        }
        println!("{path}");
    }
    Ok(())
}

/// `ruix system receive [--store DIR] [--switch] [--authorized-keys FILE]
/// [--substitutes FILE] [--root DIR] [--socket PATH] [--no-bootloader]`.
pub fn receive(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = crate::take_flags(rest, &["--switch", "--no-bootloader", "--no-reload"])?;
    let (pos, opts) = crate::options(
        &rest,
        &[
            "--store",
            "--authorized-keys",
            "--substitutes",
            "--root",
            "--socket",
        ],
    )?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let mut store = open_store(&opts)?;
    let dir = tempfile::Builder::new()
        .prefix("receive-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let incoming = dir.path().join("deployment.tar");
    let mut file = fs::File::create(&incoming).map_err(|e| e.to_string())?;
    std::io::copy(&mut std::io::stdin().lock(), &mut file).map_err(|e| e.to_string())?;
    drop(file);
    let unpacked = dir.path().join("deployment");
    ruix_store::unpack_archive(&incoming, &unpacked, ruix_store::ArchiveFormat::Tar)
        .map_err(|e| format!("unpack the deployment: {e}"))?;
    let read_json = |name: &str| -> Result<serde_json::Value, String> {
        serde_json::from_slice(&fs::read(unpacked.join(name)).map_err(|e| format!("{name}: {e}"))?)
            .map_err(|e| format!("{name}: {e}"))
    };
    let manifest: ruix_common::SystemManifest =
        serde_json::from_value(read_json("system.json")?).map_err(|e| e.to_string())?;
    let roots: BTreeMap<String, String> =
        serde_json::from_value(read_json("roots.json")?).map_err(|e| e.to_string())?;
    let closure: Vec<String> =
        serde_json::from_value(read_json("closure.json")?).map_err(|e| e.to_string())?;
    let sent = format!("file://{}", unpacked.join("substitutes").display());
    let substituter =
        system_substituter(&opts, &[sent])?.ok_or("no substitutes to receive from")?;
    let added = store
        .add_paths(&closure, &substituter)
        .map_err(|e| format!("add the deployment's store paths: {e}"))?;
    let generation = store
        .create_generation_with_roots(&manifest, &roots)
        .map_err(|e| format!("create the generation: {e}"))?;
    eprintln!(
        "ruix: received {} store path(s); generation {}",
        added.len(),
        generation.id
    );
    if flags.contains("--switch") {
        let root = PathBuf::from(opts.get("--root").map(String::as_str).unwrap_or("/"));
        let socket = (!flags.contains("--no-reload")).then(|| {
            opts.get("--socket")
                .cloned()
                .unwrap_or(DEFAULT_SOCKET.into())
        });
        let message = switch_to(
            &store,
            &generation.id,
            &root,
            socket.as_deref(),
            !flags.contains("--no-bootloader"),
        )?;
        println!("{message}");
    } else {
        println!("{}", generation.id);
    }
    Ok(())
}

/// `ruix deploy <generation> --target <user@host> --secret-key <file>
/// [--port N] [--identity FILE] [--ssh-option OPT]... [--store DIR]
/// [--remote-ruix PATH] [--no-switch]`.
pub fn deploy(rest: &[String]) -> Result<(), String> {
    let mut own = Vec::new();
    let mut ssh_options = Vec::new();
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        if arg == "--ssh-option" {
            ssh_options.push(it.next().ok_or("--ssh-option needs a value")?.clone());
        } else {
            own.push(arg.clone());
        }
    }
    let (own, flags) = crate::take_flags(&own, &["--no-switch"])?;
    let (pos, opts) = crate::options(
        &own,
        &[
            "--target",
            "--secret-key",
            "--port",
            "--identity",
            "--store",
            "--remote-ruix",
        ],
    )?;
    let [id] = pos.as_slice() else {
        return Err(crate::usage().into());
    };
    let target = opts
        .get("--target")
        .ok_or("deploy needs --target <user@host>")?;
    let key_file = opts
        .get("--secret-key")
        .ok_or("deploy needs --secret-key <file>")?;
    let key = ruix_substitute::keys::SecretKey::parse(
        &fs::read_to_string(key_file).map_err(|e| format!("{key_file}: {e}"))?,
    )
    .map_err(|e| format!("{key_file}: {e}"))?;
    let store_path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
    let store = ruix_store::Store::open_read_only(store_path)
        .map_err(|e| format!("open store {store_path}: {e}"))?;
    let generation = image::load_generation(&store, id)?;
    let roots: BTreeMap<String, String> = generation
        .manifest
        .packages
        .iter()
        .cloned()
        .zip(generation.references.iter().cloned())
        .collect();
    let closure = store
        .closure(&generation.references)
        .map_err(|e| format!("closure of {id}: {e}"))?;
    let remote_ruix = opts
        .get("--remote-ruix")
        .map(String::as_str)
        .unwrap_or("ruix");
    let ssh = |remote: &[&str]| {
        let mut cmd = Command::new("ssh");
        cmd.args(["-o", "BatchMode=yes"]);
        for option in &ssh_options {
            cmd.args(["-o", option]);
        }
        if let Some(port) = opts.get("--port") {
            cmd.args(["-p", port]);
        }
        if let Some(identity) = opts.get("--identity") {
            cmd.args(["-i", identity]);
        }
        cmd.arg(target).arg("--").arg(remote_ruix).args(remote);
        cmd
    };

    // 1. What the target lacks and cannot substitute itself.
    let mut query = ssh(&["store", "missing"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("run ssh: {e}"))?;
    {
        let mut stdin = query.stdin.take().unwrap();
        for path in &closure {
            writeln!(stdin, "{path}").map_err(|e| format!("ssh: {e}"))?;
        }
    }
    let mut answer = String::new();
    query
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut answer)
        .map_err(|e| format!("ssh: {e}"))?;
    if !query.wait().map_err(|e| e.to_string())?.success() {
        return Err(format!("ssh {target}: ruix store missing failed"));
    }
    let missing: Vec<String> = answer.lines().map(str::to_owned).collect();
    eprintln!(
        "ruix: deploy {}: {} of {} store path(s) to send",
        generation.id,
        missing.len(),
        closure.len()
    );

    // 2. The deployment: manifest, roots, closure and signed archives.
    let dir = tempfile::Builder::new()
        .prefix("ruix-deploy-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let substitutes = dir.path().join("substitutes");
    store
        .publish_paths(
            &missing,
            &key,
            &substitutes,
            ruix_substitute::pack::DEFAULT_PART_SIZE,
        )
        .map_err(|e| format!("pack the deployment: {e}"))?;
    let mut remote = vec!["system", "receive"];
    if !flags.contains("--no-switch") {
        remote.push("--switch");
    }
    let mut child = ssh(&remote)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("run ssh: {e}"))?;
    {
        let stdin = child.stdin.take().unwrap();
        let mut tar = tar::Builder::new(std::io::BufWriter::new(stdin));
        let mut add = |name: &str, bytes: &[u8]| -> Result<(), String> {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(1);
            tar.append_data(&mut header, name, bytes)
                .map_err(|e| e.to_string())
        };
        add("system.json", &generation.manifest_bytes)?;
        add("roots.json", &serde_json::to_vec(&roots).unwrap())?;
        add("closure.json", &serde_json::to_vec(&closure).unwrap())?;
        fs::create_dir_all(&substitutes).map_err(|e| e.to_string())?;
        tar.append_dir_all("substitutes", &substitutes)
            .map_err(|e| format!("send the deployment: {e}"))?;
        tar.into_inner()
            .map_err(|e| format!("send the deployment: {e}"))?
            .flush()
            .map_err(|e| format!("send the deployment: {e}"))?;
    }
    if !child.wait().map_err(|e| e.to_string())?.success() {
        return Err(format!("deploy to {target} failed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installing_a_view_replaces_the_managed_etc_files() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        for (id, files) in [("a", &["passwd", "only-a"][..]), ("b", &["passwd"][..])] {
            let view = r.join("ruix/generations").join(id);
            fs::create_dir_all(view.join("etc/ruix")).unwrap();
            let mut managed = String::new();
            for f in files {
                fs::write(view.join("etc").join(f), format!("{id}\n")).unwrap();
                managed.push_str(&format!("/etc/{f}\n"));
            }
            fs::write(view.join("managed-files"), managed).unwrap();
        }
        fs::create_dir_all(r.join("etc/ruix")).unwrap();
        fs::write(r.join("etc/hostkey"), "kept\n").unwrap();
        install_view(r, "a").unwrap();
        assert_eq!(fs::read_to_string(r.join("etc/only-a")).unwrap(), "a\n");
        assert_eq!(current_generation(r).as_deref(), Some("a"));
        install_view(r, "b").unwrap();
        assert!(!r.join("etc/only-a").exists(), "a's managed file removed");
        assert_eq!(fs::read_to_string(r.join("etc/passwd")).unwrap(), "b\n");
        assert_eq!(fs::read_to_string(r.join("etc/hostkey")).unwrap(), "kept\n");
        assert_eq!(current_generation(r).as_deref(), Some("b"));
        assert!(install_view(r, "missing").is_err());
    }
}
