//! Live system operations (roadmap Phase 11).
//!
//! On a ruix machine `/ruix` is a store (`ruix image` writes one), `/sbin/ruix`
//! is this program and `steelman` serves its control socket. Then:
//!
//! - `ruix system switch <generation>` activates a retained generation in
//!   place: it writes the generation's root view under
//!   `/ruix/generations/<id>`, installs its `/etc` files as the initramfs
//!   does at boot, points `/ruix/current` at it and asks `steelman` to
//!   `reload` the manifest, which replaces only the changed services. If a
//!   service fails to start, `steelman` restores the previous services and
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

fn store_path(opts: &BTreeMap<String, String>) -> &str {
    opts.get("--store")
        .map(String::as_str)
        .unwrap_or(DEFAULT_STORE)
}

/// Install the root view of generation `id` (already written under
/// `<root>/ruix/generations/<id>`) as the current one, as the initramfs
/// does at boot: remove the `/etc` files the previous generation managed,
/// copy the view's `etc/` (keeping the password hashes of the old
/// `/etc/shadow`), record its managed files and point `/ruix/current` at
/// it.
pub fn install_view(root: &Path, id: &str) -> Result<(), String> {
    let view = root.join("ruix/generations").join(id);
    if !view.join("etc").is_dir() {
        return Err(format!("generation {id} has no root view"));
    }
    let managed = root.join("etc/ruix/managed-files");
    let old_shadow = fs::read_to_string(root.join("etc/shadow")).ok();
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
    // Passwords set with passwd are kept, as the initramfs keeps them.
    if let Some(old) = old_shadow {
        let path = root.join("etc/shadow");
        let new = fs::read_to_string(&path).map_err(|e| format!("read /etc/shadow: {e}"))?;
        fs::write(&path, ruix_common::keep_passwords(&old, &new))
            .and_then(|_| fs::set_permissions(&path, fs::Permissions::from_mode(0o600)))
            .map_err(|e| format!("write /etc/shadow: {e}"))?;
    }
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

/// Run `f` on the mounted boot partition (the first partition of the disk
/// holding `/`).
fn with_boot_partition<T>(f: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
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
    let result = f(mount.path());
    unsafe { libc::sync() };
    unsafe { libc::umount(c(&target).as_ptr()) };
    result
}

/// Replace `syslinux.cfg` on the boot partition `dir` atomically, and
/// GRUB's `grub/grub.cfg` from it when the partition also boots on UEFI.
fn write_boot_config(dir: &Path, contents: &str) -> Result<(), String> {
    if dir.join("EFI/BOOT/BOOTX64.EFI").exists() {
        let grub = image::grub_config(contents)?;
        fs::create_dir_all(dir.join("grub")).map_err(|e| format!("create grub: {e}"))?;
        let tmp = dir.join("grub/grub.new");
        fs::write(&tmp, grub).map_err(|e| format!("write grub.cfg: {e}"))?;
        fs::rename(&tmp, dir.join("grub/grub.cfg"))
            .map_err(|e| format!("replace grub.cfg: {e}"))?;
    }
    let tmp = dir.join("syslinux.new");
    fs::write(&tmp, contents).map_err(|e| format!("write syslinux.cfg: {e}"))?;
    fs::rename(&tmp, dir.join("syslinux.cfg")).map_err(|e| format!("replace syslinux.cfg: {e}"))
}

/// Make generation `id` the boot loader's default: add its Syslinux entry
/// if missing and set `DEFAULT`, on the boot partition mounted at `dir`.
fn set_boot_default(
    dir: &Path,
    id: &str,
    kernel: Option<&Path>,
    microcode: Option<&image::MicrocodeArchive>,
    arguments: &[String],
) -> Result<(), String> {
    let config = dir.join("syslinux.cfg");
    let mut contents =
        fs::read_to_string(&config).map_err(|e| format!("read syslinux.cfg: {e}"))?;
    if !contents.lines().any(|l| l == format!("LABEL {id}")) {
        // The generation's own kernel, or the image's.
        let file = match kernel {
            Some(source) => {
                let name = image::kernel_file_name(id);
                install_boot_file(dir, &name, |tmp| fs::copy(source, tmp).map(|_| ()))?;
                name
            }
            None => "vmlinuz".into(),
        };
        if let Some(archive) = microcode {
            install_boot_file(dir, &archive.name, |tmp| fs::write(tmp, &archive.data))?;
        }
        if !contents.ends_with('\n') {
            contents.push('\n');
        }
        contents.push_str(&image::label_entry(
            id,
            &file,
            microcode.map(|archive| archive.name.as_str()),
            arguments,
        ));
    }
    write_boot_config(dir, &image::select_in_config(&contents, id)?)
}

/// Write the boot partition's file `name` unless it is there, in one step;
/// a failure (a full partition) leaves nothing behind.
fn install_boot_file(
    dir: &Path,
    name: &str,
    write: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let target = dir.join(name);
    if target.exists() {
        return Ok(());
    }
    let tmp = dir.join(format!("{name}.new"));
    write(&tmp)
        .and_then(|_| fs::rename(&tmp, &target))
        .map_err(|e| {
            let _ = fs::remove_file(&tmp);
            let hint = if e.kind() == std::io::ErrorKind::StorageFull {
                " (free space with `ruix system delete-generations`)"
            } else {
                ""
            };
            format!("write {name} to the boot partition: {e}{hint}")
        })
}

/// `syslinux.cfg` without the entries of `deleted`, its `DEFAULT` moved
/// to `fallback` if it named one of them; and the files ruix installed
/// for generations (kernels, microcode) that no remaining entry uses.
pub(crate) fn prune_boot_config(
    contents: &str,
    deleted: &[String],
    fallback: &str,
) -> (String, Vec<String>) {
    let mut kept = String::new();
    let mut skipping = false;
    let mut used = std::collections::BTreeSet::new();
    let mut all = std::collections::BTreeSet::new();
    for line in contents.lines() {
        if let Some(label) = line.strip_prefix("LABEL ") {
            skipping = deleted.iter().any(|d| d == label);
        } else if !line.starts_with(' ') && !line.starts_with('\t') {
            skipping = false;
        }
        let files = match line.trim().split_once(' ') {
            Some(("LINUX" | "INITRD", files)) => files,
            _ => "",
        };
        for file in files.split(',').filter_map(|f| f.trim().strip_prefix('/')) {
            if (file.starts_with("vmlinuz-") || file.starts_with("microcode-"))
                && !file.contains('/')
            {
                all.insert(file.to_owned());
                if !skipping {
                    used.insert(file.to_owned());
                }
            }
        }
        if skipping {
            continue;
        }
        match line.strip_prefix("DEFAULT ") {
            Some(label) if deleted.iter().any(|d| d == label) => {
                kept.push_str(&format!("DEFAULT {fallback}\n"))
            }
            _ => {
                kept.push_str(line);
                kept.push('\n');
            }
        }
    }
    (kept, all.difference(&used).cloned().collect())
}

fn reload(socket: &str) -> Result<String, String> {
    let response = ruix_supervisor::control(socket, "reload /etc/ruix/system.json")
        .map_err(|e| format!("ask steelman to reload ({socket}): {e}"))?;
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
    allow_downgrades: bool,
) -> Result<String, String> {
    let generation = image::load_generation(store, id)?;
    if !allow_downgrades
        && let Ok(bytes) = fs::read(root.join("etc/ruix/system.json"))
        && let Ok(current) = serde_json::from_slice::<ruix_common::SystemManifest>(&bytes)
    {
        check_downgrade(&current, &generation.manifest)?;
    }
    // Checked before anything changes: a generation's own kernel and
    // microcode.
    let kernel = generation
        .manifest
        .provenance
        .get("kernel")
        .map(|k| image::resolve_store_file(store, k))
        .transpose()?;
    let microcode = if bootloader {
        image::microcode_archive(store, &generation.manifest)?
    } else {
        None
    };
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
            // steelman has restored the previous services; restore the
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
        with_boot_partition(|dir| {
            set_boot_default(
                dir,
                &generation.id,
                kernel.as_deref(),
                microcode.as_ref(),
                &generation.manifest.kernel_arguments,
            )
        })?;
    }
    Ok(format!(
        "switched from {previous} to {} ({services})",
        generation.id
    ))
}

