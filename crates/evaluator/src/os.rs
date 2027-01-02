//! Lowering an `operating-system` (scheme/core/system.scm) into a version 2
//! system manifest and the build plan of the packages it refers to.
//!
//! The Steel side folds the services into lists of records; this side
//! checks them, resolves every `@{<package>:<output>}` reference to the
//! output's store path (derivations are input-addressed, so the path is
//! known before anything is built), and lists the referenced outputs as
//! the generation's packages.

use super::{
    BuildPlan, Context, Error, OutputRef, Result, Value, collect, finish_plan,
    flatten_declarations, list, run_entry, string,
};
use ruix_common::{
    AccountSpec, ActivationAction, FileSystemSpec, GroupSpec, SecretSpec, ServiceSpec,
    SystemManifest,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// An evaluated `operating-system`.
#[derive(Debug)]
pub struct OperatingSystem {
    /// Builds every package output the system refers to.
    pub plan: BuildPlan,
    pub manifest: SystemManifest,
    /// Package identifier (store basename) to store path, for the
    /// generation's roots.
    pub roots: BTreeMap<String, String>,
}

pub fn evaluate_operating_system(source: &str) -> Result<OperatingSystem> {
    lower(None, source)
}

pub fn evaluate_operating_system_file(path: &Path) -> Result<OperatingSystem> {
    let source =
        std::fs::read_to_string(path).map_err(|e| Error(format!("{}: {e}", path.display())))?;
    lower(Some(path), &source).map_err(|e| Error(format!("{}: {e}", path.display())))
}

fn integer(v: &Value, what: &str) -> Result<u32> {
    match v {
        Value::Integer(n) if *n >= 0 && *n <= u32::MAX as isize => Ok(*n as u32),
        _ => Err(Error(format!("{what} must be a non-negative integer"))),
    }
}

fn strings(v: &Value, what: &str) -> Result<Vec<String>> {
    list(v)?
        .iter()
        .map(|s| {
            string(s)
                .map(str::to_owned)
                .map_err(|_| Error(format!("{what}: expected strings")))
        })
        .collect()
}

/// A record `(tag field ...)` with exactly `fields` fields.
fn fields<'a>(v: &'a Value, tag: &str, count: usize) -> Result<&'a [Value]> {
    let items = list(v)?;
    if items.len() != count + 1 || string(&items[0])? != tag {
        return Err(Error(format!("malformed {tag} record")));
    }
    Ok(&items[1..])
}

fn tag_of(v: &Value) -> Result<&str> {
    list(v)?
        .first()
        .ok_or_else(|| Error("expected a record, found an empty list".into()))
        .and_then(string)
}

/// Insert `value`, allowing an identical repeat (several services may
/// declare the same account or file).
fn merge<T: PartialEq>(
    map: &mut BTreeMap<String, T>,
    key: &str,
    value: T,
    what: &str,
) -> Result<()> {
    match map.get(key) {
        Some(old) if *old != value => Err(Error(format!("conflicting {what} {key}"))),
        Some(_) => Ok(()),
        None => {
            map.insert(key.to_owned(), value);
            Ok(())
        }
    }
}

struct Resolver<'a, 'b> {
    ctx: &'b mut Context<'a>,
    /// (package, output) to (derivation id, store path).
    outputs: BTreeMap<(String, String), (String, String)>,
}

impl Resolver<'_, '_> {
    fn output(&mut self, package: &str, output: &str) -> Result<String> {
        let key = (package.to_owned(), output.to_owned());
        if let Some((_, path)) = self.outputs.get(&key) {
            return Ok(path.clone());
        }
        if !self.ctx.packages.contains_key(package) {
            return Err(Error(format!(
                "package {package} is not among the operating system's definitions"
            )));
        }
        let d = self.ctx.build(package)?;
        if !d.outputs.contains_key(output) {
            return Err(Error(format!("package {package} has no output {output}")));
        }
        let id = d.id().map_err(|e| Error(e.to_string()))?;
        let path = d.output_path(output).map_err(|e| Error(e.to_string()))?;
        self.outputs.insert(key, (id, path.clone()));
        Ok(path)
    }

