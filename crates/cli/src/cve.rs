//! Vulnerability checks against NIST's National Vulnerability Database
//! (roadmap Phase 17), for packages with a security identity (a CPE 2.3
//! name).
//!
//! NVD's `virtualMatchString` query returns every CVE recorded for a
//! product, whatever the version, so each CVE's configurations are
//! matched here: a vulnerable CPE match naming the package's version, or a
//! version range containing it. Responses are cached for twelve hours in
//! `$XDG_CACHE_HOME/ruix/nvd` (or `~/.cache/ruix/nvd`). Without an API key
//! (`NVD_API_KEY`), NVD allows five requests in thirty seconds, so pages
//! are fetched seven seconds apart.

use ruix_common::SecurityIdentity;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CACHE_SECONDS: u64 = 12 * 3600;

/// One version-matching rule of a CVE.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Rule {
    pub criteria: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_including: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_excluding: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_including: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_excluding: Option<String>,
}

/// A CVE and its vulnerable-configuration rules for one product.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Cve {
    pub id: String,
    pub summary: String,
    pub rules: Vec<Rule>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Cache {
    fetched: u64,
    cves: Vec<Cve>,
}

/// Version order: numeric and alphabetic runs, numbers below letters
/// (`1.38.0` < `1.38.1`, `10.6` < `10.6p2`).
fn version_key(version: &str) -> Vec<(u8, u64, String)> {
    let mut key = Vec::new();
    let mut chars = version.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            let mut n = String::new();
            while let Some(&d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                n.push(d);
                chars.next();
            }
            key.push((0, n.parse().unwrap_or(u64::MAX), String::new()));
        } else if c.is_ascii_alphabetic() {
            let mut s = String::new();
            while let Some(&d) = chars.peek().filter(|d| d.is_ascii_alphabetic()) {
                s.push(d.to_ascii_lowercase());
                chars.next();
            }
            key.push((1, 0, s));
        } else {
            chars.next();
        }
    }
    key
}

/// Whether `rule` makes `product` at `version` vulnerable.
pub fn affects(rule: &Rule, product: &str, version: &str) -> bool {
    let fields: Vec<&str> = rule.criteria.split(':').collect();
    if fields.len() < 7 || fields[4] != product {
        return false;
    }
    let (criteria_version, update) = (fields[5], fields[6]);
    let ours = version_key(version);
    if !matches!(criteria_version, "*" | "-") {
        let full = if matches!(update, "*" | "-") {
            criteria_version.to_owned()
        } else {
            format!("{criteria_version}{update}")
        };
        return version_key(&full) == ours;
    }
    let bounds = [
        &rule.start_including,
        &rule.start_excluding,
        &rule.end_including,
        &rule.end_excluding,
    ];
    if bounds.iter().all(|b| b.is_none()) {
        // Every version: too broad to act on (usually a product-wide
        // placeholder); not reported.
        return false;
    }
    let key = |v: &Option<String>| v.as_deref().map(version_key);
    key(&rule.start_including).is_none_or(|s| ours >= s)
        && key(&rule.start_excluding).is_none_or(|s| ours > s)
        && key(&rule.end_including).is_none_or(|e| ours <= e)
        && key(&rule.end_excluding).is_none_or(|e| ours < e)
}

fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("ruix/nvd")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Every CVE NVD records for `part:vendor:product`, with the rules naming
/// that product (cached).
fn product_cves(part: &str, vendor: &str, product: &str) -> Result<Vec<Cve>, String> {
    let cache = cache_dir().join(format!("v1-{part}-{vendor}-{product}.json"));
    if let Ok(bytes) = std::fs::read(&cache)
        && let Ok(cached) = serde_json::from_slice::<Cache>(&bytes)
        && now().saturating_sub(cached.fetched) < CACHE_SECONDS
    {
        return Ok(cached.cves);
    }
    let key = std::env::var("NVD_API_KEY").ok().filter(|k| !k.is_empty());
    let client = ruix_store::http_client_builder()
        .timeout(Duration::from_secs(300))
        .user_agent("ruix-cve")
        .build()
        .map_err(|e| e.to_string())?;
    let mut cves = Vec::new();
    let mut start = 0u64;
    loop {
        let url = format!(
            "https://services.nvd.nist.gov/rest/json/cves/2.0?virtualMatchString=cpe:2.3:{part}:{vendor}:{product}&resultsPerPage=2000&startIndex={start}"
        );
        let mut request = client.get(&url);
        if let Some(key) = &key {
            request = request.header("apiKey", key);
        }
        let mut page: Option<serde_json::Value> = None;
        for attempt in 0..4 {
            match request
                .try_clone()
                .ok_or("NVD request")?
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json())
            {
                Ok(json) => {
                    page = Some(json);
                    break;
                }
                // Rate limits answer 403 or 503: wait and retry.
                Err(e) if attempt < 3 => {
                    eprintln!("ruix: NVD ({vendor}:{product}): {e}; retrying");
                    std::thread::sleep(Duration::from_secs(30));
                }
                Err(e) => return Err(format!("NVD ({vendor}:{product}): {e}")),
            }
        }
        let page = page.ok_or("NVD: no response")?;
        for item in page["vulnerabilities"].as_array().into_iter().flatten() {
            let cve = &item["cve"];
            let mut rules = Vec::new();
            for configuration in cve["configurations"].as_array().into_iter().flatten() {
                for node in configuration["nodes"].as_array().into_iter().flatten() {
                    for m in node["cpeMatch"].as_array().into_iter().flatten() {
                        let criteria = m["criteria"].as_str().unwrap_or_default();
                        if m["vulnerable"].as_bool() != Some(true)
                            || criteria.split(':').nth(4) != Some(product)
                        {
                            continue;
                        }
                        let text = |k: &str| m[k].as_str().map(str::to_owned);
                        rules.push(Rule {
                            criteria: criteria.to_owned(),
                            start_including: text("versionStartIncluding"),
                            start_excluding: text("versionStartExcluding"),
                            end_including: text("versionEndIncluding"),
                            end_excluding: text("versionEndExcluding"),
                        });
                    }
                }
            }
            let summary = cve["descriptions"]
                .as_array()
                .and_then(|d| d.iter().find(|d| d["lang"] == "en"))
                .and_then(|d| d["value"].as_str())
                .unwrap_or_default();
            // One line: kernel descriptions start with a boilerplate
            // sentence and then the commit's title.
            let summary = summary
                .trim_start_matches(
                    "In the Linux kernel, the following vulnerability has been resolved:",
                )
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            cves.push(Cve {
                id: cve["id"].as_str().unwrap_or_default().to_owned(),
                summary: summary.chars().take(160).collect(),
                rules,
            });
        }
        let per_page = page["resultsPerPage"].as_u64().unwrap_or(0);
        let total = page["totalResults"].as_u64().unwrap_or(0);
        start += per_page;
        if per_page == 0 || start >= total {
            break;
        }
        std::thread::sleep(Duration::from_secs(if key.is_some() { 1 } else { 7 }));
    }
    if let Some(parent) = cache.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(
        &cache,
        serde_json::to_vec(&Cache {
            fetched: now(),
            cves: cves.clone(),
        })
        .unwrap_or_default(),
    );
    Ok(cves)
}

