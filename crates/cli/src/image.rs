//! Bootable disk image assembly (`ruix image`) and next-boot selection
//! (`ruix image select`).
//!
//! # Layout
//!
//! The image has an MBR with a FAT boot partition (Syslinux, kernel,
//! initramfs) and an ext4 root labelled `RUIXROOT`. The root holds:
//!
//! - `/ruix/store/...`: the union of every selected generation's closure;
//! - `/ruix/generations/<id>/`: one complete root view per generation:
//!   `etc/` (passwd, group, shadow, `ruix/system.json` and the generation's
//!   static files under `/etc`), `managed-files` (the `/etc` paths above) and
//!   `profile`, a symlink to the generation's profile store path;
//! - `/ruix/current`: a symlink to `generations/<id>` for the booted
//!   generation; `/bin`, `/lib` and `/libexec` link through
//!   `/ruix/current/profile/`, so each generation runs its own userland;
//! - `/etc`: a real, mutable directory. At every boot the initramfs removes the
//!   `/etc` files the previously booted generation managed (listed in
//!   `/etc/ruix/managed-files`), copies the selected generation's `etc/` over
//!   `/etc`, points `/ruix/current` at it and starts `steelman` with
//!   `/etc/ruix/system.json`. Files no generation manages (SSH host keys,
//!   mutable configuration) survive rollbacks. `steelman` then applies the
//!   manifest's static files outside `/etc` itself.
//!
//! The selected generation comes from `ruix_generation=<id>` on the kernel
//! command line, which `ruix image select` changes through Syslinux's
//! `DEFAULT`. A missing generation falls back to `/ruix/current`.
//!
//! Every inode in the root filesystem is owned by uid 0/gid 0, except account
//! home directories, which belong to their account (`/`, `/var/empty` and
//! system directories stay root-owned).
//!
//! The generation's profile is its only package, or, when it lists several,
//! the package named by its `provenance.profile` entry.
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ffi::OsString,
    fs,
    io::{Seek, SeekFrom, Write},
    os::unix::fs::PermissionsExt,
    path::{Component, Path, PathBuf},
    process::Command,
};

/// Megabytes of the FAT boot partition.
/// Room for a kernel per generation and CPU microcode (all of Intel's is
/// 19 MiB, once per version).
pub(crate) const BOOT_MIB: u64 = 256;
/// First sector of the boot partition (1 MiB alignment).
const BOOT_START: u32 = 2048;
const ROOT_LABEL: &str = "RUIXROOT";

/// The tools `ruix image` runs: found on the host (`discover`), or taken
/// from a tools profile in the store (`from_dir`, Phase 7 R6:
/// `scheme/lib/image-tools.scm`).
#[derive(Debug, Clone)]
pub struct ImageTools {
    pub mke2fs: PathBuf,
    pub debugfs: PathBuf,
    pub mformat: PathBuf,
    pub mcopy: PathBuf,
    pub syslinux: PathBuf,
    pub mbr: PathBuf,
    /// The tools profile's `bin`, the Syslinux installer's `PATH` (it runs
    /// `mattrib` and `mcopy` itself); `None` keeps the caller's `PATH`.
    pub bin_dir: Option<PathBuf>,
    /// Holds `bin_dir` for `from_dir` (dropped with the tools).
    _scratch: Option<std::sync::Arc<tempfile::TempDir>>,
}

const MBR_LOCATIONS: [&str; 4] = [
    "/usr/lib/SYSLINUX/mbr.bin",
    "/usr/lib/syslinux/bios/mbr.bin",
    "/usr/share/syslinux/mbr.bin",
    "/usr/lib/syslinux/mbr/mbr.bin",
];

/// Find an executable on `PATH` or in the usual sbin directories.
pub fn find_tool(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(["/usr/sbin", "/sbin", "/usr/bin", "/bin"].map(PathBuf::from))
        .map(|dir| dir.join(name))
        .find(|candidate| {
            fs::metadata(candidate)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

impl ImageTools {
    /// Locate every tool, or report all missing ones. `RUIX_SYSLINUX_MBR`
    /// overrides the `mbr.bin` search.
    pub fn discover() -> Result<Self, String> {
        let mut missing = Vec::new();
        let mut tool = |name: &str| {
            find_tool(name).unwrap_or_else(|| {
                missing.push(name.to_string());
                PathBuf::new()
            })
        };
        let tools = ImageTools {
            mke2fs: tool("mke2fs"),
            debugfs: tool("debugfs"),
            mformat: tool("mformat"),
            mcopy: tool("mcopy"),
            syslinux: tool("syslinux"),
            mbr: PathBuf::new(),
            bin_dir: None,
            _scratch: None,
        };
        let mbr = std::env::var_os("RUIX_SYSLINUX_MBR")
            .map(PathBuf::from)
            .into_iter()
            .chain(MBR_LOCATIONS.iter().map(PathBuf::from))
            .find(|p| p.is_file());
        if mbr.is_none() {
            missing.push(format!(
                "Syslinux mbr.bin (set RUIX_SYSLINUX_MBR or install it at one of {})",
                MBR_LOCATIONS.join(", ")
            ));
        }
        if !missing.is_empty() {
            return Err(format!(
                "ruix image needs these host tools: {}",
                missing.join("; ")
            ));
        }
        Ok(ImageTools {
            mbr: mbr.unwrap_or_default(),
            ..tools
        })
    }

    /// Every tool from one directory: `bin/{mke2fs,debugfs,mformat,mcopy,
    /// mattrib,syslinux}` and `share/syslinux/mbr.bin` (the
    /// image-tools-profile store output), or report all missing ones.
    ///
    /// Paths under `/ruix/store/`, the directory itself and its links'
    /// targets, resolve through `store` when one is given, so a profile
    /// works from a store kept anywhere. The resolved tools are linked
    /// into a scratch `bin/`, the Syslinux installer's `PATH`.
    pub fn from_dir(dir: &Path, store: Option<&ruix_store::Store>) -> Result<Self, String> {
        let resolve = |path: &Path| -> Option<PathBuf> {
            let mut path = path.to_path_buf();
            for _ in 0..16 {
                if let (Some(store), Ok(rest)) = (store, path.strip_prefix("/ruix/store")) {
                    let mut parts = rest.components();
                    let first = parts.next()?.as_os_str().to_str()?.to_owned();
                    path = store
                        .backing_path(&format!("/ruix/store/{first}"))
                        .ok()?
                        .join(parts.as_path());
                }
                match fs::read_link(&path) {
                    Ok(target) => path = path.parent()?.join(target),
                    Err(_) => return path.is_file().then_some(path),
                }
            }
            None
        };
        let dir = resolve(dir)
            .or_else(|| {
                // A directory is not a file: resolve a child, then step back.
                resolve(&dir.join("bin")).and_then(|bin| bin.parent().map(Path::to_path_buf))
            })
            .unwrap_or_else(|| dir.to_path_buf());
        let scratch = tempfile::tempdir().map_err(|e| format!("image tools: {e}"))?;
        let bin = scratch.path().join("bin");
        fs::create_dir(&bin).map_err(|e| format!("image tools: {e}"))?;
        let mut missing = Vec::new();
        let mut tool = |relative: &str| -> PathBuf {
            let name = Path::new(relative).file_name().unwrap_or_default();
            match resolve(&dir.join(relative)) {
                Some(real) => {
                    let link = bin.join(name);
                    if let Err(e) = std::os::unix::fs::symlink(&real, &link) {
                        missing.push(format!("{relative} ({e})"));
                    }
                    link
                }
                None => {
                    missing.push(relative.to_owned());
                    PathBuf::new()
                }
            }
        };
        let tools = ImageTools {
            mke2fs: tool("bin/mke2fs"),
            debugfs: tool("bin/debugfs"),
            mformat: tool("bin/mformat"),
            mcopy: tool("bin/mcopy"),
            syslinux: tool("bin/syslinux"),
            mbr: tool("share/syslinux/mbr.bin"),
            bin_dir: Some(bin.clone()),
            _scratch: Some(std::sync::Arc::new(scratch)),
        };
        tool("bin/mattrib");
        if !missing.is_empty() {
            return Err(format!(
                "image tools directory {} lacks: {}",
                dir.display(),
                missing.join(", ")
            ));
        }
        Ok(tools)
    }
}

/// Validate the root partition size and return its sector count.
pub fn root_sectors(size_mib: u64) -> Result<u32, String> {
    let boot_sectors = (BOOT_MIB * 2048) as u32;
    let root_start = BOOT_START + boot_sectors;
    let max_mib = u64::from(u32::MAX - root_start) / 2048;
    if size_mib == 0 || size_mib > max_mib {
        return Err(format!(
            "--size-mib must be between 1 and {max_mib} (MBR partitions are limited to 2 TiB)"
        ));
    }
    Ok((size_mib * 2048) as u32)
}

/// Clear group and world write permission on every directory under `dir`
/// (symlinks are not followed), except sticky directories such as /tmp.
/// Staging directories are created under the caller's umask, and mke2fs -d
/// and cpio copy their modes: without this, an image built with umask 002
/// has group-writable /etc directories, which sshd's StrictModes rejects.
fn normalize_dir_modes(dir: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(dir).map_err(|e| format!("inspect {}: {e}", dir.display()))?;
    if !meta.is_dir() {
        return Ok(());
    }
    let mode = meta.permissions().mode() & 0o7777;
    if mode & 0o1000 == 0 && mode & 0o022 != 0 {
        fs::set_permissions(dir, fs::Permissions::from_mode(mode & !0o022))
            .map_err(|e| format!("chmod {}: {e}", dir.display()))?;
    }
    for entry in fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("read entry in {}: {e}", dir.display()))?;
        if entry
            .file_type()
            .map_err(|e| format!("inspect {}: {e}", entry.path().display()))?
            .is_dir()
        {
            normalize_dir_modes(&entry.path())?;
        }
    }
    Ok(())
}

pub(crate) fn copy_tree(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("read entry in {}: {e}", src.display()))?;
        let target = dst.join(entry.file_name());
        let ty = entry
            .file_type()
            .map_err(|e| format!("inspect {}: {e}", entry.path().display()))?;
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
            let link = fs::read_link(entry.path())
                .map_err(|e| format!("read link {}: {e}", entry.path().display()))?;
            if target.symlink_metadata().is_ok() {
                fs::remove_file(&target)
                    .map_err(|e| format!("replace {} for relink: {e}", target.display()))?;
            }
            std::os::unix::fs::symlink(link, &target)
                .map_err(|e| format!("link {}: {e}", target.display()))?;
        }
    }
    Ok(())
}

