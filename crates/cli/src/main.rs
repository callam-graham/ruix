use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("read entry in {}: {e}", src.display()))?;
        let target = dst.join(entry.file_name());
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), &target).map_err(|e| {
                format!(
                    "copy {} to {}: {e}",
                    entry.path().display(),
                    target.display()
                )
            })?;
        } else if ty.is_symlink() {
            let link = fs::read_link(entry.path()).map_err(|e| e.to_string())?;
            if target.symlink_metadata().is_ok() {
                fs::remove_file(&target)
                    .map_err(|e| format!("replace {} for relink: {e}", target.display()))?;
            }
            std::os::unix::fs::symlink(link, target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn assemble_image(
    store: &ruix_store::Store,
    generation_ids: &[String],
    kernel: &Path,
    busybox: &Path,
    init: &Path,
    ssh_shim: Option<&Path>,
    output: &Path,
    size_mib: u64,
) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if generation_ids.is_empty() {
        return Err("at least one generation is required".into());
    }
    let retained = store
        .generations()
        .map_err(|e| format!("assemble[1] {e}"))?;
    let mut selected = Vec::new();
    for id in generation_ids {
        let generation = retained
            .iter()
            .find(|g| g.id == *id || g.path == *id)
            .ok_or_else(|| format!("generation not retained: {id}"))?;
        let backing = store
            .backing_path(&generation.path)
            .map_err(|e| format!("assemble[2] {e}"))?;
        let manifest =
            fs::read(backing.join("manifest.json")).map_err(|e| format!("assemble[3] {e}"))?;
        let refs: Vec<String> = serde_json::from_slice(
            &fs::read(backing.join("references.json")).map_err(|e| format!("assemble[4] {e}"))?,
        )
        .map_err(|e| format!("assemble[5] {e}"))?;
        selected.push((generation.id.clone(), manifest, refs));
    }
    let mut closure_refs = Vec::new();
    for (_, _, refs) in &selected {
        closure_refs.extend(refs.iter().cloned());
    }
    closure_refs.sort();
    closure_refs.dedup();
    let closure = store
        .closure(&closure_refs)
        .map_err(|e| format!("assemble[6] {e}"))?;
    let manifest = &selected[0].1;
    let scratch = tempfile::tempdir().map_err(|e| format!("assemble[7] {e}"))?;
    let root = scratch.path().join("root");
    fs::create_dir_all(&root).map_err(|e| format!("assemble[8] {e}"))?;
    for logical in closure {
        let object = store
            .backing_path(&logical)
            .map_err(|e| format!("assemble[9] {e}"))?;
        let target = root
            .join("ruix/store")
            .join(logical.trim_start_matches("/ruix/store/"));
        if object.is_dir() {
            copy_tree(&object, &target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("assemble[10] {e}"))?;
            }
            fs::copy(&object, &target).map_err(|e| {
                format!(
                    "copy store object {} to {}: {e}",
                    object.display(),
                    target.display()
                )
            })?;
        }
    }
    for dir in ["etc/ruix", "dev", "proc", "sys", "run", "var/empty"] {
        fs::create_dir_all(root.join(dir))
            .map_err(|e| format!("assemble[11] create {dir}: {e}"))?;
    }
    let system: ruix_common::SystemManifest =
        serde_json::from_slice(&manifest).map_err(|e| format!("assemble[12] {e}"))?;
    fs::write(root.join("etc/ruix/system.json"), &manifest)
        .map_err(|e| format!("assemble[13] {e}"))?;
    for (id, data, _) in &selected {
        fs::write(
            root.join("etc/ruix").join(format!("generation-{id}.json")),
            data,
        )
        .map_err(|e| format!("write generation manifest: {e}"))?;
    }
    let passwd = system
        .accounts
        .iter()
        .map(|(name, a)| format!("{name}:x:{}:{}::{}:{}\n", a.uid, a.gid, a.home, a.shell))
        .collect::<String>();
    let groups = system
        .accounts
        .values()
        .map(|a| format!("group{}:x:{}:\n", a.gid, a.gid))
        .collect::<String>();
    if !system.accounts.is_empty() {
        fs::write(root.join("etc/passwd"), passwd).map_err(|e| format!("assemble[14] {e}"))?;
        fs::write(root.join("etc/group"), groups).map_err(|e| format!("assemble[15] {e}"))?;
    }
    for (path, content) in &system.static_files {
        let rel = path
            .strip_prefix('/')
            .ok_or("manifest static path must be absolute")?;
        let target = root.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("assemble[16] {e}"))?;
        }
        fs::write(target, content).map_err(|e| format!("assemble[17] {e}"))?;
    }
    for (path, data) in [
        ("etc/passwd", b"root:x:0:0:root:/root:/bin/sh\n".as_slice()),
        ("etc/group", b"root:x:0:\n".as_slice()),
    ] {
        let dest = root.join(path);
        if !dest.exists() {
            if let Some(p) = dest.parent() {
                fs::create_dir_all(p).map_err(|e| format!("assemble[18] {e}"))?;
            }
            fs::write(dest, data).map_err(|e| format!("assemble[19] {e}"))?;
        }
    }
    // Link the generation's profile directories at the root: dynamic target
    // binaries (musl loader paths, /bin/sh) resolve against them, mirroring the
    // profile mounts the isolated demonstrations bind manually.
    if let Some(profile) = system.packages.iter().next() {
        let logical = if profile.starts_with("/ruix/store/") {
            profile.clone()
        } else {
            format!("/ruix/store/{profile}")
        };
        let profile_backing = store
            .backing_path(&logical)
            .map_err(|e| format!("assemble[20] {e}"))?;
        if profile_backing.is_dir() {
            // sbin is excluded: the image keeps a real /sbin directory holding
            // the copied PID 1 binary, and store backings are read-only.
            for dir in ["bin", "lib", "libexec"] {
                let source = profile_backing.join(dir);
                if source.is_dir() {
                    let link = root.join(dir);
                    if !link.exists() {
                        std::os::unix::fs::symlink(
                            std::path::PathBuf::from(&logical).join(dir),
                            &link,
                        )
                        .map_err(|e| format!("link profile {dir}: {e}"))?;
                    }
                }
            }
        }
    }
    if let Some(shim) = ssh_shim {
        let profile = system
            .packages
            .iter()
            .next()
            .ok_or("SSH shim requires a profile package in the generation")?;
        let profile = profile.strip_prefix("/ruix/store/").unwrap_or(profile);
        let shim_target = root
            .join("ruix/store")
            .join(profile)
            .join("lib/setgroups-shim.so");
        fs::copy(shim, &shim_target)
            .map_err(|e| format!("copy ssh shim {}: {e}", shim.display()))?;
    }
    fs::create_dir_all(root.join("boot")).map_err(|e| format!("assemble[21] {e}"))?;
    fs::copy(kernel, root.join("boot/vmlinuz"))
        .map_err(|e| format!("copy kernel {}: {e}", kernel.display()))?;
    let mut conf = format!("DEFAULT {}\nPROMPT 0\nTIMEOUT 10\n", selected[0].0);
    for (id, _, _) in &selected {
        conf.push_str(&format!("LABEL {id}\n  LINUX /vmlinuz\n  INITRD /initramfs.cpio.gz\n  APPEND console=ttyS0,115200n8 root=LABEL=RUIXROOT rw ruix_generation={id}\n"));
    }

    let initrd = scratch.path().join("initrd");
    fs::create_dir_all(initrd.join("bin")).map_err(|e| format!("assemble[22] {e}"))?;
    fs::create_dir_all(initrd.join("dev")).map_err(|e| format!("assemble[23] {e}"))?;
    fs::create_dir_all(initrd.join("proc")).map_err(|e| format!("assemble[24] {e}"))?;
    fs::create_dir_all(initrd.join("sys")).map_err(|e| format!("assemble[25] {e}"))?;
    fs::create_dir_all(initrd.join("newroot")).map_err(|e| format!("assemble[26] {e}"))?;
    fs::copy(busybox, initrd.join("bin/busybox"))
        .map_err(|e| format!("copy initramfs BusyBox {}: {e}", busybox.display()))?;
    // The bootstrap BusyBox is dynamically linked; include its declared store loader
    // in initramfs so /bin/busybox can execute before the root filesystem is found.
    let loader_name = "ld-musl-x86_64.so.1";
    let mut loader = None;
    let mut pending = vec![root.join("ruix/store")];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).map_err(|e| format!("assemble[27] {e}"))? {
            let entry = entry.map_err(|e| format!("assemble[28] {e}"))?;
            if entry
                .file_type()
                .map_err(|e| format!("assemble[29] {e}"))?
                .is_dir()
            {
                pending.push(entry.path());
            }
            if entry.file_name() == loader_name {
                loader = Some(entry.path());
                break;
            }
        }
        if loader.is_some() {
            break;
        }
    }
    if let Some(loader) = loader {
        fs::create_dir_all(initrd.join("lib")).map_err(|e| format!("assemble[30] {e}"))?;
        let loader_target = if loader.is_symlink() {
            let link = fs::read_link(&loader).map_err(|e| format!("assemble[31] {e}"))?;
            if link.is_absolute() {
                root.join(
                    link.strip_prefix("/")
                        .map_err(|e| format!("assemble[32] {e}"))?,
                )
            } else {
                loader.parent().ok_or("loader has no parent")?.join(link)
            }
        } else {
            loader
        };
        fs::copy(&loader_target, initrd.join("lib").join(loader_name))
            .map_err(|e| format!("copy initramfs loader {}: {e}", loader_target.display()))?;
    }
    let script = b"#!/bin/busybox sh\n/bin/busybox --install -s /bin\nmount -t proc proc /proc\nmount -t sysfs sysfs /sys\nmount -t devtmpfs devtmpfs /dev || true\n/bin/busybox mdev -s || true\n/bin/busybox ip link set lo up 2>/dev/null || true\nwhile :; do\n  for disk in /dev/sd* /dev/vd* /dev/hd*; do\n    [ -b \"$disk\" ] || continue\n    mount -t ext4 -o rw \"$disk\" /newroot 2>/dev/null || continue\n    if [ -f /newroot/etc/ruix/system.json ]; then\n      echo 'initramfs: manifest discovered' >/dev/console\n      /bin/busybox mount -t proc proc /newroot/proc || true\n      /bin/busybox mount -t sysfs sysfs /newroot/sys || true\n      /bin/busybox mount -t devtmpfs devtmpfs /newroot/dev || true\n      /bin/busybox ip link set eth0 up || true\n      /bin/busybox ip addr add 10.0.2.15/24 dev eth0 || true\n      /bin/busybox ip route add default via 10.0.2.2 || true\n      generation=$(/bin/busybox sed -n 's/.*ruix_generation=\\([^ ]*\\).*/\\1/p' /proc/cmdline)\n      manifest=/etc/ruix/system.json\n      [ -z \"$generation\" ] || manifest=/etc/ruix/generation-$generation.json\n      exec /bin/busybox switch_root /newroot /sbin/ruix-init $manifest\n    fi\n    umount /newroot\n  done\n  /bin/busybox sleep 1\ndone\n";
    fs::write(initrd.join("init"), script).map_err(|e| format!("assemble[33] {e}"))?;
    fs::set_permissions(initrd.join("init"), fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("assemble[34] {e}"))?;
    fs::create_dir_all(root.join("sbin")).map_err(|e| format!("assemble[35] {e}"))?;
    fs::copy(init, root.join("sbin/ruix-init"))
        .map_err(|e| format!("copy PID 1 {}: {e}", init.display()))?;
    let cpio = std::process::Command::new("sh")
        .arg("-c")
        .arg("find . -print0 | cpio --null -o -H newc | gzip -9 > \"$1\"")
        .arg("sh")
        .arg(root.join("boot/initramfs.cpio.gz"))
        .current_dir(&initrd)
        .status()
        .map_err(|e| format!("assemble[36] {e}"))?;
    if !cpio.success() {
        return Err("cpio initramfs creation failed".into());
    }
    if output.exists() {
        return Err(format!("refusing to overwrite {}", output.display()));
    }
    let root_image = scratch.path().join("root.ext4");
    let status = std::process::Command::new("/usr/sbin/mke2fs")
        .args(["-q", "-t", "ext4", "-F", "-L", "RUIXROOT", "-d"])
        .arg(&root)
        .arg(&root_image)
        .arg(format!("{}M", size_mib))
        .status()
        .map_err(|e| format!("assemble[37] {e}"))?;
    if !status.success() {
        return Err("mke2fs failed".into());
    }
    let boot_image = scratch.path().join("boot.fat");
    fs::File::create(&boot_image)
        .and_then(|file| file.set_len(64 * 1024 * 1024))
        .map_err(|e| format!("assemble[38] {e}"))?;
    let create = std::process::Command::new("mformat")
        .args(["-i"])
        .arg(&boot_image)
        .args(["-F", "-v", "RUIXBOOT", "::"])
        .status()
        .map_err(|e| format!("assemble[39] {e}"))?;
    if !create.success() {
        return Err("mformat failed".into());
    }
    let initrd_path = root.join("boot/initramfs.cpio.gz");
    for (source, target) in [
        (kernel, "::/vmlinuz"),
        (initrd_path.as_path(), "::/initramfs.cpio.gz"),
    ] {
        let copied = std::process::Command::new("mcopy")
            .args(["-i"])
            .arg(&boot_image)
            .arg(source)
            .arg(target)
            .status()
            .map_err(|e| format!("assemble[40] {e}"))?;
        if !copied.success() {
            return Err("mcopy failed".into());
        }
    }
    let config = scratch.path().join("syslinux.cfg");
    fs::write(&config, conf).map_err(|e| format!("assemble[41] {e}"))?;
    let copied = std::process::Command::new("mcopy")
        .args(["-i"])
        .arg(&boot_image)
        .arg(&config)
        .arg("::/syslinux.cfg")
        .status()
        .map_err(|e| format!("assemble[42] {e}"))?;
    if !copied.success() {
        return Err("mcopy syslinux.cfg failed".into());
    }
    let installed = std::process::Command::new("syslinux")
        .args(["--install"])
        .arg(&boot_image)
        .status()
        .map_err(|e| format!("assemble[43] {e}"))?;
    if !installed.success() {
        return Err("Syslinux installation failed".into());
    }
    let mbr = fs::read("/usr/lib/SYSLINUX/mbr.bin").map_err(|e| format!("assemble[44] {e}"))?;
    if mbr.len() < 440 {
        return Err("Syslinux mbr.bin is too small".into());
    }
    let total_mib = size_mib.checked_add(65).ok_or("image size overflow")?;
    let total_bytes = total_mib
        .checked_mul(1024 * 1024)
        .ok_or("image size overflow")?;
    let mut disk = fs::OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(output)
        .map_err(|e| format!("assemble[45] {e}"))?;
    disk.set_len(total_bytes)
        .map_err(|e| format!("assemble[46] {e}"))?;
    use std::io::{Seek, SeekFrom, Write};
    disk.seek(SeekFrom::Start(0))
        .map_err(|e| format!("assemble[47] {e}"))?;
    disk.write_all(&mbr[..440])
        .map_err(|e| format!("assemble[48] {e}"))?;
    let boot_start = 2048u32;
    let boot_sectors = (64 * 1024 * 1024 / 512) as u32;
    let root_start = boot_start + boot_sectors;
    let root_sectors = (size_mib * 1024 * 1024 / 512) as u32;
    let table = |offset: usize, active: u8, kind: u8, start: u32, count: u32| {
        let entry = &mut [0u8; 16][..];
        entry[0] = active;
        entry[1..4].copy_from_slice(&[0xfe, 0xff, 0xff]);
        entry[4] = kind;
        entry[5..8].copy_from_slice(&[0xfe, 0xff, 0xff]);
        entry[8..12].copy_from_slice(&start.to_le_bytes());
        entry[12..16].copy_from_slice(&count.to_le_bytes());
        (offset, entry.to_vec())
    };
    for (offset, entry) in [
        table(446, 0x80, 0x0c, boot_start, boot_sectors),
        table(462, 0, 0x83, root_start, root_sectors),
    ] {
        disk.seek(SeekFrom::Start(offset as u64))
            .map_err(|e| format!("assemble[49] {e}"))?;
        disk.write_all(&entry)
            .map_err(|e| format!("assemble[50] {e}"))?;
    }
    disk.seek(SeekFrom::Start(510))
        .map_err(|e| format!("assemble[51] {e}"))?;
    disk.write_all(&[0x55, 0xaa])
        .map_err(|e| format!("assemble[52] {e}"))?;
    for (image, offset) in [
        (&boot_image, boot_start as u64 * 512),
        (&root_image, root_start as u64 * 512),
    ] {
        disk.seek(SeekFrom::Start(offset))
            .map_err(|e| format!("assemble[53] {e}"))?;
        let mut input = fs::File::open(image).map_err(|e| format!("assemble[54] {e}"))?;
        std::io::copy(&mut input, &mut disk).map_err(|e| format!("assemble[55] {e}"))?;
    }
    Ok(())
}

