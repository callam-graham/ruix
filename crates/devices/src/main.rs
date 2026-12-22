//! ruix's kernel modules and device files (Phase 28), in place of BusyBox's
//! modprobe and uevent. The kernel-modules service type runs
//!   ruix-devices run [--load MODULE]... [--group DIRECTORY GROUP]...
//! which loads the modules of every device present, then those named, and
//! goes on to serve devices added later; `--group snd audio` gives the
//! files under /dev/snd to the group audio (mode 0660).
//!   ruix-devices scan [...]
//! does so once. Run as `modprobe` (the kernel runs /sbin/modprobe for
//! modules it needs itself), it loads the modules named.

mod events;
mod modules;

use events::{Event, Events};
use modules::Index;
use std::collections::BTreeSet;
use std::os::unix::fs::{FileTypeExt, PermissionsExt, lchown};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: ruix-devices run|scan [--load MODULE]... [--group DIRECTORY GROUP]...
       modprobe [-q] [-a] MODULE...";

#[derive(Default)]
struct Options {
    load: Vec<String>,
    /// Directories below /dev and the group that owns their files.
    groups: Vec<(String, u32)>,
}

fn group_id(databases: &str, name: &str) -> Option<u32> {
    databases.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next() == Some(name)).then(|| fields.nth(1)?.parse().ok())?
    })
}

fn parse(mut args: &[&str]) -> Result<Options, String> {
    let mut options = Options::default();
    loop {
        args = match args {
            [] => return Ok(options),
            ["--load", module, rest @ ..] => {
                options.load.push((*module).to_owned());
                rest
            }
            ["--group", directory, group, rest @ ..] => {
                let all = std::fs::read_to_string("/etc/group").unwrap_or_default();
                let id = group_id(&all, group).ok_or_else(|| format!("no group {group}"))?;
                options
                    .groups
                    .push((directory.trim_matches('/').to_owned(), id));
                rest
            }
            _ => return Err(USAGE.into()),
        };
    }
}

/// Give a device file to its directory's group, if one is named for it.
fn own(options: &Options, file: &str) {
    let of = |directory: &str| {
        file.strip_prefix(directory)
            .is_some_and(|rest| rest.starts_with('/'))
    };
    let Some((_, group)) = options.groups.iter().find(|(d, _)| of(d)) else {
        return;
    };
    let path = Path::new("/dev").join(file);
    let result = std::fs::symlink_metadata(&path).and_then(|m| {
        if !m.file_type().is_char_device() && !m.file_type().is_block_device() {
            return Ok(());
        }
        lchown(&path, None, Some(*group))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o660))
    });
    if let Err(e) = result
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("ruix-devices: {}: {e}", path.display());
    }
}

fn own_all(options: &Options) {
    for (directory, _) in &options.groups {
        walk(&Path::new("/dev").join(directory), &mut |path| {
            if let Some(file) = path.strip_prefix("/dev").ok().and_then(Path::to_str) {
                own(options, file);
            }
        });
    }
}

/// Every file below `directory`; links are not followed.
fn walk(directory: &Path, each: &mut dyn FnMut(&Path)) {
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(t) if t.is_dir() => walk(&entry.path(), each),
            Ok(_) => each(&entry.path()),
            Err(_) => {}
        }
    }
}

/// Load the modules a device's modalias names. Most devices have none
/// (their driver is built in), and one that does not load (its hardware is
/// refused, say) is reported but does not stop the others.
fn load_for(index: &Index, modalias: &str, failed: &mut BTreeSet<String>) {
    for module in index.find(modalias).unwrap_or_default() {
        if let Err(e) = index.load(&module)
            && failed.insert(module.clone())
        {
            eprintln!("ruix-devices: {module}: {e}");
        }
    }
}

/// The modules of every device there is. Loading a bus's driver may add
/// devices; their messages follow (or, for `scan`, another pass does).
fn scan(index: &Index, failed: &mut BTreeSet<String>) {
    let mut done = BTreeSet::new();
    loop {
        let mut found = BTreeSet::new();
        walk(Path::new("/sys/devices"), &mut |path| {
            if path.file_name().is_some_and(|n| n == "modalias")
                && let Ok(text) = std::fs::read_to_string(path)
                && !text.trim().is_empty()
            {
                found.insert(text.trim().to_owned());
            }
        });
        let new: Vec<_> = found.difference(&done).cloned().collect();
        if new.is_empty() {
            return;
        }
        for modalias in new {
            load_for(index, &modalias, failed);
            done.insert(modalias);
        }
    }
}

fn run(options: &Options, stay: bool) -> Result<(), String> {
    // Listening first: what is added during the scan is not missed.
    let events = Events::open().map_err(|e| format!("listen for devices: {e}"))?;
    let index = modules::running()?;
    let mut failed = BTreeSet::new();
    let mut everything = || {
        scan(&index, &mut failed);
        own_all(options);
    };
    everything();
    for name in &options.load {
        let result = match index.find(name) {
            None => Err("no such module".to_owned()),
            Some(found) => found.iter().try_for_each(|m| index.load(m)),
        };
        if let Err(e) = result {
            eprintln!("ruix-devices: {name}: {e}");
        }
    }
    own_all(options);
    eprintln!("ruix-devices: loaded the modules of the devices present");
    let mut failed = BTreeSet::new();
    if !stay {
        return Ok(());
    }
    loop {
        match events.next().map_err(|e| format!("device message: {e}"))? {
            Event::Added(device) => {
                if let Some(file) = &device.file {
                    own(options, file);
                }
                if let Some(modalias) = &device.modalias {
                    load_for(&index, modalias, &mut failed);
                }
            }
            Event::Lost => {
                scan(&index, &mut failed);
                own_all(options);
            }
        }
    }
}

/// As the kernel calls it (`modprobe -q -- name`) and people do.
fn modprobe(args: &[&str]) -> Result<(), String> {
    let mut quiet = false;
    let mut names = Vec::new();
    let mut only_names = false;
    for arg in args {
        match *arg {
            "--" if !only_names => only_names = true,
            "-q" | "--quiet" if !only_names => quiet = true,
            "-a" | "--all" | "-b" | "--use-blacklist" | "-s" | "--syslog" if !only_names => {}
            a if a.starts_with('-') && !only_names => return Err(USAGE.into()),
            name => names.push(name),
        }
    }
    if names.is_empty() {
        return Err(USAGE.into());
    }
    let index = modules::running()?;
    let mut missing = false;
    for name in names {
        match index.find(name) {
            Some(found) => found.iter().try_for_each(|m| index.load(m))?,
            None => {
                missing = true;
                if !quiet {
                    eprintln!("modprobe: {name}: no such module");
                }
            }
        }
    }
    if missing {
        // Said above, or not to be said.
        std::process::exit(1);
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (name, rest) = args.split_first().unwrap_or((&"", &[]));
    let result = if name.rsplit('/').next() == Some("modprobe") {
        modprobe(rest)
    } else {
        match rest {
            ["run", rest @ ..] => parse(rest).and_then(|o| run(&o, true)),
            ["scan", rest @ ..] => parse(rest).and_then(|o| run(&o, false)),
            _ => Err(USAGE.into()),
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-devices: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_are_looked_up_by_their_whole_name() {
        let text = "root:x:0:\naudio-x:x:7:\naudio:x:63:me,you\n";
        assert_eq!(group_id(text, "audio"), Some(63));
        assert_eq!(group_id(text, "video"), None);
    }
}
