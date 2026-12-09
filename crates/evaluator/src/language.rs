//! The pure Steel recipe language (IR v5 front end).
//!
//! Recipes may use definitions, functions, `let` forms, conditionals and a
//! curated set of pure list/string/number primitives, plus the declaration
//! constructors in `scheme/core/records.scm`. Every identifier must resolve
//! lexically to a local binding, a definition from this file or an imported
//! library, a core constructor, or the pure prelude below. Steel's sandboxed
//! engine still exposes stateful primitives (`open-input-file`, `eval`, ...);
//! the static check keeps them unreachable rather than trusting the engine.
//!
//! Files are either libraries (imports and definitions only) or entry modules
//! (imports, definitions, then one final `module` or `system` expression).
//! `(import "relative/path.scm")` forms must come first; they are resolved by
//! the Rust loader relative to the importing file and evaluated once each, in
//! dependency order, before the importing file. Import cycles are errors.
//!
//! `(include-text name "relative/path")` is a top-level definition whose value
//! is the UTF-8 text of a file next to the recipe (a build script or patch).
//! The loader reads it before evaluation, so recipes stay pure; the text
//! enters derivation identity only where a recipe embeds it.
use crate::{Error, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Component, Path, PathBuf},
};
use steel::parser::{ast::ExprKind, parser::Parser, tokens::TokenType};

/// Pure, deterministic Steel primitives available to recipes.
pub const PRELUDE: &[&str] = &[
    "list",
    "cons",
    "car",
    "cdr",
    "cadr",
    "caddr",
    "append",
    "map",
    "filter",
    "foldl",
    "foldr",
    "length",
    "null?",
    "pair?",
    "list?",
    "string?",
    "number?",
    "integer?",
    "boolean?",
    "string-append",
    "string=?",
    "equal?",
    "not",
    "+",
    "-",
    "*",
    "=",
    "<",
    ">",
    "<=",
    ">=",
    "number->string",
    "apply",
    "error",
    "reverse",
    "list-ref",
    "assoc",
    "member",
    "string-join",
    "string-length",
    "substring",
    "string-contains?",
    "first",
    "rest",
    "last",
    "empty?",
    "flatten",
    "range",
];
const MAX_DEPTH: usize = 256;
const MAX_FILE: usize = 1024 * 1024;
const MAX_FILES: usize = 512;

/// What a parsed file is allowed to contain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKind {
    Library,
    /// An entry file whose last form is a call to the named constructor.
    Entry(&'static str),
}

/// One checked file ready for evaluation.
#[derive(Debug)]
pub struct LoadedFile {
    pub path: Option<PathBuf>,
    pub source: String,
    /// `include-text` bindings: name and file contents, defined before the
    /// file's source runs.
    pub texts: Vec<(String, String)>,
}

/// Head name of a list form, including the parser's keyword tokens.
fn head(expr: &ExprKind) -> Option<String> {
    let ExprKind::Atom(a) = expr else {
        return None;
    };
    Some(match &a.syn.ty {
        TokenType::Identifier(s) => s.to_string(),
        TokenType::Define => "define".into(),
        TokenType::If => "if".into(),
        TokenType::Let => "let".into(),
        TokenType::Lambda => "lambda".into(),
        TokenType::Begin => "begin".into(),
        TokenType::Quote => "quote".into(),
        TokenType::Set => "set!".into(),
        TokenType::Require => "require".into(),
        TokenType::DefineSyntax => "define-syntax".into(),
        TokenType::SyntaxRules => "syntax-rules".into(),
        TokenType::Return => "return!".into(),
        _ => return None,
    })
}
fn identifier(expr: &ExprKind) -> Option<String> {
    expr.atom_identifier().map(|s| s.to_string())
}
fn list_args(expr: &ExprKind) -> Option<(&[ExprKind], bool)> {
    match expr {
        ExprKind::List(l) => Some((&l.args[..], l.improper)),
        _ => None,
    }
}
const SPECIAL: &[&str] = &[
    "define",
    "lambda",
    "let",
    "let*",
    "letrec",
    "if",
    "cond",
    "when",
    "unless",
    "and",
    "or",
    "begin",
    "else",
    "import",
    "include-text",
];