    /// Replace every `@{package:output}` in `text` with its store path.
    fn resolve(&mut self, text: &str) -> Result<String> {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("@{") {
            out.push_str(&rest[..at]);
            let after = &rest[at + 2..];
            let end = after
                .find('}')
                .ok_or_else(|| Error(format!("unterminated package reference in {text:?}")))?;
            let (package, output) = after[..end]
                .split_once(':')
                .ok_or_else(|| Error(format!("malformed package reference in {text:?}")))?;
            out.push_str(&self.output(package, output)?);
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    fn resolve_all(&mut self, items: Vec<String>) -> Result<Vec<String>> {
        items.iter().map(|s| self.resolve(s)).collect()
    }

    fn package(&mut self, name: &str) -> Result<String> {
        self.output(name, "out")
    }
}

fn basename(path: &str) -> String {
    path.trim_start_matches("/ruix/store/").to_owned()
}

fn lower(path: Option<&Path>, source: &str) -> Result<OperatingSystem> {
    let value = run_entry(path, source, "operating-system")?;
    let top = list(&value)?;
    if top.first().and_then(|v| string(v).ok()) != Some("operating-system") {
        return Err(Error("invalid operating-system result".into()));
    }
    let mut field = BTreeMap::new();
    for entry in &top[1..] {
        let pair = list(entry)?;
        if pair.len() != 2 {
            return Err(Error("malformed operating-system field".into()));
        }
        field.insert(string(&pair[0])?, &pair[1]);
    }
    let get = |name: &str| {
        field
            .get(name)
            .copied()
            .ok_or_else(|| Error(format!("operating-system has no {name}")))
    };

    // Package definitions, lowered (and validated) as a module's are.
    let mut declarations = Vec::new();
    flatten_declarations(list(get("definitions")?)?, &mut declarations, 0)?;
    let mut ctx = Context::new();
    if !collect(&mut ctx, &declarations)?.is_empty() {
        return Err(Error(
            "operating-system definitions take package declarations, not roots".into(),
        ));
    }
    let names: Vec<String> = ctx.packages.keys().cloned().collect();
    for name in &names {
        ctx.build(name)?;
    }
    let mut r = Resolver {
        ctx: &mut ctx,
        outputs: BTreeMap::new(),
    };

    let host = string(get("host-name")?)?.to_owned();
    let timezone = string(get("timezone")?)?.to_owned();
    let locale = string(get("locale")?)?.to_owned();
    let mut provenance = BTreeMap::new();
    let kernel = string(get("kernel")?)?;
    if !kernel.is_empty() {
        let image = r.package(kernel)?;
        provenance.insert("kernel".to_owned(), format!("{image}/bzImage"));
    }
    // CPU microcode, loaded by the kernel before anything else: ruix packs
    // these packages' files into the boot partition.
    let microcode = strings(get("microcode")?, "microcode")?;
    if !microcode.is_empty() {
        let paths = microcode
            .iter()
            .map(|package| r.package(package))
            .collect::<Result<Vec<_>>>()?;
        provenance.insert("microcode".to_owned(), paths.join(" "));
    }
    let initrd = string(get("initrd")?)?;
    if !initrd.is_empty() {
        let busybox = r.package(initrd)?;
        provenance.insert(
            "initrd-busybox".to_owned(),
            format!("{busybox}/bin/busybox"),
        );
    }
    let bootloader = list(get("bootloader")?)?;
    match bootloader {
        [] => {}
        [kind, tools] if string(kind)? == "syslinux" => {
            let tools = r.package(string(tools)?)?;
            provenance.insert("image-tools".to_owned(), tools);
        }
        [kind, tools, grub] if string(kind)? == "syslinux" => {
            let tools = r.package(string(tools)?)?;
            provenance.insert("image-tools".to_owned(), tools);
            let grub = r.package(string(grub)?)?;
            provenance.insert(
                "grub-efi".to_owned(),
                format!("{grub}/share/grub/BOOTX64.EFI"),
            );
        }
        _ => return Err(Error("unsupported bootloader".into())),
    }
    let profile = strings(get("packages")?, "packages")?;
    match profile.as_slice() {
        [] => {}
        [one] => {
            let path = r.package(one)?;
            provenance.insert("profile".to_owned(), basename(&path));
        }
        _ => {
            return Err(Error(
                "packages: a system profile of several packages is not supported yet; \
                 list one profile package"
                    .into(),
            ));
        }
    }
    for entry in list(get("provenance")?)? {
        let x = fields(entry, "provenance", 2)?;
        let value = r.resolve(string(&x[1])?)?;
        merge(&mut provenance, string(&x[0])?, value, "provenance entry")?;
    }

    let mut groups = BTreeMap::new();
    let mut account_records = Vec::new();
    for entry in list(get("accounts")?)? {
        match tag_of(entry)? {
            "user-group" => {
                let x = fields(entry, "user-group", 2)?;
                merge(
                    &mut groups,
                    string(&x[0])?,
                    GroupSpec {
                        gid: integer(&x[1], "group id")?,
                    },
                    "group",
                )?;
            }
            "user-account" => account_records.push(fields(entry, "user-account", 7)?),
            other => return Err(Error(format!("unexpected account record {other}"))),
        }
    }
    let mut accounts = BTreeMap::new();
    for x in account_records {
        let name = string(&x[0])?;
        let group = string(&x[2])?;
        let gid = match groups.get(group) {
            Some(spec) => spec.gid,
            None if group == "root" => 0,
            None => {
                return Err(Error(format!(
                    "account {name}: group {group} is not declared (add a user-group)"
                )));
            }
        };
        merge(
            &mut accounts,
            name,
            AccountSpec {
                uid: integer(&x[1], "account uid")?,
                gid,
                home: string(&x[3])?.to_owned(),
                // A package's program (Nushell) or a path of the machine.
                shell: r.resolve(string(&x[4])?)?,
                supplementary_groups: strings(&x[5], "supplementary groups")?
                    .into_iter()
                    .collect(),
                password: Some(string(&x[6])?)
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned),
            },
            "account",
        )?;
    }

    let mut static_files = BTreeMap::new();
    let mut static_file_modes = BTreeMap::new();
    for entry in list(get("etc")?)? {
        let x = fields(entry, "etc-file", 3)?;
        let path = string(&x[0])?;
        if !path.starts_with("/etc/") {
            return Err(Error(format!("etc file {path} is not under /etc/")));
        }
        let text = r.resolve(string(&x[1])?)?;
        merge(&mut static_files, path, text, "etc file")?;
        let mode = integer(&x[2], "etc file mode")?;
        if mode != 0o644 {
            merge(&mut static_file_modes, path, mode, "etc file mode")?;
        }
    }

    let mut activation = Vec::new();
    for entry in list(get("activation")?)? {
        let action = match tag_of(entry)? {
            "create-directory" => {
                let x = fields(entry, "create-directory", 4)?;
                let optional = |v: &Value| -> Result<Option<String>> {
                    let s = string(v)?;
                    Ok((!s.is_empty()).then(|| s.to_owned()))
                };
                ActivationAction::CreateDirectory {
                    path: string(&x[0])?.to_owned(),
                    mode: integer(&x[1], "directory mode")?,
                    owner: optional(&x[2])?,
                    group: optional(&x[3])?,
                }
            }
            "activation-link" => {
                let x = fields(entry, "activation-link", 2)?;
                ActivationAction::Link {
                    source: r.resolve(string(&x[0])?)?,
                    target: string(&x[1])?.to_owned(),
                }
            }
            "activation-program" => {
                let x = fields(entry, "activation-program", 2)?;
                ActivationAction::Exec {
                    name: string(&x[0])?.to_owned(),
                    argv: r.resolve_all(strings(&x[1], "activation argv")?)?,
                    inputs: BTreeSet::new(),
                    outputs: BTreeSet::new(),
                }
            }
            "activation-copy" => {
                let x = fields(entry, "activation-copy", 6)?;
                let optional = |v: &Value| -> Result<Option<String>> {
                    let s = string(v)?;
                    Ok((!s.is_empty()).then(|| s.to_owned()))
                };
                ActivationAction::Copy {
                    source: r.resolve(string(&x[0])?)?,
                    target: string(&x[1])?.to_owned(),
                    mode: integer(&x[2], "file mode")?,
                    owner: optional(&x[3])?,
                    group: optional(&x[4])?,
                    if_missing: integer(&x[5], "if-missing")? == 1,
                }
            }
            "kernel-setting" => {
                let x = fields(entry, "kernel-setting", 2)?;
                ActivationAction::KernelSetting {
                    path: string(&x[0])?.to_owned(),
                    value: r.resolve(string(&x[1])?)?,
                }
            }
            other => return Err(Error(format!("unexpected activation record {other}"))),
        };
        if !activation.contains(&action) {
            activation.push(action);
        }
    }

    let mut secrets = BTreeMap::new();
    for entry in list(get("secrets")?)? {
        let x = fields(entry, "secret", 4)?;
        merge(
            &mut secrets,
            string(&x[0])?,
            SecretSpec {
                owner: string(&x[1])?.to_owned(),
                group: string(&x[2])?.to_owned(),
                mode: integer(&x[3], "secret mode")?,
            },
            "secret",
        )?;
    }

    let mut services = BTreeMap::new();
    for entry in list(get("services")?)? {
        let x = fields(entry, "steelman-service", 16)?;
        let name = string(&x[0])?;
        let mut environment = BTreeMap::new();
        for pair in list(&x[5])? {
            let kv = strings(pair, "environment variable")?;
            let [key, value] = kv.as_slice() else {
                return Err(Error(format!(
                    "service {name}: environment variables are (name value) pairs"
                )));
            };
            if environment.insert(key.clone(), r.resolve(value)?).is_some() {
                return Err(Error(format!("service {name}: {key} set twice")));
            }
        }
        // The system's time zone and locale, unless the service sets them.
        environment
            .entry("TZ".to_owned())
            .or_insert_with(|| timezone.clone());
        environment
            .entry("LANG".to_owned())
            .or_insert_with(|| locale.clone());
        let mut actions = BTreeMap::new();
        for action in list(&x[11])? {
            let pair = list(action)?;
            let [action_name, argv] = pair else {
                return Err(Error(format!("service {name}: malformed action")));
            };
            actions.insert(
                string(action_name)?.to_owned(),
                r.resolve_all(strings(argv, "action argv")?)?,
            );
        }
        let directory = string(&x[9])?;
        let user = string(&x[2])?.to_owned();
        // By default, the user's primary group.
        let group = match string(&x[3])? {
            "" => match accounts.get(&user) {
                Some(account) => groups
                    .iter()
                    .find(|(_, g)| g.gid == account.gid)
                    .map(|(name, _)| name.clone())
                    .unwrap_or_else(|| "root".to_owned()),
                None => "root".to_owned(),
            },
            named => named.to_owned(),
        };
        let spec = ServiceSpec {
            command: r.resolve_all(strings(&x[1], "service command")?)?,
            environment,
            requires: strings(&x[4], "requirement")?.into_iter().collect(),
            user,
            group,
            restart_limit: integer(&x[10], "respawn limit")?,
            isolated: integer(&x[12], "isolation")? != 0,
            writable: strings(&x[6], "writable paths")?.into_iter().collect(),
            capabilities: strings(&x[7], "capabilities")?.into_iter().collect(),
            secrets: strings(&x[8], "secrets")?.into_iter().collect(),
            working_directory: (!directory.is_empty()).then(|| directory.to_owned()),
            actions,
            one_shot: integer(&x[13], "one-shot")? != 0,
            stop_command: r.resolve_all(strings(&x[14], "stop command")?)?,
            container: container(name, &x[15])?,
        };
        if services.insert(name.to_owned(), spec).is_some() {
            return Err(Error(format!("service {name} is defined twice")));
        }
    }

    let mut file_systems = Vec::new();
    for entry in list(get("file-systems")?)? {
        let x = fields(entry, "file-system", 6)?;
        let check = string(&x[5])?;
        file_systems.push(FileSystemSpec {
            mount_point: string(&x[0])?.to_owned(),
            device: string(&x[1])?.to_owned(),
            fs_type: string(&x[2])?.to_owned(),
            options: strings(&x[3], "mount options")?,
            create_mount_point: integer(&x[4], "create-mount-point")? != 0,
            check: if check.is_empty() {
                None
            } else {
                Some(r.resolve(check)?)
            },
        });
    }
    // The initramfs mounts the root file system by its label.
    if let Some(root) = file_systems.iter().find(|fs| fs.mount_point == "/")
        && (root.device != "LABEL=RUIXROOT" || root.fs_type != "ext4")
    {
        return Err(Error(
            "the root file system must be (file-system \"/\" \"LABEL=RUIXROOT\" \"ext4\"): \
             ruix images label their root RUIXROOT"
                .into(),
        ));
    }
    let swap_devices = strings(get("swap-devices")?, "swap devices")?;
    let log_rotation = match list(get("log-rotation")?)? {
        [] => None,
        [size, keep] => Some(ruix_common::LogRotation {
            size: integer(size, "log size")? as u64,
            keep: integer(keep, "logs kept")?,
        }),
        _ => return Err(Error("malformed service-log-rotation".into())),
    };
    let system_log = match list(get("system-log")?)? {
        [] => None,
        [one] => match list(one)? {
            [size, keep] => Some(ruix_common::LogRotation {
                size: integer(size, "system log size")? as u64,
                keep: integer(keep, "system logs kept")?,
            }),
            _ => return Err(Error("malformed system log".into())),
        },
        _ => return Err(Error("the system has more than one system log".into())),
    };
    let kernel_arguments = strings(get("kernel-arguments")?, "kernel arguments")?;

    // Every referenced output is one of the generation's packages.
    let outputs = std::mem::take(&mut r.outputs);
    let references: Vec<OutputRef> = outputs
        .values()
        .map(|(id, _)| id.clone())
        .zip(outputs.keys().map(|(_, output)| output.clone()))
        .map(|(id, output)| OutputRef { id, output })
        .collect();
    let roots: BTreeMap<String, String> = outputs
        .values()
        .map(|(_, path)| (basename(path), path.clone()))
        .collect();
    let plan = finish_plan(&mut ctx, references)?;
    // For `ruix system describe`: the identities of the closure's packages
    // (`security:<output>` = `<CPE> [fixed CVE ...]`) and the replacements
    // (`replaced:<old output>` = `<new output>`).
    let path_of = |r: &OutputRef| -> Result<String> {
        let d = plan
            .derivations
            .iter()
            .find(|d| d.id().ok().as_deref() == Some(r.id.as_str()))
            .ok_or_else(|| Error("plan derivation missing".into()))?;
        d.output_path(&r.output).map_err(|e| Error(e.to_string()))
    };
    for d in &plan.derivations {
        let id = d.id().map_err(|e| Error(e.to_string()))?;
        if let Some(identity) = plan.identities.get(&id) {
            for output in d.outputs.keys() {
                let path = d.output_path(output).map_err(|e| Error(e.to_string()))?;
                let mut value = identity.cpe.clone();
                for cve in &identity.fixed {
                    value.push(' ');
                    value.push_str(cve);
                }
                provenance.insert(format!("security:{}", basename(&path)), value);
            }
        }
    }
    for r in &plan.replacements {
        provenance.insert(
            format!("replaced:{}", basename(&path_of(&r.old)?)),
            basename(&path_of(&r.new)?),
        );
    }
    let manifest = SystemManifest {
        ir_version: 2,
        name: host.clone(),
        packages: roots.keys().cloned().collect(),
        accounts,
        static_files,
        activation,
        services,
        provenance,
        host_name: Some(host),
        kernel_arguments,
        groups,
        file_systems,
        swap_devices,
        secrets,
        static_file_modes,
        log_rotation,
        system_log,
    };
    manifest
        .validate()
        .map_err(|e| Error(format!("invalid operating system: {e}")))?;
    check_cycles(&manifest.services)?;
    Ok(OperatingSystem {
        plan,
        manifest,
        roots,
    })
}

/// A service's `(container ...)` option, if it has one.
fn container(service: &str, value: &Value) -> Result<Option<ruix_common::ContainerSpec>> {
    if list(value)?.is_empty() {
        return Ok(None);
    }
    let x = fields(value, "container", 6)?;
    let network = match string(&x[0])? {
        "none" => ruix_common::ContainerNetwork::None,
        "host" => ruix_common::ContainerNetwork::Host,
        other => return Err(Error(format!("service {service}: unknown network {other}"))),
    };
    let limit = |v: &Value, what: &str| -> Result<Option<u64>> {
        let n = integer(v, what)?;
        Ok((n != 0).then_some(n as u64))
    };
    Ok(Some(ruix_common::ContainerSpec {
        network,
        store_paths: BTreeSet::new(),
        readable: strings(&x[1], "readable paths")?.into_iter().collect(),
        memory_max: limit(&x[2], "memory limit")?.map(|mib| mib << 20),
        pids_max: limit(&x[3], "task limit")?,
        cpu_weight: limit(&x[4], "CPU weight")?.map(|w| w as u32),
        system_calls: strings(&x[5], "system calls")?.into_iter().collect(),
    }))
}

fn check_cycles(services: &BTreeMap<String, ServiceSpec>) -> Result<()> {
    fn visit(
        n: &str,
        services: &BTreeMap<String, ServiceSpec>,
        done: &mut BTreeSet<String>,
        active: &mut BTreeSet<String>,
    ) -> Result<()> {
        if done.contains(n) {
            return Ok(());
        }
        if !active.insert(n.to_owned()) {
            return Err(Error(format!("service requirement cycle at {n}")));
        }
        for dep in &services[n].requires {
            visit(dep, services, done, active)?;
        }
        active.remove(n);
        done.insert(n.to_owned());
        Ok(())
    }
    let mut done = BTreeSet::new();
    for n in services.keys() {
        visit(n, services, &mut done, &mut BTreeSet::new())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "ae71ba8748d3baa87468fc22a1d38006a917c97bf8033cda714d9585944ddd9c";

    fn system(services: &str) -> String {
        format!(
            r#"
(define defs
  (declarations
   (origin "writer" "{HASH}")
   (text-file "linux" "x86_64-linux" "writer" "kernel")
   (text-file "busybox" "x86_64-linux" "writer" "busybox")
   (text-file "tools" "x86_64-linux" "writer" "tools")
   (text-file "profile" "x86_64-linux" "writer" "profile")
   (text-file "app" "x86_64-linux" "writer" "app")))
;; A service type with a configuration (its port) that other services
;; may extend, and four extensions.
(define app-service-type
  (service-type
   "app"
   (list (service-extension steelman-root-service-type
           (lambda (port)
             (list (steelman-service "app" (list (file-append "app" "/bin/app") "--port" port)
                     (user "app") (writable-paths "/var/lib/app")
                     (secrets "/run/secrets/app/token")
                     (environment-variables (list (list "CONFIG" (file-append "profile" "/etc/app.toml"))))
                     (actions (service-action "check" (file-append "app" "/bin/app") "check"))))))
         (service-extension account-service-type
           (lambda (port) (list (user-group "app" 900) (user-account "app" 900 "app" "/var/lib/app"
                                      (shell (file-append "app" "/bin/sh")) (password "$6$s$h")))))
         (service-extension activation-service-type
           (lambda (port) (list (create-directory "/var/lib/app" 448 (owner "app") (group "app")))))
         (service-extension secret-service-type
           (lambda (port) (list (secret "/run/secrets/app/token" "app" "app" 256)))))
   (lambda (ports) (car ports))
   (lambda (port extra) extra)
   "8080"))
(operating-system
  (host-name "testhost")
  (timezone "Europe/London")
  (kernel "linux")
  (kernel-arguments (list "quiet"))
  (initrd "busybox")
  (bootloader (syslinux-bootloader "tools"))
  (packages (list "profile"))
  (definitions defs)
  (substitutes (list "https://example.org/subs") (list "k-1:mldsa65-ed25519:AAAA"))
  (authorized-keys (list "deploy-1:mldsa65-ed25519:BBBB"))
  (file-systems (list (file-system "/var/cache" "tmpfs" "tmpfs" (mount-options "size=16m") (create-mount-point))))
  (services (list {services})))
"#
        )
    }

    #[test]
    fn an_operating_system_folds_its_services_into_a_manifest() {
        let os = evaluate_operating_system(&system(
            r#"(service app-service-type) (simple-service "port" app-service-type "9090")"#,
        ))
        .unwrap();
        let m = &os.manifest;
        assert_eq!(m.ir_version, 2);
        assert_eq!(m.host_name.as_deref(), Some("testhost"));
        assert_eq!(m.kernel_arguments, ["quiet"]);
        // Five referenced outputs: the generation's packages and roots.
        assert_eq!(m.packages.len(), 5);
        assert_eq!(os.plan.roots.len(), 5);
        assert_eq!(os.roots.len(), 5);
        let kernel = &m.provenance["kernel"];
        assert!(kernel.starts_with("/ruix/store/") && kernel.ends_with("-linux-out/bzImage"));
        assert!(m.packages.contains(&m.provenance["profile"]));
        let app = &m.services["app"];
        assert!(app.command[0].starts_with("/ruix/store/") && app.command[0].ends_with("/bin/app"));
        // Extended by the simple service: the port is 9090, not 8080.
        assert_eq!(app.command[1..], ["--port", "9090"]);
        assert_eq!(app.user, "app");
        assert!(app.isolated);
        assert_eq!(app.environment["TZ"], "Europe/London");
        assert!(app.environment["CONFIG"].ends_with("-profile-out/etc/app.toml"));
        assert!(app.actions["check"][0].ends_with("/bin/app"));
        assert_eq!(m.accounts["app"].gid, 900);
        assert!(m.accounts["app"].shell.ends_with("-app-out/bin/sh"));
        assert_eq!(m.accounts["app"].password.as_deref(), Some("$6$s$h"));
        assert_eq!(m.groups["app"].gid, 900);
        assert_eq!(m.secrets["/run/secrets/app/token"].mode, 0o400);
        assert_eq!(m.static_files["/etc/hostname"], "testhost\n");
        assert!(
            m.static_files["/etc/ruix/substitutes"].contains("url = https://example.org/subs\n")
        );
        assert!(m.static_files["/etc/ruix/authorized-keys"].starts_with("deploy-1:"));
        assert_eq!(m.file_systems[0].options, ["size=16m"]);
        assert!(m.file_systems[0].create_mount_point);
        assert!(matches!(
            &m.activation[0],
            ActivationAction::CreateDirectory { owner: Some(o), mode: 0o700, .. } if o == "app"
        ));
        // Deterministic.
        let again = evaluate_operating_system(&system(
            r#"(service app-service-type) (simple-service "port" app-service-type "9090")"#,
        ))
        .unwrap();
        assert_eq!(again.manifest.id().unwrap(), m.id().unwrap());
    }

    #[test]
    fn containers_lower_with_their_limits() {
        let source = system(
            r#"(simple-service "web" steelman-root-service-type
                 (list (steelman-service "web" (list (file-append "app" "/bin/web"))
                         (user "app") (writable-paths "/var/lib/app")
                         (container (readable-paths "/run/backend") (memory-limit-mib 64)
                                    (task-limit 32) (cpu-weight 50)
                                    (allowed-system-calls "clock_adjtime")))
                       (steelman-service "proxy" (list (file-append "app" "/bin/proxy"))
                         (user "app") (container (host-network)))))
               (service app-service-type)"#,
        );
        let m = evaluate_operating_system(&source).unwrap().manifest;
        let web = m.services["web"].container.as_ref().unwrap();
        assert_eq!(web.network, ruix_common::ContainerNetwork::None);
        assert_eq!(web.memory_max, Some(64 << 20));
        assert_eq!(web.pids_max, Some(32));
        assert_eq!(web.cpu_weight, Some(50));
        assert!(web.readable.contains("/run/backend"));
        assert!(web.system_calls.contains("clock_adjtime"));
        let proxy = m.services["proxy"].container.as_ref().unwrap();
        assert_eq!(proxy.network, ruix_common::ContainerNetwork::Host);
        assert_eq!(proxy.memory_max, None);
        assert!(m.services["app"].container.is_none());
        // Refused: an unknown system call, a path the container provides.
        for bad in [
            r#"(container (allowed-system-calls "read"))"#,
            r#"(container (readable-paths "/etc/ssl"))"#,
            r#"(no-sandbox) (container)"#,
        ] {
            let source = system(&format!(
                r#"(simple-service "x" steelman-root-service-type
                     (list (steelman-service "x" (list (file-append "app" "/bin/x")) (user "root") {bad})))"#
            ));
            assert!(evaluate_operating_system(&source).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_web_service_types_lower_to_containers() {
        let web = include_str!("../../../scheme/lib/services/web.scm");
        let source = system(
            r#"(service acme-service-type
                 (acme-configuration "admin@example.org"
                   (list (acme-certificate "web" (list "example.org" "*.example.org")))))
               (service reverse-proxy-service-type
                 (reverse-proxy-configuration
                   (list (proxy-route "app.example.org" (unix-backend "/run/app" "http.sock"))
                         (proxy-route "git.example.org" (tcp-backend "127.0.0.1:3000")))))"#,
        )
        .replace(
            "(text-file \"app\"",
            "(text-file \"ruix-web-0.1.0\" \"x86_64-linux\" \"writer\" \"web\")\n   (text-file \"app\"",
        );
        let m = evaluate_operating_system(&format!("{web}\n{source}"))
            .unwrap()
            .manifest;
        let acme = &m.services["acme"];
        assert!(acme.command[0].ends_with("-ruix-web-0.1.0-out/bin/ruix-acme"));
        assert!(
            acme.command
                .windows(2)
                .any(|w| w == ["--certificate", "web=example.org,*.example.org"])
        );
        assert!(
            acme.command
                .windows(2)
                .any(|w| w == ["--email", "admin@example.org"])
        );
        assert_eq!(acme.user, "acme");
        assert!(acme.secrets.contains("/run/secrets/acme/cloudflare-token"));
        let container = acme.container.as_ref().unwrap();
        assert_eq!(container.network, ruix_common::ContainerNetwork::Host);
        assert_eq!(container.memory_max, Some(128 << 20));
        let proxy = &m.services["reverse-proxy"];
        assert!(
            proxy
                .command
                .windows(2)
                .any(|w| w == ["--route", "app.example.org=unix:/run/app/http.sock"])
        );
        assert!(
            proxy
                .command
                .windows(2)
                .any(|w| w == ["--route", "git.example.org=http://127.0.0.1:3000"])
        );
        assert!(proxy.capabilities.contains("net_bind_service"));
        let readable = &proxy.container.as_ref().unwrap().readable;
        assert!(readable.contains("/var/lib/acme/certificates") && readable.contains("/run/app"));
        assert!(
            m.accounts["ruix-proxy"]
                .supplementary_groups
                .contains("acme")
        );
    }

    #[test]
    fn wasm_services_lower_to_runner_containers() {
        let wasm = include_str!("../../../scheme/lib/services/wasm.scm");
        let source = system(
            r#"(service wasm-service-type
                 (wasm-service-configuration "hello" 980
                   (file-append "app" "/lib/wasm/hello.wasm")
                   (wasm-environment (list (list "GREETING" "hi")))
                   (wasm-directories (list "/var/lib/hello" "/data"))
                   (wasm-read-only-directories (list "/srv/hello" "/static"))
                   (wasm-secrets "token")
                   (wasm-memory-mib 64)))
               (service wasm-service-type
                 (wasm-service-configuration "job" 981 (file-append "app" "/lib/wasm/job.wasm")
                   (wasm-command "--once")
                   (wasm-connect "10.0.0.1:5432")))"#,
        )
        .replace(
            "(text-file \"app\"",
            "(text-file \"ruix-wasm-0.1.0\" \"x86_64-linux\" \"writer\" \"wasm\")\n   (text-file \"app\"",
        );
        let m = evaluate_operating_system(&format!("{wasm}\n{source}"))
            .unwrap()
            .manifest;
        let hello = &m.services["hello"];
        assert!(hello.command[0].ends_with("-ruix-wasm-0.1.0-out/bin/ruix-wasm"));
        assert_eq!(hello.command[1], "serve");
        assert!(hello.command[2].ends_with("/lib/wasm/hello.wasm"));
        let pairs: Vec<[&str; 2]> = hello
            .command
            .windows(2)
            .map(|w| [w[0].as_str(), w[1].as_str()])
            .collect();
        for expected in [
            ["--unix", "/run/hello/http.sock"],
            ["--dir", "/var/lib/hello::/data"],
            ["--dir-ro", "/srv/hello::/static"],
            ["--dir-ro", "/run/secrets/hello::/secrets"],
            ["--env", "GREETING=hi"],
            ["--memory-mib", "64"],
            ["--timeout-seconds", "30"],
        ] {
            assert!(
                pairs.contains(&expected),
                "{expected:?} in {:?}",
                hello.command
            );
        }
        assert_eq!(hello.user, "hello");
        assert!(hello.writable.contains("/run/hello") && hello.writable.contains("/var/lib/hello"));
        assert!(hello.secrets.contains("/run/secrets/hello/token"));
        let container = hello.container.as_ref().unwrap();
        assert_eq!(container.network, ruix_common::ContainerNetwork::None);
        assert!(container.readable.contains("/srv/hello"));
        assert_eq!(m.secrets["/run/secrets/hello/token"].owner, "hello");
        let job = &m.services["job"];
        assert_eq!(job.command[1], "run");
        assert!(job.one_shot);
        assert!(
            job.command
                .ends_with(&["--".to_string(), "--once".to_string()])
        );
        assert_eq!(
            job.container.as_ref().unwrap().network,
            ruix_common::ContainerNetwork::Host
        );
    }

    #[test]
    fn one_shot_services_modes_checks_and_log_rotation_lower() {
        let source = system(
            r##"(simple-service "net" steelman-root-service-type
                 (list (steelman-service "networking" (list (file-append "app" "/bin/up"))
                         (user "root") (one-shot) (stop-command (file-append "app" "/bin/down")))))
               (simple-service "hook" etc-service-type (list (etc-file "/etc/ruix/hook" "#!/bin/sh\n" 493)))"##,
        )
        .replace(
            "(create-mount-point))))",
            "(create-mount-point) (check-with (file-append \"tools\" \"/sbin/e2fsck\")))))\n  (service-log-rotation 65536 2)",
        );
        let m = evaluate_operating_system(&source).unwrap().manifest;
        let net = &m.services["networking"];
        assert!(net.one_shot);
        assert!(net.stop_command[0].ends_with("-app-out/bin/down"));
        assert_eq!(m.static_file_modes["/etc/ruix/hook"], 0o755);
        assert!(
            m.file_systems[0]
                .check
                .as_ref()
                .unwrap()
                .ends_with("/sbin/e2fsck")
        );
        assert_eq!(m.log_rotation.unwrap().size, 65536);
    }

