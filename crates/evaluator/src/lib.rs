//! Evaluate a deliberately restricted Steel declaration language into BuildPlan v1.
use ruix_common::{
    BuildOperation, BuildPhase, BuildPlan, BuilderRef, ConfigureOptions, ConfigureValue,
    Derivation, DerivedEnv, FileInstall, GeneratedFile, GeneratedFilePart, Input, InputPath,
    Output, OutputRef, RuntimeMount,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use steel::{SteelVal, steel_vm::engine::Engine};
use thiserror::Error;

#[derive(Debug, Error)]
#[error("{0}")]
pub struct Error(pub String);
type Result<T> = std::result::Result<T, Error>;
const CORE: &str = include_str!("../../../scheme/core/records.scm");
mod language;
use language::FileKind;
pub use language::{PRELUDE, set_channel_resolver};

/// Check, load and run an entry file with its imports in a fresh sandboxed
/// engine, returning the lowered value of its final expression.
fn run_entry(path: Option<&Path>, source: &str, entry: &'static str) -> Result<Value> {
    let core = language::core_names(CORE)?;
    let files = language::load(path, source, FileKind::Entry(entry), &core)?;
    let mut engine = Engine::new_sandboxed();
    engine
        .run(CORE)
        .map_err(|e| Error(format!("core contracts: {e}")))?;
    let mut last = None;
    for file in files {
        let where_ = file
            .path
            .as_ref()
            .map_or_else(|| "module".to_string(), |p| p.display().to_string());
        define_texts(&mut engine, &file.texts);
        let vals = engine
            .run(file.source)
            .map_err(|e| Error(format!("Steel evaluation ({where_}): {e}")))?;
        last = vals.last().cloned();
    }
    lower_value(
        &last.ok_or_else(|| Error(format!("{entry} returned no value")))?,
        0,
    )
}
/// Bind a file's `include-text` values before its source runs.
fn define_texts(engine: &mut Engine, texts: &[(String, String)]) {
    for (name, text) in texts {
        engine.register_value(name, SteelVal::StringV(text.clone().into()));
    }
}
/// Flatten `declarations` groups and merge identical repeated declarations.
fn flatten_declarations(items: &[Value], out: &mut Vec<Value>, depth: usize) -> Result<()> {
    if depth > 64 {
        return Err(Error("declaration groups nest too deeply".into()));
    }
    for item in items {
        if tag(item)? == "declarations" {
            flatten_declarations(&list(item)?[1..], out, depth + 1)?;
        } else if !out.contains(item) {
            out.push(item.clone());
        }
    }
    Ok(())
}
#[derive(Debug, Clone, PartialEq)]
enum Value {
    String(String),
    Integer(isize),
    List(Vec<Value>),
}
fn lower_value(value: &SteelVal, depth: usize) -> Result<Value> {
    if depth > 128 {
        return Err(Error("result nesting exceeds 128".into()));
    }
    match value {
        SteelVal::StringV(s) => Ok(Value::String(s.to_string())),
        SteelVal::IntV(n) => Ok(Value::Integer(*n)),
        SteelVal::ListV(v) => Ok(Value::List(
            v.iter()
                .map(|v| lower_value(v, depth + 1))
                .collect::<Result<_>>()?,
        )),
        _ => Err(Error("declaration produced an unsupported value".into())),
    }
}
fn list(v: &Value) -> Result<&[Value]> {
    if let Value::List(a) = v {
        Ok(a)
    } else {
        Err(Error("expected a list".into()))
    }
}
fn string(v: &Value) -> Result<&str> {
    if let Value::String(s) = v {
        Ok(s)
    } else {
        Err(Error("expected a string".into()))
    }
}
/// The tag string of a declaration list; empty lists are an error, not a panic.
fn tag(v: &Value) -> Result<&str> {
    list(v)?
        .first()
        .ok_or_else(|| Error("expected a tagged declaration, found an empty list".into()))
        .and_then(string)
}
/// Check a derived-environment format against its path count: `{}` consumes
/// paths in order, `{N}` selects one; the forms cannot be mixed and every
/// path must be used. This mirrors the builder's expansion.
fn check_placeholders(format: &str, paths: usize) -> Result<()> {
    let mut used = vec![false; paths];
    let (mut sequential, mut indexed) = (0usize, false);
    let mut rest = format;
    while let Some(pos) = rest.find('{') {
        let after = &rest[pos + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if after[digits..].starts_with('}') {
            let index = if digits == 0 {
                sequential += 1;
                sequential - 1
            } else {
                indexed = true;
                after[..digits].parse::<usize>().unwrap_or(usize::MAX)
            };
            *used.get_mut(index).ok_or_else(|| {
                Error(format!(
                    "derived environment {format:?} has more placeholders than paths"
                ))
            })? = true;
            rest = &after[digits + 1..];
        } else {
            rest = after;
        }
    }
    if sequential > 0 && indexed {
        return Err(Error(format!(
            "derived environment {format:?} mixes {{}} and {{N}} placeholders"
        )));
    }
    if used.iter().any(|u| !u) {
        return Err(Error(format!(
            "derived environment {format:?} does not use every declared path"
        )));
    }
    Ok(())
}
fn record<'a>(v: &'a Value, kind: &str, len: usize) -> Result<&'a [Value]> {
    let a = list(v)?;
    if a.len() != len || string(&a[0])? != kind {
        return Err(Error(format!(
            "expected {kind} declaration with {} fields",
            len - 1
        )));
    }
    Ok(a)
}
fn insert<T>(map: &mut BTreeMap<String, T>, key: &str, value: T, what: &str) -> Result<()> {
    if map.insert(key.into(), value).is_some() {
        return Err(Error(format!("duplicate {what}: {key}")));
    }
    Ok(())
}
struct Context<'a> {
    origins: BTreeMap<String, (String, bool)>,
    packages: BTreeMap<String, (&'a str, &'a Value)>,
    sources: BTreeMap<String, ruix_common::SourceSpec>,
    built: BTreeMap<String, Derivation>,
    active: BTreeSet<String>,
}
impl Context<'_> {
    fn build(&mut self, name: &str) -> Result<Derivation> {
        if let Some(d) = self.built.get(name) {
            return Ok(d.clone());
        }
        if !self.active.insert(name.into()) {
            return Err(Error(format!("package dependency cycle at {name}")));
        }
        let (system, recipe) = self
            .packages
            .get(name)
            .copied()
            .ok_or_else(|| Error(format!("missing package: {name}")))?;
        let kind = list(recipe)?
            .first()
            .ok_or_else(|| Error(format!("package {name}: empty recipe")))
            .and_then(string)?;
        let r = match kind {
            "derivation" => record(recipe, kind, 7),
            "derivation-v2" | "derivation-v3" => record(recipe, kind, 8),
            "derivation-v4" => record(recipe, kind, 9),
            "builtin-derivation" => record(recipe, kind, 5),
            _ => Err(Error(format!("unknown derivation kind {kind}"))),
        }
        .map_err(|e| Error(format!("package {name}: {e}")))?;
        // A builtin record is (tag builtin args inputs outputs); view it in the
        // ordinary (tag builder path args env inputs outputs) layout.
        let builtin_view;
        let r: &[Value] = if kind == "builtin-derivation" {
            builtin_view = vec![
                r[0].clone(),
                Value::String(ruix_common::BUILTIN_BUILDER.into()),
                r[1].clone(),
                r[2].clone(),
                Value::List(vec![]),
                r[3].clone(),
                r[4].clone(),
            ];
            &builtin_view
        } else {
            r
        };
        let mut env = BTreeMap::new();
        let mut inputs = BTreeMap::new();
        let mut outputs = BTreeMap::new();
        for v in list(&r[4])? {
            let x = record(v, "environment", 3)?;
            insert(
                &mut env,
                string(&x[1])?,
                string(&x[2])?.to_owned(),
                "environment variable",
            )?;
        }
        for v in list(&r[5])? {
            let x = list(v)?;
            let kind = x
                .first()
                .ok_or_else(|| Error("empty input".into()))
                .and_then(string)?;
            let (label, input) = match kind {
                "seed-input" => {
                    let x = record(v, "seed-input", 3)?;
                    let origin = string(&x[2])?;
                    let (hash, tree) = self
                        .origins
                        .get(origin)
                        .ok_or_else(|| Error(format!("package {name}: missing origin {origin}")))?;
                    (
                        string(&x[1])?,
                        if *tree {
                            Input::SeedTree {
                                sha256: hash.clone(),
                                name: origin.into(),
                            }
                        } else {
                            Input::Seed {
                                sha256: hash.clone(),
                                name: origin.into(),
                            }
                        },
                    )
                }
                "package-input" => {
                    let x = record(v, "package-input", 4)?;
                    let dependency = string(&x[2])?;
                    let output = string(&x[3])?;
                    let d = self.build(dependency)?;
                    if !d.outputs.contains_key(output) {
                        return Err(Error(format!(
                            "package {name}: {dependency} has no output {output}"
                        )));
                    }
                    (
                        string(&x[1])?,
                        Input::Derivation {
                            id: d.id().map_err(|e| Error(e.to_string()))?,
                            output: output.into(),
                        },
                    )
                }
                "derivation-input" => {
                    let x = record(v, "derivation-input", 4)?;
                    let id = string(&x[2])?;
                    let output = string(&x[3])?;
                    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(Error(format!("package {name}: invalid derivation id {id}")));
                    }
                    (
                        string(&x[1])?,
                        Input::Derivation {
                            id: id.into(),
                            output: output.into(),
                        },
                    )
                }
                _ => return Err(Error(format!("package {name}: unknown input kind {kind}"))),
            };
            insert(&mut inputs, label, input, "input")?;
        }
        for v in list(&r[6])? {
            let x = list(v)?;
            let kind = x
                .first()
                .ok_or_else(|| Error("empty output".into()))
                .and_then(string)?;
            let (label, output) = match kind {
                "ordinary-output" => {
                    let x = record(v, kind, 2)?;
                    (string(&x[1])?, Output::Ordinary)
                }
                "fixed-output" => {
                    let x = record(v, kind, 3)?;
                    (
                        string(&x[1])?,
                        Output::Fixed {
                            sha256: string(&x[2])?.into(),
                        },
                    )
                }
                _ => return Err(Error(format!("package {name}: unknown output kind {kind}"))),
            };
            insert(&mut outputs, label, output, "output")?;
        }
        let args = list(&r[3])?
            .iter()
            .map(|v| string(v).map(str::to_owned))
            .collect::<Result<Vec<_>>>()?;
        let mut mounts = BTreeMap::new();
        if kind == "derivation-v2" || kind == "derivation-v3" || kind == "derivation-v4" {
            for mount in list(&r[7])? {
                let x = record(mount, "runtime-mount", 4)?;
                insert(
                    &mut mounts,
                    string(&x[1])?,
                    RuntimeMount {
                        input: string(&x[2])?.into(),
                        path: string(&x[3])?.into(),
                    },
                    "runtime mount",
                )?;
            }
        }
        let mut phases = Vec::new();
        if kind == "derivation-v4" {
            for v in list(&r[8])? {
                let x = record(v, "build-phase", 12)?;
                let mut phase_env = BTreeMap::new();
                for v in list(&x[3])? {
                    let e = record(v, "environment", 3)?;
                    insert(
                        &mut phase_env,
                        string(&e[1])?,
                        string(&e[2])?.to_owned(),
                        "phase environment variable",
                    )?;
                }
                let argv = list(&x[2])?
                    .iter()
                    .map(|v| string(v).map(str::to_owned))
                    .collect::<Result<Vec<_>>>()?;
                let input_paths = argv
                    .iter()
                    .filter_map(|arg| arg.strip_prefix("@input:"))
                    .filter_map(|path| {
                        path.split_once('/').map(|(input, tail)| InputPath {
                            input: input.into(),
                            components: tail.split('/').map(str::to_owned).collect(),
                        })
                    })
                    .collect();
                phases.push(BuildPhase {
                    name: string(&x[1])?.into(),
                    argv,
                    env: phase_env,
                    inputs: list(&x[4])?
                        .iter()
                        .map(|v| string(v).map(str::to_owned))
                        .collect::<Result<_>>()?,
                    outputs: list(&x[5])?
                        .iter()
                        .map(|v| string(v).map(str::to_owned))
                        .collect::<Result<_>>()?,
                    input_paths,
                    configure_options: {
                        let mut options = ConfigureOptions::default();
                        for opt in list(&x[7])? {
                            let fields = list(opt)?;
                            match fields.first().and_then(|v| string(v).ok()) {
                                Some("configure-flag") => { let f = record(opt, "configure-flag", 2)?; options.flags.push(string(&f[1])?.into()); },
                                Some("configure-value") => { let f = record(opt, "configure-value", 3)?; options.values.push(ConfigureValue { key: string(&f[1])?.into(), value: string(&f[2])?.into() }); },
                                _ => return Err(Error("configure-options accepts only configure-flag and configure-value declarations".into())),
                            }
                        }
                        options
                    },
                    working_directory: if list(&x[8])?.is_empty() { None } else { let f=record(&x[8], "working-directory", 2)?; Some(string(&f[1])?.into()) },
                    generated_files: list(&x[9])?.iter().map(|v| {
                        match tag(v)? {
                            "generated-file" => { let f=record(v,"generated-file",3)?; Ok(GeneratedFile { path:string(&f[1])?.into(), contents:string(&f[2])?.into(), content_parts: vec![] }) },
                            "generated-file-compose" => { let f=record(v,"generated-file-compose",3)?; let parts=list(&f[2])?.iter().map(|part| { let p=list(part)?; match tag(part)? { "content-literal" => { let x=record(part,"content-literal",2)?; Ok(GeneratedFilePart::Literal{text:string(&x[1])?.into()}) }, "input-reference" => { if p.len()<2 {return Err(Error("input-reference requires an input label".into()));} Ok(GeneratedFilePart::InputPath{input:string(&p[1])?.into(),components:p[2..].iter().map(|x|string(x).map(str::to_owned)).collect::<Result<_>>()?}) }, _ => Err(Error("generated content accepts only literals and input-reference paths".into())) } }).collect::<Result<_>>()?; Ok(GeneratedFile{path:string(&f[1])?.into(),contents:String::new(),content_parts:parts}) },
                            _ => Err(Error("unknown generated-file declaration".into()))
                        }
                    }).collect::<Result<_>>()?,
                    derived_env: list(&x[10])?.iter().map(|v| { let f=record(v,"derived-environment",4)?; let paths: Vec<InputPath>=list(&f[3])?.iter().map(|v| { let p=list(v)?; if p.len()<2 || tag(v)? != "input-reference" { return Err(Error("expected input-reference".into())); } Ok(InputPath { input:string(&p[1])?.into(), components:p[2..].iter().map(|x|string(x).map(str::to_owned)).collect::<Result<_>>()? }) }).collect::<Result<_>>()?; let format=string(&f[2])?; check_placeholders(format, paths.len())?; Ok(DerivedEnv { key:string(&f[1])?.into(), format:format.into(), input_paths:paths }) }).collect::<Result<_>>()?,
                    operations: list(&x[11])?.iter().map(|v| { match tag(v)? { "mkdir" => {let f=record(v,"mkdir",2)?; Ok(BuildOperation::Mkdir{path:string(&f[1])?.into()})}, "copy-tree" => {let f=record(v,"copy-tree",5)?; let mode=string(&f[4])?; if mode!="writable" && mode!="preserve" {return Err(Error("copy-tree mode must be writable or preserve".into()));} Ok(BuildOperation::CopyTree{input:string(&f[1])?.into(),source:string(&f[2])?.into(),path:string(&f[3])?.into(),make_writable:mode == "writable"})}, "declared-file-copy" => {let f=record(v,"declared-file-copy",5)?; let mode=if list(&f[4])?.is_empty(){None}else{let n=u32::from_str_radix(string(&list(&f[4])?[0])?, 8).map_err(|_|Error("stage-file mode must be an octal string".into()))?;Some(n)}; Ok(BuildOperation::CopyFile{input:string(&f[1])?.into(),source:string(&f[2])?.into(),path:string(&f[3])?.into(),mode})}, "symlink" => {let f=record(v,"symlink",3)?; Ok(BuildOperation::Symlink{target:string(&f[1])?.into(),path:string(&f[2])?.into()})}, "applet-symlinks" => {let f=record(v,"applet-symlinks",3)?; Ok(BuildOperation::AppletSymlinks{input:string(&f[1])?.into(),path:string(&f[2])?.into()})}, "replace-one" => {let f=record(v,"replace-one",5)?; Ok(BuildOperation::ReplaceOne{input:string(&f[1])?.into(),path:string(&f[2])?.into(),token:string(&f[3])?.into(),replacement:string(&f[4])?.into()})}, _ => Err(Error("unknown build operation".into())) } }).collect::<Result<_>>()?,
                    installs: list(&x[6])?
                        .iter()
                        .map(|v| {
                            let p = record(v, "install-files", 4)?;
                            Ok(FileInstall {
                                output: string(&p[1])?.into(),
                                sources: list(&p[2])?
                                    .iter()
                                    .map(|x| string(x).map(str::to_owned))
                                    .collect::<Result<_>>()?,
                                destinations: list(&p[3])?
                                    .iter()
                                    .map(|x| string(x).map(str::to_owned))
                                    .collect::<Result<_>>()?,
                            })
                        })
                        .collect::<Result<_>>()?,
                });
            }
            if phases.is_empty() {
                return Err(Error(format!(
                    "package {name}: phase list must not be empty"
                )));
            }
        }
        let d = Derivation {
            network: kind == "derivation-v3",
            name: name.into(),
            system: system.into(),
            builder: BuilderRef {
                input: string(&r[1])?.into(),
                path: string(&r[2])?.into(),
            },
            args,
            env,
            inputs,
            outputs,
            mounts,
            phases,
        };
        self.active.remove(name);
        self.built.insert(name.into(), d.clone());
        Ok(d)
    }
}
/// Evaluate one self-contained module. No host path, env, clock or filesystem
/// values are available to the supported input language.
fn add_origin(origins: &mut BTreeMap<String, (String, bool)>, v: &Value, kind: &str) -> Result<()> {
    let x = record(v, kind, 3)?;
    let origin = string(&x[1])?;
    let hash = string(&x[2])?;
    if origin.is_empty()
        || origin.len() > 80
        || !origin.as_bytes()[0].is_ascii_alphanumeric()
        || !origin
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-_.".contains(&b))
        || hash.len() != 64
        || !hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error(format!(
            "invalid origin {origin}: expected a store name and lowercase SHA-256"
        )));
    }
    insert(
        origins,
        origin,
        (hash.into(), kind == "origin-tree"),
        "origin",
    )
}
fn plan_version(derivations: &[Derivation]) -> u32 {
    if derivations.iter().any(Derivation::is_builtin) {
        5
    } else if derivations.iter().any(|d| !d.phases.is_empty()) {
        4
    } else if derivations.iter().any(|d| d.network) {
        3
    } else if derivations.iter().any(|d| !d.mounts.is_empty()) {
        2
    } else {
        1
    }
}
/// Sort derivations by identity, as canonical plans require.
fn sorted_by_id(derivations: Vec<Derivation>) -> Result<Vec<Derivation>> {
    let mut keyed = derivations
        .into_iter()
        .map(|d| Ok((d.id().map_err(|e| Error(e.to_string()))?, d)))
        .collect::<Result<Vec<_>>>()?;
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(keyed.into_iter().map(|(_, d)| d).collect())
}
/// Evaluate a module given as text. Imports need a file path; use
/// [`evaluate_file`] for modules that import libraries.
pub fn evaluate(source: &str) -> Result<BuildPlan> {
    evaluate_entry(None, source)
}
pub fn evaluate_file(path: &Path) -> Result<BuildPlan> {
    let s = std::fs::read_to_string(path).map_err(|e| Error(format!("{}: {e}", path.display())))?;
    evaluate_entry(Some(path), &s).map_err(|e| Error(format!("{}: {e}", path.display())))
}
/// Record a `source` declaration: an origin plus its fetch locations.
fn add_source(ctx: &mut Context, v: &Value) -> Result<()> {
    let x = record(v, "source", 5)?;
    let name = string(&x[1])?;
    let hash = string(&x[2])?;
    add_origin(
        &mut ctx.origins,
        &Value::List(vec![
            Value::String("origin".into()),
            x[1].clone(),
            x[2].clone(),
        ]),
        "origin",
    )?;
    let urls = list(&x[3])?
        .iter()
        .map(|u| string(u).map(str::to_owned))
        .collect::<Result<Vec<_>>>()?;
    insert(
        &mut ctx.sources,
        name,
        ruix_common::SourceSpec {
            sha256: hash.into(),
            urls,
            content: string(&x[4])?.into(),
            git: None,
        },
        "source",
    )
}
/// Record a `git-source` declaration: `(git-source name tree-hash url
/// commit)`, a tree seed fetched from a Git commit, whose hash is the
/// `ruix-tree-v1` content hash of the commit's tree.
fn add_git_source(ctx: &mut Context, v: &Value) -> Result<()> {
    let x = record(v, "git-source", 5)?;
    let name = string(&x[1])?;
    add_origin(
        &mut ctx.origins,
        &Value::List(vec![
            Value::String("origin-tree".into()),
            x[1].clone(),
            x[2].clone(),
        ]),
        "origin-tree",
    )?;
    insert(
        &mut ctx.sources,
        name,
        ruix_common::SourceSpec {
            sha256: string(&x[2])?.into(),
            urls: vec![],
            content: "source".into(),
            git: Some(ruix_common::GitSource {
                url: string(&x[3])?.into(),
                commit: string(&x[4])?.into(),
            }),
        },
        "source",
    )
}
/// Collect declarations into the context; returns the requested roots.
fn collect<'a>(ctx: &mut Context<'a>, declarations: &'a [Value]) -> Result<Vec<(String, String)>> {
    let mut roots = Vec::new();
    for v in declarations {
        let kind = tag(v)?;
        match kind {
            "origin" | "origin-tree" => add_origin(&mut ctx.origins, v, kind)?,
            "source" => add_source(ctx, v)?,
            "git-source" => add_git_source(ctx, v)?,
            "package" => {
                let x = record(v, kind, 4)?;
                insert(
                    &mut ctx.packages,
                    string(&x[1])?,
                    (string(&x[2])?, &x[3]),
                    "package",
                )?;
            }
            "root" => {
                let x = record(v, kind, 3)?;
                roots.push((string(&x[1])?.to_owned(), string(&x[2])?.to_owned()));
            }
            _ => return Err(Error(format!("unknown module declaration {kind}"))),
        }
    }
    Ok(roots)
}
fn evaluate_entry(path: Option<&Path>, source: &str) -> Result<BuildPlan> {
    let val = run_entry(path, source, "module")?;
    let top = list(&val)?;
    if top.first().and_then(|v| string(v).ok()) != Some("module") {
        return Err(Error("invalid module result".into()));
    }
    let mut declarations = Vec::new();
    flatten_declarations(&top[1..], &mut declarations, 0)?;
    let mut ctx = Context {
        origins: BTreeMap::new(),
        packages: BTreeMap::new(),
        sources: BTreeMap::new(),
        built: BTreeMap::new(),
        active: BTreeSet::new(),
    };
    let roots = collect(&mut ctx, &declarations)?;
    if roots.is_empty() {
        return Err(Error("module must declare at least one root".into()));
    }
    // Every declared package is lowered and validated, so libraries cannot
    // hide broken or cyclic definitions; the plan keeps the roots' closure.
    let names: Vec<String> = ctx.packages.keys().cloned().collect();
    for name in &names {
        ctx.build(name)?;
    }
    let by_id: BTreeMap<String, Derivation> = ctx
        .built
        .values()
        .map(|d| Ok((d.id().map_err(|e| Error(e.to_string()))?, d.clone())))
        .collect::<Result<_>>()?;
    let mut references = Vec::new();
    let mut keep = BTreeSet::new();
    let mut stack = Vec::new();
    for (name, output) in roots {
        let d = ctx.build(&name)?;
        if !d.outputs.contains_key(&output) {
            return Err(Error(format!("root {name} has no output {output}")));
        }
        let id = d.id().map_err(|e| Error(e.to_string()))?;
        stack.push(id.clone());
        references.push(OutputRef { id, output });
    }
    while let Some(id) = stack.pop() {
        if !keep.insert(id.clone()) {
            continue;
        }
        if let Some(d) = by_id.get(&id) {
            for input in d.inputs.values() {
                if let Input::Derivation { id, .. } = input {
                    stack.push(id.clone());
                }
            }
        }
    }
    let derivations: Vec<Derivation> = by_id
        .into_iter()
        .filter(|(id, _)| keep.contains(id))
        .map(|(_, d)| d)
        .collect();
    let used: BTreeSet<&str> = derivations
        .iter()
        .flat_map(|d| d.inputs.values())
        .filter_map(|i| match i {
            Input::Seed { name, .. } | Input::SeedTree { name, .. } => Some(name.as_str()),
            Input::Derivation { .. } => None,
        })
        .collect();
    let sources: BTreeMap<_, _> = ctx
        .sources
        .iter()
        .filter(|(name, _)| used.contains(name.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let derivations = sorted_by_id(derivations)?;
    references.sort();
    references.dedup();
    let mut version = plan_version(&derivations);
    if !sources.is_empty() {
        version = version.max(5);
    }
    let plan = BuildPlan {
        ir_version: version,
        derivations,
        roots: references,
        sources,
    };
    plan.validate()
        .map_err(|e| Error(format!("invalid build plan: {e}")))?;
    Ok(plan)
}

/// Lower the restricted single-module system surface into the provisional manifest IR.
pub fn evaluate_system(source: &str) -> Result<ruix_common::SystemManifest> {
    evaluate_system_inner(source, false)
}
fn evaluate_system_inner(
    source: &str,
    defer_dependencies: bool,
) -> Result<ruix_common::SystemManifest> {
    use ruix_common::{AccountSpec, ServiceSpec, SystemManifest};
    let value = run_entry(None, source, "system")?;
    let top = record(&value, "system", 7)?;
    let name = string(&top[1])?.to_owned();
    // Package definitions (and the origins they use) lower through the same
    // path as package modules, so a system's packages are complete,
    // validated derivations. Each package is identified by its derivation ID.
    let mut ctx = Context {
        origins: BTreeMap::new(),
        packages: BTreeMap::new(),
        sources: BTreeMap::new(),
        built: BTreeMap::new(),
        active: BTreeSet::new(),
    };
    let mut system_packages = Vec::new();
    flatten_declarations(list(&top[2])?, &mut system_packages, 0)?;
    for p in &system_packages {
        match tag(p)? {
            kind @ ("origin" | "origin-tree") => add_origin(&mut ctx.origins, p, kind)?,
            "source" => add_source(&mut ctx, p)?,
            "git-source" => add_git_source(&mut ctx, p)?,
            "package" => {
                let fields = record(p, "package", 4)?;
                insert(
                    &mut ctx.packages,
                    string(&fields[1])?,
                    (string(&fields[2])?, &fields[3]),
                    "package",
                )?;
            }
            other => {
                return Err(Error(format!(
                    "system packages accept only package and origin declarations, not {other}"
                )));
            }
        }
    }
    let mut package_outputs = BTreeMap::new();
    let mut provenance = BTreeMap::new();
    let mut roots = Vec::new();
    let names: Vec<String> = ctx.packages.keys().cloned().collect();
    for package_name in &names {
        let d = ctx
            .build(package_name)
            .map_err(|e| Error(format!("system package {package_name}: {e}")))?;
        let id = d.id().map_err(|e| Error(e.to_string()))?;
        for output in d.outputs.keys() {
            roots.push(OutputRef {
                id: id.clone(),
                output: output.clone(),
            });
        }
        package_outputs.insert(
            package_name.clone(),
            d.outputs.keys().cloned().collect::<BTreeSet<_>>(),
        );
        provenance.insert(
            format!("package:{package_name}"),
            format!("derivation:{id}"),
        );
    }
    if !names.is_empty() {
        let derivations = sorted_by_id(ctx.built.into_values().collect())?;
        roots.sort();
        roots.dedup();
        BuildPlan {
            ir_version: plan_version(&derivations),
            derivations,
            roots,
            sources: Default::default(),
        }
        .validate()
        .map_err(|e| Error(format!("invalid system package: {e}")))?;
    }
    let package_defs: BTreeSet<String> = package_outputs.keys().cloned().collect();
    let mut accounts = BTreeMap::new();
    let mut uids = BTreeSet::new();
    for v in list(&top[3])? {
        let x = record(v, "account", 6)?;
        let n = string(&x[1])?.to_owned();
        let literal_u32 = |v: &Value, field: &str| match v {
            Value::Integer(n) if *n >= 0 && *n <= u32::MAX as isize => Ok(*n as u32),
            _ => Err(Error(format!("account {field} must be a literal u32"))),
        };
        let uid = literal_u32(&x[2], "uid")?;
        let gid = literal_u32(&x[3], "gid")?;
        if !uids.insert(uid) {
            return Err(Error(format!("duplicate account uid: {uid}")));
        }
        insert(
            &mut accounts,
            &n,
            AccountSpec {
                uid,
                gid,
                home: string(&x[4])?.into(),
                shell: string(&x[5])?.into(),
                ..Default::default()
            },
            "account name",
        )?;
    }
    let mut static_files = BTreeMap::new();
    for v in list(&top[4])? {
        let x = record(v, "static-file", 3)?;
        insert(
            &mut static_files,
            string(&x[1])?,
            string(&x[2])?.into(),
            "static file",
        )?;
    }
    let mut activation = Vec::new();
    for v in list(&top[5])? {
        let x = record(v, "activate", 5)?;
        let an = string(&x[1])?.to_owned();
        let argv = list(&x[2])?
            .iter()
            .map(|a| string(a).map(str::to_owned))
            .collect::<Result<Vec<_>>>()?;
        if argv.is_empty() {
            return Err(Error(format!("activation action {an} has empty argv")));
        }
        let inputs = list(&x[3])?
            .iter()
            .map(|a| string(a).map(str::to_owned))
            .collect::<Result<BTreeSet<_>>>()?;
        let outputs = list(&x[4])?
            .iter()
            .map(|a| string(a).map(str::to_owned))
            .collect::<Result<BTreeSet<_>>>()?;
        for reference in inputs.iter().chain(outputs.iter()) {
            let (pkg, output) = reference.split_once(':').ok_or_else(|| {
                Error(format!("activation {an} reference must be package:output"))
            })?;
            if !package_outputs
                .get(pkg)
                .is_some_and(|outputs| outputs.contains(output))
            {
                return Err(Error(format!(
                    "activation {an} references undeclared package output {reference}"
                )));
            }
        }
        activation.push(ruix_common::ActivationAction::Exec {
            name: an,
            argv,
            inputs,
            outputs,
        });
    }
    let mut services = BTreeMap::new();
    let mut edges = BTreeMap::<String, BTreeSet<String>>::new();
    for v in list(&top[6])? {
        let x = record(v, "service", 6)?;
        let n = string(&x[1])?.to_owned();
        let exe = string(&x[2])?;
        let (pkg, out) = exe
            .split_once(':')
            .ok_or_else(|| Error("service executable must be package:output".into()))?;
        if !package_outputs
            .get(pkg)
            .is_some_and(|outputs| outputs.contains(out))
        {
            return Err(Error(format!("undefined package output reference: {exe}")));
        }
        let mut command = vec![format!("@package:{pkg}:{out}")];
        command.extend(
            list(&x[3])?
                .iter()
                .map(|a| string(a).map(str::to_owned))
                .collect::<Result<Vec<_>>>()?,
        );
        let mut environment = BTreeMap::new();
        for pair in list(&x[4])? {
            let p = list(pair)?;
            if p.len() != 2 {
                return Err(Error("environment pair must have two literals".into()));
            }
            insert(
                &mut environment,
                string(&p[0])?,
                string(&p[1])?.into(),
                "environment key",
            )?;
        }
        let deps = list(&x[5])?
            .iter()
            .map(|d| string(d).map(str::to_owned))
            .collect::<Result<BTreeSet<_>>>()?;
        edges.insert(n.clone(), deps.clone());
        insert(
            &mut services,
            &n,
            ServiceSpec {
                command,
                environment,
                requires: deps,
                user: "root".into(),
                group: "root".into(),
                restart_limit: 0,
                ..Default::default()
            },
            "service name",
        )?;
    }
    let manifest = SystemManifest {
        ir_version: 1,
        name,
        packages: package_defs,
        accounts,
        static_files,
        activation,
        services,
        provenance,
        ..Default::default()
    };
    if !defer_dependencies {
        manifest.validate().map_err(|e| Error(e.to_string()))?;
        let mut done = BTreeSet::new();
        fn visit(
            n: &str,
            graph: &BTreeMap<String, BTreeSet<String>>,
            done: &mut BTreeSet<String>,
            active: &mut BTreeSet<String>,
        ) -> Result<()> {
            if done.contains(n) {
                return Ok(());
            }
            if !active.insert(n.into()) {
                return Err(Error(format!("service dependency cycle at {n}")));
            }
            for d in graph.get(n).into_iter().flatten() {
                if !graph.contains_key(d) {
                    return Err(Error(format!("service {n} has missing dependency {d}")));
                }
                visit(d, graph, done, active)?;
            }
            active.remove(n);
            done.insert(n.into());
            Ok(())
        }
        for n in edges.keys() {
            visit(n, &edges, &mut done, &mut BTreeSet::new())?;
        }
    }
    Ok(manifest)
}

/// Compose modules in caller order. Same-name entities replace only when the
/// complete lowered entity is identical; unequal duplicates are rejected.
pub fn compose_systems(modules: &[&str]) -> Result<ruix_common::SystemManifest> {
    if modules.is_empty() {
        return Err(Error(
            "system composition requires at least one module".into(),
        ));
    }
    let mut merged = evaluate_system_inner(modules[0], true)?;
    for source in &modules[1..] {
        let next = evaluate_system_inner(source, true)?;
        if next.name != merged.name {
            return Err(Error(format!(
                "system name conflict: {} vs {}",
                merged.name, next.name
            )));
        }
        for package in next.packages {
            let k = format!("package:{package}");
            if merged.packages.contains(&package)
                && merged.provenance.get(&k) != next.provenance.get(&k)
            {
                return Err(Error(format!("conflicting package definition: {package}")));
            }
            merged.packages.insert(package.clone());
            if let Some(v) = next.provenance.get(&k) {
                merged.provenance.insert(k, v.clone());
            }
        }
        merge_map(&mut merged.accounts, next.accounts, "account")?;
        merge_map(&mut merged.static_files, next.static_files, "static file")?;
        merge_map(&mut merged.services, next.services, "service")?;
        for action in next.activation {
            let name = match &action {
                ruix_common::ActivationAction::Exec { name, .. } => name.clone(),
                _ => format!("{:?}", action),
            };
            if let Some(old) = merged.activation.iter().find(|a| match a {
                ruix_common::ActivationAction::Exec { name: n, .. } => n == &name,
                _ => false,
            }) {
                if old != &action {
                    return Err(Error(format!("conflicting activation action: {name}")));
                }
            } else {
                merged.activation.push(action);
            }
        }
    }
    // UID and GID assignments are unique across names, then validate dependency
    // references and cycles on the fully composed runtime graph.
    let mut ids = BTreeMap::new();
    for (name, account) in &merged.accounts {
        if let Some(other) = ids.insert(account.uid, name)
            && other != name
        {
            return Err(Error(format!(
                "conflicting account uid {}: {other} and {name}",
                account.uid
            )));
        }
    }
    fn visit(
        n: &str,
        graph: &BTreeMap<String, ruix_common::ServiceSpec>,
        done: &mut BTreeSet<String>,
        active: &mut BTreeSet<String>,
    ) -> Result<()> {
        if done.contains(n) {
            return Ok(());
        }
        if !active.insert(n.into()) {
            return Err(Error(format!("service dependency cycle at {n}")));
        }
        let Some(spec) = graph.get(n) else {
            return Err(Error(format!("missing service {n}")));
        };
        for dep in &spec.requires {
            if !graph.contains_key(dep) {
                return Err(Error(format!("service {n} has missing dependency {dep}")));
            }
            visit(dep, graph, done, active)?;
        }
        active.remove(n);
        done.insert(n.into());
        Ok(())
    }
    let mut done = BTreeSet::new();
    for n in merged.services.keys() {
        visit(n, &merged.services, &mut done, &mut BTreeSet::new())?;
    }
    merged.validate().map_err(|e| Error(e.to_string()))?;
    Ok(merged)
}
fn merge_map<T: PartialEq>(
    dst: &mut BTreeMap<String, T>,
    src: BTreeMap<String, T>,
    kind: &str,
) -> Result<()> {
    for (name, value) in src {
        if let Some(old) = dst.get(&name) {
            if old != &value {
                return Err(Error(format!("conflicting {kind} definition: {name}")));
            }
        } else {
            dst.insert(name, value);
        }
    }
    Ok(())
}

#[cfg(test)]
mod system_module_tests {
    use super::*;
    fn fixture(packages: &str, accounts: &str, services: &str, activation: &str) -> String {
        format!(
            r#"(system "host" (list {packages}) (list {accounts}) (list (static-file "/etc/issue" "hello")) (list {activation}) (list {services}))"#
        )
    }
    fn pkg() -> &'static str {
        r#"(origin "tool" "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa") (package "p" "x86_64-linux" (derivation "seed" "self" (list) (list) (list (seed-input "seed" "tool")) (list (ordinary-output "out"))))"#
    }
    #[test]
    fn system_module_is_deterministic_and_rejects_invalid_definitions() {
        let service =
            r#"(service "web" "p:out" (list "--serve") (list (list "MODE" "safe")) (list))"#;
        let good = fixture(
            pkg(),
            r#"(account "daemon" 10 10 "/var/empty" "/bin/false")"#,
            service,
            r#"(activate "prepare" (list "mkdir" "/var/lib/web") (list "p:out") (list "p:out"))"#,
        );
        let first = evaluate_system(&good).unwrap();
        let second = evaluate_system(&good).unwrap();
        assert_eq!(
            ruix_common::canonical_json(&first).unwrap(),
            ruix_common::canonical_json(&second).unwrap()
        );
        for bad in [
            fixture(
                pkg(),
                r#"(account "a" 10 10 "/a" "/bin/sh") (account "a" 11 11 "/b" "/bin/sh")"#,
                "",
                "",
            ),
            fixture(
                pkg(),
                r#"(account "a" 10 10 "/a" "/bin/sh") (account "b" 10 11 "/b" "/bin/sh")"#,
                "",
                "",
            ),
            fixture(
                pkg(),
                "",
                r#"(service "x" "absent:out" (list "x") (list) (list))"#,
                "",
            ),
            fixture(
                pkg(),
                "",
                r#"(service "x" "p:missing" (list "x") (list) (list))"#,
                "",
            ),
            fixture(
                pkg(),
                "",
                r#"(service "x" "p:out" (list "x") (list) (list "y")) (service "y" "p:out" (list "x") (list) (list "x"))"#,
                "",
            ),
            fixture(
                pkg(),
                "",
                r#"(service "x" "p:out" (list "x") (list) (list)) (service "x" "p:out" (list "x") (list) (list))"#,
                "",
            ),
        ] {
            assert!(evaluate_system(&bad).is_err(), "accepted {bad}");
        }
        let unknown = format!(
            r#"(system "x" (list {}) (list) (list) (list) (list) "extra")"#,
            pkg()
        );
        assert!(evaluate_system(&unknown).is_err());
        assert!(evaluate_system("(system (current-time))").is_err());
    }

    #[test]
    fn system_packages_are_validated_derivations_with_stable_provenance() {
        let good = fixture(
            pkg(),
            "",
            r#"(service "web" "p:out" (list) (list) (list))"#,
            "",
        );
        let manifest = evaluate_system(&good).unwrap();
        let plan_id = evaluate(&format!(r#"(module {} (root "p" "out"))"#, pkg()))
            .unwrap()
            .roots[0]
            .id
            .clone();
        assert_eq!(
            manifest.provenance["package:p"],
            format!("derivation:{plan_id}")
        );
        // Only real output declarations create outputs: an argument list
        // shaped like (list "ordinary-output" "bin") does not.
        let fake = r#"(origin "tool" "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa") (package "p" "x86_64-linux" (derivation "seed" "self" (list) (list) (list (seed-input "seed" "tool")) (list (ordinary-output "out"))))"#;
        let fake_service = r#"(service "web" "p:bin" (list) (list) (list))"#;
        assert!(evaluate_system(&fixture(fake, "", fake_service, "")).is_err());
        for bad in [
            // builder input not declared
            r#"(package "p" "x86_64-linux" (derivation "seed" "self" (list) (list) (list) (list (ordinary-output "out"))))"#,
            // unknown origin
            r#"(package "p" "x86_64-linux" (derivation "seed" "self" (list) (list) (list (seed-input "seed" "missing")) (list (ordinary-output "out"))))"#,
            // malformed recipe
            r#"(package "p" "x86_64-linux" (list))"#,
            // non-package entry
            r#"(root "p" "out")"#,
        ] {
            assert!(
                evaluate_system(&fixture(bad, "", "", "")).is_err(),
                "accepted {bad}"
            );
        }
    }

    #[test]
    fn ordered_composition_merges_and_checks_cross_module_cycles() {
        let a = fixture(
            pkg(),
            r#"(account "daemon" 10 10 "/var/empty" "/bin/false")"#,
            r#"(service "a" "p:out" (list "a") (list) (list))"#,
            "",
        );
        let b = fixture(
            pkg(),
            "",
            r#"(service "b" "p:out" (list "b") (list) (list "a"))"#,
            "",
        );
        let first = compose_systems(&[&a, &b]).unwrap();
        let second = compose_systems(&[&a, &b]).unwrap();
        assert_eq!(first, second);
        assert!(first.services.contains_key("a") && first.services.contains_key("b"));
        let cycle_a = fixture(
            pkg(),
            "",
            r#"(service "a" "p:out" (list "a") (list) (list "b"))"#,
            "",
        );
        assert!(
            compose_systems(&[&cycle_a, &b])
                .unwrap_err()
                .to_string()
                .contains("cycle")
        );
        let conflict = fixture(
            pkg(),
            r#"(account "daemon" 11 10 "/var/empty" "/bin/false")"#,
            "",
            "",
        );
        assert!(
            compose_systems(&[&a, &conflict])
                .unwrap_err()
                .to_string()
                .contains("conflicting account")
        );
    }
}

#[cfg(test)]
mod network_tests {
    use super::*;

    #[test]
    fn fetch_source_lowers_to_versioned_network_fixed_output() {
        let hash = "a".repeat(64);
        let module = format!(
            r#"(module (origin "fetcher" "{hash}") (origin "resolver" "{hash}")
            (fetch-source "download" "x86_64-unknown-linux-gnu" "fetcher" "resolver" "https://example.org/source" "{hash}")
            (root "download" "out"))"#
        );
        let plan = evaluate(&module).unwrap();
        assert_eq!(plan.ir_version, 3);
        assert!(plan.derivations[0].network);
        assert!(matches!(
            plan.derivations[0].outputs["out"],
            Output::Fixed { .. }
        ));
        assert!(plan.derivations[0].mounts.contains_key("/etc/resolv.conf"));
        let invalid = format!(
            r#"(module (origin "fetcher" "{hash}")
            (package "download" "x86_64-unknown-linux-gnu"
              (network-derivation "fetcher" "self" (list) (list) (list (seed-input "fetcher" "fetcher"))
                (list (ordinary-output "out")) (list))) (root "download" "out"))"#
        );
        assert!(evaluate(&invalid).is_err());
    }
}

#[cfg(test)]
mod phase_tests {
    use super::*;
    fn module(phases: &str) -> String {
        format!(
            r#"(module (origin "tool" "{}") (package "p" "x86_64-linux" (phase-derivation "tool" "self" (list (seed-input "tool" "tool")) (list (ordinary-output "out")) {phases})) (root "p" "out"))"#,
            "a".repeat(64)
        )
    }
    #[test]
    fn bootstrap_recipe_plan_shapes_match_helper_invocations() {
        let musl = evaluate(include_str!("../../../tests/fixtures/recipes/musl.scm")).unwrap();
        // The plan lists derivations in dependency order, so the unpack
        // derivation precedes the phase derivation; select by name.
        let m = musl
            .derivations
            .iter()
            .find(|d| d.name == "musl")
            .expect("musl plan must contain the musl derivation");
        assert_eq!(
            m.phases.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["configure", "compile", "install"]
        );
        assert_eq!(m.phases[0].argv, vec!["/bin/sh", "/tmp/source/configure"]);
        assert_eq!(
            m.phases[0].working_directory.as_deref(),
            Some("@build/build")
        );
        assert_eq!(
            m.phases[0]
                .env
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            vec!["AR", "CC", "HOME", "LD_LIBRARY_PATH", "PATH", "RANLIB"]
        );
        assert_eq!(
            m.phases[0]
                .operations
                .iter()
                .map(|op| match op {
                    BuildOperation::Mkdir { path }
                    | BuildOperation::AppletSymlinks { path, .. }
                    | BuildOperation::CopyTree { path, .. } => path.as_str(),
                    _ => "unexpected",
                })
                .collect::<Vec<_>>(),
            vec!["tools", "build", "tools", "source"]
        );
        assert_eq!(m.phases[1].argv, vec!["@input:make/self", "-j1"]);
        assert_eq!(
            m.phases[2].argv,
            vec!["@input:make/self", "-j1", "install", "DESTDIR=@output:out"]
        );
        assert_eq!(m.phases[2].installs[0].destinations, vec!["lib", "usr/lib"]);

        let busybox =
            evaluate(include_str!("../../../tests/fixtures/recipes/busybox.scm")).unwrap();
        let b = &busybox.derivations[0];
        assert_eq!(
            b.phases.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["configure", "compile", "install"]
        );
        assert!(
            b.phases[0]
                .argv
                .windows(2)
                .any(|w| w == ["-j1", "oldconfig"])
        );
        assert_eq!(
            b.phases[0].working_directory.as_deref(),
            Some("@build/build")
        );
        assert!(matches!(
            b.phases[0].operations[5],
            BuildOperation::CopyFile {
                mode: Some(0o644),
                ..
            }
        ));
        assert!(matches!(
            b.phases[0].operations[6],
            BuildOperation::ReplaceOne { .. }
        ));
        assert_eq!(
            b.phases[0]
                .operations
                .iter()
                .map(|op| match op {
                    BuildOperation::Mkdir { .. } => "mkdir",
                    BuildOperation::AppletSymlinks { .. } => "applet-symlinks",
                    BuildOperation::Symlink { .. } => "symlink",
                    BuildOperation::CopyTree { .. } => "copy-tree",
                    BuildOperation::CopyFile { .. } => "copy-file",
                    BuildOperation::ReplaceOne { .. } => "replace-one",
                })
                .collect::<Vec<_>>(),
            vec![
                "mkdir",
                "mkdir",
                "applet-symlinks",
                "symlink",
                "copy-tree",
                "copy-file",
                "replace-one"
            ]
        );
        assert_eq!(b.phases[1].argv.last().map(String::as_str), Some("busybox"));
        assert_eq!(b.phases[2].installs[0].destinations, vec!["bin/busybox"]);

        let uutils = evaluate(include_str!(
            "../../../tests/fixtures/recipes/uutils-echo.scm"
        ))
        .unwrap();
        let u = &uutils.derivations[0];
        assert_eq!(
            u.phases.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["compile"]
        );
        assert_eq!(u.phases[0].working_directory.as_deref(), Some("@build"));
        assert_eq!(
            u.phases[0]
                .argv
                .iter()
                .filter(|arg| arg.as_str() == "--offline"
                    || arg.as_str() == "--locked"
                    || arg.as_str() == "--release")
                .count(),
            3
        );
        assert_eq!(
            u.phases[0]
                .env
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            vec![
                "CARGO_BUILD_JOBS",
                "CARGO_ENCODED_RUSTFLAGS",
                "CARGO_HOME",
                "CARGO_TARGET_DIR",
                "HOME",
                "LD_LIBRARY_PATH",
                "PATH",
                "RUIX_GNU_LINK_DIR",
                "RUIX_RUST_SYSROOT",
                "RUSTC",
                "RUSTC_WRAPPER"
            ]
        );
        assert!(
            u.phases[0]
                .generated_files
                .iter()
                .any(|f| f.path == "cargo-home/config.toml")
        );
        assert_eq!(
            u.phases[0]
                .derived_env
                .iter()
                .map(|x| x.key.as_str())
                .collect::<Vec<_>>(),
            vec![
                "RUSTC",
                "RUSTC_WRAPPER",
                "RUIX_RUST_SYSROOT",
                "RUIX_GNU_LINK_DIR",
                "LD_LIBRARY_PATH",
                "CARGO_ENCODED_RUSTFLAGS"
            ]
        );
        assert_eq!(
            u.phases[0].installs[0].sources,
            vec!["cargo-target/x86_64-unknown-linux-musl/release/coreutils"]
        );
        assert_eq!(u.phases[0].installs[0].destinations, vec!["bin/echo"]);
        for plan in [&musl, &busybox, &uutils] {
            assert_eq!(
                plan.derivations[0]
                    .outputs
                    .keys()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
                vec!["out"]
            );
            assert_eq!(
                ruix_common::canonical_json(plan).unwrap(),
                ruix_common::canonical_json(plan).unwrap()
            );
        }
    }

    #[test]
    fn phase6_binutils_recipe_lowers_declared_seed_toolchain_and_source() {
        // This fixture pins the intended first Phase 6 recipe shape without
        // requiring namespaces or executing the long binutils build.
        let source_hash = "13f74202a3c4c51118b797a39ea4200d3f6cfbe224da6d1d95bb938480132dfd";
        let sdk_hash = "d5d85d17acbaa79ba685686866329734f3925d2ec5f07b4c80f43c7273f72406";
        let module = format!(
            r#"(module
              (origin "binutils-source" "{source_hash}")
              (origin-tree "buildroot-sdk" "{sdk_hash}")
              (origin "builder" "ae71ba8748d3baa87468fc22a1d38006a917c97bf8033cda714d9585944ddd9c")
              (package "binutils-bootstrap" "x86_64-unknown-linux-gnu"
                (phase-derivation "runner" "self"
                  (list (seed-input "source" "binutils-source")
                        (seed-input "sdk" "buildroot-sdk")
                        (seed-input "runner" "builder"))
                  (list (ordinary-output "out"))
                  (list
                    (build-phase "configure"
                      (list "../source/binutils-2.43.1/configure"
                            "--target=x86_64-buildroot-linux-musl"
                            "--prefix=/usr" "--disable-nls" "--disable-werror")
                      (list (environment "CC" "@input:sdk/bin/x86_64-buildroot-linux-musl-gcc")
                            (environment "AR" "@input:sdk/bin/x86_64-buildroot-linux-musl-ar"))
                      (list "source" "sdk" "runner") (list "out"))
                    (build-phase "compile"
                      (list "@input:sdk/bin/x86_64-buildroot-linux-musl-make" "-j1")
                      (list) (list "source" "sdk" "runner") (list "out"))
                    (build-phase "install"
                      (list "@input:sdk/bin/x86_64-buildroot-linux-musl-make"
                            "-j1" "install" "DESTDIR=@output:out")
                      (list) (list "source" "sdk" "runner") (list "out")))))
              (root "binutils-bootstrap" "out"))"#
        );
        let first = evaluate(&module).unwrap();
        let second = evaluate(&module).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.ir_version, 4);
        let derivation = &first.derivations[0];
        assert_eq!(derivation.phases.len(), 3);
        assert_eq!(derivation.phases[1].argv.last().unwrap(), "-j1");
        assert_eq!(derivation.phases[0].inputs, ["source", "sdk", "runner"]);
        assert!(
            derivation.phases[0]
                .argv
                .iter()
                .any(|arg| arg == "--disable-nls")
        );
        assert_eq!(first.roots[0].output, "out");
    }
    #[test]
    fn phase_order_and_environment_independent_canonical_output() {
        let source = module(
            r#"(list (build-phase "first" (list "one") (list) (list "tool") (list "out")) (build-phase "second" (list "two") (list) (list "tool") (list "out")))"#,
        );
        let a = ruix_common::canonical_json(&evaluate(&source).unwrap()).unwrap();
        let b = ruix_common::canonical_json(&evaluate(&source).unwrap()).unwrap();
        assert_eq!(a, b);
        let s = String::from_utf8(a).unwrap();
        assert!(s.find("first").unwrap() < s.find("second").unwrap());
        assert!(s.contains("\"ir_version\":4"));
    }
    #[test]
    fn rejects_empty_unknown_labels_and_stateful_phase_forms() {
        for (phases, expected) in [
            ("(list)", "phase list must not be empty"),
            (
                r#"(list (build-phase "x" (list "x") (list) (list "missing") (list "out")))"#,
                "unknown input",
            ),
            (
                r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "missing")))"#,
                "unknown output",
            ),
        ] {
            assert!(
                evaluate(&module(phases))
                    .unwrap_err()
                    .to_string()
                    .contains(expected)
            );
        }
        assert!(evaluate(&module(r#"(list (build-phase "x" (list (current-time)) (list) (list "tool") (list "out")))"#)).is_err());
    }
    #[test]
    fn input_relative_interpolation_and_install_selection_are_literal_and_stable() {
        let source = module(
            r#"(list (build-phase "copy" (list (input-path "tool" "bin" "cc")) (list) (list "tool") (list "out") (install-files "out" (list "tree/bin/cc") (list "bin/cc"))))"#,
        );
        let plan = evaluate(&source).unwrap();
        let p = &plan.derivations[0].phases[0];
        assert_eq!(p.argv, vec!["@input:tool/bin/cc"]);
        assert_eq!(p.installs[0].sources, vec!["tree/bin/cc"]);
        let a = ruix_common::canonical_json(&plan).unwrap();
        assert_eq!(
            a,
            ruix_common::canonical_json(&evaluate(&source).unwrap()).unwrap()
        );
    }
    #[test]
    fn rejects_unknown_interpolation_sources_bad_paths_and_ambiguous_destinations() {
        for argv in [
            r#"(list (input-path "missing" "bin" "cc"))"#,
            r#"(list (input-path "tool" "../escape"))"#,
        ] {
            let src = module(&format!(
                r#"(list (build-phase "x" {argv} (list) (list "tool") (list "out")))"#
            ));
            assert!(evaluate(&src).is_err());
        }
        let installs = r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (install-files "missing" (list "a") (list "z"))))"#;
        assert!(evaluate(&module(installs)).is_err());
        let bad_source = r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (install-files "out" (list "../missing") (list "z"))))"#;
        assert!(evaluate(&module(bad_source)).is_err());
        let overlap = r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (install-files "out" (list "a" "b") (list "same" "same"))))"#;
        assert!(
            evaluate(&module(overlap))
                .unwrap_err()
                .to_string()
                .contains("overlapping")
        );
    }
    #[test]
    fn structured_configure_options_lower_stably_and_validate_inputs() {
        let source = module(
            r#"(list (build-phase "configure" (list "./configure") (list) (list "tool") (list "out") (list) (configure-options (configure-flag "--disable-nls") (configure-value "--prefix" (input-path "tool" "usr" "local")))) )"#,
        );
        let plan = evaluate(&source).unwrap();
        let options = &plan.derivations[0].phases[0].configure_options;
        assert_eq!(options.flags, vec!["--disable-nls"]);
        assert_eq!(options.values[0].key, "--prefix");
        assert_eq!(options.values[0].value, "@input:tool/usr/local");
        let canonical = ruix_common::canonical_json(&plan).unwrap();
        assert_eq!(
            canonical,
            ruix_common::canonical_json(&evaluate(&source).unwrap()).unwrap()
        );
    }
    #[test]
    fn configure_options_reject_stateful_and_undeclared_input_values() {
        for option in [
            r#"(configure-options (configure-value "--prefix" (current-time)))"#,
            r#"(configure-options (configure-value "--prefix" (input-path "missing" "usr")))"#,
        ] {
            let src = module(&format!(
                r#"(list (build-phase "configure" (list "./configure") (list) (list "tool") (list "out") (list) {option}))"#
            ));
            assert!(evaluate(&src).is_err());
        }
    }

    #[test]
    fn v4_extensions_lower_stably_and_reject_invalid_declarations() {
        let phase = r#"(list (build-phase "compile" (list "make") (list) (list "tool") (list "out") (list) (list) (working-directory "@input:tool/usr/src") (list (generated-file "config/settings" "fixed text\n")) (list (derived-environment "ROOT_FLAGS" "--sysroot={} -L{}" (list (input-reference "tool" "usr") (input-reference "tool" "lib"))))))"#;
        let plan = evaluate(&module(phase)).unwrap();
        let p = &plan.derivations[0].phases[0];
        assert_eq!(p.working_directory.as_deref(), Some("@input:tool/usr/src"));
        assert_eq!(p.generated_files[0].contents, "fixed text\n");
        assert_eq!(p.derived_env[0].input_paths.len(), 2);
        let canonical = ruix_common::canonical_json(&plan).unwrap();
        assert_eq!(
            canonical,
            ruix_common::canonical_json(&evaluate(&module(phase)).unwrap()).unwrap()
        );
        for bad in [
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (working-directory "@build/../../escape")))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list (generated-file "x" (current-time)))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list (derived-environment "X" "{}" (list (input-reference "missing" "usr"))))))"#,
        ] {
            assert!(evaluate(&module(bad)).is_err(), "accepted {bad}");
        }
        let hashless = r#"(module (origin-tree "tree" "bad") (package "p" "x86_64-linux" (phase-derivation "tool" "self" (list (seed-input "tool" "tree")) (list (ordinary-output "out")) (list (build-phase "x" (list "x") (list) (list "tool") (list "out"))))) (root "p" "out"))"#;
        assert!(evaluate(hashless).is_err());
        let tree = format!(
            r#"(module (origin-tree "tree" "{}") (package "p" "x86_64-linux" (phase-derivation "tool" "self" (list (seed-input "tool" "tree")) (list (ordinary-output "out")) (list (build-phase "x" (list "x") (list) (list "tool") (list "out"))))) (root "p" "out"))"#,
            "b".repeat(64)
        );
        assert!(matches!(
            evaluate(&tree).unwrap().derivations[0].inputs["tool"],
            Input::SeedTree { .. }
        ));
    }

    #[test]
    fn empty_lists_in_phase_positions_are_errors_not_panics() {
        // Positions: installs, configure options, generated files, generated
        // content parts, derived environments and their paths, operations.
        for bad in [
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list (list))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list (list))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list (list))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list (generated-file-compose "f" (list (list))))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list) (list (list))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list) (list (derived-environment "X" "{}" (list (list))))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list) (list) (list (list))))"#,
            r#"(list (list))"#,
        ] {
            assert!(evaluate(&module(bad)).is_err(), "accepted {bad}");
        }
        for bad in [
            r#"(module (origin "tool" "{h}") (package "p" "x86_64-linux" (list)) (root "p" "out"))"#,
            r#"(module (list) (root "p" "out"))"#,
            r#"(module (origin "tool" "{h}") (package "p" "x86_64-linux" (derivation "tool" "self" (list) (list (list)) (list (seed-input "tool" "tool")) (list (ordinary-output "out")))) (root "p" "out"))"#,
            r#"(module (origin "tool" "{h}") (package "p" "x86_64-linux" (derivation "tool" "self" (list) (list) (list (list)) (list (ordinary-output "out")))) (root "p" "out"))"#,
            r#"(module (origin "tool" "{h}") (package "p" "x86_64-linux" (derivation "tool" "self" (list) (list) (list (seed-input "tool" "tool")) (list (list)))) (root "p" "out"))"#,
        ] {
            let bad = bad.replace("{h}", &"a".repeat(64));
            assert!(evaluate(&bad).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn git_sources_are_tree_seeds_with_an_https_url_and_a_commit() {
        let h = "a".repeat(64);
        let c = "b".repeat(40);
        let module = |url: &str| {
            format!(
                r#"(module (declarations (git-source "src" "{h}" "{url}" "{c}")) (package "p" "x86_64-linux" (phase-derivation "tool" "self" (list (seed-input "tool" "src")) (list (ordinary-output "out")) (list (build-phase "x" (list "x") (list) (list "tool") (list "out"))))) (root "p" "out"))"#
            )
        };
        let plan = evaluate(&module("https://example.org/r.git")).unwrap();
        let source = &plan.sources["src"];
        assert_eq!(source.git.as_ref().unwrap().commit, c);
        assert!(source.urls.is_empty());
        assert!(matches!(
            plan.derivations[0].inputs["tool"],
            ruix_common::Input::SeedTree { .. }
        ));
        assert!(evaluate(&module("file:///etc")).is_err());
        assert!(evaluate(&module("http://example.org/r.git")).is_err());
    }

    #[test]
    fn derived_environment_placeholders_are_checked_at_evaluation() {
        let phase = |format: &str| {
            format!(
                r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list) (list (derived-environment "X" "{format}" (list (input-reference "tool" "a") (input-reference "tool" "b"))))))"#
            )
        };
        for good in ["{}:{}", "{1}{0}", "${HOME}{}{}"] {
            assert!(evaluate(&module(&phase(good))).is_ok(), "rejected {good}");
        }
        for bad in ["{}", "{}{}{}", "{0}{}", "{0}", "{2}{1}{0}"] {
            assert!(evaluate(&module(&phase(bad))).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn generic_build_operations_are_ordered_and_host_independent() {
        let phase = r#"(list (build-phase "ops" (list "true") (list) (list "tool") (list "out") (list) (list) (list) (list) (list) (list (mkdir "tmp/tools") (copy-tree "tool" "tree" "tmp/source" "writable") (symlink "../source" "tmp/tools/src") (applet-symlinks "tool" "tmp/tools") (replace-one "tool" "tmp/source/Makefile" "/bin/pwd" "pwd"))))"#;
        let first = evaluate(&module(phase)).unwrap();
        unsafe { std::env::set_var("RUIX_TEST_IR_HOST", "changed") };
        let second = evaluate(&module(phase)).unwrap();
        unsafe { std::env::remove_var("RUIX_TEST_IR_HOST") };
        let canonical = ruix_common::canonical_json(&first).unwrap();
        assert_eq!(canonical, ruix_common::canonical_json(&second).unwrap());
        let canonical = String::from_utf8(canonical).unwrap();
        assert!(
            canonical.find("\"op\":\"mkdir\"").unwrap()
                < canonical.find("\"op\":\"copy-tree\"").unwrap()
        );
        for bad in [
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list) (list) (list (mkdir "../escape"))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list) (list) (list (applet-symlinks "missing" "tools"))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list) (list) (list (copy-tree "tool" "tree" "src" (current-time)))))"#,
        ] {
            assert!(evaluate(&module(bad)).is_err());
        }
    }

    #[test]
    fn declared_file_copy_and_composed_content_are_host_independent() {
        let phase = r#"(list (build-phase "stage" (list "true") (list) (list "tool") (list "out") (list) (list) (list) (list (generated-file-compose "config.toml" (list (content-literal "directory = ") (input-reference "tool" "vendor") (content-literal "\n")))) (list) (list (declared-file-copy "tool" "busybox.config" "build/.config" "0644"))))"#;
        let first = evaluate(&module(phase)).unwrap();
        unsafe { std::env::set_var("RUIX_TEST_IR_HOST", "different") };
        let second = evaluate(&module(phase)).unwrap();
        unsafe { std::env::remove_var("RUIX_TEST_IR_HOST") };
        let canonical = ruix_common::canonical_json(&first).unwrap();
        assert_eq!(canonical, ruix_common::canonical_json(&second).unwrap());
        let p = &first.derivations[0].phases[0];
        assert!(matches!(
            p.operations[0],
            BuildOperation::CopyFile {
                mode: Some(0o644),
                ..
            }
        ));
        assert!(matches!(
            p.generated_files[0].content_parts[1],
            GeneratedFilePart::InputPath { .. }
        ));

        for bad in [
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list (generated-file-compose "x" (list (current-time))))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list (generated-file-compose "x" (list (input-reference "missing" "path"))))))"#,
            r#"(list (build-phase "x" (list "x") (list) (list "tool") (list "out") (list) (list) (list) (list) (list) (list (declared-file-copy "missing" "x" "y" "0644"))))"#,
        ] {
            assert!(evaluate(&module(bad)).is_err(), "accepted {bad}");
        }
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;
    use std::path::PathBuf;
    const SYS: &str = "x86_64-unknown-linux-gnu";
    const HASH: &str = "f4fdda675de90ab034fd3467ef43cddff61b3d372f8e0e5c2d25d145f224226f";
    fn write(dir: &Path, rel: &str, text: &str) -> PathBuf {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
    fn err(source: &str) -> String {
        evaluate(source).unwrap_err().to_string()
    }

    #[test]
    fn functions_lets_and_conditionals_lower_to_the_same_ir_as_literals() {
        let literal = format!(
            r#"(module (source "s" "{HASH}" "https://example.org/s.tar.gz" "source") (unpack "s-tree" "{SYS}" "s" "tar.gz") (root "s-tree" "out"))"#
        );
        let functional = format!(
            r#"(define sys "{SYS}")
               (define (tarball name) (string-append "https://example.org/" name ".tar.gz"))
               (define (unpacked name)
                 (let* ((tree (string-append name "-tree")) (fmt (if (= 1 1) "tar.gz" "tar")))
                   (declarations (source name "{HASH}" (tarball name) "source")
                                 (unpack tree sys name fmt))))
               (module (unpacked "s") (unpacked "s") (root "s-tree" "out"))"#
        );
        let a = evaluate(&literal).unwrap();
        let b = evaluate(&functional).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.ir_version, 5);
        assert_eq!(a.sources["s"].urls, ["https://example.org/s.tar.gz"]);
        assert!(a.derivations[0].is_builtin());
    }

    #[test]
    fn stateful_primitives_and_unsupported_forms_are_rejected_statically() {
        for (source, expected) in [
            (
                r#"(module (open-input-file "/etc/passwd"))"#,
                "unbound or unsupported identifier open-input-file",
            ),
            (
                r#"(module (eval (list)))"#,
                "unbound or unsupported identifier eval",
            ),
            (
                r#"(define x 1) (set! x 2) (module)"#,
                "only imports and definitions",
            ),
            (
                r#"(define (f) (set! x 2)) (module)"#,
                "unsupported form set!",
            ),
            (
                r#"(define (f) (quote x)) (module)"#,
                "unsupported form quote",
            ),
            (r#"(define list 1) (module)"#, "cannot redefine list"),
            (r#"(define origin 1) (module)"#, "core definition origin"),
            (r#"(define (f x x) x) (module)"#, "duplicate parameter"),
            (
                r#"(define (f) (g)) (module)"#,
                "unbound or unsupported identifier g",
            ),
            (
                r#"(module) (module)"#,
                "only imports and definitions may precede",
            ),
            (
                r#"(import "x.scm") (module)"#,
                "imports require a module file path",
            ),
        ] {
            let e = err(source);
            assert!(e.contains(expected), "{source}: {e}");
        }
    }

    #[test]
    fn imports_resolve_relative_to_the_importing_file_once_each() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "lib/base.scm",
            &format!(r#"(define base-system "{SYS}")"#),
        );
        write(
            dir.path(),
            "lib/chain.scm",
            &format!(
                r#"(import "base.scm")
                   (define chain (declarations (source "s" "{HASH}" (list "https://a.example/s.tgz" "https://b.example/s.tgz") "source")
                                               (unpack "s-tree" base-system "s" "tar.gz")))"#
            ),
        );
        write(
            dir.path(),
            "lib/other.scm",
            r#"(import "base.scm") (define other-system base-system)"#,
        );
        let entry = write(
            dir.path(),
            "chains/top.scm",
            r#"(import "../lib/chain.scm") (import "../lib/other.scm") (module chain (root "s-tree" "out"))"#,
        );
        let plan = evaluate_file(&entry).unwrap();
        assert_eq!(plan.sources["s"].urls.len(), 2);
        // Both libraries import base.scm; it is evaluated once, so its
        // definition does not collide with itself.
        assert_eq!(plan.derivations.len(), 1);
    }

    #[test]
    fn channel_imports_read_another_channels_recipes() {
        let upstream = tempfile::tempdir().unwrap();
        write(
            upstream.path(),
            "scheme/lib/base.scm",
            &format!(r#"(include-text greeting "text/greeting.txt") (define base-system "{SYS}")"#),
        );
        write(upstream.path(), "scheme/lib/text/greeting.txt", "hello\n");
        let tree = upstream.path().to_path_buf();
        crate::set_channel_resolver(move |name| match name {
            "upstream" => Ok(tree.clone()),
            other => Err(format!("no channel named {other}")),
        });
        let dir = tempfile::tempdir().unwrap();
        let entry = write(
            dir.path(),
            "chains/top.scm",
            &format!(
                r#"(import "channel:upstream/scheme/lib/base.scm")
                   (include-text again "channel:upstream/scheme/lib/text/greeting.txt")
                   (module (declarations (source "s" "{HASH}" (list "https://a.example/s.tgz") "source")
                                         (unpack (string-append "s-" (if (equal? greeting again) "same" "differ")) base-system "s" "tar.gz"))
                           (root "s-same" "out"))"#
            ),
        );
        let plan = evaluate_file(&entry).unwrap();
        assert_eq!(plan.derivations[0].name, "s-same");
        for (bad, reason) in [
            (
                "channel:missing/scheme/lib/base.scm",
                "no channel named missing",
            ),
            ("channel:upstream/../x.scm", "must stay inside the channel"),
            ("channel:upstream.scm", "expected channel:<name>/<path>"),
        ] {
            let top = write(
                dir.path(),
                "chains/bad.scm",
                &format!(r#"(import "{bad}") (module)"#),
            );
            let e = evaluate_file(&top).unwrap_err().to_string();
            assert!(e.contains(reason), "{bad}: {e}");
        }
    }

    #[test]
    fn import_cycles_collisions_and_library_expressions_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.scm", r#"(import "b.scm") (define a 1)"#);
        write(dir.path(), "b.scm", r#"(import "a.scm") (define b 1)"#);
        let e = evaluate_file(&write(
            dir.path(),
            "top.scm",
            r#"(import "a.scm") (module)"#,
        ))
        .unwrap_err();
        assert!(e.to_string().contains("import cycle"), "{e}");

        write(dir.path(), "c.scm", r#"(define same 1)"#);
        write(dir.path(), "d.scm", r#"(define same 2)"#);
        let e = evaluate_file(&write(
            dir.path(),
            "top2.scm",
            r#"(import "c.scm") (import "d.scm") (module)"#,
        ))
        .unwrap_err();
        assert!(e.to_string().contains("same is already defined"), "{e}");

        write(dir.path(), "e.scm", r#"(define e 1) (list e)"#);
        let e = evaluate_file(&write(
            dir.path(),
            "top3.scm",
            r#"(import "e.scm") (module)"#,
        ))
        .unwrap_err();
        assert!(
            e.to_string().contains("only imports and definitions"),
            "{e}"
        );

        let e = evaluate_file(&write(
            dir.path(),
            "top4.scm",
            r#"(import "/etc/x.scm") (module)"#,
        ))
        .unwrap_err();
        assert!(e.to_string().contains("relative .scm path"), "{e}");
    }

    #[test]
    fn include_text_binds_file_contents_relative_to_the_including_file() {
        let dir = tempfile::tempdir().unwrap();
        let script = "set -ex\necho \"quoted\" \\\n  ${PREFIX}\n\ttab\n";
        write(dir.path(), "lib/scripts/build.kaem", script);
        write(
            dir.path(),
            "lib/pkg.scm",
            &format!(
                r#"(include-text build-script "scripts/build.kaem")
                   (define pkg
                     (package "p" "{SYS}"
                       (phase-derivation "seed" "self" (list (seed-input "seed" "s")) (list (ordinary-output "out"))
                         (list (build-phase "run" (list "x") (list) (list) (list "out") (list)
                                            (configure-options) (working-directory "@build")
                                            (list (generated-file "build.kaem" build-script)))))))"#
            ),
        );
        let entry = write(
            dir.path(),
            "chains/top.scm",
            &format!(
                r#"(import "../lib/pkg.scm") (module (origin "s" "{HASH}") pkg (root "p" "out"))"#
            ),
        );
        let plan = evaluate_file(&entry).unwrap();
        let file = &plan.derivations[0].phases[0].generated_files[0];
        assert_eq!(file.contents, script);
        // The text is part of the derivation, so changing it changes identity.
        let before = plan.derivations[0].id().unwrap();
        write(dir.path(), "lib/scripts/build.kaem", "changed\n");
        let after = evaluate_file(&entry).unwrap().derivations[0].id().unwrap();
        assert_ne!(before, after);
    }

    #[test]
    fn include_text_misuse_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "bin.dat", "\u{0}ok");
        std::fs::write(dir.path().join("bad.dat"), [0xff, 0xfe]).unwrap();
        std::fs::create_dir(dir.path().join("subdir")).unwrap();
        for (source, expected) in [
            (r#"(include-text t "missing.txt") (module)"#, "missing.txt"),
            (
                r#"(include-text t "/etc/passwd") (module)"#,
                "expected a relative path",
            ),
            (r#"(include-text t "bad.dat") (module)"#, "not UTF-8"),
            (
                r#"(include-text t "subdir") (module)"#,
                "not a regular file",
            ),
            (
                r#"(include-text "t" "bin.dat") (module)"#,
                "include-text takes a name",
            ),
            (r#"(include-text t) (module)"#, "include-text takes a name"),
            (
                r#"(define (f) (include-text t "bin.dat")) (module)"#,
                "only allowed at the top level",
            ),
            (
                r#"(define t 1) (include-text t "bin.dat") (module)"#,
                "duplicate",
            ),
        ] {
            let e = evaluate_file(&write(dir.path(), "top.scm", source))
                .unwrap_err()
                .to_string();
            assert!(e.contains(expected), "{source}: {e}");
        }
        let e = err(r#"(include-text t "x.txt") (module)"#);
        assert!(e.contains("requires a module file path"), "{e}");
    }

    #[test]
    fn conflicting_duplicates_fail_but_unrooted_library_packages_are_validated_and_dropped() {
        let e = err(&format!(
            r#"(module (source "s" "{HASH}" "https://a.example/s" "source") (source "s" "{HASH}" "https://b.example/s" "source") (unpack "t" "{SYS}" "s" "tar"))"#
        ));
        assert!(e.contains("duplicate origin: s"), "{e}");
        // An unrooted package is still lowered (and must be valid)...
        let e = err(&format!(
            r#"(module (source "s" "{HASH}" "https://a.example/s" "source") (unpack "t" "{SYS}" "s" "tar") (unpack "u" "{SYS}" "missing" "tar") (root "t" "out"))"#
        ));
        assert!(e.contains("missing origin"), "{e}");
        // ...but only the roots' closure, and its sources, enter the plan.
        let plan = evaluate(&format!(
            r#"(module (source "s" "{HASH}" "https://a.example/s" "source") (source "v" "{HASH}" "https://a.example/v" "binary") (unpack "t" "{SYS}" "s" "tar") (unpack "u" "{SYS}" "v" "tar") (root "t" "out"))"#
        ))
        .unwrap();
        assert_eq!(plan.derivations.len(), 1);
        assert_eq!(plan.sources.keys().collect::<Vec<_>>(), ["s"]);
    }

    #[test]
    fn builtin_unpack_validation() {
        let e = err(&format!(
            r#"(module (source "s" "{HASH}" "https://a.example/s" "source") (unpack "t" "{SYS}" "s" "zip") (root "t" "out"))"#
        ));
        assert!(e.contains("tar|tar.gz|tar.xz"), "{e}");
        let e = err(&format!(
            r#"(module (source "s" "{HASH}" "ftp://a.example/s" "source") (unpack "t" "{SYS}" "s" "tar") (root "t" "out"))"#
        ));
        assert!(e.contains("invalid URL"), "{e}");
    }
}

/// Check a library file (imports and definitions only) and run it, so
/// libraries no entry module imports yet are still validated.
pub fn check_library(path: &Path) -> Result<()> {
    let text =
        std::fs::read_to_string(path).map_err(|e| Error(format!("{}: {e}", path.display())))?;
    let core = language::core_names(CORE)?;
    let files = language::load(Some(path), &text, FileKind::Library, &core)
        .map_err(|e| Error(format!("{}: {e}", path.display())))?;
    let mut engine = Engine::new_sandboxed();
    engine
        .run(CORE)
        .map_err(|e| Error(format!("core contracts: {e}")))?;
    for file in files {
        define_texts(&mut engine, &file.texts);
        engine
            .run(file.source)
            .map_err(|e| Error(format!("{}: Steel evaluation: {e}", path.display())))?;
    }
    Ok(())
}

/// Recipe hygiene for Phase 7: packages are referenced by name, so source
/// text must not embed store paths or raw derivation IDs. Returns findings.
pub fn lint_recipe_text(text: &str) -> Vec<String> {
    let mut findings = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let code = line.split(';').next().unwrap_or("");
        if code.contains("/ruix/store/") {
            findings.push(format!("line {}: literal /ruix/store path", n + 1));
        }
        if code.contains("(derivation-input") {
            findings.push(format!("line {}: raw derivation-input ID", n + 1));
        }
    }
    findings
}
