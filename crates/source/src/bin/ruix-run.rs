//! Development bootstrap helper: execute a declared tool inside a derivation.
use std::{
    env, fs,
    path::{Component, Path},
    process::{Command, ExitCode, Stdio},
};
fn input(label: &str) -> Result<String, String> {
    if label.is_empty()
        || !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-_.".contains(&b))
    {
        return Err("invalid input label".into());
    }
    let encoded: String = label
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    env::var(format!("RUIX_INPUT_{encoded}")).map_err(|_| format!("missing input {label}"))
}
fn expand(arg: &str, output: &str) -> Result<String, String> {
    if arg == "@output:out" {
        return Ok(output.into());
    }
    let (prefix, token) = if let Some(token) = arg.strip_prefix("@input:") {
        ("", token)
    } else if let Some(token) = arg.strip_prefix("linker=@input:") {
        ("linker=", token)
    } else {
        return Ok(arg.into());
    };
    let (label, rest) = token.split_once('/').unwrap_or((token, ""));
    if !rest.is_empty()
        && !Path::new(rest)
            .components()
            .all(|p| matches!(p, Component::Normal(_)))
    {
        return Err("invalid input-relative path".into());
    }
    let mut result = input(label)?;
    if !rest.is_empty() {
        result.push('/');
        result.push_str(rest);
    }
    Ok(format!("{prefix}{result}"))
}
fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let first = args
        .next()
        .ok_or("usage: ruix-run [--artifact] <tool-relative-path> [args...]")?;
    let artifact = first == "--artifact";
    let first_path = if artifact {
        args.next().ok_or("missing tool path")?
    } else {
        first
    };
    let tool_lib = if first_path == "--tool-lib" {
        Some(args.next().ok_or("missing tool library path")?)
    } else {
        None
    };
    let relative = if tool_lib.is_some() {
        args.next().ok_or("missing tool path")?
    } else {
        first_path
    };
    if relative.is_empty()
        || !Path::new(&relative)
            .components()
            .all(|p| matches!(p, Component::Normal(_)))
    {
        return Err("tool path must contain only relative normal components".into());
    }
    let tool = input("tool")?;
    let out = env::var("RUIX_OUTPUT_6F7574").map_err(|_| "missing out output")?;
    let expanded = args
        .map(|arg| expand(&arg, &out))
        .collect::<Result<Vec<_>, _>>()?;
    let executable = Path::new(&tool).join(relative);
    let mut command = Command::new(&executable);
    command.stdin(Stdio::inherit()).args(expanded);
    if let Some(relative_lib) = tool_lib {
        if relative_lib.is_empty()
            || !Path::new(&relative_lib)
                .components()
                .all(|p| matches!(p, Component::Normal(_)))
        {
            return Err("tool library path must be relative normal components".into());
        }
        let path = Path::new(&tool).join(relative_lib);
        // Empty components make the loader search the working directory.
        let mut value = path.display().to_string();
        for existing in env::var("LD_LIBRARY_PATH")
            .unwrap_or_default()
            .split(':')
            .filter(|c| !c.is_empty())
        {
            value.push(':');
            value.push_str(existing);
        }
        command.env("LD_LIBRARY_PATH", value);
    }
    let result = command
        .output()
        .map_err(|e| format!("cannot execute tool {}: {e}", executable.display()))?;
    if !result.status.success() {
        return Err(format!(
            "tool failed: {}: {}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    if artifact {
        if !Path::new(&out).exists() {
            return Err("tool did not create out artifact".into());
        }
        Ok(())
    } else {
        fs::write(out, result.stdout).map_err(|e| e.to_string())
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ruix-run: {e}");
            ExitCode::FAILURE
        }
    }
}