    #[test]
    fn copies_kernel_settings_and_the_system_log_lower() {
        let source = system(
            r##"(simple-service "x" activation-service-type
                 (list (activation-copy (file-append "app" "/key") "/var/lib/key" 384 (owner "root") (if-missing))
                       (kernel-setting "/proc/sys/kernel/modules_disabled" "1")))
               (simple-service "log" system-log-service-type (list (list 65536 2)))"##,
        );
        let m = evaluate_operating_system(&source).unwrap().manifest;
        assert_eq!(m.system_log.unwrap().keep, 2);
        assert!(m.activation.iter().any(|a| matches!(
            a,
            ActivationAction::Copy { source, mode: 0o600, if_missing: true, owner: Some(o), .. }
                if source.ends_with("-app-out/key") && o == "root"
        )));
        assert!(m.activation.contains(&ActivationAction::KernelSetting {
            path: "/proc/sys/kernel/modules_disabled".into(),
            value: "1".into(),
        }));
    }

    #[test]
    fn operating_system_mistakes_are_refused() {
        for bad in ["/etc/passwd", "/proc/sys/../../etc/passwd"] {
            let setting = format!(
                r#"(simple-service "x" activation-service-type (list (kernel-setting "{bad}" "1")))"#
            );
            let error = evaluate_operating_system(&system(&setting)).unwrap_err();
            assert!(
                error.to_string().contains("invalid kernel setting"),
                "{error}"
            );
        }
        for (services, expected) in [
            (
                r#"(simple-service "x" steelman-root-service-type (list (steelman-service "x" (list "/bin/x"))))"#,
                "runs as root only",
            ),
            (
                r#"(simple-service "x" steelman-root-service-type (list (steelman-service "x" (list (file-append "nope" "/bin/x")) (user "root"))))"#,
                "not among the operating system's definitions",
            ),
            (
                r#"(simple-service "x" steelman-root-service-type (list (steelman-service "x" (list "/bin/x") (user "ghost"))))"#,
                "user ghost is not an account",
            ),
            (
                r#"(simple-service "x" etc-service-type (list (etc-file "/var/x" "y")))"#,
                "not under /etc/",
            ),
            (
                r#"(simple-service "x" secret-service-type (list (secret "/run/secrets/x" "root" "root" 420)))"#,
                "gives other accounts access",
            ),
            (
                r#"(simple-service "x" etc-service-type (list (etc-file "/etc/hostname" "other")))"#,
                "conflicting etc file /etc/hostname",
            ),
        ] {
            let err = evaluate_operating_system(&system(services))
                .unwrap_err()
                .to_string();
            assert!(err.contains(expected), "{expected}: {err}");
        }
    }
}