/// One seed reached from a build plan's roots.
struct ClosureSeed {
    name: String,
    sha256: String,
    form: &'static str,
    used_by: std::collections::BTreeSet<String>,
}

/// Walk the plan from its roots and collect every seed input, keyed by logical
/// store path. Derivation inputs absent from the plan (raw-ID references) are
/// returned separately: their seeds cannot be seen from this module.
fn plan_seed_closure(
    plan: &ruix_common::BuildPlan,
) -> Result<
    (
        std::collections::BTreeMap<String, ClosureSeed>,
        usize,
        std::collections::BTreeSet<(String, String)>,
    ),
    String,
> {
    use ruix_common::Input;
    let mut by_id = std::collections::BTreeMap::new();
    for d in &plan.derivations {
        by_id.insert(d.id().map_err(|e| format!("seeds: {e}"))?, d);
    }
    let mut seeds = std::collections::BTreeMap::<String, ClosureSeed>::new();
    let mut external = std::collections::BTreeSet::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut pending: Vec<String> = plan.roots.iter().map(|r| r.id.clone()).collect();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(d) = by_id.get(&id) else {
            continue;
        };
        for input in d.inputs.values() {
            match input {
                Input::Seed { sha256, name } | Input::SeedTree { sha256, name } => {
                    let path = input.seed_path().map_err(|e| format!("seeds: {e}"))?;
                    let form = if matches!(input, Input::SeedTree { .. }) {
                        "tree"
                    } else {
                        "file"
                    };
                    seeds
                        .entry(path)
                        .or_insert_with(|| ClosureSeed {
                            name: name.clone(),
                            sha256: sha256.clone(),
                            form,
                            used_by: Default::default(),
                        })
                        .used_by
                        .insert(d.name.clone());
                }
                Input::Derivation { id, output } => {
                    if by_id.contains_key(id) {
                        pending.push(id.clone());
                    } else {
                        external.insert((id.clone(), output.clone()));
                    }
                }
            }
        }
    }
    let walked = seen.iter().filter(|id| by_id.contains_key(*id)).count();
    Ok((seeds, walked, external))
}