/// Lexical scope check. `globals` holds every top-level name visible to the
/// file; `locals` the enclosing bindings.
struct Checker<'a> {
    globals: &'a BTreeSet<String>,
}
impl Checker<'_> {
    fn bound(&self, name: &str, locals: &[BTreeSet<String>]) -> bool {
        locals.iter().any(|s| s.contains(name))
            || self.globals.contains(name)
            || PRELUDE.contains(&name)
    }
    fn expr(&self, e: &ExprKind, locals: &mut Vec<BTreeSet<String>>, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(Error(format!("expression nesting exceeds {MAX_DEPTH}")));
        }
        match e {
            ExprKind::Atom(a) => match &a.syn.ty {
                TokenType::StringLiteral(_)
                | TokenType::Number(_)
                | TokenType::BooleanLiteral(_) => Ok(()),
                TokenType::Identifier(s) => {
                    let s = s.to_string();
                    if SPECIAL.contains(&s.as_str()) {
                        return Err(Error(format!("misplaced keyword {s}")));
                    }
                    if self.bound(&s, locals) {
                        Ok(())
                    } else {
                        Err(Error(format!("unbound or unsupported identifier {s}")))
                    }
                }
                other => Err(Error(format!("unsupported token {other:?}"))),
            },
            ExprKind::List(l) => {
                if l.improper {
                    return Err(Error(
                        "improper lists are only allowed as parameters".into(),
                    ));
                }
                let Some(first) = l.args.first() else {
                    return Err(Error("empty application".into()));
                };
                let args = &l.args[1..];
                match head(first).as_deref() {
                    Some("define") => self.body_define(args, locals, depth),
                    Some("lambda") => {
                        let (params, rest) = args
                            .split_first()
                            .ok_or_else(|| Error("lambda needs parameters".into()))?;
                        let scope = self.params(params)?;
                        self.body(rest, scope, locals, depth)
                    }
                    Some(kind @ ("let" | "let*" | "letrec")) => {
                        self.let_form(kind, args, locals, depth)
                    }
                    Some("if") => {
                        if args.len() != 2 && args.len() != 3 {
                            return Err(Error("if takes a test and one or two branches".into()));
                        }
                        args.iter()
                            .try_for_each(|x| self.expr(x, locals, depth + 1))
                    }
                    Some("cond") => {
                        for (i, clause) in args.iter().enumerate() {
                            let (parts, improper) = list_args(clause)
                                .ok_or_else(|| Error("cond clauses must be lists".into()))?;
                            if improper || parts.is_empty() {
                                return Err(Error("malformed cond clause".into()));
                            }
                            let body = if identifier(&parts[0]).as_deref() == Some("else") {
                                if i + 1 != args.len() {
                                    return Err(Error("else must be the last cond clause".into()));
                                }
                                &parts[1..]
                            } else {
                                parts
                            };
                            body.iter()
                                .try_for_each(|x| self.expr(x, locals, depth + 1))?;
                        }
                        Ok(())
                    }
                    Some("when" | "unless" | "and" | "or" | "begin") => args
                        .iter()
                        .try_for_each(|x| self.expr(x, locals, depth + 1)),
                    Some(form @ ("import" | "include-text")) => Err(Error(format!(
                        "{form} is only allowed at the top level of a file"
                    ))),
                    Some(name) if !SPECIAL.contains(&name) && identifier(first).is_none() => {
                        Err(Error(format!("unsupported form {name}")))
                    }
                    _ => l
                        .args
                        .iter()
                        .try_for_each(|x| self.expr(x, locals, depth + 1)),
                }
            }
            _ => Err(Error("unsupported expression form".into())),
        }
    }
    fn params(&self, params: &ExprKind) -> Result<BTreeSet<String>> {
        let mut scope = BTreeSet::new();
        let names: Vec<&ExprKind> = match params {
            ExprKind::List(l) => l.args.iter().collect(),
            single => vec![single],
        };
        for p in names {
            let name =
                identifier(p).ok_or_else(|| Error("parameters must be identifiers".into()))?;
            if SPECIAL.contains(&name.as_str()) || !scope.insert(name.clone()) {
                return Err(Error(format!("invalid or duplicate parameter {name}")));
            }
        }
        Ok(scope)
    }
    /// A body: optional internal definitions, then at least one expression.
    fn body(
        &self,
        body: &[ExprKind],
        mut scope: BTreeSet<String>,
        locals: &mut Vec<BTreeSet<String>>,
        depth: usize,
    ) -> Result<()> {
        if body.is_empty() {
            return Err(Error("empty body".into()));
        }
        // Internal definitions are visible to the whole body (letrec*).
        for form in body {
            if let Some((parts, _)) = list_args(form)
                && parts.first().and_then(head).as_deref() == Some("define")
            {
                scope.insert(defined_name(&parts[1..])?);
            }
        }
        locals.push(scope);
        let result = body
            .iter()
            .try_for_each(|x| self.expr(x, locals, depth + 1));
        locals.pop();
        result
    }
    fn body_define(
        &self,
        args: &[ExprKind],
        locals: &mut Vec<BTreeSet<String>>,
        depth: usize,
    ) -> Result<()> {
        if args.len() < 2 {
            return Err(Error("define needs a name and a value".into()));
        }
        match &args[0] {
            ExprKind::List(_) => {
                let (sig, _) = list_args(&args[0]).unwrap();
                let params = &sig[1..];
                let mut scope = BTreeSet::new();
                for p in params {
                    let name = identifier(p)
                        .ok_or_else(|| Error("parameters must be identifiers".into()))?;
                    if SPECIAL.contains(&name.as_str()) || !scope.insert(name.clone()) {
                        return Err(Error(format!("invalid or duplicate parameter {name}")));
                    }
                }
                self.body(&args[1..], scope, locals, depth)
            }
            _ => {
                if args.len() != 2 {
                    return Err(Error(
                        "define of a value takes exactly one expression".into(),
                    ));
                }
                self.expr(&args[1], locals, depth + 1)
            }
        }
    }
    fn let_form(
        &self,
        kind: &str,
        args: &[ExprKind],
        locals: &mut Vec<BTreeSet<String>>,
        depth: usize,
    ) -> Result<()> {
        let (mut args, named) = match args.first().and_then(identifier) {
            Some(name) if kind == "let" => (&args[1..], Some(name)),
            _ => (args, None),
        };
        let (bindings, body) = args
            .split_first()
            .ok_or_else(|| Error(format!("{kind} needs bindings")))?;
        args = body;
        let (pairs, improper) =
            list_args(bindings).ok_or_else(|| Error(format!("{kind} bindings must be a list")))?;
        if improper {
            return Err(Error(format!("{kind} bindings must be a proper list")));
        }
        let mut scope = BTreeSet::new();
        let mut names = Vec::new();
        for pair in pairs {
            let (parts, improper) = list_args(pair)
                .filter(|(p, i)| p.len() == 2 && !i)
                .ok_or_else(|| Error(format!("{kind} bindings are (name value) pairs")))?;
            let _ = improper;
            let name = identifier(&parts[0])
                .ok_or_else(|| Error(format!("{kind} binding names must be identifiers")))?;
            if SPECIAL.contains(&name.as_str()) || !scope.insert(name.clone()) {
                return Err(Error(format!("invalid or duplicate binding {name}")));
            }
            names.push((name, &parts[1]));
        }
        match kind {
            "let" => {
                for (_, value) in &names {
                    self.expr(value, locals, depth + 1)?;
                }
            }
            _ => {
                // let* sees earlier bindings; letrec sees all of them.
                let mut visible = if kind == "letrec" {
                    scope.clone()
                } else {
                    BTreeSet::new()
                };
                for (name, value) in &names {
                    locals.push(visible.clone());
                    let r = self.expr(value, locals, depth + 1);
                    locals.pop();
                    r?;
                    visible.insert(name.clone());
                }
            }
        }
        if let Some(name) = named {
            scope.insert(name);
        }
        self.body(args, scope, locals, depth)
    }
}
fn defined_name(args: &[ExprKind]) -> Result<String> {
    let target = args
        .first()
        .ok_or_else(|| Error("define needs a name".into()))?;
    let name = match target {
        ExprKind::List(l) => l.args.first().and_then(identifier),
        other => identifier(other),
    }
    .ok_or_else(|| Error("define needs an identifier name".into()))?;
    if SPECIAL.contains(&name.as_str()) || PRELUDE.contains(&name.as_str()) {
        return Err(Error(format!("cannot redefine {name}")));
    }
    Ok(name)
}