pub(crate) fn write_file(path: &Path, data: &[u8], mode: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    fs::write(path, data).map_err(|e| format!("write {}: {e}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|e| format!("chmod {}: {e}", path.display()))
}

/// Resolve `path` (absolute, as seen inside the image) to a file under
/// `root`, following symlinks only inside `root`.
pub fn resolve_in_root(root: &Path, path: &str) -> Result<PathBuf, String> {
    let mut queue: VecDeque<OsString> = Path::new(path)
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_os_string()),
            Component::ParentDir => Some("..".into()),
            _ => None,
        })
        .collect();
    let mut resolved = PathBuf::new();
    let mut hops = 0;
    while let Some(part) = queue.pop_front() {
        if part == ".." {
            resolved.pop();
            continue;
        }
        let candidate = resolved.join(&part);
        let full = root.join(&candidate);
        let meta = fs::symlink_metadata(&full)
            .map_err(|e| format!("resolve {path} in image: {}: {e}", candidate.display()))?;
        if meta.file_type().is_symlink() {
            hops += 1;
            if hops > 40 {
                return Err(format!("resolve {path} in image: too many symlinks"));
            }
            let target =
                fs::read_link(&full).map_err(|e| format!("read link {}: {e}", full.display()))?;
            if target.is_absolute() {
                resolved = PathBuf::new();
            }
            let mut next: VecDeque<OsString> = target
                .components()
                .filter_map(|c| match c {
                    Component::Normal(n) => Some(n.to_os_string()),
                    Component::ParentDir => Some("..".into()),
                    _ => None,
                })
                .collect();
            next.extend(queue);
            queue = next;
        } else {
            resolved = candidate;
        }
    }
    Ok(root.join(resolved))
}