fn provenance_counts(
    kinds: impl Iterator<Item = ruix_store::Provenance>,
) -> std::collections::BTreeMap<&'static str, usize> {
    let mut counts: std::collections::BTreeMap<_, _> = ruix_store::Provenance::ALL
        .iter()
        .map(|p| (p.as_str(), 0))
        .collect();
    for kind in kinds {
        *counts.get_mut(kind.as_str()).unwrap() += 1;
    }
    counts
}

fn origins_json(origins: &[ruix_store::SeedOrigin]) -> serde_json::Value {
    origins
        .iter()
        .map(|o| serde_json::json!({"kind": o.kind.as_str(), "location": o.location}))
        .collect()
}

fn origins_text(origins: &[ruix_store::SeedOrigin]) -> String {
    if origins.is_empty() {
        "-".into()
    } else {
        origins
            .iter()
            .map(|o| o.location.as_str())
            .collect::<Vec<_>>()
            .join(",")
    }
}

fn counts_text(counts: &std::collections::BTreeMap<&'static str, usize>) -> String {
    ruix_store::Provenance::ALL
        .iter()
        .map(|p| format!("{}={}", p.as_str(), counts[p.as_str()]))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Text rows: `<marker> <provenance> <name> <path> <sha256> <origins>`; the
/// marker `!` flags host-provided bytes (Phase 7 R1 trust-reduction targets).
fn seed_row(
    provenance: ruix_store::Provenance,
    name: &str,
    path: &str,
    sha256: &str,
    origins: &[ruix_store::SeedOrigin],
) -> String {
    format!(
        "{}\t{}\t{name}\t{path}\t{sha256}\t{}",
        if provenance.is_host_provided() {
            "!"
        } else {
            " "
        },
        provenance.as_str(),
        origins_text(origins)
    )
}

fn seeds_command(rest: &[String]) -> Result<(), String> {
    let mut json = false;
    let mut inventory = false;
    let mut remaining = Vec::new();
    for arg in rest {
        match arg.as_str() {
            "--json" if !json => json = true,
            "--inventory" if !inventory => inventory = true,
            "--json" | "--inventory" => return Err(format!("duplicate option {arg}")),
            _ => remaining.push(arg.clone()),
        }
    }
    let (pos, opts) = options(&remaining, &["--store"])?;
    let store_path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
    let emit = |value: serde_json::Value| -> Result<(), String> {
        println!(
            "{}",
            serde_json::to_string_pretty(&value).map_err(|e| format!("seeds: {e}"))?
        );
        Ok(())
    };
    if inventory {
        if !pos.is_empty() {
            return Err(usage().into());
        }
        let store = ruix_store::Store::open(store_path).map_err(|e| format!("seeds: {e}"))?;
        let records = store.seed_records().map_err(|e| format!("seeds: {e}"))?;
        let counts = provenance_counts(records.iter().map(|r| r.provenance()));
        if json {
            let seeds: Vec<_> = records
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "name": r.name,
                        "path": r.path,
                        "sha256": r.sha256,
                        "provenance": r.provenance().as_str(),
                        "host_provided": r.provenance().is_host_provided(),
                        "origins": origins_json(&r.origins),
                    })
                })
                .collect();
            return emit(serde_json::json!({
                "format": "ruix-seed-inventory-v1",
                "seeds": seeds,
                "counts": counts,
            }));
        }
        println!("seed inventory: {} registered seed(s)", records.len());
        for r in &records {
            println!(
                "{}",
                seed_row(r.provenance(), &r.name, &r.path, &r.sha256, &r.origins)
            );
        }
        println!("counts: {}", counts_text(&counts));
        return Ok(());
    }
    if pos.len() != 1 {
        return Err(usage().into());
    }
    let plan = ruix_evaluator::evaluate_file(Path::new(&pos[0])).map_err(|e| format!("{e}"))?;
    let (closure, derivation_count, external) = plan_seed_closure(&plan)?;
    // A read-only query does not create a store; with none, nothing is registered.
    let store = if Path::new(store_path).join(".ruix-store-v1").exists() {
        Some(ruix_store::Store::open(store_path).map_err(|e| format!("seeds: {e}"))?)
    } else {
        eprintln!("ruix: no store at {store_path}; seeds are reported unregistered");
        None
    };
    let mut rows = Vec::new();
    for (path, seed) in &closure {
        let record = match &store {
            Some(store) => store.seed_record(path).map_err(|e| format!("seeds: {e}"))?,
            None => None,
        };
        let (provenance, origins) = match record {
            Some(r) if r.sha256 == seed.sha256 && r.name == seed.name => {
                (r.provenance(), r.origins)
            }
            _ => (ruix_store::Provenance::Unregistered, Vec::new()),
        };
        rows.push((path, seed, provenance, origins));
    }
    let counts = provenance_counts(rows.iter().map(|r| r.2));
    let by_id: std::collections::BTreeMap<_, _> = plan
        .derivations
        .iter()
        .map(|d| (d.id().unwrap_or_default(), d.name.clone()))
        .collect();
    let roots: Vec<_> = plan
        .roots
        .iter()
        .map(|r| {
            let name = by_id
                .get(&r.id)
                .cloned()
                .unwrap_or_else(|| "external".into());
            (name, r.id.clone(), r.output.clone())
        })
        .collect();
    if json {
        let seeds: Vec<_> = rows
            .iter()
            .map(|(path, seed, provenance, origins)| {
                serde_json::json!({
                    "name": seed.name,
                    "path": path,
                    "sha256": seed.sha256,
                    "form": seed.form,
                    "provenance": provenance.as_str(),
                    "host_provided": provenance.is_host_provided(),
                    "origins": origins_json(origins),
                    "used_by": seed.used_by,
                })
            })
            .collect();
        return emit(serde_json::json!({
            "format": "ruix-seeds-v1",
            "derivations": roots.iter().map(|r| r.0.clone()).collect::<Vec<_>>(),
            "roots": roots
                .iter()
                .map(|(name, id, output)| serde_json::json!({"name": name, "id": id, "output": output}))
                .collect::<Vec<_>>(),
            "closure_derivations": derivation_count,
            "seeds": seeds,
            "counts": counts,
            "external_inputs": external
                .iter()
                .map(|(id, output)| serde_json::json!({"id": id, "output": output}))
                .collect::<Vec<_>>(),
        }));
    }
    let names: Vec<_> = roots.iter().map(|r| r.0.as_str()).collect();
    println!(
        "seed closure of {}: {} derivation(s), {} seed(s)",
        names.join(" "),
        derivation_count,
        rows.len()
    );
    for (path, seed, provenance, origins) in &rows {
        println!(
            "{}",
            seed_row(*provenance, &seed.name, path, &seed.sha256, origins)
        );
    }
    println!("counts: {}", counts_text(&counts));
    for (id, output) in &external {
        println!("external input (seeds not visible): {id} {output}");
    }
    Ok(())
}

