use super::*;
use ruix_common::{BuildPhase, BuilderRef, Output};
use std::{fs, os::unix::fs::symlink};

const BWRAP: &str = "/usr/bin/bwrap";

fn no_sandbox() -> OperationSandbox<'static> {
    OperationSandbox {
        bwrap: Path::new(BWRAP),
        mounts: &[],
    }
}

/// Report explicitly when the host cannot run the bubblewrap demonstration.
fn bwrap_available() -> bool {
    let ok = Path::new(BWRAP).exists()
        && Command::new(BWRAP)
            .args(["--unshare-user", "--ro-bind", "/", "/", "true"])
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("bubblewrap or unprivileged user namespaces unavailable; sandbox test not run");
    }
    ok
}

#[test]
fn staging_operations_copy_writable_symlink_and_guarded_rewrite() {
    use ruix_common::BuildOperation as Op;
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("input");
    let build = tmp.path().join("build");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(&build).unwrap();
    fs::write(input.join("Makefile"), "x /bin/pwd y").unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert("src".into(), input.clone());
    execute_operations(
        &[
            Op::Mkdir {
                path: "tools".into(),
            },
            Op::CopyTree {
                input: "src".into(),
                source: "Makefile".into(),
                path: "source/Makefile".into(),
                make_writable: true,
            },
            Op::ReplaceOne {
                input: "src".into(),
                path: "source/Makefile".into(),
                token: "/bin/pwd".into(),
                replacement: "pwd".into(),
            },
            Op::Symlink {
                target: "../source".into(),
                path: "tools/source".into(),
            },
            Op::Symlink {
                target: "@input:src/x".into(),
                path: "tools/input".into(),
            },
        ],
        &inputs,
        &BTreeMap::from([("src".to_string(), "/ruix/store/source".to_string())]),
        &build,
        &no_sandbox(),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(build.join("source/Makefile")).unwrap(),
        "x pwd y"
    );
    assert!(
        fs::symlink_metadata(build.join("tools/source"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_link(build.join("tools/input")).unwrap(),
        PathBuf::from("/ruix/store/source/x")
    );
}

#[test]
fn guarded_rewrite_fails_without_exactly_one_match() {
    use ruix_common::BuildOperation::ReplaceOne;
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("src");
    let build = tmp.path().join("build");
    fs::create_dir_all(&source).unwrap();
    fs::create_dir_all(&build).unwrap();
    fs::write(build.join("Makefile"), "/bin/pwd /bin/pwd").unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert("src".into(), source);
    let err = execute_operations(
        &[ReplaceOne {
            input: "src".into(),
            path: "Makefile".into(),
            token: "/bin/pwd".into(),
            replacement: "pwd".into(),
        }],
        &inputs,
        &BTreeMap::from([("src".to_string(), "/ruix/store/source".to_string())]),
        &build,
        &no_sandbox(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("exactly one"));
}

#[test]
fn staged_symlink_cannot_redirect_later_host_writes() {
    use ruix_common::BuildOperation as Op;
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("input");
    let build = tmp.path().join("build");
    let victim = tmp.path().join("victim");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(&build).unwrap();
    fs::write(input.join("config"), "payload").unwrap();
    fs::write(&victim, "original").unwrap();
    let inputs = BTreeMap::from([("cfg".to_string(), input)]);
    let paths = BTreeMap::from([("cfg".to_string(), "/ruix/store/cfg".to_string())]);
    for (link_path, write_path) in [("x", "x"), ("dir", "dir/x")] {
        let target = if link_path == "dir" {
            tmp.path().to_str().unwrap().to_owned()
        } else {
            victim.to_str().unwrap().to_owned()
        };
        let err = execute_operations(
            &[
                Op::Symlink {
                    target,
                    path: link_path.into(),
                },
                Op::CopyFile {
                    input: "cfg".into(),
                    source: "config".into(),
                    path: write_path.into(),
                    mode: Some(0o644),
                },
            ],
            &inputs,
            &paths,
            &build,
            &no_sandbox(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("symlink"), "{err}");
        fs::remove_file(build.join(link_path)).unwrap();
    }
    assert_eq!(fs::read_to_string(&victim).unwrap(), "original");
    assert!(!tmp.path().join("x").exists());
    // replace-one refuses a symlinked target as well.
    symlink(&victim, build.join("Makefile")).unwrap();
    let err = execute_operations(
        &[Op::ReplaceOne {
            input: "cfg".into(),
            path: "Makefile".into(),
            token: "original".into(),
            replacement: "changed".into(),
        }],
        &inputs,
        &paths,
        &build,
        &no_sandbox(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("not a regular file"), "{err}");
    assert_eq!(fs::read_to_string(&victim).unwrap(), "original");
}

#[test]
fn planted_symlinks_are_not_followed_by_host_file_helpers() {
    let tmp = tempfile::tempdir().unwrap();
    let tree = tmp.path().join("tree");
    let host = tmp.path().join("host");
    fs::create_dir_all(&tree).unwrap();
    fs::create_dir_all(&host).unwrap();
    fs::write(host.join("secret"), "secret").unwrap();
    // Phase log files and generated files.
    symlink(host.join("secret"), tree.join("build.stdout")).unwrap();
    assert!(safefs::create_file(&tree, "build.stdout", 0o644).is_err());
    assert!(safefs::write_file(&tree, "build.stdout", b"x").is_err());
    symlink(&host, tree.join("gen")).unwrap();
    assert!(safefs::write_file(&tree, "gen/file", b"x").is_err());
    assert!(!host.join("file").exists());
    assert_eq!(fs::read_to_string(host.join("secret")).unwrap(), "secret");
    // Failure log tails never read host files through planted links.
    assert!(safefs::read_tail(&tree, "build.stdout", 1024).is_err());
    assert!(safefs::list_dir(&tree, Some("gen")).is_err());
    // Install sources: links leaving the sandbox /tmp view are rejected,
    // in-tree absolute and relative links resolve inside the tree.
    fs::write(tree.join("real"), "ok").unwrap();
    symlink("/tmp/real", tree.join("abs")).unwrap();
    symlink("real", tree.join("rel")).unwrap();
    symlink(host.join("secret"), tree.join("escape")).unwrap();
    symlink("../host/secret", tree.join("climb")).unwrap();
    assert_eq!(
        safefs::resolve_in_tree(&tree, "abs", "/tmp").unwrap(),
        "real"
    );
    assert_eq!(
        safefs::resolve_in_tree(&tree, "rel", "/tmp").unwrap(),
        "real"
    );
    for bad in ["escape", "climb", "gen/secret"] {
        assert!(
            safefs::resolve_in_tree(&tree, bad, "/tmp").is_err(),
            "{bad}"
        );
    }
    // Install destinations: a symlink planted in the output is refused.
    let out = tmp.path().join("out");
    fs::create_dir_all(&out).unwrap();
    symlink(&host, out.join("bin")).unwrap();
    assert!(safefs::open_parent(&out, "bin/tool", true).is_err());
    // Nested symlinks in copied directories are recreated, not dereferenced.
    fs::create_dir_all(tree.join("d")).unwrap();
    symlink(host.join("secret"), tree.join("d/link")).unwrap();
    let (src, name) = safefs::open_parent(&tree, "d", false).unwrap();
    let (dst, dst_name) = safefs::open_parent(&out, "copied", true).unwrap();
    safefs::copy_at(
        &src,
        name,
        &dst,
        dst_name,
        safefs::CopyOptions {
            make_writable: false,
        },
    )
    .unwrap();
    assert!(
        fs::symlink_metadata(out.join("copied/link"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn applet_enumeration_runs_inside_the_sandbox() {
    use ruix_common::BuildOperation::AppletSymlinks;
    use std::os::unix::fs::PermissionsExt;
    if !bwrap_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let binary = tmp.path().join("busybox");
    let build = tmp.path().join("build");
    let marker = tmp.path().join("ran-on-host");
    fs::create_dir_all(&build).unwrap();
    fs::write(
        &binary,
        format!(
            "#!/bin/sh\necho x > {} 2>/dev/null\nprintf 'cp\\nchmod\\n'\n",
            marker.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    // The fake applet binary is a host shell script; give the sandbox the
    // host shell's runtime the way a recipe declares its loader mounts.
    let mut mounts = vec![ValidatedMount {
        source: "/usr".into(),
        destination: "/usr".into(),
    }];
    for dir in ["/bin", "/lib", "/lib64"] {
        if Path::new(dir).exists() {
            mounts.push(ValidatedMount {
                source: dir.into(),
                destination: dir.into(),
            });
        }
    }
    let inputs = BTreeMap::from([("busybox".to_string(), binary.clone())]);
    let paths = BTreeMap::from([("busybox".into(), "/ruix/store/busybox".into())]);
    execute_operations(
        &[AppletSymlinks {
            input: "busybox".into(),
            path: "tools".into(),
        }],
        &inputs,
        &paths,
        &build,
        &OperationSandbox {
            bwrap: Path::new(BWRAP),
            mounts: &mounts,
        },
    )
    .unwrap();
    assert!(!marker.exists(), "applet listing ran with host access");
    for applet in ["cp", "chmod"] {
        assert_eq!(
            fs::read_link(build.join("tools").join(applet)).unwrap(),
            PathBuf::from("/ruix/store/busybox")
        );
    }
}

#[test]
fn placeholders_match_whole_labels_only() {
    let inputs = BTreeMap::from([
        ("sdk".to_string(), "/ruix/store/aaa-sdk".to_string()),
        ("sdk2".to_string(), "/ruix/store/bbb-sdk2".to_string()),
        ("make".to_string(), "/ruix/store/ccc-make".to_string()),
    ]);
    let outputs = BTreeMap::from([
        ("out".to_string(), "/ruix/store/ddd-out".to_string()),
        ("outdev".to_string(), "/ruix/store/eee-outdev".to_string()),
    ]);
    let subst = Substitutions {
        inputs: &inputs,
        file_seeds: BTreeSet::from(["make".to_string()]),
        outputs: Some(&outputs),
        build: Some("/tmp"),
    };
    assert_eq!(
        subst.apply("@input:sdk2/bin:@input:sdk/lib"),
        "/ruix/store/bbb-sdk2/bin:/ruix/store/aaa-sdk/lib"
    );
    assert_eq!(subst.apply("@input:make/self"), "/ruix/store/ccc-make");
    assert_eq!(
        subst.apply("@input:make/selfish"),
        "/ruix/store/ccc-make/selfish"
    );
    assert_eq!(
        subst.apply("--prefix=@output:outdev @output:out/x"),
        "--prefix=/ruix/store/eee-outdev /ruix/store/ddd-out/x"
    );
    assert_eq!(subst.apply("@build/src @builder"), "/tmp/src @builder");
    assert_eq!(subst.apply("@input:unknown/x"), "@input:unknown/x");
}

#[test]
fn derived_environment_placeholders_are_sequential_or_indexed() {
    let paths = vec!["/a".to_string(), "/b".to_string()];
    assert_eq!(
        format_derived_env("{}:{}/lib", &paths).unwrap(),
        "/a:/b/lib"
    );
    assert_eq!(format_derived_env("{1}:{0}", &paths).unwrap(), "/b:/a");
    assert_eq!(
        format_derived_env("${X}{}{y}{}", &paths).unwrap(),
        "${X}/a{y}/b"
    );
    for bad in ["{}", "{}{}{}", "{0}{}", "{2}{0}{1}", "{0}"] {
        assert!(format_derived_env(bad, &paths).is_err(), "{bad}");
    }
}

#[test]
fn elf_audit_reads_interpreter_and_rejects_missing_runtime() {
    let executable = Path::new("/bin/ls");
    let requirements = elf_requirements(executable).unwrap().unwrap();
    assert!(requirements.interpreter.is_some());
    assert!(!requirements.needed.is_empty());
    let error = audit_elf(executable, &[]).unwrap_err();
    assert!(error.to_string().contains("missing ELF interpreter"));
}

#[test]
fn elf_parser_rejects_truncated_elf_and_ignores_scripts() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("bad");
    fs::write(&file, b"\x7fELF\x02").unwrap();
    assert!(elf_requirements(&file).is_err());
    fs::write(&file, b"#!/bin/sh\n").unwrap();
    assert_eq!(elf_requirements(&file).unwrap(), None);
    assert_eq!(
        script_interpreter(&file).unwrap().as_deref(),
        Some("/bin/sh")
    );
    fs::write(&file, b"\x7f").unwrap();
    assert_eq!(elf_requirements(&file).unwrap(), None);
}

/// Compile a test program and library with the host C compiler, or report
/// that the ELF resolution demonstration cannot run.
fn compile(args: &[&str], dir: &Path) -> bool {
    let ok = Command::new("cc")
        .args(args)
        .current_dir(dir)
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("host C compiler unavailable; ELF resolution test not run");
    }
    ok
}

#[test]
fn elf_audit_resolves_origin_and_absolute_needed_inside_the_view() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("dep.c"), "int dep(void){return 1;}\n").unwrap();
    fs::write(
        src.join("main.c"),
        "int dep(void); int main(void){return dep();}\n",
    )
    .unwrap();
    let object = tmp.path().join(format!("{}-pkg", "a".repeat(52)));
    fs::create_dir_all(object.join("bin")).unwrap();
    fs::create_dir_all(object.join("lib")).unwrap();
    let lib = object.join("lib/libdep.so");
    if !compile(
        &["-shared", "-fPIC", "-o", lib.to_str().unwrap(), "dep.c"],
        &src,
    ) {
        return;
    }
    let prog = object.join("bin/prog");
    let escape = object.join("bin/escape");
    let absolute = object.join("bin/absolute");
    assert!(compile(
        &[
            "-o",
            prog.to_str().unwrap(),
            "main.c",
            "-L",
            object.join("lib").to_str().unwrap(),
            "-ldep",
            "-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib",
        ],
        &src,
    ));
    assert!(compile(
        &[
            "-o",
            escape.to_str().unwrap(),
            "main.c",
            "-L",
            object.join("lib").to_str().unwrap(),
            "-ldep",
            "-Wl,-rpath,$ORIGIN/../../../../../../../../../../../../lib",
        ],
        &src,
    ));
    // Linking a soname-less library by absolute host path records that host
    // path as DT_NEEDED; it must resolve in the view, not on the host.
    let nosoname = src.join("libnosoname.so");
    assert!(compile(
        &[
            "-shared",
            "-fPIC",
            "-o",
            nosoname.to_str().unwrap(),
            "dep.c"
        ],
        &src,
    ));
    assert!(compile(
        &[
            "-o",
            absolute.to_str().unwrap(),
            "main.c",
            nosoname.to_str().unwrap(),
        ],
        &src,
    ));
    // The view supplies the C runtime from the host the way runtime mounts do.
    let view = tempfile::tempdir().unwrap();
    let interp = elf_requirements(&prog)
        .unwrap()
        .unwrap()
        .interpreter
        .unwrap();
    let libc_dir = [
        "/usr/lib/x86_64-linux-gnu",
        "/lib/x86_64-linux-gnu",
        "/usr/lib",
    ]
    .into_iter()
    .find(|d| Path::new(d).join("libc.so.6").exists())
    .unwrap();
    let place = |logical: &str, host: &Path| {
        let target = view.path().join(logical.trim_start_matches('/'));
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        symlink(host, target).unwrap();
    };
    place(&interp, &fs::canonicalize(&interp).unwrap());
    place("/lib/x86_64-linux-gnu", Path::new(libc_dir));
    // Some hosts' libc.so.6 is itself executable and names a loader path.
    let libc_interp = elf_requirements(&Path::new(libc_dir).join("libc.so.6"))
        .unwrap()
        .unwrap()
        .interpreter;
    if let Some(i) = libc_interp.filter(|i| *i != interp) {
        place(&i, &fs::canonicalize(&i).unwrap());
    }
    let roots = [view.path().to_path_buf()];
    audit_elf(&prog, &roots).unwrap();
    let err = audit_elf(&escape, &roots).unwrap_err();
    assert!(err.to_string().contains("escapes"), "{err}");
    let err = audit_elf(&absolute, &roots).unwrap_err();
    assert!(err.to_string().contains("missing DT_NEEDED"), "{err}");
    // Without the library the RUNPATH lookup fails instead of finding a host copy.
    fs::remove_file(&lib).unwrap();
    assert!(audit_elf(&prog, &roots).is_err());
}

fn derivation(builder_input: Input, builder_path: &str) -> Derivation {
    Derivation {
        network: false,
        name: "audit-test".into(),
        system: "x86_64-unknown-linux-gnu".into(),
        builder: BuilderRef {
            input: "tool".into(),
            path: builder_path.into(),
        },
        args: vec![],
        env: BTreeMap::new(),
        inputs: BTreeMap::from([("tool".into(), builder_input)]),
        outputs: BTreeMap::from([("out".into(), Output::Ordinary)]),
        mounts: BTreeMap::new(),
        phases: vec![],
    }
}

#[test]
fn builder_is_audited_through_its_backing_path() {
    let tmp = tempfile::tempdir().unwrap();
    let tree = tmp.path().join(format!("{}-tool", "b".repeat(52)));
    fs::create_dir_all(tree.join("bin")).unwrap();
    // A dynamically linked builder without a declared loader fails the audit.
    fs::copy("/bin/ls", tree.join("bin/dynamic")).unwrap();
    // A script builder needs its interpreter declared too.
    fs::write(tree.join("bin/script"), "#!/bin/sh\nexit 0\n").unwrap();
    let logical = "/ruix/store/tool".to_string();
    let inputs = BTreeMap::from([(logical.clone(), tree.clone())]);
    let labels = BTreeMap::from([("tool".into(), logical)]);
    let input = Input::Derivation {
        id: "a".repeat(64),
        output: "out".into(),
    };
    for (path, expected) in [
        ("bin/dynamic", "missing ELF interpreter"),
        ("bin/script", "missing script interpreter"),
        ("bin/absent", "does not resolve"),
    ] {
        let d = derivation(input.clone(), path);
        let err = run(&d, &inputs, &labels, tmp.path(), Path::new(BWRAP)).unwrap_err();
        assert!(err.to_string().contains(expected), "{path}: {err}");
    }
}

fn escaping_mount_derivation(phases: Vec<BuildPhase>) -> (Derivation, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let tree = tmp.path().join("tree");
    fs::create_dir(&tree).unwrap();
    symlink("/etc", tree.join("escape")).unwrap();
    let mut d = derivation(
        Input::Derivation {
            id: "a".repeat(64),
            output: "out".into(),
        },
        "bin/builder",
    );
    d.mounts = BTreeMap::from([(
        "/lib/x86_64-linux-gnu".into(),
        ruix_common::RuntimeMount {
            input: "tool".into(),
            path: "escape".into(),
        },
    )]);
    d.phases = phases;
    (d, tmp)
}

#[test]
fn mount_source_cannot_escape_declared_tree() {
    let phase = BuildPhase {
        name: "build".into(),
        argv: vec!["/bin/sh".into()],
        env: BTreeMap::new(),
        inputs: vec!["tool".into()],
        outputs: vec!["out".into()],
        input_paths: vec![],
        installs: vec![],
        configure_options: Default::default(),
        working_directory: None,
        generated_files: vec![],
        derived_env: vec![],
        operations: vec![],
    };
    for phases in [vec![], vec![phase]] {
        let (derivation, tmp) = escaping_mount_derivation(phases);
        let logical = "/ruix/store/test".to_string();
        let inputs = BTreeMap::from([(logical.clone(), tmp.path().join("tree"))]);
        let labels = BTreeMap::from([("tool".into(), logical)]);
        let scratch = tmp.path().join("scratch");
        fs::create_dir(&scratch).unwrap();
        let error = run(&derivation, &inputs, &labels, &scratch, Path::new(BWRAP)).unwrap_err();
        assert!(
            error.to_string().contains("escapes declared input"),
            "{error}"
        );
    }
}

#[test]
fn phases_see_only_declared_inputs_and_outputs() {
    if !bwrap_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let mk = |name: &str| {
        let p = tmp.path().join(name);
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("marker"), name).unwrap();
        p
    };
    let visible = mk("visible");
    let hidden = mk("hidden");
    let src = tmp.path().join("probe.c");
    fs::write(
        &src,
        r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
static int put(const char *dir) {
    char path[4096]; snprintf(path, sizeof path, "%s/ok", dir);
    FILE *f = fopen(path, "w"); if (!f) return 0; fputs("x", f); fclose(f); return 1;
}
int main(void) {
    char host[64] = {0};
    if (access("/ruix/store/visible/marker", F_OK) != 0) return 10;
    if (access("/ruix/store/hidden/marker", F_OK) == 0) return 11;
    if (gethostname(host, sizeof host - 1) != 0 || strcmp(host, "ruix-build") != 0) return 12;
    if (!put(getenv("RUIX_OUTPUT_6F7574"))) return 13;
    if (put(getenv("RUIX_OUTPUT_646F63"))) return 14;
    return 0;
}
"#,
    )
    .unwrap();
    let probe = tmp.path().join("probe");
    if !compile(
        &[
            "-static",
            "-o",
            probe.to_str().unwrap(),
            src.to_str().unwrap(),
        ],
        tmp.path(),
    ) {
        return;
    }
    let built = |c: char| Input::Derivation {
        id: c.to_string().repeat(64),
        output: "out".into(),
    };
    let mut d = derivation(
        Input::Seed {
            sha256: "c".repeat(64),
            name: "probe".into(),
        },
        "self",
    );
    d.inputs.insert("visible".into(), built('a'));
    d.inputs.insert("hidden".into(), built('b'));
    d.outputs.insert("doc".into(), Output::Ordinary);
    d.phases = vec![BuildPhase {
        name: "probe".into(),
        argv: vec!["@input:tool/self".into()],
        env: BTreeMap::new(),
        inputs: vec!["tool".into(), "visible".into()],
        outputs: vec!["out".into()],
        input_paths: vec![],
        installs: vec![],
        configure_options: Default::default(),
        working_directory: None,
        generated_files: vec![],
        derived_env: vec![],
        operations: vec![],
    }];
    let logical = |name: &str| format!("/ruix/store/{name}");
    let mut inputs = BTreeMap::new();
    let mut labels = BTreeMap::new();
    for (label, host) in [("tool", probe), ("visible", visible), ("hidden", hidden)] {
        inputs.insert(logical(label), host);
        labels.insert(label.to_string(), logical(label));
    }
    let scratch = tmp.path().join("scratch");
    fs::create_dir(&scratch).unwrap();
    run(&d, &inputs, &labels, &scratch, Path::new(BWRAP)).unwrap();
    let out = d.output_path("out").unwrap();
    let out = scratch.join(out.rsplit('/').next().unwrap());
    assert_eq!(fs::read_to_string(out.join("ok")).unwrap(), "x");
}

#[test]
fn build_cores_takes_a_positive_host_setting_or_the_available_parallelism() {
    assert_eq!(build_cores(Some("3")), 3);
    assert_eq!(build_cores(Some(" 8\n")), 8);
    let available = std::thread::available_parallelism().map_or(1, |n| n.get());
    for bad in [None, Some(""), Some("0"), Some("-2"), Some("many")] {
        assert_eq!(build_cores(bad), available, "{bad:?}");
    }
}

/// Run a one-phase derivation whose builder is the static C program
/// `body` (the inside of `main`), under `control`.
fn run_program(body: &str, control: &Control) -> Option<(Result<(), Error>, tempfile::TempDir)> {
    if !bwrap_available() {
        return None;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("prog.c");
    fs::write(
        &src,
        format!(
            "#include <stdio.h>\n#include <unistd.h>\nint main(void) {{ setvbuf(stdout, 0, _IONBF, 0); {body} }}\n"
        ),
    )
    .unwrap();
    let prog = tmp.path().join("prog");
    if !compile(
        &[
            "-static",
            "-o",
            prog.to_str().unwrap(),
            src.to_str().unwrap(),
        ],
        tmp.path(),
    ) {
        return None;
    }
    let mut d = derivation(
        Input::Seed {
            sha256: "c".repeat(64),
            name: "prog".into(),
        },
        "self",
    );
    d.phases = vec![BuildPhase {
        name: "run".into(),
        argv: vec!["@input:tool/self".into()],
        env: BTreeMap::new(),
        inputs: vec!["tool".into()],
        outputs: vec!["out".into()],
        input_paths: vec![],
        installs: vec![],
        configure_options: Default::default(),
        working_directory: None,
        generated_files: vec![],
        derived_env: vec![],
        operations: vec![],
    }];
    let inputs = BTreeMap::from([("/ruix/store/tool".to_string(), prog)]);
    let labels = BTreeMap::from([("tool".to_string(), "/ruix/store/tool".to_string())]);
    let scratch = tmp.path().join("scratch");
    fs::create_dir(&scratch).unwrap();
    let result = run_controlled(&d, &inputs, &labels, &scratch, Path::new(BWRAP), control);
    Some((result, tmp))
}

#[test]
fn a_silent_build_is_killed_and_its_log_kept() {
    let log = tempfile::tempdir().unwrap();
    let control = Control {
        max_silent: Some(std::time::Duration::from_secs(1)),
        log: Some(log.path().join("build.log")),
        ..Control::default()
    };
    let start = std::time::Instant::now();
    let Some((result, _tmp)) = run_program("puts(\"started\"); sleep(60); return 0;", &control)
    else {
        return;
    };
    let err = result.unwrap_err().to_string();
    assert!(err.contains("no output for 1s"), "{err}");
    assert!(start.elapsed() < std::time::Duration::from_secs(30));
    let text = fs::read_to_string(log.path().join("build.log")).unwrap();
    assert!(text.contains("started"), "{text}");
    assert!(
        text.contains("build stopped: build no output for 1s"),
        "{text}"
    );
}

#[test]
fn a_build_past_its_timeout_is_killed_even_while_talking() {
    let control = Control {
        timeout: Some(std::time::Duration::from_secs(1)),
        max_silent: Some(std::time::Duration::from_secs(30)),
        ..Control::default()
    };
    let Some((result, _tmp)) =
        run_program("for (;;) { puts(\"tick\"); usleep(100000); }", &control)
    else {
        return;
    };
    let err = result.unwrap_err().to_string();
    assert!(err.contains("timed out after 1s"), "{err}");
}

#[test]
fn a_cancelled_build_stops() {
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let control = Control {
        cancel: Some(cancel.clone()),
        ..Control::default()
    };
    let flag = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let Some((result, _tmp)) = run_program("sleep(60); return 0;", &control) else {
        return;
    };
    let err = result.unwrap_err().to_string();
    assert!(err.contains("build cancelled"), "{err}");
}

#[test]
fn keep_failed_keeps_only_a_failed_build_tree() {
    let control = Control {
        keep_failed: true,
        ..Control::default()
    };
    let Some((result, _tmp)) = run_program("puts(\"oops\"); return 3;", &control) else {
        return;
    };
    let err = result.unwrap_err().to_string();
    let kept = err
        .split("build tree kept: ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("kept tree path");
    assert!(err.contains("phase run failed"), "{err}");
    let stdout = fs::read_to_string(Path::new(kept).join("run.stdout")).unwrap();
    assert_eq!(stdout, "oops\n");
    fs::remove_dir_all(kept).unwrap();
    // A successful build leaves nothing behind.
    let Some((result, _tmp)) = run_program("return 0;", &control) else {
        return;
    };
    result.unwrap();
}

#[test]
fn a_sandboxed_tool_sees_only_its_inputs_and_output() {
    if !bwrap_available() || !Path::new("/usr/bin/cp").exists() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let input = tmp.path().join("input");
    fs::write(&input, b"declared").unwrap();
    let out = tmp.path().join("out");
    fs::create_dir(&out).unwrap();
    let run = |args: &[&str]| {
        run_tool_sandboxed(
            Path::new(BWRAP),
            Path::new("/usr/bin/cp"),
            &args
                .iter()
                .map(std::ffi::OsString::from)
                .collect::<Vec<_>>(),
            &[(input.clone(), "/in".into())],
            (&out, "/out"),
        )
    };
    run(&["/in", "/out/copied"]).unwrap();
    assert_eq!(fs::read(out.join("copied")).unwrap(), b"declared");
    // The host's files are not there.
    let err = run(&["/etc/passwd", "/out/passwd"])
        .unwrap_err()
        .to_string();
    assert!(err.contains("sandboxed"), "{err}");
    assert!(!out.join("passwd").exists());
    // The dynamic executable's own libraries were found and bound.
    let closure = host_runtime_closure(Path::new("/usr/bin/cp")).unwrap();
    assert!(closure.len() > 1, "{closure:?}");
    // Host directory aliases need not exist inside the sandbox.
    let cp = elf_requirements(Path::new("/usr/bin/cp")).unwrap().unwrap();
    for lib in cp.needed {
        let arch_path = Path::new("/usr/lib").join(&lib);
        if arch_path.is_file()
            && closure
                .iter()
                .any(|p| p.canonicalize().unwrap() == arch_path.canonicalize().unwrap())
        {
            assert!(closure.contains(&arch_path), "missing {arch_path:?}");
        }
    }
}

/// glibc's libraries carry no RUNPATH: its loader searches its own lib/.
/// A library beside a glibc loader resolves its siblings there; without
/// the loader, it does not.
#[test]
fn elf_audit_resolves_glibc_libraries_through_their_loaders_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("inner.c"), "int inner(void){return 1;}\n").unwrap();
    fs::write(
        src.join("outer.c"),
        "int inner(void); int outer(void){return inner();}\n",
    )
    .unwrap();
    let object = tmp
        .path()
        .join(format!("{}-glibc-2.44-out", "b".repeat(52)));
    let lib = object.join("lib");
    fs::create_dir_all(&lib).unwrap();
    if !compile(
        &[
            "-shared",
            "-fPIC",
            "-nostdlib",
            "-Wl,-soname,libinner.so.1",
            "-o",
            lib.join("libinner.so.1").to_str().unwrap(),
            "inner.c",
        ],
        &src,
    ) {
        return;
    }
    assert!(compile(
        &[
            "-shared",
            "-fPIC",
            "-nostdlib",
            "-o",
            lib.join("libouter.so.1").to_str().unwrap(),
            "outer.c",
            lib.join("libinner.so.1").to_str().unwrap()
        ],
        &src,
    ));
    let outer = lib.join("libouter.so.1");
    let error = audit_elf(&outer, &[]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unresolved DT_NEEDED libinner.so.1"),
        "{error}"
    );
    fs::write(lib.join("ld-linux-x86-64.so.2"), b"loader").unwrap();
    audit_elf(&outer, &[]).unwrap();
}

#[test]
fn phases_get_sandbox_etc_files_only_when_they_declare_them() {
    if !bwrap_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("probe.c");
    fs::write(
        &src,
        r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static int has(const char *path, const char *text) {
    char buf[4096] = {0}; FILE *f = fopen(path, "r"); if (!f) return 0;
    size_t n = fread(buf, 1, sizeof buf - 1, f); fclose(f); buf[n] = 0;
    return strstr(buf, text) != NULL;
}
int main(void) {
    const char *want = getenv("RUIX_SANDBOX_ETC");
    int expected = want && strcmp(want, "1") == 0;
    if (has("/etc/hosts", "127.0.0.1 localhost") != expected) return 10;
    if (has("/etc/passwd", "root:x:0:0:") != expected) return 11;
    if (has("/etc/group", "root:x:0:") != expected) return 12;
    return 0;
}
"#,
    )
    .unwrap();
    let probe = tmp.path().join("probe");
    if !compile(
        &[
            "-static",
            "-o",
            probe.to_str().unwrap(),
            src.to_str().unwrap(),
        ],
        tmp.path(),
    ) {
        return;
    }
    for declared in [true, false] {
        let mut d = derivation(
            Input::Seed {
                sha256: "c".repeat(64),
                name: "probe".into(),
            },
            "self",
        );
        let mut env = BTreeMap::new();
        if declared {
            env.insert(crate::SANDBOX_ETC.to_string(), "1".to_string());
        }
        d.phases = vec![BuildPhase {
            name: "probe".into(),
            argv: vec!["@input:tool/self".into()],
            env,
            inputs: vec!["tool".into()],
            outputs: vec!["out".into()],
            input_paths: vec![],
            installs: vec![],
            configure_options: Default::default(),
            working_directory: None,
            generated_files: vec![],
            derived_env: vec![],
            operations: vec![],
        }];
        let inputs = BTreeMap::from([("/ruix/store/tool".to_string(), probe.clone())]);
        let labels = BTreeMap::from([("tool".to_string(), "/ruix/store/tool".to_string())]);
        let scratch = tmp.path().join(format!("scratch-{declared}"));
        fs::create_dir(&scratch).unwrap();
        run(&d, &inputs, &labels, &scratch, Path::new(BWRAP))
            .unwrap_or_else(|e| panic!("declared {declared}: {e}"));
    }
}

#[test]
fn a_build_tree_with_unreadable_directories_is_removed() {
    use std::os::unix::fs::PermissionsExt;
    let tree = keep_or_temp().unwrap();
    let path = tree.path().to_path_buf();
    let outside = tempfile::tempdir().unwrap();
    fs::set_permissions(outside.path(), fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink(outside.path(), path.join("link")).unwrap();
    fs::create_dir_all(path.join("a/b/c")).unwrap();
    fs::write(path.join("a/b/c/file"), "x").unwrap();
    for dir in ["a/b/c", "a/b", "a"] {
        fs::set_permissions(path.join(dir), fs::Permissions::from_mode(0o000)).unwrap();
    }
    drop(tree);
    assert!(!path.exists());
    let mode = fs::metadata(outside.path()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
}
