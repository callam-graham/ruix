//! `ruix pull`, `describe` and `time-machine`, the `--channel` option of
//! the recipe commands, and the configuration files (`channels`,
//! `substitutes`) under the configuration directory.

use ruix_channel::config::{self, Channel, Lock};
use ruix_channel::state::State;
use std::path::{Path, PathBuf};

/// `$RUIX_CONFIG_DIR`, else `$XDG_CONFIG_HOME/ruix`, else `~/.config/ruix`.
pub fn config_dir() -> Option<PathBuf> {
    dir_from_env("RUIX_CONFIG_DIR", "XDG_CONFIG_HOME", ".config")
}

/// `$RUIX_STATE_DIR`, else `$XDG_STATE_HOME/ruix`, else `~/.local/state/ruix`.
pub fn state_dir() -> Result<PathBuf, String> {
    dir_from_env("RUIX_STATE_DIR", "XDG_STATE_HOME", ".local/state")
        .ok_or_else(|| "no state directory: set RUIX_STATE_DIR or HOME".into())
}

fn dir_from_env(own: &str, xdg: &str, home_relative: &str) -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(dir) = set(own) {
        return Some(dir.into());
    }
    if let Some(dir) = set(xdg) {
        return Some(PathBuf::from(dir).join("ruix"));
    }
    set("HOME").map(|home| PathBuf::from(home).join(home_relative).join("ruix"))
}

fn open_state() -> Result<State, String> {
    let dir = state_dir()?;
    State::open(&dir).map_err(|e| format!("open state {}: {e}", dir.display()))
}