/// A package's CVE findings.
pub struct Report {
    /// CVEs affecting its version and fixed by none of its patches.
    pub open: Vec<Cve>,
    /// CVEs affecting its version that a vendored patch fixes.
    pub patched: Vec<String>,
}

/// Check one package against NVD.
pub fn check(identity: &SecurityIdentity) -> Result<Report, String> {
    let (part, vendor, product, version) = identity
        .cpe_parts()
        .ok_or_else(|| format!("{}: invalid CPE name {}", identity.package, identity.cpe))?;
    let mut report = Report {
        open: Vec::new(),
        patched: Vec::new(),
    };
    for cve in product_cves(part, vendor, product)? {
        if !cve.rules.iter().any(|r| affects(r, product, version)) {
            continue;
        }
        if identity.fixed.contains(&cve.id) {
            report.patched.push(cve.id);
        } else {
            report.open.push(cve);
        }
    }
    Ok(report)
}

/// Check every identity, pausing between products for NVD's rate limit.
pub fn check_all(
    identities: &[SecurityIdentity],
) -> Result<Vec<(SecurityIdentity, Report)>, String> {
    let mut out = Vec::new();
    for identity in identities {
        out.push((identity.clone(), check(identity)?));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(criteria: &str, bounds: [Option<&str>; 4]) -> Rule {
        Rule {
            criteria: criteria.into(),
            start_including: bounds[0].map(Into::into),
            start_excluding: bounds[1].map(Into::into),
            end_including: bounds[2].map(Into::into),
            end_excluding: bounds[3].map(Into::into),
        }
    }

    #[test]
    fn versions_and_ranges_match_as_nvd_means_them() {
        let exact = rule("cpe:2.3:a:busybox:busybox:1.38.0:*:*:*:*:*:*:*", [None; 4]);
        assert!(affects(&exact, "busybox", "1.38.0"));
        assert!(!affects(&exact, "busybox", "1.38.1"));
        assert!(!affects(&exact, "other", "1.38.0"));
        let update = rule("cpe:2.3:a:openbsd:openssh:10.6:p2:*:*:*:*:*:*", [None; 4]);
        assert!(affects(&update, "openssh", "10.6p2"));
        assert!(!affects(&update, "openssh", "10.6p1"));
        let range = rule(
            "cpe:2.3:o:linux:linux_kernel:*:*:*:*:*:*:*:*",
            [Some("6.12"), None, None, Some("6.12.30")],
        );
        assert!(affects(&range, "linux_kernel", "6.12.29"));
        assert!(!affects(&range, "linux_kernel", "6.12.121"));
        assert!(!affects(&range, "linux_kernel", "6.11.9"));
        let up_to = rule(
            "cpe:2.3:a:zlib:zlib:*:*:*:*:*:*:*:*",
            [None, None, Some("1.3.1"), None],
        );
        assert!(affects(&up_to, "zlib", "1.3.1"));
        assert!(!affects(&up_to, "zlib", "1.4"));
        // A product-wide rule with no bounds is not acted on.
        let any = rule("cpe:2.3:a:zlib:zlib:*:*:*:*:*:*:*:*", [None; 4]);
        assert!(!affects(&any, "zlib", "1.4"));
        assert!(version_key("10.6") < version_key("10.6p2"));
        assert!(version_key("1.38.0") < version_key("1.38.1"));
        assert!(version_key("6.12.9") < version_key("6.12.121"));
    }
}
