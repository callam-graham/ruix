//! `ruix pack`: the packages' store closure and their profile as a
//! tarball to unpack at `/`, or as an OCI image.
//!
//! The archive holds `ruix/store/<object>` for every object in the
//! closure, the union profile at `ruix/profile`, and symlinks from
//! `--symlink <path>=<profile path>` (by default `/bin`, `/sbin` and `/lib`
//! to the profile's, when it has them). Entries are sorted, owned by root
//! and dated 1970-01-01T00:00:01Z, so the same closure packs to the same
//! bytes.
//!
//! The OCI format is an image layout tarball (`oci-layout`, `index.json`,
//! `blobs/sha256/`) with one uncompressed layer, plus Docker's
//! `manifest.json`, so both `podman load` and `docker load` accept it.

use crate::profile;
use crate::shell;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

const MTIME: u64 = 1;

/// Append `path` (on the host) and everything under it as `name`.
fn append_tree(
    builder: &mut tar::Builder<impl Write>,
    host: &Path,
    name: &str,
) -> Result<(), String> {
    let meta = fs::symlink_metadata(host).map_err(|e| format!("{}: {e}", host.display()))?;
    let mut header = tar::Header::new_gnu();
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(MTIME);
    let err = |e: io::Error| format!("{name}: {e}");
    if meta.file_type().is_symlink() {
        let target = fs::read_link(host).map_err(err)?;
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_mode(0o777);
        header.set_size(0);
        builder
            .append_link(&mut header, name, &target)
            .map_err(err)?;
    } else if meta.is_dir() {
        header.set_entry_type(tar::EntryType::Directory);
        header.set_mode(0o755);
        header.set_size(0);
        builder
            .append_data(&mut header, format!("{name}/"), io::empty())
            .map_err(err)?;
        let mut entries: Vec<_> = fs::read_dir(host)
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let child = entry.file_name();
            let child = child
                .to_str()
                .ok_or_else(|| format!("{name}: non-UTF-8 file name"))?;
            append_tree(builder, &host.join(child), &format!("{name}/{child}"))?;
        }
    } else {
        use std::os::unix::fs::PermissionsExt;
        let executable = meta.permissions().mode() & 0o111 != 0;
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mode(if executable { 0o755 } else { 0o644 });
        header.set_size(meta.len());
        let file = fs::File::open(host).map_err(err)?;
        builder.append_data(&mut header, name, file).map_err(err)?;
    }
    Ok(())
}

fn append_symlink(
    builder: &mut tar::Builder<impl Write>,
    name: &str,
    target: &str,
) -> Result<(), String> {
    let mut header = tar::Header::new_gnu();
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(MTIME);
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_mode(0o777);
    header.set_size(0);
    builder
        .append_link(&mut header, name, target)
        .map_err(|e| format!("{name}: {e}"))
}

fn append_dir(builder: &mut tar::Builder<impl Write>, name: &str) -> Result<(), String> {
    let mut header = tar::Header::new_gnu();
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(MTIME);
    header.set_entry_type(tar::EntryType::Directory);
    header.set_mode(0o755);
    header.set_size(0);
    builder
        .append_data(&mut header, format!("{name}/"), io::empty())
        .map_err(|e| format!("{name}: {e}"))
}

/// `/bin=bin` → (`bin`, `/ruix/profile/bin`).
fn parse_symlink(spec: &str) -> Result<(String, String), String> {
    let (link, target) = spec
        .split_once('=')
        .ok_or_else(|| format!("--symlink takes <path>=<profile path>, not {spec}"))?;
    let link = link.trim_start_matches('/');
    let target = target.trim_start_matches('/');
    let bad = |p: &str| {
        p.is_empty()
            || Path::new(p)
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
    };
    if bad(link) || bad(target) || link == "ruix" || link.starts_with("ruix/") {
        return Err(format!("invalid --symlink {spec}"));
    }
    Ok((link.to_owned(), format!("/ruix/profile/{target}")))
}