fn read_channels_file(path: Option<&String>) -> Result<Vec<Channel>, String> {
    let path = match path {
        Some(p) => PathBuf::from(p),
        None => config_dir()
            .ok_or("no configuration directory: set RUIX_CONFIG_DIR or HOME")?
            .join("channels"),
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    config::read_channels(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Apply `--commit <name>=<commit>` pins.
fn apply_pins(channels: &mut [Channel], pins: &[String]) -> Result<(), String> {
    for pin in pins {
        let (name, commit) = pin
            .split_once('=')
            .ok_or_else(|| format!("--commit takes <channel>=<commit>, not {pin}"))?;
        let channel = channels
            .iter_mut()
            .find(|c| c.name == name)
            .ok_or_else(|| format!("--commit: no channel named {name}"))?;
        channel.commit = Some(commit.to_owned());
        channel.check().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Split repeated `--commit` options out of `args`.
fn take_pins(args: &[String]) -> Result<(Vec<String>, Vec<String>), String> {
    let mut rest = Vec::new();
    let mut pins = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--commit" {
            pins.push(it.next().ok_or("--commit needs a value")?.clone());
        } else {
            rest.push(arg.clone());
        }
    }
    Ok((rest, pins))
}

pub fn pull(rest: &[String]) -> Result<(), String> {
    let (rest, pins) = take_pins(rest)?;
    let (rest, flags) = crate::take_flags(
        &rest,
        &["--allow-downgrades", "--list-generations", "--rollback"],
    )?;
    let (pos, opts) = crate::options(&rest, &["--channels", "--switch-generation"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let state = open_state()?;
    let current = state.current().map_err(|e| e.to_string())?;
    let modes = flags.contains("--list-generations") as u8
        + flags.contains("--rollback") as u8
        + opts.contains_key("--switch-generation") as u8;
    if modes > 1
        || (modes == 1
            && (!pins.is_empty()
                || opts.contains_key("--channels")
                || flags.contains("--allow-downgrades")))
    {
        return Err(crate::usage().into());
    }
    if flags.contains("--list-generations") {
        for n in state.generations().map_err(|e| e.to_string())? {
            let lock = state.load(n).map_err(|e| e.to_string())?;
            let marker = if Some(n) == current { " (current)" } else { "" };
            println!("generation {n}{marker}");
            print_channels(&lock);
        }
        return Ok(());
    }
    let switch_to = if flags.contains("--rollback") {
        let current = current.ok_or("no pull generation to roll back from")?;
        let earlier = state
            .generations()
            .map_err(|e| e.to_string())?
            .into_iter()
            .rfind(|n| *n < current)
            .ok_or_else(|| format!("generation {current} is the oldest pull generation"))?;
        Some(earlier)
    } else if let Some(n) = opts.get("--switch-generation") {
        Some(
            n.parse::<u64>()
                .map_err(|_| format!("invalid generation {n}"))?,
        )
    } else {
        None
    };
    if let Some(n) = switch_to {
        state.switch(n).map_err(|e| e.to_string())?;
        println!("switched from generation {} to {n}", current.unwrap_or(0));
        return Ok(());
    }
    let mut channels = read_channels_file(opts.get("--channels"))?;
    apply_pins(&mut channels, &pins)?;
    let previous = match current {
        Some(n) => Some(state.load(n).map_err(|e| e.to_string())?),
        None => None,
    };
    let mut pinned = Vec::new();
    for channel in &channels {
        let before = previous.as_ref().and_then(|l| {
            l.channels
                .iter()
                .find(|c| c.name == channel.name && c.introduction == channel.introduction)
                .and_then(|c| c.commit.clone())
        });
        let updated = state
            .update(
                channel,
                before.as_deref(),
                flags.contains("--allow-downgrades"),
            )
            .map_err(|e| format!("pull: {e}"))?;
        let commit = updated.channel.commit.clone().unwrap_or_default();
        eprintln!(
            "ruix: channel {}: {commit} ({} commit(s) newly authenticated)",
            channel.name, updated.authenticated
        );
        pinned.push(updated.channel);
    }
    let lock = Lock::new(pinned);
    if let (Some(n), Some(previous)) = (current, &previous)
        && *previous == lock
    {
        println!("nothing to pull: generation {n} is up to date");
        return Ok(());
    }
    let n = state.add(&lock).map_err(|e| e.to_string())?;
    println!("pull generation {n}");
    print_channels(&lock);
    Ok(())
}

fn print_channels(lock: &Lock) {
    for c in &lock.channels {
        println!(
            "  {}\t{}\t{}\t{}",
            c.name,
            c.commit.as_deref().unwrap_or("-"),
            c.branch,
            c.url
        );
    }
}

pub fn describe(rest: &[String]) -> Result<(), String> {
    let (pos, opts) = crate::options(rest, &["--format", "--generation"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let state = open_state()?;
    let current = state.current().map_err(|e| e.to_string())?;
    let n = match opts.get("--generation") {
        Some(n) => n.parse().map_err(|_| format!("invalid generation {n}"))?,
        None => current.ok_or("no pull generation yet: run ruix pull")?,
    };
    let lock = state.load(n).map_err(|e| e.to_string())?;
    match opts.get("--format").map(String::as_str) {
        None | Some("text") => {
            let marker = if Some(n) == current { " (current)" } else { "" };
            println!("generation {n}{marker}");
            print_channels(&lock);
        }
        Some("lock") => print!("{}", lock.to_text()),
        Some(other) => return Err(format!("--format must be text or lock, not {other}")),
    }
    Ok(())
}

/// Channel trees by name, for `--channel`.
pub type ChannelSet = Vec<(String, PathBuf)>;

fn current_set() -> Result<ChannelSet, String> {
    let state = open_state()?;
    let n = state
        .current()
        .map_err(|e| e.to_string())?
        .ok_or("--channel: no pull generation yet: run ruix pull")?;
    let lock = state.load(n).map_err(|e| e.to_string())?;
    lock.channels
        .iter()
        .map(|c| {
            state
                .tree(c)
                .map(|t| (c.name.clone(), t))
                .map_err(|e| e.to_string())
        })
        .collect()
}

/// `ruix time-machine [--channels <file>] [--commit <name>=<commit>]...
/// -- <command>...`: authenticate the given commits and run the command
/// with their recipes as the channel set.
pub fn time_machine(rest: &[String]) -> Result<(), String> {
    let split = rest
        .iter()
        .position(|a| a == "--")
        .ok_or("time-machine: put the command after --")?;
    let (own, command) = (&rest[..split], &rest[split + 1..]);
    if command.is_empty() {
        return Err(crate::usage().into());
    }
    let (own, pins) = take_pins(own)?;
    let (pos, opts) = crate::options(&own, &["--channels"])?;
    if !pos.is_empty() {
        return Err(crate::usage().into());
    }
    let state = open_state()?;
    let mut channels = match opts.get("--channels") {
        Some(_) => read_channels_file(opts.get("--channels"))?,
        None => match state.current().map_err(|e| e.to_string())? {
            Some(n) => state.load(n).map_err(|e| e.to_string())?.channels,
            None => read_channels_file(None)?,
        },
    };
    apply_pins(&mut channels, &pins)?;
    let mut set = Vec::new();
    for channel in &channels {
        let updated = state
            .update(channel, None, true)
            .map_err(|e| format!("time-machine: {e}"))?;
        eprintln!(
            "ruix: time-machine: channel {} at {}",
            channel.name,
            updated.channel.commit.as_deref().unwrap_or("-")
        );
        set.push((
            channel.name.clone(),
            state.tree(&updated.channel).map_err(|e| e.to_string())?,
        ));
    }
    drop(state);
    TIME_MACHINE
        .set(set)
        .map_err(|_| "time-machine cannot be nested".to_string())?;
    crate::run_args(command.to_vec())
}

/// The channel set of a time-machine run, if this is one.
static TIME_MACHINE: std::sync::OnceLock<ChannelSet> = std::sync::OnceLock::new();

/// The channel set: a time-machine run's, else the current pull
/// generation's.
fn channel_set() -> Result<ChannelSet, String> {
    match TIME_MACHINE.get() {
        Some(set) => Ok(set.clone()),
        None => current_set(),
    }
}

/// The recipes of channel `name`: `RUIX_CHANNEL_PATH` (`name=dir`
/// entries separated by `:`, for working on channels from checkouts), else
/// the channel set.
pub fn channel_tree(name: &str) -> Result<PathBuf, String> {
    if let Ok(paths) = std::env::var("RUIX_CHANNEL_PATH") {
        for entry in paths.split(':').filter(|e| !e.is_empty()) {
            if let Some((n, dir)) = entry.split_once('=')
                && n == name
            {
                return std::fs::canonicalize(dir)
                    .map_err(|e| format!("RUIX_CHANNEL_PATH {name}={dir}: {e}"));
            }
        }
    }
    channel_set()?
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, t)| t)
        .ok_or_else(|| format!("--channel: no channel named {name}"))
}

/// Resolve `--channel <name>` in a recipe command's arguments: relative
/// module paths (and `--scheme`) are taken inside that channel's recipes.
/// In a time-machine run with a single channel, `--channel` is implied.
pub fn resolve_channel_args(args: Vec<String>) -> Result<Vec<String>, String> {
    if args.first().is_some_and(|a| {
        [
            "time-machine",
            "install",
            "upgrade",
            "remove",
            "shell",
            "pack",
        ]
        .contains(&a.as_str())
    }) {
        // time-machine resolves its command when it runs; the profile,
        // shell and pack commands record or resolve channels themselves.
        return Ok(args);
    }
    let set = TIME_MACHINE.get();
    let mut name = None;
    let mut rest = Vec::new();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        if arg == "--channel" {
            if name.is_some() {
                return Err("duplicate option --channel".into());
            }
            name = Some(it.next().ok_or("--channel needs a value")?);
        } else {
            rest.push(arg);
        }
    }
    let tree = match (name, set) {
        (None, None) => return Ok(rest),
        (None, Some(set)) if set.len() == 1 => set[0].1.clone(),
        (None, Some(_)) => {
            return Err("time-machine with several channels: choose one with --channel".into());
        }
        (Some(name), _) => channel_tree(&name)?,
    };
    let Some((cmd, tail)) = rest.split_first() else {
        return Err(crate::usage().into());
    };
    let inside = |p: &str| -> String {
        if Path::new(p).is_absolute() {
            p.to_owned()
        } else {
            tree.join(p).to_string_lossy().into_owned()
        }
    };
    let mut out = vec![cmd.clone()];
    match cmd.as_str() {
        "eval" | "build" | "seeds" | "system" => {
            let mut takes_value = false;
            for arg in tail {
                if takes_value {
                    out.push(arg.clone());
                    takes_value = false;
                } else if arg.starts_with("--") {
                    takes_value = !matches!(
                        arg.as_str(),
                        "--json"
                            | "--inventory"
                            | "--no-substitutes"
                            | "--keep-failed"
                            | "--keep-going"
                    );
                    out.push(arg.clone());
                } else if arg.ends_with(".scm") {
                    out.push(inside(arg));
                } else {
                    out.push(arg.clone());
                }
            }
        }
        "check-recipes" | "check-repo" => {
            let mut has_scheme = false;
            let mut it = tail.iter();
            while let Some(arg) = it.next() {
                out.push(arg.clone());
                if arg == "--scheme" {
                    has_scheme = true;
                    let value = it.next().ok_or("--scheme needs a value")?;
                    out.push(inside(value));
                }
            }
            if !has_scheme {
                out.push("--scheme".into());
                out.push(inside("scheme"));
            }
        }
        other => return Err(format!("--channel does not apply to ruix {other}")),
    }
    Ok(out)
}

/// Substitute servers and trusted keys from a `substitutes` file:
///
/// ```text
/// [substitutes]
/// url = https://github.com/callam-graham/ruix/releases/download/substitutes-r2
/// trusted-key = ruix-github-1:<base64>
/// ```
/// The `source-mirror` templates of a substitutes file (see
/// `ruix_store::BuildSettings::source_mirrors`).
pub fn read_source_mirrors(path: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let sections = config::parse_sections(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(sections
        .iter()
        .flat_map(|s| s.entries.iter())
        .filter(|(k, _)| k == "source-mirror")
        .map(|(_, v)| v.clone())
        .collect())
}

pub fn read_substitutes(path: &Path) -> Result<(Vec<String>, String), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let sections = config::parse_sections(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut urls = Vec::new();
    let mut keys = String::new();
    for section in &sections {
        if section.kind != "substitutes" || section.name.is_some() {
            return Err(format!(
                "{}: unknown section [{}]",
                path.display(),
                section.kind
            ));
        }
        for (key, value) in &section.entries {
            match key.as_str() {
                "url" => urls.push(value.clone()),
                "trusted-key" => {
                    keys.push_str(value);
                    keys.push('\n');
                }
                "source-mirror" => {}
                other => return Err(format!("{}: unknown key {other}", path.display())),
            }
        }
    }
    if urls.is_empty() || keys.is_empty() {
        return Err(format!(
            "{}: needs at least one url and one trusted-key",
            path.display()
        ));
    }
    Ok((urls, keys))
}