/// The import paths and defined names of one file, after checking its shape.
struct Shape {
    imports: Vec<String>,
    defines: Vec<String>,
    /// `include-text` name and relative path, in file order.
    texts: Vec<(String, String)>,
}
fn parse(source: &str) -> Result<Vec<ExprKind>> {
    if source.len() > MAX_FILE {
        return Err(Error("module exceeds 1 MiB".into()));
    }
    Parser::parse_without_lowering(source).map_err(|e| Error(format!("Steel syntax: {e}")))
}
fn shape(forms: &[ExprKind], kind: FileKind) -> Result<Shape> {
    let mut imports = Vec::new();
    let mut defines = Vec::new();
    let mut texts = Vec::new();
    let mut seen_other = false;
    for (i, form) in forms.iter().enumerate() {
        let parts = list_args(form).map(|(p, _)| p);
        let name = parts.and_then(|p| p.first()).and_then(head);
        match name.as_deref() {
            Some("import") => {
                if seen_other {
                    return Err(Error("imports must precede every other form".into()));
                }
                let p = parts.unwrap();
                let path = match p {
                    [_, ExprKind::Atom(a)] => match &a.syn.ty {
                        TokenType::StringLiteral(s) => s.to_string(),
                        _ => return Err(Error("import takes one string path".into())),
                    },
                    _ => return Err(Error("import takes one string path".into())),
                };
                imports.push(path);
            }
            Some("define") => {
                seen_other = true;
                defines.push(defined_name(&parts.unwrap()[1..])?);
            }
            Some("include-text") => {
                seen_other = true;
                let (name, path) = match parts.unwrap() {
                    [_, name, ExprKind::Atom(a)] => match (identifier(name), &a.syn.ty) {
                        (Some(name), TokenType::StringLiteral(s)) => (name, s.to_string()),
                        _ => return Err(Error(INCLUDE_USAGE.into())),
                    },
                    _ => return Err(Error(INCLUDE_USAGE.into())),
                };
                defines.push(name.clone());
                texts.push((name, path));
            }
            _ => {
                seen_other = true;
                match kind {
                    FileKind::Entry(entry) if i + 1 == forms.len() => {
                        if name.as_deref() != Some(entry) {
                            return Err(Error(format!("top-level expression must be {entry}")));
                        }
                    }
                    FileKind::Entry(entry) => {
                        return Err(Error(format!(
                            "only imports and definitions may precede the final {entry} expression"
                        )));
                    }
                    FileKind::Library => {
                        return Err(Error(
                            "libraries may contain only imports and definitions".into(),
                        ));
                    }
                }
            }
        }
    }
    if let FileKind::Entry(entry) = kind
        && !forms
            .last()
            .and_then(list_args)
            .and_then(|(p, _)| p.first())
            .and_then(head)
            .is_some_and(|h| h == entry)
    {
        return Err(Error(format!("top-level expression must be {entry}")));
    }
    Ok(Shape {
        imports,
        defines,
        texts,
    })
}
const INCLUDE_USAGE: &str = "include-text takes a name and one string path";

