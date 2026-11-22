use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = dst.join(entry.file_name());
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), target).map_err(|e| e.to_string())?;
        } else if ty.is_symlink() {
            let link = fs::read_link(entry.path()).map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(link, target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn assemble_image(
    store: &ruix_store::Store,
    generation: &str,
    kernel: &Path,
    busybox: &Path,
    init: &Path,
    output: &Path,
    size_mib: u64,
) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let generation = store
        .generations()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|g| g.id == generation || g.path == generation)
        .ok_or("generation not retained")?;
    let backing = store
        .backing_path(&generation.path)
        .map_err(|e| e.to_string())?;
    let manifest = fs::read(backing.join("manifest.json")).map_err(|e| e.to_string())?;
    let refs: Vec<String> = serde_json::from_slice(
        &fs::read(backing.join("references.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let closure = store.closure(&refs).map_err(|e| e.to_string())?;
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = scratch.path().join("root");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for logical in closure {
        let object = store.backing_path(&logical).map_err(|e| e.to_string())?;
        let target = root
            .join("ruix/store")
            .join(logical.trim_start_matches("/ruix/store/"));
        if object.is_dir() {
            copy_tree(&object, &target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::copy(object, target).map_err(|e| e.to_string())?;
        }
    }
    fs::create_dir_all(root.join("etc/ruix")).map_err(|e| e.to_string())?;
    let system: ruix_common::SystemManifest =
        serde_json::from_slice(&manifest).map_err(|e| e.to_string())?;
    fs::write(root.join("etc/ruix/system.json"), &manifest).map_err(|e| e.to_string())?;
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
        fs::write(root.join("etc/passwd"), passwd).map_err(|e| e.to_string())?;
        fs::write(root.join("etc/group"), groups).map_err(|e| e.to_string())?;
    }
    for (path, content) in &system.static_files {
        let rel = path
            .strip_prefix('/')
            .ok_or("manifest static path must be absolute")?;
        let target = root.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(target, content).map_err(|e| e.to_string())?;
    }
    for (path, data) in [
        ("etc/passwd", b"root:x:0:0:root:/root:/bin/sh\n".as_slice()),
        ("etc/group", b"root:x:0:\n".as_slice()),
    ] {
        let dest = root.join(path);
        if !dest.exists() {
            if let Some(p) = dest.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::write(dest, data).map_err(|e| e.to_string())?;
        }
    }
    fs::create_dir_all(root.join("boot")).map_err(|e| e.to_string())?;
    fs::copy(kernel, root.join("boot/vmlinuz")).map_err(|e| e.to_string())?;
    let conf = format!(
        "DEFAULT ruix\nPROMPT 1\nTIMEOUT 50\nLABEL ruix\n  LINUX /boot/vmlinuz\n  INITRD /boot/initramfs.cpio.gz\n  APPEND root=LABEL=RUIXROOT rw\n"
    );
    fs::write(root.join("boot/syslinux.cfg"), conf).map_err(|e| e.to_string())?;

    let initrd = scratch.path().join("initrd");
    fs::create_dir_all(initrd.join("bin")).map_err(|e| e.to_string())?;
    fs::create_dir_all(initrd.join("dev")).map_err(|e| e.to_string())?;
    fs::create_dir_all(initrd.join("proc")).map_err(|e| e.to_string())?;
    fs::create_dir_all(initrd.join("sys")).map_err(|e| e.to_string())?;
    fs::create_dir_all(initrd.join("newroot")).map_err(|e| e.to_string())?;
    fs::copy(busybox, initrd.join("bin/busybox")).map_err(|e| e.to_string())?;
    let script = b"#!/bin/busybox sh\n/bin/busybox --install -s /bin\nmount -t proc proc /proc\nmount -t sysfs sysfs /sys\nmount -t devtmpfs devtmpfs /dev || true\n/bin/busybox mdev -s || true\n/bin/busybox ip link set lo up 2>/dev/null || true\nwhile :; do\n  for disk in /dev/sd* /dev/vd* /dev/hd*; do\n    [ -b \"$disk\" ] || continue\n    mount -t ext4 -o rw \"$disk\" /newroot 2>/dev/null || continue\n    if [ -f /newroot/etc/ruix/system.json ]; then\n      exec /bin/busybox switch_root /newroot /sbin/ruix-init /etc/ruix/system.json\n    fi\n    umount /newroot\n  done\n  /bin/busybox sleep 1\ndone\n";
    fs::write(initrd.join("init"), script).map_err(|e| e.to_string())?;
    fs::set_permissions(initrd.join("init"), fs::Permissions::from_mode(0o755))
        .map_err(|e| e.to_string())?;
    fs::create_dir_all(root.join("sbin")).map_err(|e| e.to_string())?;
    fs::copy(init, root.join("sbin/ruix-init")).map_err(|e| e.to_string())?;
    let cpio = std::process::Command::new("sh")
        .arg("-c")
        .arg("find . -print0 | cpio --null -o -H newc | gzip -9 > \"$1\"")
        .arg("sh")
        .arg(root.join("boot/initramfs.cpio.gz"))
        .current_dir(&initrd)
        .status()
        .map_err(|e| e.to_string())?;
    if !cpio.success() {
        return Err("cpio initramfs creation failed".into());
    }
    if output.exists() {
        return Err(format!("refusing to overwrite {}", output.display()));
    }
    let status = std::process::Command::new("/usr/sbin/mke2fs")
        .args(["-q", "-t", "ext4", "-F", "-L", "RUIXROOT", "-d"])
        .arg(&root)
        .arg(output)
        .arg(format!("{}M", size_mib))
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("mke2fs failed".into());
    }
    Ok(())
}

fn usage() -> &'static str {
    "usage: ruix build <module.scm> [--store <directory>] [--bwrap <absolute-path>]\n       ruix system build <module.scm>... [--store <directory>] [--roots <json-file>]\n       ruix import-seed <file> <sha256> <name> [--store <directory>]\n       ruix fetch-source <url> <sha256> <name> [--store <directory>]\n       ruix unpack-source <archive> <destination> <tar|tar.gz|tar.xz>\n       ruix closure <store-path>... [--store <directory>]\n       ruix check-repo [--scheme <directory>]\n       ruix check-recipes [--scheme <directory>]\n       ruix eval <module.scm>\n       ruix ctl [--socket <path>] <status|start <name>|stop <name>>"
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
        let entry = entry.map_err(|e| e.to_string())?;
        let ty = entry.file_type().map_err(|e| e.to_string())?;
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
            let (pos, opts) = options(
                rest,
                &[
                    "--store",
                    "--kernel",
                    "--busybox",
                    "--init",
                    "--output",
                    "--size-mib",
                ],
            )?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            let required = |key: &str| {
                opts.get(key)
                    .map(PathBuf::from)
                    .ok_or_else(|| format!("image requires {key}"))
            };
            let store =
                ruix_store::Store::open(opts.get("--store").map(String::as_str).unwrap_or(".ruix"))
                    .map_err(|e| e.to_string())?;
            let size = opts
                .get("--size-mib")
                .map(|s| s.parse::<u64>())
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or(2048);
            assemble_image(
                &store,
                &pos[0],
                &required("--kernel")?,
                &required("--busybox")?,
                &required("--init")?,
                &required("--output")?,
                size,
            )?;
        }
        "gc" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if !pos.is_empty() {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            for object in store.gc().map_err(|e| e.to_string())? {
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
            let response =
                ruix_supervisor::control(socket, &pos.join(" ")).map_err(|e| e.to_string())?;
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
            let manifest = ruix_evaluator::compose_systems(&refs).map_err(|e| e.to_string())?;
            let mut store =
                ruix_store::Store::open(opts.get("--store").map(String::as_str).unwrap_or(".ruix"))
                    .map_err(|e| e.to_string())?;
            let generation = if let Some(path) = opts.get("--roots") {
                let bytes = fs::read(path).map_err(|e| format!("{path}: {e}"))?;
                let roots: std::collections::BTreeMap<String, String> =
                    serde_json::from_slice(&bytes)
                        .map_err(|e| format!("invalid package roots JSON: {e}"))?;
                store.create_generation_with_roots(&manifest, &roots)
            } else {
                store.create_generation(&manifest)
            }
            .map_err(|e| e.to_string())?;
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
                ruix_evaluator::evaluate_file(f).map_err(|e| e.to_string())?;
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
                ruix_evaluator::evaluate_file(f).map_err(|e| e.to_string())?;
                println!("checked {}", f.display());
            }
            println!("checked {} package recipe(s)", files.len());
        }
        "eval" => {
            let (pos, _) = options(rest, &[])?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            let p = ruix_evaluator::evaluate_file(Path::new(&pos[0])).map_err(|e| e.to_string())?;
            println!(
                "{}",
                String::from_utf8(ruix_common::canonical_json(&p).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?
            );
        }
        "closure" => {
            let (roots, opts) = options(rest, &["--store"])?;
            if roots.is_empty() {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            for logical in store.closure(&roots).map_err(|e| e.to_string())? {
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
                .map_err(|e| e.to_string())?;
        }
        "fetch-source" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            let result = store
                .fetch_source(&pos[0], &pos[1], &pos[2])
                .map_err(|e| e.to_string())?;
            println!("{result}");
        }
        "import-seed" => {
            let (pos, opts) = options(rest, &["--store"])?;
            if pos.len() != 3 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            let mut store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            let result = store
                .import_seed(&pos[0], &pos[1], &pos[2])
                .map_err(|e| e.to_string())?;
            println!("{result}");
        }
        "build" => {
            let (pos, opts) = options(rest, &["--store", "--bwrap"])?;
            if pos.len() != 1 {
                return Err(usage().into());
            }
            let path = opts.get("--store").map(String::as_str).unwrap_or(".ruix");
            // Evaluate and validate before opening the store or starting a builder.
            let plan =
                ruix_evaluator::evaluate_file(Path::new(&pos[0])).map_err(|e| e.to_string())?;
            let mut store = ruix_store::Store::open(path).map_err(|e| e.to_string())?;
            let bwrap = Path::new(
                opts.get("--bwrap")
                    .map(String::as_str)
                    .unwrap_or("/usr/bin/bwrap"),
            );
            let result = store.build(&plan, bwrap).map_err(|e| e.to_string())?;
            eprintln!(
                "built {}, reused {} derivation(s)",
                result.built.len(),
                result.reused.len()
            );
            for root in plan.roots {
                let meta = store
                    .output_metadata(&root.id, &root.output)
                    .map_err(|e| e.to_string())?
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
        let image = tmp.path().join("root.ext4");
        assemble_image(&store, &generation.id, &kernel, &busybox, &init, &image, 64).unwrap();
        for path in [
            "/etc/ruix/system.json",
            "/boot/vmlinuz",
            "/boot/initramfs.cpio.gz",
            "/boot/syslinux.cfg",
            "/sbin/ruix-init",
        ] {
            let output = std::process::Command::new("/usr/sbin/debugfs")
                .args(["-R", &format!("stat {path}")])
                .arg(&image)
                .output()
                .unwrap();
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("Type:"),
                "missing {path}"
            );
        }
        let output = std::process::Command::new("/usr/sbin/debugfs")
            .args(["-R", "cat /boot/syslinux.cfg"])
            .arg(&image)
            .output()
            .unwrap();
        let config = String::from_utf8_lossy(&output.stdout);
        assert!(
            config.contains("DEFAULT ruix")
                && config.contains("INITRD /boot/initramfs.cpio.gz")
                && config.contains("root=LABEL=RUIXROOT")
        );
    }
}
