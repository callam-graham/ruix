//! `ruix shell`: run a command with packages (and optionally a profile)
//! in its environment, in a Bubblewrap namespace that shows the user's
//! store at `/ruix/store` and the packages' union at `/ruix/profile`.
//!
//! Without `--container`, the rest of the host stays visible and the
//! environment is kept, with the profile first on `PATH`. With
//! `--container`, the command sees only the packages' store closure, the
//! profile (also as `/bin`, `/sbin` and `/lib` when the profile has them),
//! the current directory, a private `/tmp`, `/proc` and `/dev`, and no
//! network unless `--network`; its environment is reset.

use crate::profile::{self, Manifest, Package, Spec};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The packages of a shell or pack command: built specs, plus a profile's.
pub struct Selection {
    pub store: ruix_store::Store,
    pub store_dir: PathBuf,
    pub packages: Vec<Package>,
    /// The profile's union, used as-is when no packages are added to it.
    pub profile_tree: Option<PathBuf>,
}

pub fn select(args: &profile::Args) -> Result<Selection, String> {
    let channel = args.opts.get("--channel").map(String::as_str);
    let specs = args
        .positional
        .iter()
        .map(|a| Spec::parse(a, channel))
        .collect::<Result<Vec<_>, _>>()?;
    let mut base: Option<(Manifest, PathBuf)> = None;
    if let Some(name) = args.opts.get("--profile") {
        let p = profile::Profile::open(name)?;
        let n = p
            .current()?
            .ok_or_else(|| format!("profile {name} has no generation yet"))?;
        base = Some((p.load(n)?, p.generation_path(n)));
    }
    if specs.is_empty() && base.is_none() {
        return Err("name packages (<module.scm>[:<root>]) or --profile <name>".into());
    }
    let store_dir = match (args.opts.get("--store"), &base) {
        (Some(s), _) => PathBuf::from(s),
        (None, Some((m, _))) => PathBuf::from(&m.store),
        (None, None) => crate::channels::state_dir()?.join("store"),
    };
    if let (Some((m, _)), Some(s)) = (&base, args.opts.get("--store"))
        && std::fs::canonicalize(s).ok() != std::fs::canonicalize(&m.store).ok()
    {
        return Err(format!(
            "the profile's packages are in the store {}, not {s}",
            m.store
        ));
    }
    let mut store = ruix_store::Store::open(&store_dir)
        .map_err(|e| format!("open store {}: {e}", store_dir.display()))?;
    let substituter = crate::substituter(&args.opts, &args.flags)?;
    let bwrap = PathBuf::from(
        args.opts
            .get("--bwrap")
            .map(String::as_str)
            .unwrap_or("/usr/bin/bwrap"),
    );
    let built = profile::build_specs(&specs, &mut store, &bwrap, substituter.as_ref())?;
    let (mut packages, profile_tree) = match base {
        Some((m, tree)) => (m.packages, built.is_empty().then_some(tree)),
        None => (Vec::new(), None),
    };
    packages.extend(built);
    Ok(Selection {
        store_dir: std::fs::canonicalize(&store_dir).map_err(|e| e.to_string())?,
        store,
        packages,
        profile_tree,
    })
}

impl Selection {
    /// The union of the packages: the profile's own, or a new one in `tmp`.
    pub fn union(&self, tmp: &Path) -> Result<PathBuf, String> {
        if let Some(tree) = &self.profile_tree {
            return Ok(tree.clone());
        }
        let dest = tmp.join("profile");
        profile::union(&self.store, &self.packages, &dest)?;
        Ok(dest)
    }

    /// Every store object the packages need, by logical path.
    pub fn closure(&self) -> Result<Vec<String>, String> {
        let roots: Vec<String> = self.packages.iter().map(|p| p.path.clone()).collect();
        self.store.closure(&roots).map_err(|e| e.to_string())
    }
}