/// Read one `include-text` file relative to the including file.
fn read_text(base: &Path, relative: &str) -> Result<String> {
    if relative.is_empty() || relative.starts_with('/') || relative.contains('\0') {
        return Err(Error(format!(
            "include-text {relative}: expected a relative path"
        )));
    }
    let target = join_path(base, relative, "include-text")?;
    let meta = std::fs::metadata(&target)
        .map_err(|e| Error(format!("include-text {}: {e}", target.display())))?;
    if !meta.is_file() {
        return Err(Error(format!(
            "include-text {}: not a regular file",
            target.display()
        )));
    }
    if meta.len() > MAX_FILE as u64 {
        return Err(Error(format!(
            "include-text {}: exceeds 1 MiB",
            target.display()
        )));
    }
    let bytes = std::fs::read(&target)
        .map_err(|e| Error(format!("include-text {}: {e}", target.display())))?;
    String::from_utf8(bytes)
        .map_err(|_| Error(format!("include-text {}: not UTF-8 text", target.display())))
}

/// Lexically normalise `base/relative` without touching the filesystem.
fn join_import(base: &Path, relative: &str) -> Result<PathBuf> {
    if relative.is_empty()
        || relative.starts_with('/')
        || !relative.ends_with(".scm")
        || relative.contains('\0')
    {
        return Err(Error(format!(
            "import {relative}: expected a relative .scm path"
        )));
    }
    join_path(base, relative, "import")
}

