//! Assemble a profile from explicitly declared input files.
use std::{
    env, fs,
    os::unix::fs::symlink,
    path::{Component, Path},
    process::ExitCode,
};

fn run() -> Result<(), String> {
    let out = env::var("RUIX_OUTPUT_6F7574").map_err(|_| "missing out output")?;
    let args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() || args.len() % 2 != 0 {
        return Err("expected destination and input-label pairs".into());
    }
    fs::create_dir(&out).map_err(|e| e.to_string())?;
    for pair in args.as_chunks::<2>().0 {
        let destination = Path::new(&pair[0]);
        if destination.as_os_str().is_empty()
            || !destination
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(format!("invalid destination: {}", pair[0]));
        }
        let (label, relative) = pair[1].split_once('/').unwrap_or((&pair[1], ""));
        if !relative.is_empty()
            && !Path::new(relative)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err("invalid input-relative path".into());
        }
        if label.is_empty()
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-_.".contains(&b))
        {
            return Err(format!("invalid input label: {label}"));
        }
        let encoded: String = label
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect();
        let input = env::var(format!("RUIX_INPUT_{encoded}"))
            .map_err(|_| format!("missing input: {label}"))?;
        let mut parent = Path::new(&out).to_path_buf();
        for component in destination.parent().ok_or("missing parent")?.components() {
            parent.push(component);
            match fs::symlink_metadata(&parent) {
                Ok(metadata) if metadata.file_type().is_dir() => (),
                Ok(_) => return Err("profile parent is not a directory".into()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir(&parent).map_err(|e| e.to_string())?;
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        let target = if relative.is_empty() {
            input
        } else {
            format!("{input}/{relative}")
        };
        let base = fs::canonicalize(
            env::var(format!("RUIX_INPUT_{encoded}")).map_err(|_| "missing input")?,
        )
        .map_err(|e| e.to_string())?;
        let resolved = fs::canonicalize(&target).map_err(|e| e.to_string())?;
        if !resolved.starts_with(&base) {
            return Err("profile target escapes declared input".into());
        }
        symlink(target, Path::new(&out).join(destination)).map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-profile-tree: {e}");
            ExitCode::FAILURE
        }
    }
}