/// The initramfs `/init` script. It finds the root by its ext4 label,
/// mounts it read-only, checks it, remounts it read-write, installs the
/// selected generation's `/etc` and switches root to `steelman`.
pub fn initramfs_script() -> String {
    format!(
        r#"#!/bin/busybox sh
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev || true
/bin/busybox mdev -s || true
# mdev gives the nodes it touches mode 0660, and devtmpfs is one instance
# shared with the root system: restore the devices every account uses.
chmod 666 /dev/null /dev/zero /dev/full /dev/random /dev/urandom /dev/tty 2>/dev/null || true
mkdir -p /dev/shm && chmod 1777 /dev/shm || true
/bin/busybox ip link set lo up 2>/dev/null || true
generation=$(sed -n 's/.*ruix_generation=\([^ ]*\).*/\1/p' /proc/cmdline)
root_device=
while [ -z "$root_device" ]; do
  for disk in /dev/sd* /dev/vd* /dev/hd*; do
    [ -b "$disk" ] || continue
    # The ext4 volume label is 16 bytes at offset 1144 (superblock + 120).
    disk_label=$(dd if="$disk" bs=1 skip=1144 count=16 2>/dev/null | tr -d '\000')
    [ "$disk_label" = "{ROOT_LABEL}" ] || continue
    mount -t ext4 -o ro "$disk" /newroot 2>/dev/null || continue
    if [ -d /newroot/ruix/generations ] && [ -x /newroot/sbin/steelman ]; then
      root_device=$disk
      break
    fi
    umount /newroot
  done
  [ -n "$root_device" ] || sleep 1
done
echo "initramfs: root $root_device (LABEL={ROOT_LABEL})" >/dev/console
mount -o remount,rw /newroot
generations=/newroot/ruix/generations
case "$generation" in
  ''|*/*|.*) generation= ;;
esac
if [ -z "$generation" ] || [ ! -d "$generations/$generation" ]; then
  fallback=$(readlink /newroot/ruix/current)
  echo "initramfs: generation '$generation' not found; using ${{fallback##*/}}" >/dev/console
  generation=${{fallback##*/}}
fi
selected=$generations/$generation
# Passwords set with passwd (hashes in the old /etc/shadow) are kept for
# the accounts the generation has (ruix_common::keep_passwords).
[ -f /newroot/etc/shadow ] && cp /newroot/etc/shadow /newroot/etc/.shadow.ruix-old
if [ -f /newroot/etc/ruix/managed-files ]; then
  while IFS= read -r path; do
    case "$path" in
      /etc/*) rm -f "/newroot$path" ;;
    esac
  done < /newroot/etc/ruix/managed-files
fi
mkdir -p /newroot/etc
cp -a "$selected/etc/." /newroot/etc/
if [ -f /newroot/etc/.shadow.ruix-old ]; then
  awk -F: 'NR == FNR {{ if ($2 ~ /^[$][^:]+$/ && length($2) > 3) kept[$1] = $0; next }}
           ($1 in kept) {{ print kept[$1]; next }} {{ print }}' \
    /newroot/etc/.shadow.ruix-old "$selected/etc/shadow" > /newroot/etc/.shadow.ruix-new &&
    chmod 600 /newroot/etc/.shadow.ruix-new &&
    mv /newroot/etc/.shadow.ruix-new /newroot/etc/shadow
  rm -f /newroot/etc/.shadow.ruix-old /newroot/etc/.shadow.ruix-new
fi
cp "$selected/managed-files" /newroot/etc/ruix/managed-files
ln -sfn "generations/$generation" /newroot/ruix/current
sync
echo "initramfs: manifest discovered for generation $generation" >/dev/console
mount -t proc proc /newroot/proc || true
mount -t sysfs sysfs /newroot/sys || true
mount -t devtmpfs devtmpfs /newroot/dev || true
# Version 2 systems configure the network with their services; version 1
# manifests keep the QEMU user-network address they were written for.
if grep -q '"ir_version":1[,}}]' "$selected/etc/ruix/system.json"; then
  ip link set eth0 up || true
  ip addr add 10.0.2.15/24 dev eth0 || true
  ip route add default via 10.0.2.2 || true
fi
exec switch_root /newroot /sbin/steelman /etc/ruix/system.json
"#
    )
}

pub(crate) struct SelectedGeneration {
    pub id: String,
    pub manifest_bytes: Vec<u8>,
    pub manifest: ruix_common::SystemManifest,
    pub profile: Option<String>,
    /// Resolved store paths, in package-identifier order.
    pub references: Vec<String>,
}

/// The profile store path of a generation: its only package, or the
/// package named by `provenance.profile` when there are several.
pub(crate) fn choose_profile(
    id: &str,
    manifest: &ruix_common::SystemManifest,
    references: &[String],
) -> Result<Option<String>, String> {
    if references.len() != manifest.packages.len() {
        return Err(format!(
            "generation {id}: references.json does not match its packages"
        ));
    }
    // references.json lists resolved paths in package-identifier order.
    let resolved: BTreeMap<&String, &String> = manifest.packages.iter().zip(references).collect();
    let chosen = match resolved.len() {
        0 => return Ok(None),
        1 => resolved.values().next().copied(),
        _ => {
            let name = manifest.provenance.get("profile").ok_or_else(|| {
                format!(
                    "generation {id} has {} packages; set provenance.profile to the profile package",
                    resolved.len()
                )
            })?;
            Some(*resolved.get(name).ok_or_else(|| {
                format!("generation {id}: provenance.profile {name} is not one of its packages")
            })?)
        }
    };
    Ok(chosen.map(|p| {
        if p.starts_with("/ruix/store/") {
            p.clone()
        } else {
            format!("/ruix/store/{p}")
        }
    }))
}

fn is_system_dir(path: &str) -> bool {
    matches!(
        path,
        "/" | "/var/empty"
            | "/bin"
            | "/boot"
            | "/dev"
            | "/etc"
            | "/lib"
            | "/libexec"
            | "/proc"
            | "/run"
            | "/sbin"
            | "/sys"
            | "/tmp"
            | "/usr"
            | "/var"
    ) || path == "/ruix"
        || path.starts_with("/ruix/")
}

/// Inputs to [`assemble_image`].
pub struct ImageRequest<'a> {
    pub generation_ids: &'a [String],
    pub kernel: &'a Path,
    pub busybox: &'a Path,
    pub init: &'a Path,
    /// A static `ruix` for the machine, installed as `/sbin/ruix`.
    pub ruix: Option<&'a Path>,
    /// Logical store path of a registered `setgroups` shim seed, or of a
    /// file inside a registered build output.
    pub ssh_shim: Option<&'a str>,
    pub output: &'a Path,
    pub size_mib: u64,
    /// GRUB's standalone `BOOTX64.EFI` (provenance `grub-efi`): the image
    /// also boots on UEFI machines, its boot partition an EFI system
    /// partition.
    pub grub_efi: Option<&'a Path>,
}

pub fn assemble_image(
    store: &ruix_store::Store,
    tools: &ImageTools,
    request: &ImageRequest,
) -> Result<(), String> {
    let root_sectors = root_sectors(request.size_mib)?;
    if request.generation_ids.is_empty() {
        return Err("at least one generation is required".into());
    }
    if request.output.symlink_metadata().is_ok() && !is_block_device(request.output) {
        return Err(format!(
            "refusing to overwrite {}",
            request.output.display()
        ));
    }
    let mut selected = Vec::new();
    let mut closure_refs = BTreeSet::new();
    for id in request.generation_ids {
        let generation = load_generation(store, id)?;
        if selected
            .iter()
            .any(|s: &SelectedGeneration| s.id == generation.id)
        {
            return Err(format!("generation listed twice: {id}"));
        }
        closure_refs.extend(generation.references.iter().cloned());
        selected.push(generation);
    }
    let closure_refs: Vec<String> = closure_refs.into_iter().collect();

    let scratch = tempfile::tempdir().map_err(|e| format!("create scratch directory: {e}"))?;
    let root = scratch.path().join("root");
    fs::create_dir_all(&root).map_err(|e| format!("create image root: {e}"))?;
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("chmod image root: {e}"))?;
    // /ruix is a real store on the machine (`ruix --store /ruix`): the
    // closure with its metadata, and every generation, rooted.
    let written = (|| {
        let mut image_store = ruix_store::Store::open(root.join("ruix"))
            .map_err(|e| format!("create the image's store: {e}"))?;
        image_store
            .copy_closure_from(store, &closure_refs)
            .map_err(|e| format!("copy the closure into the image's store: {e}"))?;
        for generation in &selected {
            let roots = generation
                .manifest
                .packages
                .iter()
                .cloned()
                .zip(generation.references.iter().cloned())
                .collect();
            image_store
                .create_generation_with_roots(&generation.manifest, &roots)
                .map_err(|e| format!("generation {} in the image's store: {e}", generation.id))?;
        }
        drop(image_store);
        // The store links its roots by absolute backing path, which here is
        // the scratch directory; on the machine the store is /ruix.
        let scratch_store = fs::canonicalize(root.join("ruix")).map_err(|e| e.to_string())?;
        for dir in ["gc-roots", "roots"] {
            let Ok(entries) = fs::read_dir(root.join("ruix").join(dir)) else {
                continue;
            };
            for entry in entries.flatten() {
                let link = entry.path();
                let Ok(target) = fs::read_link(&link) else {
                    continue;
                };
                if let Ok(rest) = target.strip_prefix(&scratch_store) {
                    fs::remove_file(&link).map_err(|e| e.to_string())?;
                    std::os::unix::fs::symlink(Path::new("/ruix").join(rest), &link)
                        .map_err(|e| format!("relink {}: {e}", link.display()))?;
                }
            }
        }
        Ok::<(), String>(())
    })();
    let _ = fs::remove_file(root.join("ruix/lock"));
    if let Err(e) = written {
        make_writable(&root);
        return Err(e);
    }
    let result = assemble_root(
        store,
        tools,
        request,
        &selected,
        &root,
        scratch.path(),
        root_sectors,
    );
    make_writable(&root);
    result
}

/// Make every directory under `dir` writable again (store objects are
/// read-only), so a scratch tree can be removed.
pub(crate) fn make_writable(dir: &Path) {
    if let Ok(meta) = fs::symlink_metadata(dir)
        && meta.is_dir()
    {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                make_writable(&entry.path());
            }
        }
    }
}

/// Read a retained generation of `store` (by ID or store path).
pub(crate) fn load_generation(
    store: &ruix_store::Store,
    id: &str,
) -> Result<SelectedGeneration, String> {
    let retained = store
        .generations()
        .map_err(|e| format!("list generations: {e}"))?;
    let generation = retained
        .iter()
        .find(|g| g.id == id || g.path == id)
        .ok_or_else(|| format!("generation not retained: {id}"))?;
    let backing = store
        .backing_path(&generation.path)
        .map_err(|e| format!("generation {id}: {e}"))?;
    let manifest_bytes = fs::read(backing.join("manifest.json"))
        .map_err(|e| format!("read manifest of generation {id}: {e}"))?;
    let manifest: ruix_common::SystemManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("decode manifest of generation {id}: {e}"))?;
    manifest
        .validate()
        .map_err(|e| format!("invalid manifest of generation {id}: {e}"))?;
    let references: Vec<String> = serde_json::from_slice(
        &fs::read(backing.join("references.json"))
            .map_err(|e| format!("read references of generation {id}: {e}"))?,
    )
    .map_err(|e| format!("decode references of generation {id}: {e}"))?;
    let profile = choose_profile(&generation.id, &manifest, &references)?;
    Ok(SelectedGeneration {
        id: generation.id.clone(),
        manifest_bytes,
        manifest,
        profile,
        references,
    })
}

/// Write generation `generation`'s root view to `views/<id>`: `etc/`
/// (accounts, `ruix/system.json`, static files under `/etc`),
/// `managed-files` and the `profile` link. Returns the profile's top-level
/// directories among `bin`, `lib` and `libexec`, and the account homes.
pub(crate) fn write_view(
    store: &ruix_store::Store,
    generation: &SelectedGeneration,
    views: &Path,
) -> Result<(BTreeSet<&'static str>, BTreeMap<String, (u32, u32)>), String> {
    let view = views.join(&generation.id);
    let etc = view.join("etc");
    let db = generation.manifest.account_databases();
    let mut managed = vec![
        "/etc/passwd".to_string(),
        "/etc/group".into(),
        "/etc/shadow".into(),
        "/etc/ruix/system.json".into(),
    ];
    write_file(&etc.join("passwd"), db.passwd.as_bytes(), 0o644)?;
    write_file(&etc.join("group"), db.group.as_bytes(), 0o644)?;
    write_file(&etc.join("shadow"), db.shadow.as_bytes(), 0o600)?;
    write_file(
        &etc.join("ruix/system.json"),
        &generation.manifest_bytes,
        0o644,
    )?;
    for (path, content) in &generation.manifest.static_files {
        if let Some(rel) = path.strip_prefix("/etc/") {
            let mode = generation
                .manifest
                .static_file_modes
                .get(path)
                .copied()
                .unwrap_or(0o644);
            write_file(&etc.join(rel), content.as_bytes(), mode)?;
            managed.push(path.clone());
        }
    }
    managed.sort();
    let list: String = managed.iter().map(|p| format!("{p}\n")).collect();
    write_file(&view.join("managed-files"), list.as_bytes(), 0o644)?;
    let mut profile_dirs = BTreeSet::new();
    if let Some(profile) = &generation.profile {
        std::os::unix::fs::symlink(profile, view.join("profile"))
            .map_err(|e| format!("link profile of generation {}: {e}", generation.id))?;
        let backing = store
            .backing_path(profile)
            .map_err(|e| format!("profile {profile}: {e}"))?;
        for dir in ["bin", "lib", "libexec"] {
            if backing.join(dir).is_dir() {
                profile_dirs.insert(dir);
            }
        }
    }
    let mut homes = BTreeMap::new();
    for account in generation.manifest.accounts.values() {
        homes
            .entry(account.home.clone())
            .or_insert((account.uid, account.gid));
    }
    // root is always an account (see `account_databases`).
    if !generation.manifest.accounts.contains_key("root") {
        homes.entry("/root".to_owned()).or_insert((0, 0));
    }
    Ok((profile_dirs, homes))
}

fn assemble_root(
    source: &ruix_store::Store,
    tools: &ImageTools,
    request: &ImageRequest,
    selected: &[SelectedGeneration],
    root: &Path,
    scratch: &Path,
    root_sectors: u32,
) -> Result<(), String> {
    let root = root.to_path_buf();
    for dir in [
        "etc/ruix",
        "dev",
        "proc",
        "sys",
        "run",
        "tmp",
        "var/empty",
        "ruix/generations",
        "sbin",
        "boot",
    ] {
        fs::create_dir_all(root.join(dir)).map_err(|e| format!("create /{dir}: {e}"))?;
    }
    fs::set_permissions(root.join("tmp"), fs::Permissions::from_mode(0o1777))
        .map_err(|e| format!("chmod /tmp: {e}"))?;
    // The machine's clock does not start before now (steelman's clock.rs):
    // the time service checks certificates.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    fs::create_dir_all(root.join("var/lib/ruix"))
        .and_then(|()| fs::write(root.join("var/lib/ruix/clock"), format!("{now}\n")))
        .map_err(|e| format!("write the clock: {e}"))?;

    // One complete root view per generation.
    let mut profile_dirs = BTreeSet::new();
    let mut homes = BTreeMap::<String, (u32, u32)>::new();
    let store_view = ruix_store::Store::open_read_only(root.join("ruix"))
        .map_err(|e| format!("open the image's store: {e}"))?;
    for generation in selected {
        let (dirs, generation_homes) =
            write_view(&store_view, generation, &root.join("ruix/generations"))?;
        profile_dirs.extend(dirs);
        for (home, ids) in generation_homes {
            homes.entry(home).or_insert(ids);
        }
    }
    // The first generation is the default; install its view as the
    // initial /etc, exactly as the initramfs does at boot.
    let default = &selected[0];
    let default_view = root.join("ruix/generations").join(&default.id);
    copy_tree(&default_view.join("etc"), &root.join("etc"))?;
    fs::copy(
        default_view.join("managed-files"),
        root.join("etc/ruix/managed-files"),
    )
    .map_err(|e| format!("install managed-files: {e}"))?;
    std::os::unix::fs::symlink(
        format!("generations/{}", default.id),
        root.join("ruix/current"),
    )
    .map_err(|e| format!("link /ruix/current: {e}"))?;
    // sbin is excluded: the image keeps a real /sbin holding PID 1.
    for dir in profile_dirs {
        std::os::unix::fs::symlink(format!("/ruix/current/profile/{dir}"), root.join(dir))
            .map_err(|e| format!("link /{dir}: {e}"))?;
    }
    // Account homes. System directories stay root-owned.
    let mut owned_homes = Vec::new();
    for (home, (uid, gid)) in &homes {
        let dir = root.join(home.trim_start_matches('/'));
        if !dir.exists() {
            fs::create_dir_all(&dir).map_err(|e| format!("create home {home}: {e}"))?;
            let mode = if *uid == 0 { 0o700 } else { 0o755 };
            fs::set_permissions(&dir, fs::Permissions::from_mode(mode))
                .map_err(|e| format!("chmod home {home}: {e}"))?;
        }
        if !is_system_dir(home) && (*uid, *gid) != (0, 0) {
            owned_homes.push((home.clone(), *uid, *gid));
        }
    }

    if let Some(shim) = request.ssh_shim {
        let (data, origin) = read_ssh_shim(source, shim)?;
        write_file(&root.join("ruix/local/lib/setgroups-shim.so"), &data, 0o755)?;
        let manifest = serde_json::json!({
            "setgroups-shim": {
                "path": shim,
                "sha256": ruix_common::sha256(&data),
                "origin": origin,
                "installed": "/ruix/local/lib/setgroups-shim.so",
                "note": "demo-only trust exception: no-op setgroups() for unprivileged sshd tests",
            }
        });
        write_file(
            &root.join("ruix/local/manifest.json"),
            serde_json::to_string_pretty(&manifest)
                .map_err(|e| format!("encode local manifest: {e}"))?
                .as_bytes(),
            0o644,
        )?;
    }

    fs::copy(request.kernel, root.join("boot/vmlinuz"))
        .map_err(|e| format!("copy kernel {}: {e}", request.kernel.display()))?;
    // A generation naming its kernel (provenance.kernel) boots that file;
    // the others boot the image's --kernel.
    let mut boot_files = vec![(request.kernel.to_path_buf(), "vmlinuz".to_string())];
    let mut conf = format!("DEFAULT {}\nPROMPT 0\nTIMEOUT 10\n", default.id);
    for generation in selected {
        let file = match generation.manifest.provenance.get("kernel") {
            Some(kernel) => {
                let name = kernel_file_name(&generation.id);
                boot_files.push((resolve_store_file(&store_view, kernel)?, name.clone()));
                name
            }
            None => "vmlinuz".into(),
        };
        let microcode = microcode_archive(&store_view, &generation.manifest)?;
        if let Some(archive) = &microcode {
            let path = scratch.join(&archive.name);
            fs::write(&path, &archive.data).map_err(|e| format!("write {}: {e}", archive.name))?;
            // Generations with the same microcode share the file.
            if !boot_files.iter().any(|(_, name)| *name == archive.name) {
                boot_files.push((path, archive.name.clone()));
            }
        }
        conf.push_str(&label_entry(
            &generation.id,
            &file,
            microcode.as_ref().map(|archive| archive.name.as_str()),
            &generation.manifest.kernel_arguments,
        ));
    }

    let initrd = scratch.join("initrd");
    for dir in ["bin", "dev", "proc", "sys", "newroot"] {
        fs::create_dir_all(initrd.join(dir))
            .map_err(|e| format!("create initramfs /{dir}: {e}"))?;
    }
    fs::copy(request.busybox, initrd.join("bin/busybox"))
        .map_err(|e| format!("copy initramfs BusyBox {}: {e}", request.busybox.display()))?;
    // A dynamically linked BusyBox needs its own ELF interpreter, at the
    // exact path it names, before the root filesystem is mounted.
    let requirements = ruix_builder::elf_requirements(request.busybox)
        .map_err(|e| format!("inspect BusyBox {}: {e}", request.busybox.display()))?
        .ok_or_else(|| format!("BusyBox {} is not an ELF file", request.busybox.display()))?;
    if let Some(interpreter) = &requirements.interpreter {
        let source = resolve_in_root(&root, interpreter)
            .map_err(|e| format!("BusyBox interpreter {interpreter} is not in the image: {e}"))?;
        let target = initrd.join(interpreter.trim_start_matches('/'));
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create initramfs {}: {e}", parent.display()))?;
        }
        fs::copy(&source, &target)
            .map_err(|e| format!("copy initramfs loader {}: {e}", source.display()))?;
    }
    write_file(&initrd.join("init"), initramfs_script().as_bytes(), 0o755)?;
    fs::copy(request.init, root.join("sbin/steelman"))
        .map_err(|e| format!("copy PID 1 {}: {e}", request.init.display()))?;
    if let Some(ruix) = request.ruix {
        fs::copy(ruix, root.join("sbin/ruix"))
            .map_err(|e| format!("copy ruix {}: {e}", ruix.display()))?;
        fs::set_permissions(root.join("sbin/ruix"), fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod ruix: {e}"))?;
    }
    fs::set_permissions(
        root.join("sbin/steelman"),
        fs::Permissions::from_mode(0o755),
    )
    .map_err(|e| format!("chmod PID 1: {e}"))?;
    normalize_dir_modes(&initrd)?;
    let initrd_path = scratch.join("initramfs.cpio.gz");
    write_initramfs(&initrd, &initrd_path)?;
    fs::copy(&initrd_path, root.join("boot/initramfs.cpio.gz"))
        .map_err(|e| format!("copy initramfs into root: {e}"))?;

    normalize_dir_modes(&root)?;
    let root_image = scratch.join("root.ext4");
    let status = Command::new(&tools.mke2fs)
        .args([
            "-q",
            "-t",
            "ext4",
            "-F",
            "-L",
            ROOT_LABEL,
            "-E",
            "root_owner=0:0",
            "-d",
        ])
        .arg(&root)
        .arg(&root_image)
        .arg(format!("{}M", request.size_mib))
        .status()
        .map_err(|e| format!("run {}: {e}", tools.mke2fs.display()))?;
    if !status.success() {
        return Err("mke2fs failed".into());
    }
    normalize_ownership(tools, &root, &root_image, &owned_homes)?;

    let boot_image = scratch.join("boot.fat");
    fs::File::create(&boot_image)
        .and_then(|file| file.set_len(BOOT_MIB * 1024 * 1024))
        .map_err(|e| format!("create boot partition image: {e}"))?;
    run_tool(
        Command::new(&tools.mformat)
            .arg("-i")
            .arg(&boot_image)
            .args(["-F", "-v", "RUIXBOOT", "::"]),
        "mformat",
    )?;
    let config = scratch.join("syslinux.cfg");
    fs::write(&config, conf).map_err(|e| format!("write syslinux.cfg: {e}"))?;
    let mut copies: Vec<(PathBuf, String)> = boot_files
        .into_iter()
        .map(|(source, name)| (source, format!("::/{name}")))
        .collect();
    copies.dedup_by(|a, b| a.1 == b.1);
    copies.push((initrd_path.clone(), "::/initramfs.cpio.gz".into()));
    copies.push((config.clone(), "::/syslinux.cfg".into()));
    // UEFI: GRUB at the removable-media path, reading grub.cfg (written
    // from syslinux.cfg) from the same partition.
    let mut trees = Vec::new();
    if let Some(grub) = request.grub_efi {
        let esp = scratch.join("esp");
        fs::create_dir_all(esp.join("EFI/BOOT")).map_err(|e| format!("create EFI/BOOT: {e}"))?;
        fs::create_dir_all(esp.join("grub")).map_err(|e| format!("create grub: {e}"))?;
        fs::copy(grub, esp.join("EFI/BOOT/BOOTX64.EFI"))
            .map_err(|e| format!("copy {}: {e}", grub.display()))?;
        let syslinux =
            fs::read_to_string(&config).map_err(|e| format!("read syslinux.cfg: {e}"))?;
        fs::write(esp.join("grub/grub.cfg"), grub_config(&syslinux)?)
            .map_err(|e| format!("write grub.cfg: {e}"))?;
        trees.push(esp.join("EFI"));
        trees.push(esp.join("grub"));
    }
    for (source, target) in &copies {
        run_tool(
            Command::new(&tools.mcopy)
                .arg("-i")
                .arg(&boot_image)
                .arg(source)
                .arg(target),
            "mcopy",
        )?;
    }
    for tree in &trees {
        run_tool(
            Command::new(&tools.mcopy)
                .args(["-s", "-i"])
                .arg(&boot_image)
                .arg(tree)
                .arg("::/"),
            "mcopy",
        )?;
    }
    let mut install = Command::new(&tools.syslinux);
    install.arg("--install").arg(&boot_image);
    if let Some(bin) = &tools.bin_dir {
        install.env("PATH", bin);
    }
    run_tool(&mut install, "Syslinux installation")?;
    let mbr = fs::read(&tools.mbr).map_err(|e| format!("read {}: {e}", tools.mbr.display()))?;
    if mbr.len() < 440 {
        return Err(format!("{} is too small for an MBR", tools.mbr.display()));
    }

    // A block device (the installer writing a disk) is written in place;
    // otherwise a new image file is created.
    let device = is_block_device(request.output);
    let mut disk = if device {
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(request.output)
    } else {
        fs::OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(request.output)
    }
    .map_err(|e| format!("open {}: {e}", request.output.display()))?;
    let written = write_disk(
        &mut disk,
        &mbr[..440],
        &boot_image,
        &root_image,
        root_sectors,
        device,
        request.grub_efi.is_some(),
    )
    .and_then(|_| {
        disk.sync_all()
            .map_err(|e| format!("sync {}: {e}", request.output.display()))
    });
    if let Err(e) = written {
        drop(disk);
        if !device {
            let _ = fs::remove_file(request.output);
        }
        return Err(e);
    }
    Ok(())
}

/// Write `dir` as a gzipped newc cpio archive, the initramfs: entries in
/// byte order of their paths (directories before their contents), owned by
/// 0:0, with modification time 0, so equal trees give equal archives.
/// Regular files, directories and symbolic links only.
pub fn write_initramfs(dir: &Path, out: &Path) -> Result<(), String> {
    let file = fs::File::create(out).map_err(|e| format!("create {}: {e}", out.display()))?;
    let mut gz = flate2::GzBuilder::new()
        .mtime(0)
        .write(std::io::BufWriter::new(file), flate2::Compression::best());
    write_cpio(dir, &mut gz).map_err(|e| format!("write initramfs {}: {e}", out.display()))?;
    gz.finish()
        .and_then(|mut w| w.flush())
        .map_err(|e| format!("write initramfs {}: {e}", out.display()))
}

/// The newc archive of [`write_initramfs`], uncompressed.
fn write_cpio(dir: &Path, w: &mut impl Write) -> Result<(), String> {
    fn walk(dir: &Path, prefix: &str, entries: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
        let mut names: Vec<OsString> = fs::read_dir(dir)
            .map_err(|e| format!("read {}: {e}", dir.display()))?
            .map(|entry| entry.map(|e| e.file_name()))
            .collect::<Result<_, _>>()
            .map_err(|e| format!("read {}: {e}", dir.display()))?;
        names.sort();
        for name in names {
            let name = name
                .into_string()
                .map_err(|n| format!("non-UTF-8 initramfs name {n:?}"))?;
            let path = dir.join(&name);
            let archived = format!("{prefix}{name}");
            let is_dir = fs::symlink_metadata(&path)
                .map_err(|e| format!("stat {}: {e}", path.display()))?
                .is_dir();
            entries.push((archived.clone(), path.clone()));
            if is_dir {
                walk(&path, &format!("{archived}/"), entries)?;
            }
        }
        Ok(())
    }
    fn header(
        w: &mut impl Write,
        ino: u32,
        mode: u32,
        nlink: u32,
        size: u32,
        name: &str,
    ) -> std::io::Result<()> {
        let namesize = name.len() as u32 + 1;
        write!(
            w,
            "070701{ino:08X}{mode:08X}{:08X}{:08X}{nlink:08X}{:08X}{size:08X}{:08X}{:08X}{:08X}{:08X}{namesize:08X}{:08X}",
            0, 0, 0, 0, 0, 0, 0, 0
        )?;
        w.write_all(name.as_bytes())?;
        w.write_all(&[0])?;
        pad(w, 110 + namesize as usize)
    }
    fn pad(w: &mut impl Write, len: usize) -> std::io::Result<()> {
        w.write_all(&[0; 3][..(4 - len % 4) % 4])
    }
    let mut entries = Vec::new();
    walk(dir, "", &mut entries)?;
    let io = |e: std::io::Error| e.to_string();
    for (ino, (name, path)) in (1u32..).zip(&entries) {
        let meta =
            fs::symlink_metadata(path).map_err(|e| format!("stat {}: {e}", path.display()))?;
        let perm = meta.permissions().mode() & 0o7777;
        let kind = meta.file_type();
        if kind.is_dir() {
            header(w, ino, 0o040000 | perm, 2, 0, name).map_err(io)?;
        } else if kind.is_symlink() {
            let target =
                fs::read_link(path).map_err(|e| format!("read link {}: {e}", path.display()))?;
            let target = target.as_os_str().as_encoded_bytes();
            header(w, ino, 0o120777, 1, target.len() as u32, name).map_err(io)?;
            w.write_all(target).map_err(io)?;
            pad(w, target.len()).map_err(io)?;
        } else if kind.is_file() {
            let data = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
            let size = u32::try_from(data.len())
                .map_err(|_| format!("{} is too large", path.display()))?;
            header(w, ino, 0o100000 | perm, 1, size, name).map_err(io)?;
            w.write_all(&data).map_err(io)?;
            pad(w, data.len()).map_err(io)?;
        } else {
            return Err(format!(
                "unsupported initramfs file type: {}",
                path.display()
            ));
        }
    }
    header(w, 0, 0, 1, 0, "TRAILER!!!").map_err(io)
}

/// CPU microcode for the boot partition: an uncompressed cpio archive the
/// boot loader puts in front of the initramfs, where the kernel looks for
/// it before anything else runs. It holds AMD's and Intel's microcode for
/// every CPU; the kernel picks its own.
pub struct MicrocodeArchive {
    /// Named by content, so generations with equal microcode share a file.
    pub name: String,
    pub data: Vec<u8>,
}

/// The microcode archive of a generation, from the packages its
/// `provenance.microcode` names (separated by spaces), each with
/// `lib/firmware/amd-ucode` or `lib/firmware/intel-ucode`.
pub fn microcode_archive(
    store: &ruix_store::Store,
    manifest: &ruix_common::SystemManifest,
) -> Result<Option<MicrocodeArchive>, String> {
    let Some(packages) = manifest.provenance.get("microcode") else {
        return Ok(None);
    };
    let packages: Vec<PathBuf> = packages
        .split_whitespace()
        .map(|package| resolve_store_file(store, package))
        .collect::<Result<_, _>>()?;
    pack_microcode(&packages).map(Some)
}

fn pack_microcode(packages: &[PathBuf]) -> Result<MicrocodeArchive, String> {
    let (mut amd, mut intel) = (Vec::new(), Vec::new());
    for package in packages {
        let mut found = false;
        for (vendor, blob) in [("amd-ucode", &mut amd), ("intel-ucode", &mut intel)] {
            let dir = package.join("lib/firmware").join(vendor);
            if !dir.is_dir() {
                continue;
            }
            let mut files: Vec<PathBuf> = fs::read_dir(&dir)
                .map_err(|e| format!("read {}: {e}", dir.display()))?
                .map(|entry| entry.map(|e| e.path()))
                .collect::<Result<_, _>>()
                .map_err(|e| format!("read {}: {e}", dir.display()))?;
            files.sort();
            for file in files {
                // AMD's directory also has a README and signatures.
                if vendor == "amd-ucode" && file.extension().is_none_or(|e| e != "bin") {
                    continue;
                }
                let data = fs::read(&file).map_err(|e| format!("read {}: {e}", file.display()))?;
                // The kernel skips what it does not recognise without a
                // word: AMD's container magic, Intel's header version 1.
                let magic: &[u8] = match vendor {
                    "amd-ucode" => b"DMA\0",
                    _ => &[1, 0, 0, 0],
                };
                if !data.starts_with(magic) {
                    return Err(format!("{} is not {vendor} microcode", file.display()));
                }
                blob.extend_from_slice(&data);
                found = true;
            }
        }
        if !found {
            return Err(format!(
                "{} has no microcode (lib/firmware/amd-ucode or intel-ucode)",
                package.display()
            ));
        }
    }
    let tree = tempfile::tempdir().map_err(|e| format!("create scratch directory: {e}"))?;
    let dir = tree.path().join("kernel/x86/microcode");
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    for (name, blob) in [("AuthenticAMD.bin", amd), ("GenuineIntel.bin", intel)] {
        if !blob.is_empty() {
            write_file(&dir.join(name), &blob, 0o644)?;
        }
    }
    normalize_dir_modes(tree.path())?;
    let mut data = Vec::new();
    write_cpio(tree.path(), &mut data).map_err(|e| format!("write microcode archive: {e}"))?;
    Ok(MicrocodeArchive {
        name: format!("microcode-{}.cpio", &ruix_common::sha256(&data)[..12]),
        data,
    })
}

fn run_tool(command: &mut Command, what: &str) -> Result<(), String> {
    let status = command.status().map_err(|e| format!("run {what}: {e}"))?;
    if !status.success() {
        return Err(format!("{what} failed ({status})"));
    }
    Ok(())
}

/// Set every inode to uid 0/gid 0, then hand account homes to their owners.
fn normalize_ownership(
    tools: &ImageTools,
    root: &Path,
    image: &Path,
    homes: &[(String, u32, u32)],
) -> Result<(), String> {
    fn quote(path: &str) -> Result<String, String> {
        if path.contains('"') || path.chars().any(char::is_control) {
            return Err(format!("cannot set ownership of {path:?} with debugfs"));
        }
        Ok(format!("\"{path}\""))
    }
    let mut script = String::new();
    let mut pending = vec![PathBuf::from("/")];
    while let Some(path) = pending.pop() {
        let text = path
            .to_str()
            .ok_or_else(|| format!("non-UTF-8 path in image: {}", path.display()))?;
        let quoted = quote(text)?;
        script.push_str(&format!("sif {quoted} uid 0\nsif {quoted} gid 0\n"));
        let full = root.join(path.strip_prefix("/").unwrap_or(&path));
        let meta =
            fs::symlink_metadata(&full).map_err(|e| format!("inspect {}: {e}", full.display()))?;
        if meta.is_dir() {
            let mut children: Vec<_> = fs::read_dir(&full)
                .map_err(|e| format!("read {}: {e}", full.display()))?
                .map(|e| e.map(|e| e.file_name()))
                .collect::<Result<_, _>>()
                .map_err(|e| format!("read {}: {e}", full.display()))?;
            children.sort();
            pending.extend(children.into_iter().map(|c| path.join(c)));
        }
    }
    for (home, uid, gid) in homes {
        let quoted = quote(home)?;
        script.push_str(&format!("sif {quoted} uid {uid}\nsif {quoted} gid {gid}\n"));
    }
    let script_path = image.with_extension("debugfs");
    fs::write(&script_path, script).map_err(|e| format!("write debugfs script: {e}"))?;
    let output = Command::new(&tools.debugfs)
        .arg("-w")
        .arg("-f")
        .arg(&script_path)
        .arg(image)
        .output()
        .map_err(|e| format!("run {}: {e}", tools.debugfs.display()))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    // debugfs reports per-command failures on stderr but still exits 0.
    let failures: Vec<_> = stderr
        .lines()
        .filter(|l| !l.starts_with("debugfs ") && !l.trim().is_empty())
        .collect();
    if !output.status.success() || !failures.is_empty() {
        return Err(format!(
            "debugfs ownership normalization failed: {}",
            failures.join("; ")
        ));
    }
    Ok(())
}

fn write_disk(
    disk: &mut fs::File,
    mbr_code: &[u8],
    boot_image: &Path,
    root_image: &Path,
    root_sectors: u32,
    device: bool,
    uefi: bool,
) -> Result<(), String> {
    let io = |e: std::io::Error| format!("write disk image: {e}");
    // The boot partition: FAT32 (0x0c), or an EFI system partition (0xef)
    // when the image also boots on UEFI; Syslinux's MBR code boots the
    // active partition whatever its type.
    let boot_type = if uefi { 0xef } else { 0x0c };
    let boot_sectors = (BOOT_MIB * 2048) as u32;
    let root_start = BOOT_START + boot_sectors;
    let total_bytes = (u64::from(root_start) + u64::from(root_sectors)) * 512;
    if device {
        let size = disk.seek(SeekFrom::End(0)).map_err(io)?;
        if size < total_bytes {
            return Err(format!(
                "the device holds {size} bytes; the image needs {total_bytes} (lower --size-mib)"
            ));
        }
    } else {
        disk.set_len(total_bytes).map_err(io)?;
    }
    disk.seek(SeekFrom::Start(0)).map_err(io)?;
    disk.write_all(mbr_code).map_err(io)?;
    let entry = |active: u8, kind: u8, start: u32, count: u32| {
        let mut entry = [0u8; 16];
        entry[0] = active;
        entry[1..4].copy_from_slice(&[0xfe, 0xff, 0xff]);
        entry[4] = kind;
        entry[5..8].copy_from_slice(&[0xfe, 0xff, 0xff]);
        entry[8..12].copy_from_slice(&start.to_le_bytes());
        entry[12..16].copy_from_slice(&count.to_le_bytes());
        entry
    };
    for (offset, bytes) in [
        (446, entry(0x80, boot_type, BOOT_START, boot_sectors)),
        (462, entry(0, 0x83, root_start, root_sectors)),
    ] {
        disk.seek(SeekFrom::Start(offset)).map_err(io)?;
        disk.write_all(&bytes).map_err(io)?;
    }
    disk.seek(SeekFrom::Start(510)).map_err(io)?;
    disk.write_all(&[0x55, 0xaa]).map_err(io)?;
    for (image, offset) in [
        (boot_image, u64::from(BOOT_START) * 512),
        (root_image, u64::from(root_start) * 512),
    ] {
        disk.seek(SeekFrom::Start(offset)).map_err(io)?;
        let mut input =
            fs::File::open(image).map_err(|e| format!("open {}: {e}", image.display()))?;
        std::io::copy(&mut input, disk).map_err(io)?;
    }
    Ok(())
}

fn is_block_device(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    fs::metadata(path).is_ok_and(|m| m.file_type().is_block_device())
}

/// Make `label` the next-boot generation by rewriting Syslinux's DEFAULT.
pub fn select(image: &Path, label: &str, mcopy: &Path) -> Result<(), String> {
    if label.is_empty()
        || !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("invalid Syslinux generation label".into());
    }
    let tmp = tempfile::tempdir().map_err(|e| format!("image select: {e}"))?;
    let cfg = tmp.path().join("syslinux.cfg");
    // Syslinux lives in the FAT partition at the 1 MiB disk offset.
    let fat_partition = format!("{}@@{}", image.display(), u64::from(BOOT_START) * 512);
    run_tool(
        Command::new(mcopy)
            .arg("-i")
            .arg(&fat_partition)
            .arg("::syslinux.cfg")
            .arg(&cfg),
        "read syslinux.cfg from image (mcopy)",
    )?;
    let contents = fs::read_to_string(&cfg).map_err(|e| format!("read syslinux.cfg: {e}"))?;
    let updated = select_in_config(&contents, label)?;
    fs::write(&cfg, &updated).map_err(|e| format!("write syslinux.cfg: {e}"))?;
    run_tool(
        Command::new(mcopy)
            .args(["-o", "-i"])
            .arg(&fat_partition)
            .arg(&cfg)
            .arg("::syslinux.cfg"),
        "update syslinux.cfg in image (mcopy)",
    )?;
    // An image that also boots on UEFI has GRUB's grub.cfg to match.
    let grub = tmp.path().join("grub.cfg");
    let has_grub = Command::new(mcopy)
        .arg("-i")
        .arg(&fat_partition)
        .arg("::grub/grub.cfg")
        .arg(&grub)
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if has_grub {
        fs::write(&grub, grub_config(&updated)?).map_err(|e| format!("write grub.cfg: {e}"))?;
        run_tool(
            Command::new(mcopy)
                .args(["-o", "-i"])
                .arg(&fat_partition)
                .arg(&grub)
                .arg("::grub/grub.cfg"),
            "update grub.cfg in image (mcopy)",
        )?;
    }
    Ok(())
}

/// GRUB's configuration for UEFI boot, from the Syslinux one ruix writes
/// (`DEFAULT`, `TIMEOUT` in tenths of a second, and per generation
/// `LABEL`, `LINUX`, `INITRD` and `APPEND`): the same entries, default
/// and timeout, on the screen and the first serial port.
pub fn grub_config(syslinux: &str) -> Result<String, String> {
    // Arguments are quoted for GRUB unless plainly safe (GRUB expands $).
    let quote = |arg: &str| -> String {
        if !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "=,._/:-+@".contains(c))
        {
            arg.to_owned()
        } else {
            format!("'{}'", arg.replace('\'', "'\\''"))
        }
    };
    let mut default = None;
    let mut timeout = 10u32;
    let mut entries: Vec<(String, String, String, String)> = Vec::new();
    for line in syslinux.lines() {
        let line = line.trim();
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        let value = value.trim();
        match key {
            "DEFAULT" => default = Some(value.to_owned()),
            "TIMEOUT" => timeout = value.parse().unwrap_or(10),
            "LABEL" => entries.push((
                value.to_owned(),
                String::new(),
                String::new(),
                String::new(),
            )),
            "LINUX" | "INITRD" | "APPEND" => {
                let entry = entries
                    .last_mut()
                    .ok_or_else(|| format!("syslinux.cfg: {key} before any LABEL"))?;
                match key {
                    "LINUX" => entry.1 = value.to_owned(),
                    "INITRD" => entry.2 = value.to_owned(),
                    _ => entry.3 = value.to_owned(),
                }
            }
            _ => {}
        }
    }
    let mut out = String::from(
        "# Written by ruix from syslinux.cfg, which lists the same generations.\n\
         serial --unit=0 --speed=115200\n\
         terminal_input console serial\n\
         terminal_output console serial\n",
    );
    // TIMEOUT is in tenths of a second; GRUB's in seconds (0 boots at once).
    out += &format!("set timeout={}\n", timeout.div_ceil(10));
    // Entry IDs start with a letter: GRUB reads a default that starts
    // with digits as an entry number.
    if let Some(d) = default {
        out += &format!("set default={}\n", quote(&format!("gen-{d}")));
    }
    for (label, kernel, initrd, append) in entries {
        if label.is_empty() || kernel.is_empty() {
            return Err(format!("syslinux.cfg: entry {label:?} has no kernel"));
        }
        let args: Vec<String> = append.split_whitespace().map(quote).collect();
        out += &format!(
            "menuentry {} --id {} {{\n    linux {} {}\n",
            quote(&format!("ruix generation {label}")),
            quote(&format!("gen-{label}")),
            quote(&kernel),
            args.join(" ")
        );
        if !initrd.is_empty() {
            // Syslinux separates several archives with commas, GRUB with spaces.
            let files: Vec<String> = initrd.split(',').map(quote).collect();
            out += &format!("    initrd {}\n", files.join(" "));
        }
        out += "}\n";
    }
    Ok(out)
}

/// The Syslinux entry booting generation `id` with the boot partition's
/// kernel file `kernel` and microcode archive `microcode`, if any, which
/// must come before the initramfs; `arguments` are the manifest's extra
/// kernel arguments.
pub fn label_entry(
    id: &str,
    kernel: &str,
    microcode: Option<&str>,
    arguments: &[String],
) -> String {
    let microcode: String = microcode.map(|m| format!("/{m},")).unwrap_or_default();
    let extra: String = arguments.iter().map(|a| format!(" {a}")).collect();
    format!(
        "LABEL {id}\n  LINUX /{kernel}\n  INITRD {microcode}/initramfs.cpio.gz\n  APPEND console=tty0 console=ttyS0,115200n8 root=LABEL={ROOT_LABEL} rw ruix_generation={id}{extra}\n"
    )
}

/// The boot partition's file for the kernel a generation names.
pub fn kernel_file_name(id: &str) -> String {
    format!("vmlinuz-{}", &id[..id.len().min(12)])
}

/// A file inside a store object, by logical path (`/ruix/store/<object>/...`),
/// resolved to the store's backing path.
pub fn resolve_store_file(store: &ruix_store::Store, logical: &str) -> Result<PathBuf, String> {
    let rest = logical
        .strip_prefix("/ruix/store/")
        .ok_or_else(|| format!("{logical} is not a store path"))?;
    let (object, inner) = rest.split_once('/').unwrap_or((rest, ""));
    if inner.split('/').any(|c| c == ".." || c == ".") {
        return Err(format!("{logical}: invalid path"));
    }
    let mut path = store
        .backing_path(&format!("/ruix/store/{object}"))
        .map_err(|e| format!("{logical}: {e}"))?;
    if !inner.is_empty() {
        path = path.join(inner);
    }
    if !path.exists() {
        return Err(format!("{logical} is not in the store"));
    }
    Ok(path)
}

/// Rewrite the `DEFAULT` line of a Syslinux configuration.
pub fn select_in_config(contents: &str, label: &str) -> Result<String, String> {
    if !contents
        .lines()
        .any(|line| line == format!("LABEL {label}"))
    {
        return Err(format!("generation label not present: {label}"));
    }
    Ok(contents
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
        + "\n")
}

#[cfg(test)]
mod tests {

    fn initramfs_tree(root: &Path) {
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("dev")).unwrap();
        write_file(&root.join("init"), b"#!/bin/busybox sh\n", 0o755).unwrap();
        write_file(&root.join("bin/busybox"), b"odd-length", 0o755).unwrap();
        std::os::unix::fs::symlink("busybox", root.join("bin/sh")).unwrap();
    }

    #[test]
    fn ssh_shim_must_be_a_verified_seed_or_a_file_in_a_registered_output() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = ruix_store::Store::open(tmp.path().join("store")).unwrap();
        let file = tmp.path().join("shim.so");
        fs::write(&file, b"shim bytes").unwrap();
        let seed = store
            .import_seed(&file, &ruix_common::sha256(b"shim bytes"), "setgroups-shim")
            .unwrap();
        let (data, origin) = read_ssh_shim(&store, &seed).unwrap();
        assert_eq!(
            (data.as_slice(), origin.as_str()),
            (&b"shim bytes"[..], "seed")
        );

        let unregistered = format!("/ruix/store/{}-shim-out/setgroups-shim.so", "a".repeat(52));
        for bad in [
            unregistered.as_str(),
            "/tmp/setgroups-shim.so",
            "/ruix/store/x/../setgroups-shim.so",
            &format!("{seed}/setgroups-shim.so"),
        ] {
            assert!(read_ssh_shim(&store, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn initramfs_is_a_deterministic_sorted_newc_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        initramfs_tree(&a);
        initramfs_tree(&b);
        let (out_a, out_b) = (tmp.path().join("a.cpio.gz"), tmp.path().join("b.cpio.gz"));
        write_initramfs(&a, &out_a).unwrap();
        write_initramfs(&b, &out_b).unwrap();
        assert_eq!(fs::read(&out_a).unwrap(), fs::read(&out_b).unwrap());
        let mut raw = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::GzDecoder::new(fs::File::open(&out_a).unwrap()),
            &mut raw,
        )
        .unwrap();
        assert_eq!(raw.len() % 4, 0);
        let text = String::from_utf8_lossy(&raw);
        let names: Vec<usize> = [
            "bin\0",
            "bin/busybox\0",
            "bin/sh\0",
            "dev\0",
            "init\0",
            "TRAILER!!!\0",
        ]
        .iter()
        .map(|n| text.find(n).unwrap_or_else(|| panic!("{n:?} missing")))
        .collect();
        assert!(
            names.windows(2).all(|w| w[0] < w[1]),
            "entries are not sorted"
        );
        assert!(raw.starts_with(b"070701"));
        // The host cpio, when there is one, reads it back.
        if find_tool("cpio").is_some() {
            let extract = tmp.path().join("x");
            fs::create_dir(&extract).unwrap();
            let status = Command::new("sh")
                .arg("-c")
                .arg("gzip -dc \"$1\" | cpio -id --quiet")
                .arg("sh")
                .arg(&out_a)
                .current_dir(&extract)
                .status()
                .unwrap();
            assert!(status.success());
            assert_eq!(
                fs::read(extract.join("bin/busybox")).unwrap(),
                b"odd-length"
            );
            assert_eq!(
                fs::read_link(extract.join("bin/sh")).unwrap(),
                Path::new("busybox")
            );
            let mode = fs::metadata(extract.join("init"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755);
        }
    }

    #[test]
    fn tools_directory_reports_every_missing_tool() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("bin")).unwrap();
        write_file(&tmp.path().join("bin/mke2fs"), b"", 0o755).unwrap();
        let err = ImageTools::from_dir(tmp.path(), None).unwrap_err();
        for tool in [
            "debugfs", "mformat", "mcopy", "syslinux", "mattrib", "mbr.bin",
        ] {
            assert!(err.contains(tool), "{tool} not reported: {err}");
        }
        assert!(!err.contains("mke2fs"), "{err}");
    }

    #[test]
    fn staged_directory_modes_do_not_depend_on_the_umask() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        fs::create_dir_all(root.join("etc/ruix/ssh")).unwrap();
        fs::create_dir_all(root.join("tmp")).unwrap();
        for (dir, mode) in [
            ("", 0o775),
            ("etc", 0o777),
            ("etc/ruix", 0o775),
            ("etc/ruix/ssh", 0o770),
        ] {
            fs::set_permissions(root.join(dir), fs::Permissions::from_mode(mode)).unwrap();
        }
        fs::set_permissions(root.join("tmp"), fs::Permissions::from_mode(0o1777)).unwrap();
        fs::write(root.join("etc/file"), b"x").unwrap();
        fs::set_permissions(root.join("etc/file"), fs::Permissions::from_mode(0o664)).unwrap();
        normalize_dir_modes(&root).unwrap();
        let mode = |p: &str| fs::metadata(root.join(p)).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(""), 0o755);
        assert_eq!(mode("etc"), 0o755);
        assert_eq!(mode("etc/ruix"), 0o755);
        assert_eq!(mode("etc/ruix/ssh"), 0o750);
        assert_eq!(mode("tmp"), 0o1777);
        assert_eq!(mode("etc/file"), 0o664, "files keep their modes");
    }

    use super::*;

    #[test]
    fn grub_config_follows_syslinux_cfg() {
        let syslinux = "DEFAULT bbb\nPROMPT 0\nTIMEOUT 10\n".to_owned()
            + &label_entry("aaa", "vmlinuz", None, &[])
            + &label_entry("bbb", "vmlinuz-bbb", None, &["quiet".into(), "x=$y".into()]);
        let grub = grub_config(&syslinux).unwrap();
        assert!(grub.contains("set timeout=1\n"));
        assert!(grub.contains("set default=gen-bbb\n"));
        assert!(
            grub.contains("menuentry 'ruix generation aaa' --id gen-aaa {\n    linux /vmlinuz ")
        );
        assert!(
            grub.contains(
                "menuentry 'ruix generation bbb' --id gen-bbb {\n    linux /vmlinuz-bbb "
            )
        );
        assert!(
            grub.contains(" ruix_generation=bbb quiet 'x=$y'\n    initrd /initramfs.cpio.gz\n}")
        );
        assert!(grub.contains("terminal_output console serial"));
        // Selecting another generation moves GRUB's default too.
        let other = grub_config(&select_in_config(&syslinux, "aaa").unwrap()).unwrap();
        assert!(other.contains("set default=gen-aaa\n"));
        // Generation IDs are hex and may start with digits.
        let numeric = grub_config(&format!(
            "DEFAULT 5350a\n{}",
            label_entry("5350a", "vmlinuz", None, &[])
        ))
        .unwrap();
        assert!(numeric.contains("set default=gen-5350a\n"));
        assert!(grub_config("LINUX /vmlinuz\n").is_err());
        assert!(
            grub_config("TIMEOUT 0\n")
                .unwrap()
                .contains("set timeout=0\n")
        );
    }
    use ruix_common::{AccountSpec, SystemManifest};

    #[test]
    fn size_is_validated_against_mbr_limits() {
        assert!(root_sectors(0).is_err());
        assert_eq!(root_sectors(1).unwrap(), 2048);
        assert!(root_sectors(2 * 1024 * 1024).is_err());
        let max = (u64::from(u32::MAX) - 2048 - BOOT_MIB * 2048) / 2048;
        assert!(root_sectors(max).is_ok());
        assert!(root_sectors(max + 1).is_err());
    }

    /// A package directory with microcode files.
    fn microcode_package(root: &Path, files: &[(&str, &[u8])]) -> PathBuf {
        for (name, data) in files {
            let path = root.join("lib/firmware").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        root.to_path_buf()
    }

    #[test]
    fn microcode_is_packed_uncompressed_where_the_kernel_looks() {
        let tmp = tempfile::tempdir().unwrap();
        let amd = microcode_package(
            &tmp.path().join("amd"),
            &[
                ("amd-ucode/microcode_amd_fam17h.bin", b"DMA\0second"),
                ("amd-ucode/microcode_amd.bin", b"DMA\0first."),
                ("amd-ucode/microcode_amd.bin.asc", b"signature"),
                ("amd-ucode/README", b"text"),
            ],
        );
        let intel = microcode_package(
            &tmp.path().join("intel"),
            &[("intel-ucode/06-55-04", b"\x01\0\0\0intel")],
        );
        let both = pack_microcode(&[amd.clone(), intel.clone()]).unwrap();
        assert!(both.data.starts_with(b"070701"));
        assert_eq!(both.data.len() % 4, 0);
        let text = String::from_utf8_lossy(&both.data);
        assert!(text.contains("kernel/x86/microcode/AuthenticAMD.bin\0"));
        assert!(text.contains("kernel/x86/microcode/GenuineIntel.bin\0"));
        assert!(text.contains("DMA\0first.DMA\0second"));
        assert!(!text.contains("signature"));
        assert_eq!(
            both.name,
            pack_microcode(&[amd.clone(), intel]).unwrap().name
        );
        let one = pack_microcode(&[amd]).unwrap();
        assert_ne!(one.name, both.name);
        assert!(!String::from_utf8_lossy(&one.data).contains("GenuineIntel"));
    }

    #[test]
    fn packages_without_valid_microcode_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let none = microcode_package(&tmp.path().join("a"), &[("i915/x.bin", b"x")]);
        assert!(pack_microcode(&[none]).is_err_and(|e| e.contains("has no microcode")));
        let bad = microcode_package(&tmp.path().join("b"), &[("intel-ucode/06-55-04", b"x")]);
        assert!(pack_microcode(&[bad]).is_err_and(|e| e.contains("is not intel-ucode")));
    }

    #[test]
    fn microcode_comes_before_the_initramfs_in_both_loaders() {
        let entry = label_entry("aaa", "vmlinuz", Some("microcode-1.cpio"), &[]);
        assert!(entry.contains("  INITRD /microcode-1.cpio,/initramfs.cpio.gz\n"));
        let grub = grub_config(&format!("DEFAULT aaa\n{entry}")).unwrap();
        assert!(grub.contains("    initrd /microcode-1.cpio /initramfs.cpio.gz\n"));
        let entry = label_entry("aaa", "vmlinuz", None, &[]);
        assert!(entry.contains("  INITRD /initramfs.cpio.gz\n"));
    }

    #[test]
    fn initramfs_selects_the_root_by_label_and_mounts_read_only_first() {
        let script = initramfs_script();
        assert!(script.contains("skip=1144 count=16"));
        assert!(script.contains("[ \"$disk_label\" = \"RUIXROOT\" ]"));
        let ro = script.find("mount -t ext4 -o ro").unwrap();
        let rw = script.find("mount -o remount,rw /newroot").unwrap();
        assert!(ro < rw);
        assert!(!script.contains("-o rw \"$disk\""));
        assert!(script.contains("not found; using"));
        assert!(script.contains("cp -a \"$selected/etc/.\" /newroot/etc/"));
        assert!(script.contains("exec switch_root /newroot /sbin/steelman /etc/ruix/system.json"));
        // Non-root accounts can use /dev/null after mdev.
        assert!(script.contains("chmod 666 /dev/null"));
    }

    #[test]
    fn select_rewrites_default_and_rejects_unknown_labels() {
        let cfg = "DEFAULT a\nPROMPT 0\nLABEL a\n  LINUX /vmlinuz\nLABEL b\n  LINUX /vmlinuz\n";
        let out = select_in_config(cfg, "b").unwrap();
        assert!(out.starts_with("DEFAULT b\n"));
        assert!(select_in_config(cfg, "c").is_err());
    }

    #[test]
    fn resolve_in_root_stays_inside_the_image() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("ruix/store/m/lib")).unwrap();
        fs::write(root.join("ruix/store/m/lib/libc.so"), b"x").unwrap();
        std::os::unix::fs::symlink("libc.so", root.join("ruix/store/m/lib/ld-musl.so.1")).unwrap();
        std::os::unix::fs::symlink("/ruix/store/m/lib", root.join("lib")).unwrap();
        assert_eq!(
            resolve_in_root(root, "/lib/ld-musl.so.1").unwrap(),
            root.join("ruix/store/m/lib/libc.so")
        );
        std::os::unix::fs::symlink("/etc/passwd-not-here", root.join("escape")).unwrap();
        assert!(resolve_in_root(root, "/escape").is_err());
    }

    fn static_elf_header() -> Vec<u8> {
        let mut h = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, 0];
        h.resize(16, 0);
        h.extend(2u16.to_le_bytes()); // ET_EXEC
        h.extend(0x3eu16.to_le_bytes()); // x86-64
        h.extend(1u32.to_le_bytes());
        h.extend([0u8; 24]); // entry, phoff, shoff
        h.extend(0u32.to_le_bytes());
        h.extend(64u16.to_le_bytes());
        h.extend(56u16.to_le_bytes());
        h.extend(0u16.to_le_bytes());
        h.extend(64u16.to_le_bytes());
        h.extend([0u8; 4]);
        h
    }

    #[test]
    fn static_elf_fixture_has_no_interpreter() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("elf");
        fs::write(&path, static_elf_header()).unwrap();
        let req = ruix_builder::elf_requirements(&path).unwrap().unwrap();
        assert_eq!(req.interpreter, None);
    }

    fn manifest(packages: &[&str], profile: Option<&str>) -> SystemManifest {
        SystemManifest {
            ir_version: 1,
            name: "t".into(),
            packages: packages.iter().map(|p| p.to_string()).collect(),
            accounts: BTreeMap::new(),
            static_files: BTreeMap::new(),
            activation: vec![],
            services: BTreeMap::new(),
            provenance: profile
                .map(|p| BTreeMap::from([("profile".to_string(), p.to_string())]))
                .unwrap_or_default(),
            ..Default::default()
        }
    }

    #[test]
    fn profile_choice_is_explicit_for_several_packages() {
        let refs = vec!["/ruix/store/a-x".to_string(), "/ruix/store/b-y".to_string()];
        assert!(choose_profile("g", &manifest(&["a", "b"], None), &refs).is_err());
        assert_eq!(
            choose_profile("g", &manifest(&["a", "b"], Some("b")), &refs).unwrap(),
            Some("/ruix/store/b-y".into())
        );
        assert!(choose_profile("g", &manifest(&["a", "b"], Some("c")), &refs).is_err());
        assert_eq!(
            choose_profile("g", &manifest(&["a"], None), &refs[..1]).unwrap(),
            Some("/ruix/store/a-x".into())
        );
        assert_eq!(
            choose_profile("g", &manifest(&[], None), &[]).unwrap(),
            None
        );
    }

    /// Full assembly with two generations that differ in profile and
    /// accounts. Needs mke2fs, debugfs, mtools, syslinux and mbr.bin.
    #[test]
    fn image_assembly_keeps_a_complete_root_view_per_generation() {
        let tools = match ImageTools::discover() {
            Ok(tools) => tools,
            Err(missing) => {
                eprintln!("skipping image assembly test: {missing}");
                return;
            }
        };
        let Some(mdir) = find_tool("mdir") else {
            eprintln!("skipping image assembly test: mdir is missing");
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let mut store = ruix_store::Store::open(tmp.path().join("store")).unwrap();
        let mut import = |name: &str, data: &[u8]| {
            let file = tmp.path().join(name);
            fs::write(&file, data).unwrap();
            store
                .import_seed(&file, &ruix_common::sha256(data), name)
                .unwrap()
        };
        let profile_a = import("profile-a", b"profile-a");
        let profile_b = import("profile-b", b"profile-b");
        let generation = |store: &mut ruix_store::Store, profile: &str, user: &str, uid: u32| {
            let mut m = manifest(&[profile.trim_start_matches("/ruix/store/")], None);
            m.name = format!("gen-{user}");
            m.accounts.insert(
                user.into(),
                AccountSpec {
                    uid,
                    gid: uid,
                    home: format!("/home/{user}"),
                    shell: "/bin/sh".into(),
                    ..Default::default()
                },
            );
            m.static_files
                .insert("/etc/ruix/revision".into(), format!("{user}\n"));
            let key = profile.trim_start_matches("/ruix/store/").to_string();
            store
                .create_generation_with_roots(&m, &BTreeMap::from([(key, profile.to_string())]))
                .unwrap()
        };
        let first = generation(&mut store, &profile_a, "alice", 1000);
        let second = generation(&mut store, &profile_b, "bob", 1001);
        let kernel = tmp.path().join("kernel");
        fs::write(&kernel, b"kernel-fixture").unwrap();
        let init = tmp.path().join("steelman");
        fs::write(&init, b"init-fixture").unwrap();
        // A minimal static ELF header (no PT_INTERP) stands in for BusyBox.
        let busybox = tmp.path().join("busybox");
        fs::write(&busybox, static_elf_header()).unwrap();
        let image = tmp.path().join("disk.img");
        let ids = [second.id.clone(), first.id.clone()];
        let request = ImageRequest {
            generation_ids: &ids,
            kernel: &kernel,
            busybox: &busybox,
            init: &init,
            ruix: Some(&init),
            ssh_shim: None,
            output: &image,
            size_mib: 64,
            grub_efi: None,
        };
        assemble_image(&store, &tools, &request).unwrap();
        // A second run refuses to overwrite the finished image.
        assert!(
            assemble_image(&store, &tools, &request)
                .unwrap_err()
                .contains("refusing to overwrite")
        );
        let root_part = tmp.path().join("root.ext4");
        let mut disk = fs::File::open(&image).unwrap();
        disk.seek(SeekFrom::Start((1 + BOOT_MIB) * 1024 * 1024))
            .unwrap();
        let mut partition = fs::File::create(&root_part).unwrap();
        std::io::copy(&mut disk, &mut partition).unwrap();
        let debugfs = |cmd: &str| {
            let out = Command::new(&tools.debugfs)
                .args(["-R", cmd])
                .arg(&root_part)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        for (id, user, profile) in [
            (&first.id, "alice", &profile_a),
            (&second.id, "bob", &profile_b),
        ] {
            let passwd = debugfs(&format!("cat /ruix/generations/{id}/etc/passwd"));
            assert!(passwd.contains(&format!("{user}:x:")), "{passwd}");
            // A slow symlink's data block holds its target.
            let link = debugfs(&format!("cat /ruix/generations/{id}/profile"));
            assert!(link.contains(profile.as_str()), "{link}");
        }
        assert_eq!(debugfs("cat /etc/ruix/revision"), "bob\n");
        // /ruix is a store holding both generations, and ruix is installed.
        assert_eq!(debugfs("cat /ruix/.ruix-store-v1"), "ruix-store-v1\n");
        assert!(debugfs("stat /ruix/metadata.sqlite").contains("Type: regular"));
        let roots = debugfs("ls -l /ruix/gc-roots");
        for id in [&first.id, &second.id] {
            assert!(roots.contains(id.as_str()), "{roots}");
            // Rooted at the machine's store path, not the build's scratch
            // (a short target is a fast symlink, shown by stat).
            let link = debugfs(&format!("stat /ruix/gc-roots/{id}"));
            assert!(link.contains("link dest: \"/ruix/store/"), "{link}");
        }
        assert!(debugfs("ls /ruix").contains("generations"));
        assert!(!debugfs("ls /ruix").contains(" lock "));
        assert_eq!(debugfs("cat /sbin/ruix"), "init-fixture");
        assert!(debugfs("stat /home/bob").contains("User:  1001"));
        assert!(debugfs("stat /etc/passwd").contains("User:     0"));
        let fat = format!("{}@@1048576", image.display());
        let listing = Command::new(mdir)
            .args(["-a", "-i", &fat, "::"])
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&listing.stdout).contains("ldlinux  sys"));
        let mbr = fs::read(&image).unwrap();
        assert_eq!(&mbr[510..512], &[0x55, 0xaa]);
        assert_eq!(mbr[450], 0x0c);
        assert_eq!(mbr[466], 0x83);
    }
}

/// Read the `setgroups` shim named by `--ssh-shim`: a registered seed
/// (checked against its hash) or a file inside a registered build output
/// (the output checked against its recorded content hash). Returns the
/// bytes and a description of what vouched for them.
fn read_ssh_shim(store: &ruix_store::Store, shim: &str) -> Result<(Vec<u8>, String), String> {
    let records = store
        .seed_records()
        .map_err(|e| format!("look up SSH shim seed: {e}"))?;
    if let Some(record) = records.into_iter().find(|r| r.path == shim) {
        let backing = store
            .backing_path(&record.path)
            .map_err(|e| format!("SSH shim {shim}: {e}"))?;
        let data =
            fs::read(&backing).map_err(|e| format!("read SSH shim {}: {e}", backing.display()))?;
        if ruix_common::sha256(&data) != record.sha256 {
            return Err(format!(
                "SSH shim {shim} does not match its registered hash"
            ));
        }
        return Ok((data, "seed".into()));
    }
    let not_registered =
        || format!("--ssh-shim must be a registered seed or a file in a registered output: {shim}");
    let rest = shim
        .strip_prefix("/ruix/store/")
        .ok_or_else(not_registered)?;
    let (object, file) = rest.split_once('/').ok_or_else(not_registered)?;
    if file
        .split('/')
        .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return Err(not_registered());
    }
    let object = format!("/ruix/store/{object}");
    // closure() verifies every object against its recorded content hash
    // and rejects paths that are not registered outputs or seeds.
    store
        .closure(std::slice::from_ref(&object))
        .map_err(|e| format!("SSH shim {shim}: {e}"))?;
    let backing = store
        .backing_path(&object)
        .map_err(|e| format!("SSH shim {shim}: {e}"))?
        .join(file);
    let meta = fs::symlink_metadata(&backing)
        .map_err(|e| format!("SSH shim {}: {e}", backing.display()))?;
    if !meta.is_file() {
        return Err(format!("SSH shim {shim} is not a regular file"));
    }
    let data =
        fs::read(&backing).map_err(|e| format!("read SSH shim {}: {e}", backing.display()))?;
    Ok((data, format!("output {object}")))
}