/// Write the layer (the root file system) to `out`.
fn write_layer(
    out: impl Write,
    selection: &shell::Selection,
    union: &Path,
    symlinks: &BTreeMap<String, String>,
) -> Result<(), String> {
    let mut builder = tar::Builder::new(out);
    builder.follow_symlinks(false);
    let mut dirs = std::collections::BTreeSet::new();
    for link in symlinks.keys() {
        let mut parent = Path::new(link).parent();
        while let Some(p) = parent.filter(|p| !p.as_os_str().is_empty()) {
            dirs.insert(p.to_string_lossy().into_owned());
            parent = p.parent();
        }
    }
    for dir in &dirs {
        append_dir(&mut builder, dir)?;
    }
    for (link, target) in symlinks {
        append_symlink(&mut builder, link, target)?;
    }
    append_dir(&mut builder, "ruix")?;
    append_tree(&mut builder, union, "ruix/profile")?;
    append_dir(&mut builder, "ruix/store")?;
    for logical in selection.closure()? {
        let backing = selection
            .store()
            .backing_path(&logical)
            .map_err(|e| e.to_string())?;
        append_tree(&mut builder, &backing, logical.trim_start_matches('/'))?;
    }
    builder
        .into_inner()
        .map_err(|e| e.to_string())?
        .flush()
        .map_err(|e| e.to_string())
}

fn sha256_file(file: &mut fs::File) -> Result<(String, u64), String> {
    file.rewind().map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let size = io::copy(file, &mut hasher).map_err(|e| e.to_string())?;
    Ok((format!("{:x}", hasher.finalize()), size))
}

fn json_blob(value: &serde_json::Value) -> (Vec<u8>, String) {
    let bytes = serde_json::to_vec(value).expect("JSON serialises");
    let digest = format!("{:x}", Sha256::digest(&bytes));
    (bytes, digest)
}

fn append_bytes(
    builder: &mut tar::Builder<impl Write>,
    name: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let mut header = tar::Header::new_gnu();
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(MTIME);
    header.set_mode(0o644);
    header.set_size(bytes.len() as u64);
    builder
        .append_data(&mut header, name, bytes)
        .map_err(|e| format!("{name}: {e}"))
}