/// Resolves the `channel:<name>/<path>` form of `import` and
/// `include-text` to a channel's recipes (set by the CLI from its channel
/// set: a pull generation, a time-machine run, or `RUIX_CHANNEL_PATH`).
type ChannelResolver = Box<dyn Fn(&str) -> std::result::Result<PathBuf, String> + Send + Sync>;
static CHANNEL_RESOLVER: std::sync::OnceLock<ChannelResolver> = std::sync::OnceLock::new();

/// Install the resolver for `channel:` paths (once per process).
pub fn set_channel_resolver(
    resolver: impl Fn(&str) -> std::result::Result<PathBuf, String> + Send + Sync + 'static,
) {
    let _ = CHANNEL_RESOLVER.set(Box::new(resolver));
}

/// Lexically join a relative path (no absolute or prefix components). A
/// `channel:<name>/<path>` path is taken from that channel's recipes
/// instead, and may not leave them.
fn join_path(base: &Path, relative: &str, what: &str) -> Result<PathBuf> {
    if let Some(rest) = relative.strip_prefix("channel:") {
        let (name, inner) = rest
            .split_once('/')
            .ok_or_else(|| Error(format!("{what} {relative}: expected channel:<name>/<path>")))?;
        if inner.is_empty()
            || !Path::new(inner)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(Error(format!(
                "{what} {relative}: a channel path must stay inside the channel"
            )));
        }
        let resolver = CHANNEL_RESOLVER.get().ok_or_else(|| {
            Error(format!(
                "{what} {relative}: channel paths are not available here"
            ))
        })?;
        let tree = resolver(name).map_err(|e| Error(format!("{what} {relative}: {e}")))?;
        return Ok(tree.join(inner));
    }
    let mut out = base.to_path_buf();
    for c in Path::new(relative).components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::ParentDir => {
                if !out.pop() {
                    return Err(Error(format!(
                        "{what} {relative} escapes the filesystem root"
                    )));
                }
            }
            Component::CurDir => {}
            _ => return Err(Error(format!("{what} {relative}: unsupported path"))),
        }
    }
    Ok(out)
}