fn usage() -> &'static str {
    "usage: ruix build <module.scm> [--store <directory>] [--bwrap <absolute-path>]\n       ruix system build <module.scm>... [--store <directory>] [--roots <json-file>]\n       ruix system import <manifest.json> --roots <json-file> [--store <directory>]\n       ruix import-seed <file> <sha256> <name> [--store <directory>]\n       ruix fetch-source <url> <sha256> <name> [--store <directory>]\n       ruix unpack-source <archive> <destination> <tar|tar.gz|tar.xz>\n       ruix closure <store-path>... [--store <directory>]\n       ruix check-repo [--scheme <directory>]\n       ruix check-recipes [--scheme <directory>]\n       ruix eval <module.scm>\n       ruix seeds [--json] <module.scm> [--store <directory>]\n       ruix seeds --inventory [--json] [--store <directory>]\n       ruix ctl [--socket <path>] <status|start <name>|stop <name>>"
}
fn options(
    args: &[String],
    accepted: &[&str],
) -> Result<(Vec<String>, std::collections::BTreeMap<String, String>), String> {
    let mut positional = Vec::new();
    let mut flags = std::collections::BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        let x = &args[i];
        if x.starts_with("--") {
            if !accepted.contains(&x.as_str()) {
                return Err(format!("unknown option {x}"));
            }
            i += 1;
            let value = args
                .get(i)
                .ok_or_else(|| format!("missing value for {x}"))?;
            if flags.insert(x.clone(), value.clone()).is_some() {
                return Err(format!("duplicate option {x}"));
            }
        } else {
            positional.push(x.clone());
        }
        i += 1;
    }
    Ok((positional, flags))
}
fn scheme_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("assemble[56] {e}"))?;
        let ty = entry.file_type().map_err(|e| format!("assemble[57] {e}"))?;
        if ty.is_symlink() {
            return Err(format!(
                "module tree contains symlink: {}",
                entry.path().display()
            ));
        }
        if ty.is_dir() {
            scheme_files(&entry.path(), files)?;
        } else if ty.is_file() && entry.path().extension().is_some_and(|s| s == "scm") {
            files.push(entry.path());
        }
    }
    Ok(())
}
fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let (cmd, rest) = args.split_first().ok_or_else(|| usage().to_owned())?;
    match cmd.as_str() {
        "image" => {
            if rest.first().is_some_and(|arg| arg == "select") {
                if rest.len() != 3 {
                    return Err("usage: ruix image select <disk.img> <generation-label>".into());
                }
                let image = Path::new(&rest[1]);
                let label = &rest[2];
                if !label
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                {
                    return Err("invalid Syslinux generation label".into());
                }
                let tmp = tempfile::tempdir().map_err(|e| format!("image select: {e}"))?;
                let cfg = tmp.path().join("syslinux.cfg");
                // Syslinux lives in the FAT partition beginning at the 1 MiB
                // disk offset. Point mtools at that partition inside the MBR
                // image instead of interpreting the whole disk as a FAT image.
                let fat_partition = format!("{}@@1048576", image.display());
                let status = std::process::Command::new("mcopy")
                    .args(["-i"])
                    .arg(&fat_partition)
                    .arg("::syslinux.cfg")
                    .arg(&cfg)
                    .status()
                    .map_err(|e| format!("mcopy: {e}"))?;
                if !status.success() {
                    return Err("cannot read syslinux.cfg from image".into());
                }
                let contents =
                    fs::read_to_string(&cfg).map_err(|e| format!("read syslinux.cfg: {e}"))?;
                if !contents
                    .lines()
                    .any(|line| line == format!("LABEL {label}"))
                {
                    return Err(format!("generation label not present: {label}"));
                }
                let updated = contents
                    .lines()
                    .map(|line| {
                        if line.starts_with("DEFAULT ") {
                            format!("DEFAULT {label}")
                        } else {
                            line.to_owned()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n";
                fs::write(&cfg, updated).map_err(|e| format!("write syslinux.cfg: {e}"))?;
                let status = std::process::Command::new("mcopy")
                    .args(["-o", "-i"])
                    .arg(&fat_partition)
                    .arg(&cfg)
                    .arg("::syslinux.cfg")
                    .status()
                    .map_err(|e| format!("mcopy: {e}"))?;
                if !status.success() {
                    return Err("cannot update syslinux.cfg in image".into());
                }
                fs::write(image.with_extension("next_boot"), format!("{label}\n"))
                    .map_err(|e| format!("persist next-boot pointer: {e}"))?;
                println!("next boot generation: {label}");
                return Ok(());
            }
            let (pos, opts) = options(
                rest,
                &[
                    "--store",
                    "--kernel",
                    "--busybox",
                    "--init",
                    "--ssh-shim",
                    "--output",
                    "--size-mib",
                ],
            )?;
            if pos.is_empty() {
                return Err(usage().into());
            }
            let required = |key: &str| {
                opts.get(key)
                    .map(PathBuf::from)
                    .ok_or_else(|| format!("image requires {key}"))
            };
            let store =
                ruix_store::Store::open(opts.get("--store").map(String::as_str).unwrap_or(".ruix"))
                    .map_err(|e| format!("assemble[58] {e}"))?;
            let size = opts
                .get("--size-mib")
                .map(|s| s.parse::<u64>())
                .transpose()
                .map_err(|e| format!("assemble[59] {e}"))?
                .unwrap_or(2048);
            assemble_image(
                &store,
                &pos,
                &required("--kernel")?,
                &required("--busybox")?,
                &required("--init")?,
                opts.get("--ssh-shim").map(Path::new),
                &required("--output")?,
                size,
            )?;
        }
        "system" if rest.first().is_some_and(|arg| arg == "import") => {
            let (pos, opts) = options(&rest[1..], &["--store", "--roots"])?;
            if pos.len() != 1 {
                return Err(
                    "usage: ruix system import <manifest.json> --roots <roots.json> [--store DIR]"
                        .into(),
                );
            }
            let roots_path = opts
                .get("--roots")
                .ok_or("system import requires --roots")?;
            let manifest: ruix_common::SystemManifest = serde_json::from_slice(
                &fs::read(&pos[0]).map_err(|e| format!("assemble[60] {e}"))?,
            )
            .map_err(|e| format!("assemble[61] {e}"))?;
            let roots: std::collections::BTreeMap<String, String> = serde_json::from_slice(
                &fs::read(roots_path).map_err(|e| format!("assemble[62] {e}"))?,
            )
            .map_err(|e| format!("assemble[63] {e}"))?;
            let mut store =
                ruix_store::Store::open(opts.get("--store").map(String::as_str).unwrap_or(".ruix"))
                    .map_err(|e| format!("assemble[64] {e}"))?;
            let generation = store
                .create_generation_with_roots(&manifest, &roots)
                .map_err(|e| format!("assemble[65] {e}"))?;
            println!("{}", generation.id);
        }
        "gc" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if !pos.is_empty() {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store =
                ruix_store::Store::open(path).map_err(|e| format!("assemble[66] {e}"))?;
            for object in store.gc().map_err(|e| format!("assemble[67] {e}"))? {
                println!("collected {object}");
            }
        }
        "ctl" => {
            let (pos, opts) = options(rest, &["--socket"])?;
            if pos.is_empty() {
                return Err(
                    "usage: ruix ctl [--socket <path>] <status|start <name>|stop <name>>".into(),
                );
            }
            let socket = opts
                .get("--socket")
                .map(String::as_str)
                .unwrap_or("/run/ruix/control.sock");
            let response = ruix_supervisor::control(socket, &pos.join(" "))
                .map_err(|e| format!("assemble[68] {e}"))?;
            if response.starts_with("error:") {
                return Err(response.trim().to_owned());
            }
            print!("{response}");
        }
        "system" => {
            let (sub, tail) = rest.split_first().ok_or_else(|| usage().to_owned())?;
            if sub != "build" {
                return Err(usage().into());
            }
            let (pos, opts) = options(tail, &["--store", "--roots"])?;
            if pos.is_empty() {
                return Err(usage().into());
            }
            let sources = pos
                .iter()
                .map(|p| fs::read_to_string(p).map_err(|e| format!("{p}: {e}")))
                .collect::<Result<Vec<_>, _>>()?;
            let refs = sources.iter().map(String::as_str).collect::<Vec<_>>();
            let manifest =
                ruix_evaluator::compose_systems(&refs).map_err(|e| format!("assemble[69] {e}"))?;
            let mut store =
                ruix_store::Store::open(opts.get("--store").map(String::as_str).unwrap_or(".ruix"))
                    .map_err(|e| format!("assemble[70] {e}"))?;
            let generation = if let Some(path) = opts.get("--roots") {
                let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
                let roots: std::collections::BTreeMap<String, String> =
                    serde_json::from_slice(&bytes)
                        .map_err(|e| format!("invalid package roots JSON: {e}"))?;
                store.create_generation_with_roots(&manifest, &roots)
            } else {
                store.create_generation(&manifest)
            }
            .map_err(|e| format!("assemble[71] {e}"))?;
            println!("{}", generation.path);
        }
        "check-repo" => {
            let (pos, opts) = options(rest, &["--scheme"])?;
            if !pos.is_empty() {
                return Err(usage().into());
            }
            let root = PathBuf::from(opts.get("--scheme").map(String::as_str).unwrap_or("scheme"));
            let mut files = Vec::new();
            for dir in ["packages", "services"] {
                scheme_files(&root.join(dir), &mut files)?;
            }
            files.sort();
            for f in &files {
                ruix_evaluator::evaluate_file(f).map_err(|e| format!("assemble[72] {e}"))?;
                println!("checked {}", f.display());
            }
            println!("checked {} module(s)", files.len());
        }
        "check-recipes" => {
            let (pos, opts) = options(rest, &["--scheme"])?;
            if !pos.is_empty() {
                return Err(usage().into());
            }
            let root = PathBuf::from(opts.get("--scheme").map(String::as_str).unwrap_or("scheme"));
            let mut files = Vec::new();
            scheme_files(&root.join("packages"), &mut files)?;
            files.sort();
            for f in &files {
                ruix_evaluator::evaluate_file(f).map_err(|e| format!("assemble[73] {e}"))?;
                println!("checked {}", f.display());
            }
            println!("checked {} package recipe(s)", files.len());
        }
        "eval" => {
            let (pos, _) = options(rest, &[])?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            let p = ruix_evaluator::evaluate_file(Path::new(&pos[0]))
                .map_err(|e| format!("assemble[74] {e}"))?;
            println!(
                "{}",
                String::from_utf8(
                    ruix_common::canonical_json(&p).map_err(|e| format!("assemble[75] {e}"))?
                )
                .map_err(|e| format!("assemble[76] {e}"))?
            );
        }
        "seeds" => seeds_command(rest)?,
        "closure" => {
            let (roots, opts) = options(rest, &["--store"])?;
            if roots.is_empty() {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let store = ruix_store::Store::open(path).map_err(|e| format!("assemble[77] {e}"))?;
            for logical in store
                .closure(&roots)
                .map_err(|e| format!("assemble[78] {e}"))?
            {
                println!("{logical}");
            }
        }
        "unpack-source" => {
            let (pos, _) = options(rest, &[])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let format = match pos[2].as_str() {
                "tar" => ruix_store::ArchiveFormat::Tar,
                "tar.gz" => ruix_store::ArchiveFormat::TarGz,
                "tar.xz" => ruix_store::ArchiveFormat::TarXz,
                _ => {
                    return Err(
                        "unsupported archive format (expected tar, tar.gz, or tar.xz)".into(),
                    );
                }
            };
            ruix_store::unpack_archive(Path::new(&pos[0]), Path::new(&pos[1]), format)
                .map_err(|e| format!("assemble[79] {e}"))?;
        }
        "fetch-source" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store =
                ruix_store::Store::open(path).map_err(|e| format!("assemble[80] {e}"))?;
            let result = store
                .fetch_source(&pos[0], &pos[1], &pos[2])
                .map_err(|e| format!("assemble[81] {e}"))?;
            println!("{result}");
        }
        "import-seed" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store =
                ruix_store::Store::open(path).map_err(|e| format!("assemble[82] {e}"))?;
            let result = store
                .import_seed(&pos[0], &pos[1], &pos[2])
                .map_err(|e| format!("assemble[83] {e}"))?;
            println!("{result}");
        }
        "build" => {
            let (pos, opts) = options(rest, &["--store", "--bwrap"])?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            // Evaluate and validate before opening the store or starting a builder.
            let plan = ruix_evaluator::evaluate_file(Path::new(&pos[0]))
                .map_err(|e| format!("assemble[84] {e}"))?;
            let mut store =
                ruix_store::Store::open(path).map_err(|e| format!("assemble[85] {e}"))?;
            let bwrap = Path::new(
                opts.get("--bwrap")
                    .map(String::as_str)
                    .unwrap_or("/usr/bin/bwrap"),
            );
            let result = store
                .build(&plan, bwrap)
                .map_err(|e| format!("assemble[86] {e}"))?;
            eprintln!(
                "built {}, reused {} derivation(s)",
                result.built.len(),
                result.reused.len()
            );
            for root in plan.roots {
                let meta = store
                    .output_metadata(&root.id, &root.output)
                    .map_err(|e| format!("assemble[87] {e}"))?
                    .ok_or("missing root output")?;
                println!("{}", meta.path);
            }
        }
        _ => return Err(usage().into()),
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    #[test]
    fn image_assembly_places_manifest_kernel_initramfs_and_syslinux_entry() {
        if !Path::new("/usr/sbin/mke2fs").exists() || !Path::new("/usr/sbin/debugfs").exists() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let store_dir = tmp.path().join("store");
        let seed = tmp.path().join("profile");
        fs::create_dir(&seed).unwrap();
        fs::write(seed.join("marker"), b"profile-data").unwrap();
        let mut store = ruix_store::Store::open(&store_dir).unwrap();
        let hash = format!("{:x}", {
            use sha2::Digest;
            sha2::Sha256::digest(b"profile-data")
        });
        let package = store
            .import_seed(&seed.join("marker"), &hash, "profile")
            .unwrap();
        let manifest = ruix_common::SystemManifest {
            ir_version: 1,
            name: "test".into(),
            packages: BTreeSet::from([package.clone()]),
            accounts: BTreeMap::new(),
            static_files: BTreeMap::new(),
            activation: vec![],
            services: BTreeMap::new(),
            provenance: BTreeMap::new(),
        };
        let generation = store
            .create_generation_with_roots(&manifest, &BTreeMap::from([(package.clone(), package)]))
            .unwrap();
        let kernel = tmp.path().join("kernel");
        let busybox = tmp.path().join("busybox");
        let init = tmp.path().join("ruix-init");
        fs::write(&kernel, b"kernel-fixture").unwrap();
        fs::write(&busybox, b"busybox-fixture").unwrap();
        fs::write(&init, b"init-fixture").unwrap();
        let image = tmp.path().join("disk.img");
        assemble_image(
            &store,
            &[generation.id.clone()],
            &kernel,
            &busybox,
            &init,
            None,
            &image,
            64,
        )
        .unwrap();
        let root_part = tmp.path().join("root.ext4");
        let mut disk = fs::File::open(&image).unwrap();
        use std::io::{Seek, SeekFrom};
        disk.seek(SeekFrom::Start(65 * 1024 * 1024)).unwrap();
        let mut partition = fs::File::create(&root_part).unwrap();
        std::io::copy(&mut disk, &mut partition).unwrap();
        for path in [
            "/etc/ruix/system.json",
            "/boot/vmlinuz",
            "/boot/initramfs.cpio.gz",
            "/sbin/ruix-init",
        ] {
            let output = std::process::Command::new("/usr/sbin/debugfs")
                .args(["-R", &format!("stat {path}")])
                .arg(&root_part)
                .output()
                .unwrap();
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("Type:"),
                "missing {path}"
            );
        }
        let fat = format!("{}@@1048576", image.display());
        let output = std::process::Command::new("mdir")
            .args(["-a", "-i", &fat, "::"])
            .output()
            .unwrap();
        assert!(output.status.success(), "FAT boot partition missing");
        let listing = String::from_utf8_lossy(&output.stdout);
        assert!(
            listing.contains("syslinux cfg")
                && listing.contains("ldlinux  sys")
                && listing.contains("vmlinuz")
                && listing.contains("initramfs.cpio.gz"),
            "missing Syslinux files: {listing}"
        );
        let output = std::process::Command::new("mtype")
            .args(["-i", &fat, "::syslinux.cfg"])
            .output()
            .unwrap();
        let config = String::from_utf8_lossy(&output.stdout);
        assert!(
            config.contains(&format!("DEFAULT {}", generation.id))
                && config.contains(&format!("LABEL {}", generation.id))
                && config.contains("INITRD /initramfs.cpio.gz")
                && config.contains("root=LABEL=RUIXROOT")
        );
        let mbr = fs::read(&image).unwrap();
        assert_eq!(&mbr[510..512], &[0x55, 0xaa]);
        assert_eq!(mbr[450], 0x0c);
        assert_eq!(mbr[466], 0x83);
    }
}