pub fn pack(rest: &[String]) -> Result<(), String> {
    // Repeated --symlink options.
    let mut own = Vec::new();
    let mut symlink_specs = Vec::new();
    let mut it = rest.iter();
    while let Some(arg) = it.next() {
        if arg == "--symlink" || arg == "-S" {
            symlink_specs.push(it.next().ok_or("--symlink needs a value")?.clone());
        } else {
            own.push(arg.clone());
        }
    }
    let args = profile::parse(
        &own,
        &[
            "--profile",
            "--channel",
            "--format",
            "--output",
            "--entry-point",
            "--tag",
        ],
        &[],
    )?;
    let format = args
        .opts
        .get("--format")
        .map(String::as_str)
        .unwrap_or("tarball");
    if !["tarball", "oci"].contains(&format) {
        return Err(format!("--format must be tarball or oci, not {format}"));
    }
    let output = PathBuf::from(
        args.opts
            .get("--output")
            .ok_or("pack needs --output <file>")?,
    );
    let selection = shell::select(&args)?;
    let tmp = tempfile::Builder::new()
        .prefix("ruix-pack-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let union = selection.union(tmp.path())?;
    let mut symlinks = BTreeMap::new();
    if symlink_specs.is_empty() {
        for dir in ["bin", "sbin", "lib"] {
            if union.join(dir).is_dir() {
                symlinks.insert(dir.to_owned(), format!("/ruix/profile/{dir}"));
            }
        }
    }
    for spec in &symlink_specs {
        let (link, target) = parse_symlink(spec)?;
        symlinks.insert(link, target);
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut layer = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    write_layer(
        io::BufWriter::new(layer.as_file_mut()),
        &selection,
        &union,
        &symlinks,
    )?;
    if format == "tarball" {
        layer.persist(&output).map_err(|e| e.to_string())?;
        println!("{}", output.display());
        return Ok(());
    }

    let (layer_digest, layer_size) = sha256_file(layer.as_file_mut())?;
    let mut config = serde_json::json!({
        "architecture": "amd64",
        "os": "linux",
        "created": "1970-01-01T00:00:01Z",
        "config": {
            "Env": ["PATH=/ruix/profile/bin:/ruix/profile/sbin:/bin:/sbin"],
        },
        "rootfs": {"type": "layers", "diff_ids": [format!("sha256:{layer_digest}")]},
        "history": [{"created": "1970-01-01T00:00:01Z", "created_by": "ruix pack"}],
    });
    if let Some(entry) = args.opts.get("--entry-point") {
        let entry = entry.trim_start_matches('/');
        config["config"]["Entrypoint"] = serde_json::json!([format!("/ruix/profile/{entry}")]);
    }
    let (config_bytes, config_digest) = json_blob(&config);
    let manifest = serde_json::json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "config": {
            "mediaType": "application/vnd.oci.image.config.v1+json",
            "digest": format!("sha256:{config_digest}"),
            "size": config_bytes.len(),
        },
        "layers": [{
            "mediaType": "application/vnd.oci.image.layer.v1.tar",
            "digest": format!("sha256:{layer_digest}"),
            "size": layer_size,
        }],
    });
    let (manifest_bytes, manifest_digest) = json_blob(&manifest);
    let tag = args
        .opts
        .get("--tag")
        .map(String::as_str)
        .unwrap_or("ruix-pack:latest");
    let index = serde_json::json!({
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.index.v1+json",
        "manifests": [{
            "mediaType": "application/vnd.oci.image.manifest.v1+json",
            "digest": format!("sha256:{manifest_digest}"),
            "size": manifest_bytes.len(),
            "annotations": {
                "io.containerd.image.name": tag,
                "org.opencontainers.image.ref.name": tag.rsplit_once(':').map_or(tag, |(_, t)| t),
            },
        }],
    });
    let docker = serde_json::json!([{
        "Config": format!("blobs/sha256/{config_digest}"),
        "RepoTags": [tag],
        "Layers": [format!("blobs/sha256/{layer_digest}")],
    }]);

    let mut image = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    {
        let mut builder = tar::Builder::new(io::BufWriter::new(image.as_file_mut()));
        append_bytes(
            &mut builder,
            "oci-layout",
            br#"{"imageLayoutVersion":"1.0.0"}"#,
        )?;
        append_bytes(
            &mut builder,
            "index.json",
            &serde_json::to_vec(&index).unwrap(),
        )?;
        append_bytes(
            &mut builder,
            "manifest.json",
            &serde_json::to_vec(&docker).unwrap(),
        )?;
        append_dir(&mut builder, "blobs")?;
        append_dir(&mut builder, "blobs/sha256")?;
        append_bytes(
            &mut builder,
            &format!("blobs/sha256/{config_digest}"),
            &config_bytes,
        )?;
        append_bytes(
            &mut builder,
            &format!("blobs/sha256/{manifest_digest}"),
            &manifest_bytes,
        )?;
        let mut header = tar::Header::new_gnu();
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(MTIME);
        header.set_mode(0o644);
        header.set_size(layer_size);
        let file = layer.as_file_mut();
        file.rewind().map_err(|e| e.to_string())?;
        builder
            .append_data(
                &mut header,
                format!("blobs/sha256/{layer_digest}"),
                file.take(layer_size),
            )
            .map_err(|e| e.to_string())?;
        builder
            .into_inner()
            .map_err(|e| e.to_string())?
            .flush()
            .map_err(|e| e.to_string())?;
    }
    image.persist(&output).map_err(|e| e.to_string())?;
    println!("{}", output.display());
    eprintln!("ruix: OCI image {tag}, layer sha256:{layer_digest}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symlinks_point_into_the_profile() {
        assert_eq!(
            parse_symlink("/bin=bin").unwrap(),
            ("bin".into(), "/ruix/profile/bin".into())
        );
        assert_eq!(
            parse_symlink("usr/bin/env=bin/env").unwrap().1,
            "/ruix/profile/bin/env"
        );
        for bad in ["bin", "/ruix/x=bin", "../x=bin", "x=../bin", "=bin"] {
            assert!(parse_symlink(bad).is_err(), "{bad}");
        }
    }
}