/// Load and check an entry file and its imports. Returns every file in
/// evaluation order (imports first, each once) with the entry last.
pub fn load(
    entry: Option<&Path>,
    source: &str,
    kind: FileKind,
    core_names: &BTreeSet<String>,
) -> Result<Vec<LoadedFile>> {
    struct Loader<'a> {
        core: &'a BTreeSet<String>,
        order: Vec<LoadedFile>,
        done: BTreeMap<PathBuf, BTreeSet<String>>,
        active: Vec<PathBuf>,
        // All files share one engine namespace, so a name may be defined once.
        defined: BTreeMap<String, String>,
    }
    impl Loader<'_> {
        /// Load one file; returns the names it (transitively) makes visible.
        fn file(
            &mut self,
            path: Option<&Path>,
            source: &str,
            kind: FileKind,
        ) -> Result<BTreeSet<String>> {
            let forms = parse(source)?;
            let shape = shape(&forms, kind)?;
            let mut visible: BTreeSet<String> = self.core.clone();
            for import in &shape.imports {
                let base = path
                    .and_then(Path::parent)
                    .ok_or_else(|| Error("imports require a module file path".into()))?;
                let target = join_import(base, import)?;
                let canonical = std::fs::canonicalize(&target)
                    .map_err(|e| Error(format!("import {}: {e}", target.display())))?;
                if self.active.contains(&canonical) {
                    return Err(Error(format!("import cycle at {}", canonical.display())));
                }
                let names = if let Some(names) = self.done.get(&canonical) {
                    names.clone()
                } else {
                    if self.done.len() >= MAX_FILES {
                        return Err(Error(format!("more than {MAX_FILES} imported files")));
                    }
                    let text = std::fs::read_to_string(&canonical)
                        .map_err(|e| Error(format!("import {}: {e}", canonical.display())))?;
                    self.active.push(canonical.clone());
                    let names = self
                        .file(Some(&canonical), &text, FileKind::Library)
                        .map_err(|e| Error(format!("{}: {e}", canonical.display())))?;
                    self.active.pop();
                    self.done.insert(canonical.clone(), names.clone());
                    names
                };
                visible.extend(names);
            }
            let mut own = BTreeSet::new();
            for name in &shape.defines {
                if self.core.contains(name) || !own.insert(name.clone()) {
                    return Err(Error(format!("duplicate or core definition {name}")));
                }
                let here = path.map_or("<module>".into(), |p| p.display().to_string());
                if let Some(other) = self.defined.insert(name.clone(), here) {
                    return Err(Error(format!("{name} is already defined in {other}")));
                }
            }
            visible.extend(own.iter().cloned());
            let checker = Checker { globals: &visible };
            for form in &forms {
                let parts = list_args(form).map(|(p, _)| p);
                match parts.and_then(|p| p.first()).and_then(head).as_deref() {
                    Some("import" | "include-text") => {}
                    Some("define") => {
                        let mut locals = Vec::new();
                        checker.body_define(&parts.unwrap()[1..], &mut locals, 0)?;
                    }
                    _ => checker.expr(form, &mut Vec::new(), 0)?,
                }
            }
            let mut texts = Vec::new();
            for (name, relative) in &shape.texts {
                let base = path
                    .and_then(Path::parent)
                    .ok_or_else(|| Error("include-text requires a module file path".into()))?;
                texts.push((name.clone(), read_text(base, relative)?));
            }
            self.order.push(LoadedFile {
                path: path.map(Path::to_path_buf),
                source: source.to_owned(),
                texts,
            });
            // A library exports its own definitions plus what it imported.
            visible.retain(|n| !self.core.contains(n));
            Ok(visible)
        }
    }
    let mut loader = Loader {
        core: core_names,
        order: Vec::new(),
        done: BTreeMap::new(),
        active: Vec::new(),
        defined: BTreeMap::new(),
    };
    let canonical = entry
        .map(std::fs::canonicalize)
        .transpose()
        .map_err(|e| Error(format!("{e}")))?;
    if let Some(c) = &canonical {
        loader.active.push(c.clone());
    }
    loader.file(canonical.as_deref(), source, kind)?;
    Ok(loader.order)
}

/// Top-level names defined by the core constructor library.
pub fn core_names(core: &str) -> Result<BTreeSet<String>> {
    let forms = parse(core)?;
    let mut names = BTreeSet::new();
    for form in &forms {
        if let Some((parts, _)) = list_args(form)
            && parts.first().and_then(head).as_deref() == Some("define")
        {
            let target = &parts[1];
            let name = match target {
                ExprKind::List(l) => l.args.first().and_then(identifier),
                other => identifier(other),
            }
            .ok_or_else(|| Error("core definition without a name".into()))?;
            names.insert(name);
        }
    }
    Ok(names)
}
