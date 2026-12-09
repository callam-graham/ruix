//! `ruix lint` (roadmap Phase 12): checks a module's declared sources.
//!
//! Always: every URL is `https://` (plain `http://` is reported: the hash
//! still protects the bytes, but not the privacy of the fetch), binary
//! sources are reported (prebuilt bytes outside the bootstrap's recorded
//! seeds), and sources with a single URL are noted (no mirror).
//! `--cargo-lock <file>` adds a lock file's crates.io packages.
//! `--network`: every URL answers a HEAD (or ranged GET) request.
//! `--cve`: every crates.io crate (`static.crates.io/crates/<name>/...`)
//! is checked against the OSV vulnerability database (api.osv.dev). Other
//! sources have no package-ecosystem identity OSV can match yet; they are
//! counted as unchecked.

use std::collections::BTreeMap;
use std::path::Path;

struct Finding {
    level: &'static str,
    source: String,
    message: String,
}

/// (name, version) of a crates.io archive URL.
fn crate_of(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://static.crates.io/crates/")?;
    let (name, file) = rest.split_once('/')?;
    let version = file
        .strip_prefix(&format!("{name}-"))?
        .strip_suffix(".crate")?;
    Some((name.to_owned(), version.to_owned()))
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("ruix-lint")
        .build()
        .map_err(|e| e.to_string())
}