/// `ruix system switch <generation> [--store DIR] [--root DIR] [--socket
/// PATH] [--no-bootloader] [--no-reload]`.
pub fn switch(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = crate::take_flags(
        rest,
        &["--no-bootloader", "--no-reload", "--allow-downgrades"],
    )?;
    let (pos, opts) = crate::options(&rest, &["--store", "--root", "--socket"])?;
    let [id] = pos.as_slice() else {
        return Err(crate::usage().into());
    };
    // Switching only reads the store.
    let path = store_path(&opts);
    let store =
        ruix_store::Store::open_read_only(path).map_err(|e| format!("open store {path}: {e}"))?;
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
        flags.contains("--allow-downgrades"),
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
    let (rest, flags) = crate::take_flags(
        rest,
        &[
            "--switch",
            "--no-bootloader",
            "--no-reload",
            "--allow-downgrades",
        ],
    )?;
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
    let daemon = crate::store_daemon(store_path(&opts));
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
    let (added, generation_id) = match &daemon {
        // The daemon's account owns the store: it adds the paths itself,
        // reading the deployment from a directory handed to it.
        Some(client) => {
            let owner = client.request(serde_json::json!({"op": "info"}))?["owner"]
                .as_u64()
                .ok_or("daemon: no store owner")? as u32;
            let substitutes = unpacked.join("substitutes");
            hand_over(dir.path(), owner)?;
            let keys = system_trusted_keys(&opts)?;
            let response = client.request(serde_json::json!({
                "op": "import",
                "dir": substitutes,
                "keys": keys,
                "closure": closure,
                "manifest": manifest,
                "roots": roots,
            }))?;
            (
                response["added"].as_u64().unwrap_or(0) as usize,
                response["id"].as_str().unwrap_or_default().to_owned(),
            )
        }
        None => {
            let mut store = open_store(&opts)?;
            let sent = format!("file://{}", unpacked.join("substitutes").display());
            let substituter =
                system_substituter(&opts, &[sent])?.ok_or("no substitutes to receive from")?;
            let added = store
                .add_paths(&closure, &substituter)
                .map_err(|e| format!("add the deployment's store paths: {e}"))?;
            let generation = store
                .create_generation_with_roots(&manifest, &roots)
                .map_err(|e| format!("create the generation: {e}"))?;
            (added.len(), generation.id)
        }
    };
    eprintln!("ruix: received {added} store path(s); generation {generation_id}");
    if flags.contains("--switch") {
        let root = PathBuf::from(opts.get("--root").map(String::as_str).unwrap_or("/"));
        let socket = (!flags.contains("--no-reload")).then(|| {
            opts.get("--socket")
                .cloned()
                .unwrap_or(DEFAULT_SOCKET.into())
        });
        let path = store_path(&opts);
        let store = ruix_store::Store::open_read_only(path)
            .map_err(|e| format!("open store {path}: {e}"))?;
        let message = switch_to(
            &store,
            &generation_id,
            &root,
            socket.as_deref(),
            !flags.contains("--no-bootloader"),
            flags.contains("--allow-downgrades"),
        )?;
        println!("{message}");
    } else {
        println!("{generation_id}");
    }
    Ok(())
}

