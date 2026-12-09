//! `ruix refresh <module.scm>...` (roadmap Phase 12, the updater): which
//! pinned crates.io crates have newer releases, from the crates.io sparse
//! index (index.crates.io). It reports the newest semver-compatible release
//! (a `cargo update` would pick it) and the newest overall, then the lock
//! file is updated upstream and the list regenerated with `ruix import
//! crates`. Other sources are counted as unchecked.

use std::collections::BTreeMap;
use std::path::Path;

/// (major, minor, patch) of a release version; pre-releases are `None`.
fn version(text: &str) -> Option<(u64, u64, u64)> {
    let core = text.split('+').next()?;
    if core.contains('-') {
        return None;
    }
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// Whether `candidate` is semver-compatible with `current` (Cargo's caret).
fn compatible(current: (u64, u64, u64), candidate: (u64, u64, u64)) -> bool {
    match current {
        (0, 0, _) => candidate == current,
        (0, minor, _) => candidate.0 == 0 && candidate.1 == minor,
        (major, _, _) => candidate.0 == major,
    }
}

fn index_path(name: &str) -> String {
    let name = name.to_lowercase();
    match name.len() {
        1 => format!("1/{name}"),
        2 => format!("2/{name}"),
        3 => format!("3/{}/{name}", &name[..1]),
        _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
    }
}

/// Non-yanked release versions of a crate.
fn releases(
    client: &reqwest::blocking::Client,
    name: &str,
) -> Result<Vec<(u64, u64, u64)>, String> {
    let text = client
        .get(format!("https://index.crates.io/{}", index_path(name)))
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.text())
        .map_err(|e| format!("{name}: {e}"))?;
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|entry| !entry["yanked"].as_bool().unwrap_or(false))
        .filter_map(|entry| entry["vers"].as_str().and_then(version))
        .collect())
}

fn show((a, b, c): (u64, u64, u64)) -> String {
    format!("{a}.{b}.{c}")
}

pub fn refresh(rest: &[String]) -> Result<(), String> {
    let (pos, _) = crate::options(rest, &[])?;
    if pos.is_empty() {
        return Err(crate::usage().into());
    }
    let mut crates = BTreeMap::new();
    let mut other = 0;
    for module in &pos {
        let plan = ruix_evaluator::evaluate_file(Path::new(module))
            .map_err(|e| format!("refresh: {e}"))?;
        for source in plan.sources.values() {
            let krate = source.urls.iter().find_map(|url| {
                let rest = url.strip_prefix("https://static.crates.io/crates/")?;
                let (name, file) = rest.split_once('/')?;
                let v = file
                    .strip_prefix(&format!("{name}-"))?
                    .strip_suffix(".crate")?;
                Some((name.to_owned(), v.to_owned()))
            });
            match krate {
                Some((name, v)) => {
                    crates.entry(name).or_insert_with(Vec::new).push(v);
                }
                None => other += 1,
            }
        }
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("ruix-refresh")
        .build()
        .map_err(|e| e.to_string())?;
    let (mut outdated, mut checked) = (0, 0);
    for (name, versions) in &crates {
        let available = releases(&client, name)?;
        for current_text in versions {
            let Some(current) = version(current_text) else {
                continue;
            };
            checked += 1;
            let newest_compatible = available
                .iter()
                .copied()
                .filter(|v| compatible(current, *v) && *v > current)
                .max();
            let newest = available.iter().copied().filter(|v| *v > current).max();
            if let Some(newest) = newest {
                outdated += 1;
                let compatible_note = match newest_compatible {
                    Some(v) => format!("compatible {}", show(v)),
                    None => "no compatible update".into(),
                };
                println!(
                    "{name} {current_text}: {compatible_note}, newest {}",
                    show(newest)
                );
            }
        }
    }
    eprintln!(
        "ruix refresh: {checked} crate(s) checked, {outdated} with newer releases; {other} other source(s) unchecked"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_caret_compatibility() {
        assert_eq!(version("1.2.3"), Some((1, 2, 3)));
        assert_eq!(version("1.2.3-rc.1"), None);
        assert_eq!(version("1.2.3+build"), Some((1, 2, 3)));
        assert!(compatible((1, 2, 3), (1, 9, 0)));
        assert!(!compatible((1, 2, 3), (2, 0, 0)));
        assert!(compatible((0, 4, 1), (0, 4, 9)));
        assert!(!compatible((0, 4, 1), (0, 5, 0)));
        assert!(!compatible((0, 0, 3), (0, 0, 4)));
        assert_eq!(index_path("a"), "1/a");
        assert_eq!(index_path("ab"), "2/ab");
        assert_eq!(index_path("abc"), "3/a/abc");
        assert_eq!(index_path("Serde"), "se/rd/serde");
    }
}