pub fn shell(rest: &[String]) -> Result<(), String> {
    let split = rest.iter().position(|a| a == "--");
    let (own, command) = match split {
        Some(i) => (&rest[..i], rest[i + 1..].to_vec()),
        None => (rest, vec!["sh".to_owned()]),
    };
    if command.is_empty() {
        return Err(crate::usage().into());
    }
    let args = profile::parse(
        own,
        &["--profile", "--channel"],
        &["--container", "--network"],
    )?;
    let container = args.flags.contains("--container");
    if args.flags.contains("--network") && !container {
        return Err("--network applies to --container".into());
    }
    let selection = select(&args)?;
    let closure = selection.closure()?;
    let tmp = tempfile::Builder::new()
        .prefix("ruix-shell-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let union = selection.union(tmp.path())?;
    let mut cmd = Command::new(
        args.opts
            .get("--bwrap")
            .map(String::as_str)
            .unwrap_or("/usr/bin/bwrap"),
    );
    cmd.args(["--unshare-user", "--die-with-parent"]);
    let path_dirs = "/ruix/profile/bin:/ruix/profile/sbin";
    if container {
        cmd.args(["--unshare-all", "--proc", "/proc", "--dev", "/dev"])
            .args(["--tmpfs", "/tmp", "--dir", "/ruix/store"]);
        if args.flags.contains("--network") {
            cmd.args([
                "--share-net",
                "--ro-bind-try",
                "/etc/resolv.conf",
                "/etc/resolv.conf",
            ]);
        }
        for logical in &closure {
            let backing = selection
                .store
                .backing_path(logical)
                .map_err(|e| e.to_string())?;
            cmd.arg("--ro-bind").arg(backing).arg(logical);
        }
        cmd.arg("--ro-bind").arg(&union).arg("/ruix/profile");
        for dir in ["bin", "sbin", "lib"] {
            if union.join(dir).is_dir() {
                cmd.args([
                    "--symlink",
                    &format!("/ruix/profile/{dir}"),
                    &format!("/{dir}"),
                ]);
            }
        }
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        if cwd != Path::new("/") {
            cmd.arg("--bind").arg(&cwd).arg(&cwd);
        }
        cmd.arg("--chdir").arg(&cwd);
        cmd.args(["--clearenv", "--setenv", "PATH", path_dirs])
            .args([
                "--setenv",
                "HOME",
                "/tmp",
                "--setenv",
                "RUIX_PROFILE",
                "/ruix/profile",
            ]);
        if let Ok(term) = std::env::var("TERM") {
            cmd.args(["--setenv", "TERM", &term]);
        }
    } else {
        host_root(&mut cmd, &selection.store_dir)?;
        cmd.arg("--ro-bind").arg(&union).arg("/ruix/profile");
        let path = match std::env::var("PATH") {
            Ok(p) if !p.is_empty() => format!("{path_dirs}:{p}"),
            _ => path_dirs.to_owned(),
        };
        cmd.args(["--setenv", "PATH", &path])
            .args(["--setenv", "RUIX_PROFILE", "/ruix/profile"]);
    }
    cmd.arg("--").args(&command);
    let status = cmd.status().map_err(|e| format!("run bwrap: {e}"))?;
    drop(tmp);
    match status.code() {
        Some(0) => Ok(()),
        Some(code) => std::process::exit(code),
        None => Err(format!("{} was killed: {status}", command[0])),
    }
}

/// Recreate the host's root (everything but `/proc`, `/dev` and `/ruix`)
/// and put the store at `/ruix/store`.
fn host_root(cmd: &mut Command, store_dir: &Path) -> Result<(), String> {
    let skip: BTreeSet<&str> = ["proc", "dev", "ruix"].into();
    let mut entries: Vec<_> = std::fs::read_dir("/")
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if skip.contains(name) {
            continue;
        }
        let host = Path::new("/").join(name);
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            let target = std::fs::read_link(&host).map_err(|e| e.to_string())?;
            cmd.arg("--symlink").arg(target).arg(&host);
        } else {
            cmd.arg("--dev-bind").arg(&host).arg(&host);
        }
    }
    cmd.args(["--proc", "/proc", "--dev-bind", "/dev", "/dev"]);
    cmd.arg("--ro-bind")
        .arg(store_dir.join("store"))
        .arg("/ruix/store");
    Ok(())
}