/// The keys a received deployment may be signed with: the system's
/// substitute keys and the authorized deployment keys.
fn system_trusted_keys(opts: &BTreeMap<String, String>) -> Result<String, String> {
    let mut keys = String::new();
    let config = opts.get("--substitutes").cloned().or_else(|| {
        Path::new(SYSTEM_SUBSTITUTES)
            .exists()
            .then(|| SYSTEM_SUBSTITUTES.into())
    });
    if let Some(file) = config {
        keys.push_str(&crate::channels::read_substitutes(Path::new(&file))?.1);
        keys.push('\n');
    }
    let file = opts
        .get("--authorized-keys")
        .map(String::as_str)
        .unwrap_or(AUTHORIZED_KEYS);
    keys.push_str(&fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?);
    Ok(keys)
}

/// Give the tree at `dir` to `uid`, so the daemon's account can read it.
fn hand_over(dir: &Path, uid: u32) -> Result<(), String> {
    fn walk(path: &Path, uid: u32) -> std::io::Result<()> {
        std::os::unix::fs::lchown(path, Some(uid), None)?;
        if fs::symlink_metadata(path)?.is_dir() {
            for entry in fs::read_dir(path)? {
                walk(&entry?.path(), uid)?;
            }
        }
        Ok(())
    }
    walk(dir, uid).map_err(|e| format!("hand {} to the daemon: {e}", dir.display()))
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
    let (own, flags) = crate::take_flags(&own, &["--no-switch", "--allow-downgrades"])?;
    let (pos, opts) = crate::options(
        &own,
        &[
            "--target",
            "--secret-key",
            "--port",
            "--identity",
            "--store",
            "--remote-ruix",
            "--secrets",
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

    // 0. No downgrade of the running system's channels (checked here,
    // where the channels' repositories are).
    if !flags.contains("--allow-downgrades") {
        let output = ssh(&["system", "manifest"])
            .stdout(Stdio::piped())
            .output()
            .map_err(|e| format!("run ssh: {e}"))?;
        match serde_json::from_slice::<ruix_common::SystemManifest>(&output.stdout) {
            Ok(current) => check_downgrade(&current, &generation.manifest)?,
            Err(_) => eprintln!(
                "ruix: deploy: cannot read the target's system; not checked for a downgrade"
            ),
        }
    }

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

    // 2. The secrets, straight into the target's RAM-only /run/secrets
    // (before switching, so the services needing them can start).
    if !generation.manifest.secrets.is_empty() {
        match opts.get("--secrets") {
            Some(dir) => {
                let lines = secret_lines(&generation.manifest, Path::new(dir))?;
                let mut child = ssh(&["secrets", "install"])
                    .stdin(Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("run ssh: {e}"))?;
                child
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(lines.as_bytes())
                    .map_err(|e| format!("send secrets: {e}"))?;
                if !child.wait().map_err(|e| e.to_string())?.success() {
                    return Err(format!("ssh {target}: ruix secrets install failed"));
                }
                eprintln!(
                    "ruix: deploy {}: sent {} secret(s)",
                    generation.id,
                    generation.manifest.secrets.len()
                );
            }
            None => eprintln!(
                "ruix: deploy {}: no --secrets: services needing its {} secret(s) start only once they are sent",
                generation.id,
                generation.manifest.secrets.len()
            ),
        }
    }

    // 3. The deployment: manifest, roots, closure and signed archives.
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
    // The target has no channel repositories to check against: checked above.
    let mut remote = vec!["system", "receive", "--allow-downgrades"];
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

/// The secrets `manifest` declares, read from `dir` (the file for
/// `/run/secrets/a/b` is `<dir>/a/b`), as the JSON lines `ruix secrets
/// install` reads: path, owner and group IDs, mode and base64 contents.
fn secret_lines(manifest: &ruix_common::SystemManifest, dir: &Path) -> Result<String, String> {
    use base64::Engine;
    let mut lines = String::new();
    for (path, secret) in &manifest.secrets {
        let relative = path
            .strip_prefix(ruix_common::SECRETS_DIR)
            .unwrap_or(path)
            .trim_start_matches('/');
        let file = dir.join(relative);
        let bytes =
            fs::read(&file).map_err(|e| format!("secret {path}: {}: {e}", file.display()))?;
        let uid = manifest
            .account_uid(&secret.owner)
            .ok_or_else(|| format!("secret {path}: unknown owner {}", secret.owner))?;
        let gid = manifest
            .group_gid(&secret.group)
            .ok_or_else(|| format!("secret {path}: unknown group {}", secret.group))?;
        let line = serde_json::json!({
            "path": path,
            "uid": uid,
            "gid": gid,
            "mode": secret.mode,
            "data": base64::engine::general_purpose::STANDARD.encode(bytes),
        });
        lines.push_str(&line.to_string());
        lines.push('\n');
    }
    Ok(lines)
}

/// `ruix secrets install [--root DIR]`: install the secrets on stdin (JSON
/// lines from `ruix deploy --secrets`) into `/run/secrets`, which
/// `steelman` keeps in RAM. They never touch a disk here.
pub fn secrets_install(rest: &[String]) -> Result<(), String> {
    use base64::Engine;
    let (pos, opts) = crate::options(rest, &["--root"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let root = PathBuf::from(opts.get("--root").map(String::as_str).unwrap_or("/"));
    let mut count = 0;
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        if line.is_empty() {
            continue;
        }
        let entry: serde_json::Value =
            serde_json::from_str(&line).map_err(|e| format!("secrets: {e}"))?;
        let field = |name: &str| {
            entry[name]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| format!("secrets: bad {name}"))
        };
        let path = entry["path"].as_str().ok_or("secrets: no path")?;
        let mode = field("mode")?;
        if mode & 0o007 != 0 || mode > 0o777 {
            return Err(format!(
                "secret {path}: mode {mode:o} is open to other accounts"
            ));
        }
        let data = base64::engine::general_purpose::STANDARD
            .decode(entry["data"].as_str().ok_or("secrets: no data")?)
            .map_err(|e| format!("secret {path}: {e}"))?;
        ruix_supervisor::system::install_secret(
            &root,
            path,
            field("uid")?,
            field("gid")?,
            mode,
            &data,
        )
        .map_err(|e| format!("secret {path}: {e}"))?;
        count += 1;
    }
    eprintln!("ruix: installed {count} secret(s)");
    Ok(())
}

/// Refuse `new` if, for a channel both systems were built from, its commit
/// is not a descendant of the running system's (a downgrade, or an
/// unrelated history), as `guix system reconfigure` does. A channel whose
/// repository is not available here is not checked (with a note).
pub fn check_downgrade(
    current: &ruix_common::SystemManifest,
    new: &ruix_common::SystemManifest,
) -> Result<(), String> {
    for (key, commit) in &new.provenance {
        let Some(channel) = key.strip_prefix("channel:") else {
            continue;
        };
        let Some(running) = current.provenance.get(key) else {
            continue;
        };
        let clean = |c: &str| c.trim_end_matches("-dirty").to_owned();
        let (running, commit) = (clean(running), clean(commit));
        if running == commit {
            continue;
        }
        let Ok(dir) = crate::channels::channel_tree(channel) else {
            eprintln!("ruix: channel {channel} is not available here; not checked for a downgrade");
            continue;
        };
        let status = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["merge-base", "--is-ancestor", &running, &commit])
            .stderr(Stdio::null())
            .status();
        match status.map(|s| s.code()) {
            Ok(Some(0)) => {}
            Ok(Some(1)) => {
                return Err(format!(
                    "channel {channel}: {commit} is not a descendant of the running system's {running}: \
                     a downgrade (or an unrelated history); pass --allow-downgrades to go ahead"
                ));
            }
            _ => eprintln!(
                "ruix: channel {channel}: cannot compare {running} and {commit}; not checked for a downgrade"
            ),
        }
    }
    Ok(())
}

/// The generation booted: the kernel command line's `ruix_generation`.
fn booted_generation() -> Option<String> {
    fs::read_to_string("/proc/cmdline")
        .ok()?
        .split_whitespace()
        .find_map(|a| a.strip_prefix("ruix_generation=").map(str::to_owned))
}

/// `ruix system manifest [<generation>] [--store DIR] [--root DIR]`: a
/// generation's manifest, or the running system's.
pub fn manifest(rest: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(rest, &["--store", "--root"])?;
    let bytes = match pos.as_slice() {
        [] => {
            let root = PathBuf::from(opts.get("--root").map(String::as_str).unwrap_or("/"));
            fs::read(root.join("etc/ruix/system.json"))
                .map_err(|e| format!("/etc/ruix/system.json: {e}"))?
        }
        [id] => {
            let store = ruix_store::Store::open_read_only(store_path(&opts))
                .map_err(|e| format!("open store: {e}"))?;
            image::load_generation(&store, id)?.manifest_bytes
        }
        _ => return Err(crate::usage().into()),
    };
    std::io::stdout()
        .write_all(&bytes)
        .map_err(|e| e.to_string())?;
    println!();
    Ok(())
}

/// Unix seconds as `YYYY-MM-DD HH:MM UTC`.
fn utc_date_time(seconds: i64) -> String {
    let (days, rest) = (seconds.div_euclid(86400), seconds.rem_euclid(86400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60
    )
}

/// The retained generations, numbered in creation order.
fn numbered(
    store: &ruix_store::Store,
) -> Result<Vec<(usize, ruix_store::Generation, String)>, String> {
    Ok(store
        .generations_in_order()
        .map_err(|e| format!("list generations: {e}"))?
        .into_iter()
        .enumerate()
        .map(|(i, (g, t))| (i + 1, g, t))
        .collect())
}

/// `ruix system list-generations [--store DIR] [--root DIR]`.
pub fn list_generations(rest: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(rest, &["--store", "--root"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let store = ruix_store::Store::open_read_only(store_path(&opts))
        .map_err(|e| format!("open store: {e}"))?;
    let root = PathBuf::from(opts.get("--root").map(String::as_str).unwrap_or("/"));
    let current = current_generation(&root);
    let booted = booted_generation();
    for (n, g, created) in numbered(&store)? {
        let mut marks = Vec::new();
        if current.as_deref() == Some(g.id.as_str()) {
            marks.push("current");
        }
        if booted.as_deref() == Some(g.id.as_str()) {
            marks.push("booted");
        }
        let created = created.parse::<i64>().map(utc_date_time).unwrap_or(created);
        println!(
            "{n:>4}  {}  {}  created {created}{}",
            &g.id[..g.id.len().min(20)],
            g.name.trim_end_matches("-generation"),
            if marks.is_empty() {
                String::new()
            } else {
                format!("  ({})", marks.join(", "))
            }
        );
    }
    Ok(())
}

/// `ruix system roll-back [--store DIR] [--root DIR] [--socket PATH]
/// [--no-bootloader] [--no-reload]`: switch to the generation created
/// before the current one.
pub fn roll_back(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = crate::take_flags(rest, &["--no-bootloader", "--no-reload"])?;
    let (pos, opts) = crate::options(&rest, &["--store", "--root", "--socket"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let path = store_path(&opts);
    let store =
        ruix_store::Store::open_read_only(path).map_err(|e| format!("open store {path}: {e}"))?;
    let root = PathBuf::from(opts.get("--root").map(String::as_str).unwrap_or("/"));
    let current = current_generation(&root).ok_or("no current generation")?;
    let list = numbered(&store)?;
    let position = list
        .iter()
        .position(|(_, g, _)| g.id == current)
        .ok_or_else(|| format!("the current generation {current} is not retained"))?;
    let Some((n, previous, _)) = position.checked_sub(1).map(|p| &list[p]) else {
        return Err("no generation before the current one".into());
    };
    let socket = (!flags.contains("--no-reload")).then(|| {
        opts.get("--socket")
            .cloned()
            .unwrap_or(DEFAULT_SOCKET.into())
    });
    // Going back is the point: no downgrade check.
    let message = switch_to(
        &store,
        &previous.id,
        &root,
        socket.as_deref(),
        !flags.contains("--no-bootloader"),
        true,
    )?;
    println!("rolled back to generation {n}: {message}");
    Ok(())
}

/// `ruix system delete-generations [<number>|<id>...] [--store DIR] [--root
/// DIR] [--no-bootloader]`: stop retaining generations (every one but the
/// current and booted ones, without arguments), remove their root views
/// and their boot entries and kernels. Refuses the current and booted
/// generations. `ruix gc` then collects what only they kept.
pub fn delete_generations(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = crate::take_flags(rest, &["--no-bootloader"])?;
    let (pos, opts) = crate::options(&rest, &["--store", "--root"])?;
    let path = store_path(&opts).to_owned();
    let root = PathBuf::from(opts.get("--root").map(String::as_str).unwrap_or("/"));
    let store =
        ruix_store::Store::open_read_only(&path).map_err(|e| format!("open store {path}: {e}"))?;
    let list = numbered(&store)?;
    drop(store);
    let current = current_generation(&root).ok_or("no current generation")?;
    let booted = booted_generation();
    let keep = |id: &str| id == current || booted.as_deref() == Some(id);
    let mut doomed = Vec::new();
    if pos.is_empty() {
        doomed.extend(
            list.iter()
                .filter(|(_, g, _)| !keep(&g.id))
                .map(|(_, g, _)| g.id.clone()),
        );
    } else {
        for arg in &pos {
            let found = list
                .iter()
                .find(|(n, g, _)| arg.parse::<usize>().ok() == Some(*n) || g.id == *arg)
                .ok_or_else(|| format!("no generation {arg}"))?;
            if keep(&found.1.id) {
                return Err(format!(
                    "generation {arg} is the current or booted one; switch or reboot first"
                ));
            }
            doomed.push(found.1.id.clone());
        }
    }
    if doomed.is_empty() {
        println!("no generations to delete");
        return Ok(());
    }
    if let Some(client) = crate::store_daemon(&path) {
        for id in &doomed {
            client.request(serde_json::json!({
                "op": "system-root", "action": "unroot-generation", "name": id,
            }))?;
        }
    } else {
        let mut store =
            ruix_store::Store::open(&path).map_err(|e| format!("open store {path}: {e}"))?;
        for id in &doomed {
            store
                .unroot_generation(id)
                .map_err(|e| format!("delete generation {id}: {e}"))?;
        }
    }
    for id in &doomed {
        let view = root.join("ruix/generations").join(id);
        if view.exists() {
            image::make_writable(&view);
            fs::remove_dir_all(&view).map_err(|e| format!("remove {}: {e}", view.display()))?;
        }
        println!("deleted generation {id}");
    }
    if !flags.contains("--no-bootloader") {
        let pruned = with_boot_partition(|dir| {
            let config = fs::read_to_string(dir.join("syslinux.cfg"))
                .map_err(|e| format!("read syslinux.cfg: {e}"))?;
            let (kept, unused) = prune_boot_config(&config, &doomed, &current);
            write_boot_config(dir, &kept)?;
            for file in &unused {
                fs::remove_file(dir.join(file)).map_err(|e| format!("remove {file}: {e}"))?;
            }
            Ok(unused)
        })?;
        let kernels = pruned.iter().filter(|f| f.starts_with("vmlinuz-")).count();
        println!(
            "boot partition: removed {} entr(ies) and {kernels} kernel(s)",
            doomed.len()
        );
        if pruned.len() > kernels {
            println!(
                "boot partition: removed {} microcode file(s)",
                pruned.len() - kernels
            );
        }
    }
    println!("run `ruix gc` to collect what only these generations kept");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_times_are_shown_as_utc_dates() {
        assert_eq!(utc_date_time(0), "1970-01-01 00:00 UTC");
        assert_eq!(utc_date_time(1_796_998_606), "2026-12-11 14:16 UTC");
        assert_eq!(utc_date_time(951_782_400), "2000-02-29 00:00 UTC");
    }

    #[test]
    fn pruning_removes_deleted_entries_and_their_kernels() {
        let config = "DEFAULT old\nPROMPT 0\nTIMEOUT 10\n\
LABEL old\n  LINUX /vmlinuz-old\n  INITRD /initramfs.cpio.gz\n  APPEND x\n\
LABEL keep\n  LINUX /vmlinuz-keep\n  INITRD /initramfs.cpio.gz\n  APPEND y\n\
LABEL shared\n  LINUX /vmlinuz-keep\n  APPEND z\n";
        let (kept, unused) = prune_boot_config(config, &["old".into(), "shared".into()], "keep");
        assert_eq!(
            kept,
            "DEFAULT keep\nPROMPT 0\nTIMEOUT 10\nLABEL keep\n  LINUX /vmlinuz-keep\n  INITRD /initramfs.cpio.gz\n  APPEND y\n"
        );
        assert_eq!(unused, ["vmlinuz-old"]);
    }

    #[test]
    fn switching_installs_microcode_that_pruning_keeps_while_used() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let config = || fs::read_to_string(dir.join("syslinux.cfg")).unwrap();
        fs::write(
            dir.join("syslinux.cfg"),
            "DEFAULT old\nPROMPT 0\nTIMEOUT 10\nLABEL old\n  LINUX /vmlinuz\n  INITRD /initramfs.cpio.gz\n  APPEND x\n",
        )
        .unwrap();
        let archive = |name: &str| image::MicrocodeArchive {
            name: format!("microcode-{name}.cpio"),
            data: name.as_bytes().to_vec(),
        };
        for (id, microcode) in [("one", "a"), ("two", "a"), ("three", "b")] {
            set_boot_default(dir, id, None, Some(&archive(microcode)), &[]).unwrap();
        }
        assert!(config().starts_with("DEFAULT three\n"));
        assert_eq!(fs::read(dir.join("microcode-a.cpio")).unwrap(), b"a");
        assert!(config().contains("INITRD /microcode-b.cpio,/initramfs.cpio.gz\n"));
        // "two" still uses the microcode of "one".
        let (kept, unused) = prune_boot_config(&config(), &["one".into()], "three");
        assert!(unused.is_empty(), "{unused:?}");
        let (_, unused) = prune_boot_config(&kept, &["two".into(), "old".into()], "three");
        assert_eq!(unused, ["microcode-a.cpio"]);
        // A failed write leaves nothing on the partition.
        let failed = install_boot_file(dir, "microcode-c.cpio", |file| {
            fs::write(file, b"part")?;
            Err(std::io::ErrorKind::StorageFull.into())
        });
        assert!(failed.unwrap_err().contains("delete-generations"));
        assert!(!dir.join("microcode-c.cpio.new").exists());
    }

    #[test]
    fn a_channel_downgrade_is_refused() {
        let repo = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(repo.path())
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.org",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "a"]);
        let a = git(&["rev-parse", "HEAD"]);
        git(&["commit", "-q", "--allow-empty", "-m", "b"]);
        let b = git(&["rev-parse", "HEAD"]);
        // SAFETY: no other test reads RUIX_CHANNEL_PATH.
        unsafe {
            std::env::set_var(
                "RUIX_CHANNEL_PATH",
                format!("downgrade-test={}", repo.path().display()),
            )
        };
        let system = |commit: &str| ruix_common::SystemManifest {
            provenance: BTreeMap::from([("channel:downgrade-test".into(), commit.into())]),
            ..Default::default()
        };
        check_downgrade(&system(&a), &system(&b)).unwrap();
        check_downgrade(&system(&b), &system(&format!("{b}-dirty"))).unwrap();
        let err = check_downgrade(&system(&b), &system(&a)).unwrap_err();
        assert!(
            err.contains("not a descendant") && err.contains("--allow-downgrades"),
            "{err}"
        );
        // A channel this machine does not have is not checked.
        let other = |c: &str| ruix_common::SystemManifest {
            provenance: BTreeMap::from([("channel:elsewhere".into(), c.into())]),
            ..Default::default()
        };
        check_downgrade(&other(&b), &other(&a)).unwrap();
    }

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

/// Disks under /sys/block (not loop, RAM or optical devices), with sizes.
fn disks() -> Vec<(String, u64)> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/block") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if ["loop", "ram", "sr", "zram"]
                .iter()
                .any(|p| name.starts_with(p))
            {
                continue;
            }
            let sectors: u64 = fs::read_to_string(entry.path().join("size"))
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            out.push((format!("/dev/{name}"), sectors * 512));
        }
    }
    out.sort();
    out
}

fn prompt(question: &str) -> Result<String, String> {
    eprint!("{question}");
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    Ok(line.trim().to_owned())
}

/// `ruix system install [<generation> <device>] [--store DIR] [--size-mib N]
/// [--yes]`: install a generation of this machine's store onto a disk, as
/// an installer image does. Boot files come from the generation's
/// provenance (`kernel`, `initrd-busybox`, `image-tools`, `ssh-shim`),
/// `/sbin/steelman` and `/sbin/ruix`. Without arguments on a terminal, it
/// asks for the generation and the disk; it always asks before erasing
/// unless `--yes`.
pub fn install(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = crate::take_flags(rest, &["--yes"])?;
    let (pos, opts) = crate::options(&rest, &["--store", "--size-mib"])?;
    let store_dir = opts.get("--store").cloned().unwrap_or(DEFAULT_STORE.into());
    let interactive = unsafe { libc::isatty(0) } == 1;
    let (generation, device) = match pos.as_slice() {
        [g, d] => (g.clone(), d.clone()),
        [] if interactive => {
            let store = ruix_store::Store::open_read_only(&store_dir)
                .map_err(|e| format!("open store {store_dir}: {e}"))?;
            let current = current_generation(Path::new("/"));
            eprintln!("Generations in {store_dir}:");
            for g in store.generations().map_err(|e| e.to_string())? {
                let marker = if Some(&g.id) == current.as_ref() {
                    " (running)"
                } else {
                    ""
                };
                eprintln!("  {}  {}{marker}", g.id, g.name);
            }
            let generation = prompt("Generation to install: ")?;
            eprintln!("Disks:");
            for (disk, bytes) in disks() {
                eprintln!("  {disk}  {} MiB", bytes >> 20);
            }
            (generation, prompt("Disk to install onto: ")?)
        }
        _ => return Err(crate::usage().into()),
    };
    if !device.starts_with("/dev/") {
        return Err(format!("{device} is not a device"));
    }
    if let Ok(boot) = boot_device()
        && device == boot.trim_end_matches('1')
    {
        return Err(format!("{device} holds the running system"));
    }
    let bytes = disks()
        .into_iter()
        .find(|(d, _)| *d == device)
        .map(|(_, b)| b)
        .ok_or_else(|| format!("{device} is not a disk"))?;
    // The boot partition and its alignment come first.
    let size_mib = match opts.get("--size-mib") {
        Some(n) => n
            .parse::<u64>()
            .map_err(|_| format!("invalid --size-mib {n}"))?,
        None => (bytes >> 20).saturating_sub(image::BOOT_MIB + 2),
    };
    if !flags.contains("--yes") {
        let answer = prompt(&format!(
            "This erases {device} ({} MiB) and installs generation {generation}.\nType {device} to continue: ",
            bytes >> 20
        ))?;
        if answer != device {
            return Err("not confirmed; nothing was written".into());
        }
    }
    let mut args: Vec<String> = [
        "image",
        &generation,
        "--store",
        &store_dir,
        "--output",
        &device,
        "--size-mib",
        &size_mib.to_string(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if Path::new("/sbin/ruix").is_file() {
        args.extend(["--ruix".into(), "/sbin/ruix".into()]);
    }
    crate::run_args(args)?;
    unsafe { libc::sync() };
    println!("installed generation {generation} onto {device}");
    Ok(())
}

/// `ruix system describe <generation> [--store DIR]`: a generation's
/// packages, profile, kernel and the grafts in its closure.
pub fn describe(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = crate::take_flags(rest, &["--cve"])?;
    let (pos, opts) = crate::options(&rest, &["--store"])?;
    let [id] = pos.as_slice() else {
        return Err(crate::usage().into());
    };
    let path = opts
        .get("--store")
        .map(String::as_str)
        .unwrap_or(DEFAULT_STORE);
    let store =
        ruix_store::Store::open_read_only(path).map_err(|e| format!("open store {path}: {e}"))?;
    let generation = image::load_generation(&store, id)?;
    println!(
        "generation {} ({})",
        generation.id, generation.manifest.name
    );
    for (package, resolved) in generation
        .manifest
        .packages
        .iter()
        .zip(&generation.references)
    {
        println!("  package {package}\t{resolved}");
    }
    if let Some(profile) = &generation.profile {
        println!("  profile {profile}");
    }
    if let Some(kernel) = generation.manifest.provenance.get("kernel") {
        println!("  kernel {kernel}");
    }
    if let Some(packages) = generation.manifest.provenance.get("microcode") {
        for package in packages.split_whitespace() {
            println!("  microcode {package}");
        }
    }
    for (key, commit) in &generation.manifest.provenance {
        if let Some(channel) = key.strip_prefix("channel:") {
            println!("  channel {channel} {commit}");
        }
    }
    let closure = store
        .closure(&generation.references)
        .map_err(|e| e.to_string())?;
    let mut grafts = 0;
    for object in &closure {
        if let Some((original, pairs)) = store.graft_of(object).map_err(|e| e.to_string())? {
            grafts += 1;
            println!("  graft {object}");
            println!("    of {original}");
            for (old, new) in pairs {
                println!("    {old} -> {new}");
            }
        }
    }
    println!("  closure {} object(s), {grafts} graft(s)", closure.len());
    // Replaced packages the closure still holds (a dependant that could not
    // be grafted, or a build with --no-grafts).
    let in_closure = |basename: &str| closure.iter().any(|p| p.ends_with(&format!("/{basename}")));
    let mut warnings = 0;
    for (key, new) in &generation.manifest.provenance {
        if let Some(old) = key.strip_prefix("replaced:")
            && in_closure(old)
        {
            warnings += 1;
            println!("  warning: the closure still holds {old}, replaced by {new}");
        }
    }
    if flags.contains("--cve") {
        let identities: Vec<ruix_common::SecurityIdentity> = generation
            .manifest
            .provenance
            .iter()
            .filter_map(|(key, value)| {
                let basename = key.strip_prefix("security:")?;
                in_closure(basename).then_some(())?;
                let mut words = value.split_whitespace();
                Some(ruix_common::SecurityIdentity {
                    package: basename.to_owned(),
                    cpe: words.next()?.to_owned(),
                    fixed: words.map(str::to_owned).collect(),
                })
            })
            .collect();
        let mut open = 0;
        for (identity, report) in crate::cve::check_all(&identities)? {
            for cve in &report.open {
                open += 1;
                println!(
                    "  vulnerable {}: {}: {}",
                    identity.package, cve.id, cve.summary
                );
            }
            if !report.patched.is_empty() {
                println!(
                    "  patched {}: {}",
                    identity.package,
                    report.patched.join(", ")
                );
            }
        }
        println!(
            "  CVE check: {} package(s) with a security identity, {open} open CVE(s)",
            identities.len()
        );
        warnings += open;
    }
    if warnings > 0 {
        eprintln!(
            "ruix: {warnings} warning(s) for generation {}",
            generation.id
        );
    }
    Ok(())
}