/// OSV advisories for crates: crate (name, version) → advisory IDs.
fn osv_crates(
    crates: &[(String, String)],
) -> Result<BTreeMap<(String, String), Vec<String>>, String> {
    let client = client()?;
    let mut found = BTreeMap::new();
    for chunk in crates.chunks(500) {
        let queries: Vec<_> = chunk
            .iter()
            .map(|(name, version)| {
                serde_json::json!({
                    "package": {"name": name, "ecosystem": "crates.io"},
                    "version": version,
                })
            })
            .collect();
        let response: serde_json::Value = client
            .post("https://api.osv.dev/v1/querybatch")
            .json(&serde_json::json!({ "queries": queries }))
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("OSV: {e}"))?
            .json()
            .map_err(|e| format!("OSV: {e}"))?;
        let results = response["results"]
            .as_array()
            .ok_or("OSV: unexpected response")?;
        for (krate, result) in chunk.iter().zip(results) {
            let ids: Vec<String> = result["vulns"]
                .as_array()
                .map(|v| {
                    v.iter()
                        .filter_map(|x| x["id"].as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            if !ids.is_empty() {
                found.insert(krate.clone(), ids);
            }
        }
    }
    Ok(found)
}

pub fn lint(rest: &[String]) -> Result<(), String> {
    let (rest, flags) = crate::take_flags(rest, &["--network", "--cve"])?;
    let (pos, opts) = crate::options(&rest, &["--cargo-lock"])?;
    if pos.is_empty() && !opts.contains_key("--cargo-lock") {
        return Err(crate::usage().into());
    }
    let mut findings = Vec::new();
    let mut crates = Vec::new();
    let mut other = 0usize;
    let mut sources = BTreeMap::new();
    for module in &pos {
        let plan =
            ruix_evaluator::evaluate_file(Path::new(module)).map_err(|e| format!("lint: {e}"))?;
        sources.extend(plan.sources);
    }
    for (name, source) in &sources {
        let mut add = |level, message: String| {
            findings.push(Finding {
                level,
                source: name.clone(),
                message,
            })
        };
        for url in &source.urls {
            if url.starts_with("http://") {
                add("warning", format!("plain HTTP URL {url}"));
            }
        }
        if source.content == "binary" {
            add("note", "prebuilt binary source".into());
        }
        if source.urls.len() == 1 && !source.urls[0].starts_with("https://static.crates.io/") {
            add("note", "a single URL (no mirror)".into());
        }
        match source.urls.iter().find_map(|u| crate_of(u)) {
            Some(krate) => crates.push(krate),
            None => other += 1,
        }
    }
    // A Cargo.lock's crates.io packages, checked before they are pinned.
    if let Some(lock) = opts.get("--cargo-lock") {
        let text = std::fs::read_to_string(lock).map_err(|e| format!("{lock}: {e}"))?;
        for (name, version, _) in
            crate::import::lock_crates(&text).map_err(|e| format!("{lock}: {e}"))?
        {
            crates.push((name, version));
        }
    }
    if flags.contains("--network") {
        let client = client()?;
        for (name, source) in &sources {
            let reachable = source.urls.iter().any(|url| {
                client
                    .head(url)
                    .send()
                    .and_then(|r| r.error_for_status())
                    .is_ok()
                    || client
                        .get(url)
                        .header("Range", "bytes=0-0")
                        .send()
                        .and_then(|r| r.error_for_status())
                        .is_ok()
            });
            if !reachable {
                findings.push(Finding {
                    level: "error",
                    source: name.clone(),
                    message: format!("no URL answers: {}", source.urls.join(" ")),
                });
            }
        }
    }
    let mut vulnerable = 0;
    if flags.contains("--cve") {
        crates.sort();
        crates.dedup();
        let client = client()?;
        for ((name, version), ids) in osv_crates(&crates)? {
            let advisories: Vec<(String, serde_json::Value)> = ids
                .iter()
                .map(|id| {
                    let advisory = client
                        .get(format!("https://api.osv.dev/v1/vulns/{id}"))
                        .send()
                        .and_then(|r| r.error_for_status())
                        .and_then(|r| r.json())
                        .unwrap_or_default();
                    (id.clone(), advisory)
                })
                .collect();
            let (serious, notes) = classify(&advisories);
            if serious {
                vulnerable += 1;
            }
            findings.push(Finding {
                level: if serious { "error" } else { "warning" },
                source: format!("{name}-{version}.crate"),
                message: notes.join("; "),
            });
        }
    }
    for f in &findings {
        println!("{}: {}: {}", f.level, f.source, f.message);
    }
    let errors = findings.iter().filter(|f| f.level == "error").count();
    eprintln!(
        "ruix lint: {} source(s), {} finding(s), {errors} error(s){}",
        sources.len(),
        findings.len(),
        if flags.contains("--cve") {
            format!(
                "; CVE check: {} crate(s), {vulnerable} with vulnerabilities, {other} other source(s) unchecked",
                crates.len()
            )
        } else {
            String::new()
        }
    );
    if errors > 0 {
        return Err(format!("lint found {errors} error(s)"));
    }
    Ok(())
}

fn aliases(advisory: &serde_json::Value) -> Vec<String> {
    advisory["aliases"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// RustSec's informational advisories (unmaintained, unsound).
fn informational(advisory: &serde_json::Value) -> Option<String> {
    advisory["database_specific"]["informational"]
        .as_str()
        .or_else(|| advisory["affected"][0]["database_specific"]["informational"].as_str())
        .map(str::to_owned)
}

/// Whether a crate's OSV advisories include a vulnerability, and one note
/// per advisory. Informational ones are warnings. The same advisory in two
/// databases (a GHSA copy of a RUSTSEC one) is reported once, by its
/// RUSTSEC ID, with the RUSTSEC classification.
fn classify(advisories: &[(String, serde_json::Value)]) -> (bool, Vec<String>) {
    let mut serious = false;
    let mut notes = Vec::new();
    for (id, advisory) in advisories {
        let linked: Vec<&(String, serde_json::Value)> = advisories
            .iter()
            .filter(|(other, a)| {
                other != id && (aliases(advisory).contains(other) || aliases(a).contains(id))
            })
            .collect();
        if !id.starts_with("RUSTSEC-")
            && linked
                .iter()
                .any(|(other, _)| other.starts_with("RUSTSEC-"))
        {
            continue;
        }
        let kind =
            informational(advisory).or_else(|| linked.iter().find_map(|(_, a)| informational(a)));
        let summary = advisory["summary"].as_str().unwrap_or("").trim();
        match kind {
            Some(kind) => notes.push(format!("{id} ({kind}): {summary}")),
            None => {
                serious = true;
                notes.push(format!("{id}: {summary}"));
            }
        }
    }
    (serious, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_urls_name_a_crate_and_version() {
        assert_eq!(
            crate_of("https://static.crates.io/crates/serde-json/serde-json-1.0.2.crate"),
            Some(("serde-json".into(), "1.0.2".into()))
        );
        assert_eq!(crate_of("https://example.org/serde-1.0.crate"), None);
    }

    use serde_json::json;

    #[test]
    fn ghsa_copies_take_their_rustsec_classification() {
        let unsound = vec![
            (
                "GHSA-x".to_owned(),
                json!({"aliases": ["RUSTSEC-1"], "summary": "copy"}),
            ),
            (
                "RUSTSEC-1".to_owned(),
                json!({"aliases": ["GHSA-x"], "summary": "unsound thing",
                       "database_specific": {"informational": "unsound"}}),
            ),
        ];
        assert_eq!(
            classify(&unsound),
            (false, vec!["RUSTSEC-1 (unsound): unsound thing".to_owned()])
        );
        let vulnerable = vec![
            ("GHSA-y".to_owned(), json!({"summary": "unlinked"})),
            ("RUSTSEC-2".to_owned(), json!({"summary": "overflow"})),
        ];
        let (serious, notes) = classify(&vulnerable);
        assert!(serious);
        assert_eq!(notes.len(), 2);
    }
}
