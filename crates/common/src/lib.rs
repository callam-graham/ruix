//! Versioned build-plan data and deterministic derivation identities.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Debug, Error)]
#[error("{0}")]
pub struct Error(pub String);
type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BuildPlan {
    pub ir_version: u32,
    pub derivations: Vec<Derivation>,
    pub roots: Vec<OutputRef>,
    /// IR v5: where the orchestrator may fetch each named seed. This is
    /// metadata, not identity: seed store paths depend only on name and
    /// SHA-256, so mirrors can change without rebuilding anything.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_map"
    )]
    pub sources: BTreeMap<String, SourceSpec>,
    /// Phase 17: `(replacement old new)` declarations whose `old` output is
    /// in the plan. After building, every root whose run-time closure holds
    /// `old` is grafted onto `new` (each `new` is also a root).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replacements: Vec<Replacement>,
    /// Phase 17: vulnerability-database identities, by derivation ID.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_map"
    )]
    pub identities: BTreeMap<String, SecurityIdentity>,
}

/// A package output replaced by another (a security fix delivered by
/// grafting instead of rebuilding dependants).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Replacement {
    pub old: OutputRef,
    pub new: OutputRef,
}

/// How vulnerability databases know a package.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SecurityIdentity {
    /// The package's name in the recipes.
    pub package: String,
    /// Its CPE 2.3 name (`cpe:2.3:a:<vendor>:<product>:<version>`), as NVD
    /// lists it.
    pub cpe: String,
    /// CVEs its vendored patches fix (named in their file names or text).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub fixed: BTreeSet<String>,
}

impl SecurityIdentity {
    /// (part, vendor, product, version) of the CPE name, if well formed.
    pub fn cpe_parts(&self) -> Option<(&str, &str, &str, &str)> {
        let parts: Vec<&str> = self.cpe.split(':').collect();
        match parts.as_slice() {
            ["cpe", "2.3", part, vendor, product, version, ..]
                if ["a", "o", "h"].contains(part)
                    && !vendor.is_empty()
                    && !product.is_empty()
                    && !version.is_empty() =>
            {
                Some((part, vendor, product, version))
            }
            _ => None,
        }
    }
}

/// The CVE IDs (`CVE-YYYY-NNNN...`) named in `text`.
pub fn cve_ids(text: &str) -> BTreeSet<String> {
    let bytes = text.as_bytes();
    let mut found = BTreeSet::new();
    let mut i = 0;
    while let Some(at) = text[i..].find("CVE-") {
        let start = i + at;
        let mut j = start + 4;
        let year = bytes[j..].iter().take_while(|b| b.is_ascii_digit()).count();
        j += year;
        if year == 4 && bytes.get(j) == Some(&b'-') {
            let number = bytes[j + 1..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if number >= 4 {
                found.insert(text[start..j + 1 + number].to_owned());
            }
        }
        i = start + 4;
    }
    found
}
/// A pinned upstream location for a seed, used by the orchestrator only.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceSpec {
    pub sha256: String,
    pub urls: Vec<String>,
    /// `source` for upstream source archives, `binary` for prebuilt bytes.
    pub content: String,
    /// A Git commit instead of URLs (Phase 14): the seed is a tree seed
    /// whose `sha256` is the `ruix-tree-v1` content hash of the commit's
    /// tree, as `git archive` exports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitSource>,
}
/// A Git repository and a full commit ID.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GitSource {
    pub url: String,
    pub commit: String,
}
/// The reserved builder input naming orchestrator built-ins (IR v5).
pub const BUILTIN_BUILDER: &str = "builtin";
/// Built-ins run inside the trusted orchestrator and need no builder seed.
pub const BUILTINS: &[&str] = &["unpack", "graft"];
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Derivation {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
    pub name: String,
    pub system: String,
    pub builder: BuilderRef,
    pub args: Vec<String>,
    #[serde(deserialize_with = "unique_map")]
    pub env: BTreeMap<String, String>,
    #[serde(deserialize_with = "unique_map")]
    pub inputs: BTreeMap<String, Input>,
    #[serde(deserialize_with = "unique_map")]
    pub outputs: BTreeMap<String, Output>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_map"
    )]
    pub mounts: BTreeMap<String, RuntimeMount>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phases: Vec<BuildPhase>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BuildPhase {
    pub name: String,
    pub argv: Vec<String>,
    #[serde(deserialize_with = "unique_map")]
    pub env: BTreeMap<String, String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input_paths: Vec<InputPath>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub installs: Vec<FileInstall>,
    #[serde(default, skip_serializing_if = "ConfigureOptions::is_empty")]
    pub configure_options: ConfigureOptions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_directory: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generated_files: Vec<GeneratedFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub derived_env: Vec<DerivedEnv>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<BuildOperation>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "kebab-case", deny_unknown_fields)]
pub enum BuildOperation {
    Mkdir {
        path: String,
    },
    CopyTree {
        input: String,
        source: String,
        path: String,
        #[serde(default)]
        make_writable: bool,
    },
    Symlink {
        target: String,
        path: String,
    },
    AppletSymlinks {
        input: String,
        path: String,
    },
    ReplaceOne {
        input: String,
        path: String,
        token: String,
        replacement: String,
    },
    CopyFile {
        input: String,
        source: String,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<u32>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GeneratedFile {
    pub path: String,
    pub contents: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub content_parts: Vec<GeneratedFilePart>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum GeneratedFilePart {
    Literal {
        text: String,
    },
    InputPath {
        input: String,
        components: Vec<String>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DerivedEnv {
    pub key: String,
    pub format: String,
    pub input_paths: Vec<InputPath>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConfigureOptions {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<ConfigureValue>,
}
impl ConfigureOptions {
    fn is_empty(&self) -> bool {
        self.flags.is_empty() && self.values.is_empty()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConfigureValue {
    pub key: String,
    pub value: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InputPath {
    pub input: String,
    pub components: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FileInstall {
    pub output: String,
    pub sources: Vec<String>,
    pub destinations: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RuntimeMount {
    pub input: String,
    pub path: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BuilderRef {
    pub input: String,
    pub path: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Input {
    Seed { sha256: String, name: String },
    SeedTree { sha256: String, name: String },
    Derivation { id: String, output: String },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Output {
    Ordinary,
    Fixed { sha256: String },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct OutputRef {
    pub id: String,
    pub output: String,
}

/// Provisional Phase 4 system description. Collections whose order has no
/// semantic meaning use BTreeMap/BTreeSet for canonical, reproducible encoding.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SystemManifest {
    pub ir_version: u32,
    pub name: String,
    pub packages: BTreeSet<String>,
    pub accounts: BTreeMap<String, AccountSpec>,
    pub static_files: BTreeMap<String, String>,
    pub activation: Vec<ActivationAction>,
    pub services: BTreeMap<String, ServiceSpec>,
    pub provenance: BTreeMap<String, String>,
    // Version 2 (`operating-system`) fields. They are absent from version 1
    // manifests, so those keep their encodings and IDs.
    /// The machine's host name, set by `steelman` at boot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_name: Option<String>,
    /// Extra kernel command-line arguments for this generation's boot entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kernel_arguments: Vec<String>,
    /// Groups by name. With groups declared, every account's `gid` must be
    /// one of them (or 0, root's).
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_map"
    )]
    pub groups: BTreeMap<String, GroupSpec>,
    /// File systems `steelman` mounts at boot (in mount-point order) and
    /// unmounts at shutdown. `/` is mounted by the initramfs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file_systems: Vec<FileSystemSpec>,
    /// Swap devices or files `steelman` enables at boot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub swap_devices: Vec<String>,
    /// Secrets by path (under `/run/secrets/`): only their owner and mode;
    /// their contents never enter the store or the manifest.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_map"
    )]
    pub secrets: BTreeMap<String, SecretSpec>,
    /// Modes of static files other than 0644 (0755 for scripts).
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_map"
    )]
    pub static_file_modes: BTreeMap<String, u32>,
    /// Size-based rotation of the services' logs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_rotation: Option<LogRotation>,
    /// Keep the system log (`/var/log/messages`): `steelman` takes
    /// programs' messages at `/dev/log` and the kernel's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_log: Option<LogRotation>,
}

/// Rotate a service's log at `size` bytes, keeping `keep` old logs
/// (`<service>.log.1` newest).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LogRotation {
    pub size: u64,
    pub keep: u32,
}

impl LogRotation {
    /// Without a declared rotation: 1 MiB, three old logs.
    pub const DEFAULT: LogRotation = LogRotation {
        size: 1 << 20,
        keep: 3,
    };
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AccountSpec {
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
    /// Names of further groups (version 2), which must be declared.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub supplementary_groups: BTreeSet<String>,
    /// The initial password, as a crypt(3) hash (Phase 27). A password the
    /// running system already has for the account (set with `passwd`) is
    /// kept instead: see [`keep_passwords`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

/// Whether `hash` may be an account's crypt(3) password hash in
/// `/etc/shadow`: `$id$...`, without the file's separators.
pub fn valid_password_hash(hash: &str) -> bool {
    hash.starts_with('$')
        && hash.len() > 3
        && !hash.contains([':', '\n', '\r'])
        && hash.chars().all(|c| c.is_ascii_graphic())
}

/// `new`'s `/etc/shadow` with the entries of `old` (the running system's)
/// whose password field is a hash (not `*`, `!...` or empty) in place of
/// those for the same accounts: a password set with `passwd` survives
/// activation and reboots, and a declared password is only the initial
/// one, as in Guix. Accounts `new` does not have are dropped.
pub fn keep_passwords(old: &str, new: &str) -> String {
    let kept: BTreeMap<&str, &str> = old
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(3, ':');
            let name = fields.next()?;
            let hash = fields.next()?;
            (!name.is_empty() && valid_password_hash(hash)).then_some((name, line))
        })
        .collect();
    new.lines()
        .map(|line| {
            let name = line.split(':').next().unwrap_or("");
            format!("{}\n", kept.get(name).copied().unwrap_or(line))
        })
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GroupSpec {
    pub gid: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FileSystemSpec {
    /// `/dev/...`, `LABEL=<ext2/3/4 label>`, or a name for virtual file
    /// systems (`tmpfs`, `none`).
    pub device: String,
    pub mount_point: String,
    #[serde(rename = "type")]
    pub fs_type: String,
    /// Mount options (`ro`, `nosuid`, `size=64m`, ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// Create the mount point if it is missing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub create_mount_point: bool,
    /// A checker (`e2fsck`) run as `<check> -p <device>` before mounting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SecretSpec {
    /// Owning account and group (names).
    pub owner: String,
    pub group: String,
    /// File mode; never readable or writable by other accounts.
    pub mode: u32,
}

/// Where secrets live on a running machine: a RAM-only file system.
pub const SECRETS_DIR: &str = "/run/secrets";

/// Linux capability names (without `CAP_`, lower case), by number.
pub const CAPABILITIES: [&str; 41] = [
    "chown",
    "dac_override",
    "dac_read_search",
    "fowner",
    "fsetid",
    "kill",
    "setgid",
    "setuid",
    "setpcap",
    "linux_immutable",
    "net_bind_service",
    "net_broadcast",
    "net_admin",
    "net_raw",
    "ipc_lock",
    "ipc_owner",
    "sys_module",
    "sys_rawio",
    "sys_chroot",
    "sys_ptrace",
    "sys_pacct",
    "sys_admin",
    "sys_boot",
    "sys_nice",
    "sys_resource",
    "sys_time",
    "sys_tty_config",
    "mknod",
    "lease",
    "audit_write",
    "audit_control",
    "setfcap",
    "mac_override",
    "mac_admin",
    "syslog",
    "wake_alarm",
    "block_suspend",
    "audit_read",
    "perfmon",
    "bpf",
    "checkpoint_restore",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ActivationAction {
    CreateDirectory {
        path: String,
        mode: u32,
        /// Owning account and group (version 2); root's by default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    Link {
        source: String,
        target: String,
    },
    Exec {
        name: String,
        argv: Vec<String>,
        inputs: BTreeSet<String>,
        outputs: BTreeSet<String>,
    },
    /// Copy a file, in one step (version 2): the target is never there
    /// incomplete or without its owner and mode.
    Copy {
        source: String,
        target: String,
        mode: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        /// Leave a target that is there and not empty alone.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        if_missing: bool,
    },
    /// Write a kernel setting, a file under /proc/sys/ or /sys/ (version 2).
    KernelSetting {
        path: String,
        value: String,
    },
}

/// Lowered runtime service. Its `requires` graph is separate from service
/// composition, which produces the manifest containing this map.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ServiceSpec {
    pub command: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_map"
    )]
    pub environment: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub requires: BTreeSet<String>,
    pub user: String,
    pub group: String,
    pub restart_limit: u32,
    // Version 2 fields.
    /// Run in a sandbox: a private mount namespace with a read-only root
    /// file system (except `writable`), a private `/tmp`, no new
    /// privileges and no capabilities but `capabilities`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub isolated: bool,
    /// Paths the sandboxed service may write.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub writable: BTreeSet<String>,
    /// Capabilities the service keeps (names from [`CAPABILITIES`]).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub capabilities: BTreeSet<String>,
    /// Secrets (manifest `secrets` paths) that must be present before the
    /// service starts.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub secrets: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_directory: Option<String>,
    /// Named actions (`ruix ctl action <service> <name>`): commands run
    /// with the service's account and sandbox.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "unique_map"
    )]
    pub actions: BTreeMap<String, Vec<String>>,
    /// Runs to completion (it is up once it exits successfully), like
    /// network configuration; `stop_command` undoes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub one_shot: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stop_command: Vec<String>,
    /// Run as a container (Phase 22): the isolated sandbox, plus its own
    /// PID, IPC, UTS, cgroup and (unless `network` is host) network
    /// namespaces, a root file system holding only its store closure and
    /// declared paths, cgroup limits and a system call filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<ContainerSpec>,
}

/// How a container reaches the network.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ContainerNetwork {
    /// Its own network namespace with only the loopback interface: it is
    /// reached through Unix sockets in shared directories.
    #[default]
    None,
    /// The machine's network.
    Host,
}

/// A service container's extra declarations (see [`ServiceSpec::container`]).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ContainerSpec {
    #[serde(default)]
    pub network: ContainerNetwork,
    /// Store paths visible in the container: the run-time closure of the
    /// store paths the service names. `ruix system build` fills it in.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub store_paths: BTreeSet<String>,
    /// Further paths of the machine visible read-only (directories holding
    /// other services' sockets, for example).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub readable: BTreeSet<String>,
    /// cgroup limits: memory in bytes (`memory.max`), the number of tasks
    /// (`pids.max`) and the CPU weight (`cpu.weight`, 1 to 10000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_max: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pids_max: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_weight: Option<u32>,
    /// System calls the container's filter refuses by default
    /// ([`REFUSED_SYSTEM_CALLS`]) that this service may make.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub system_calls: BTreeSet<String>,
}

impl ContainerSpec {
    /// Whether it sets any cgroup limit.
    pub fn limits(&self) -> bool {
        self.memory_max.is_some() || self.pids_max.is_some() || self.cpu_weight.is_some()
    }
}

/// System calls a container may not make unless it declares them (in
/// [`ContainerSpec::system_calls`]): those that change the kernel or the
/// machine (modules, kexec, reboot, swap, clock, host name), mount file
/// systems or enter namespaces, inspect other processes (ptrace,
/// process_vm_*), and the large kernel interfaces containers rarely need
/// (BPF, perf, keyrings, userfaultfd, io_uring). Close to the defaults of
/// Docker and systemd's `@system-service`. `clone` creating namespaces and
/// non-native system calls (i386, x32) are refused as well.
pub const REFUSED_SYSTEM_CALLS: [&str; 46] = [
    "acct",
    "add_key",
    "adjtimex",
    "bpf",
    "clock_adjtime",
    "clock_settime",
    "delete_module",
    "finit_module",
    "fsconfig",
    "fsmount",
    "fsopen",
    "fspick",
    "init_module",
    "io_uring_enter",
    "io_uring_register",
    "io_uring_setup",
    "ioperm",
    "iopl",
    "kcmp",
    "kexec_file_load",
    "kexec_load",
    "keyctl",
    "lookup_dcookie",
    "mount",
    "mount_setattr",
    "move_mount",
    "name_to_handle_at",
    "open_by_handle_at",
    "open_tree",
    "perf_event_open",
    "pivot_root",
    "process_vm_readv",
    "process_vm_writev",
    "ptrace",
    "quotactl",
    "reboot",
    "request_key",
    "setdomainname",
    "sethostname",
    "setns",
    "settimeofday",
    "swapoff",
    "swapon",
    "syslog",
    "umount2",
    "unshare",
];

impl ServiceSpec {
    fn uses_v2(&self) -> bool {
        self.container.is_some()
            || self.isolated
            || !self.writable.is_empty()
            || !self.capabilities.is_empty()
            || !self.secrets.is_empty()
            || self.working_directory.is_some()
            || !self.actions.is_empty()
            || self.one_shot
            || !self.stop_command.is_empty()
    }
}

/// A valid host name: dot-separated labels of letters, digits and inner
/// hyphens.
pub fn host_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// A container's paths: absolute, distinct, and none inside another (a
/// container's root is assembled from them, so nesting would create
/// directories on the machine's own file system).
fn validate_container(id: &str, service: &ServiceSpec, container: &ContainerSpec) -> Result<()> {
    if !service.isolated {
        return Err(Error(format!(
            "service {id}: a container is always isolated"
        )));
    }
    if let Some(path) = container.store_paths.iter().find(|p| {
        !p.strip_prefix("/ruix/store/")
            .is_some_and(|n| !n.is_empty() && !n.contains('/'))
    }) {
        return Err(Error(format!("service {id}: invalid store path {path}")));
    }
    if let Some(path) = container.readable.iter().find(|p| !root_path(p)) {
        return Err(Error(format!("service {id}: invalid readable path {path}")));
    }
    if let Some(call) = container
        .system_calls
        .iter()
        .find(|c| !REFUSED_SYSTEM_CALLS.contains(&c.as_str()))
    {
        return Err(Error(format!(
            "service {id}: {call} is not a system call containers are refused"
        )));
    }
    if container
        .cpu_weight
        .is_some_and(|w| !(1..=10000).contains(&w))
        || container.memory_max == Some(0)
        || container.pids_max == Some(0)
    {
        return Err(Error(format!("service {id}: invalid container limits")));
    }
    // Paths the container's root is built from, besides the store.
    let reserved = ["/dev", "/proc", "/tmp", "/etc", "/ruix", "/ruix/store"];
    let paths: Vec<&str> = container
        .readable
        .iter()
        .chain(&service.writable)
        .chain(&service.secrets)
        .map(String::as_str)
        .collect();
    for (i, a) in paths.iter().enumerate() {
        let inside = |a: &str, b: &str| a == b || a.starts_with(&format!("{b}/"));
        if let Some(r) = reserved.iter().find(|r| inside(a, r) || inside(r, a)) {
            return Err(Error(format!(
                "service {id}: container path {a} overlaps {r}, which the container provides"
            )));
        }
        if let Some(b) = paths[i + 1..].iter().find(|b| inside(a, b) || inside(b, a)) {
            return Err(Error(format!(
                "service {id}: container paths {a} and {b} overlap"
            )));
        }
    }
    Ok(())
}

impl SystemManifest {
    fn uses_v2(&self) -> bool {
        self.host_name.is_some()
            || !self.kernel_arguments.is_empty()
            || !self.groups.is_empty()
            || !self.file_systems.is_empty()
            || !self.swap_devices.is_empty()
            || !self.secrets.is_empty()
            || !self.static_file_modes.is_empty()
            || self.log_rotation.is_some()
            || self.system_log.is_some()
            || self
                .accounts
                .values()
                .any(|a| !a.supplementary_groups.is_empty())
            || self.activation.iter().any(|a| {
                matches!(a, ActivationAction::CreateDirectory { owner, group, .. }
                    if owner.is_some() || group.is_some())
                    || matches!(
                        a,
                        ActivationAction::Copy { .. } | ActivationAction::KernelSetting { .. }
                    )
            })
            || self.services.values().any(ServiceSpec::uses_v2)
    }

    /// The uid of an account name (`root` is always 0).
    pub fn account_uid(&self, account: &str) -> Option<u32> {
        match self.accounts.get(account) {
            Some(spec) => Some(spec.uid),
            None => (account == "root").then_some(0),
        }
    }

    /// The gid of a group name: a declared group, `root` (0), or, in a
    /// manifest without declared groups, an account's name for its own
    /// primary group.
    pub fn group_gid(&self, group: &str) -> Option<u32> {
        if let Some(spec) = self.groups.get(group) {
            return Some(spec.gid);
        }
        if group == "root" {
            return Some(0);
        }
        if self.groups.is_empty() {
            return self.accounts.get(group).map(|a| a.gid);
        }
        None
    }

    fn validate_v2(&self) -> Result<()> {
        if let Some(host) = &self.host_name
            && !host_name(host)
        {
            return Err(Error(format!("invalid host name {host:?}")));
        }
        for argument in &self.kernel_arguments {
            if argument.is_empty()
                || argument
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control())
                || argument.starts_with("ruix_generation=")
            {
                return Err(Error(format!("invalid kernel argument {argument:?}")));
            }
        }
        let mut gids = BTreeSet::new();
        for (group, spec) in &self.groups {
            if !name(group) || group == "root" || spec.gid == 0 {
                return Err(Error(format!("invalid group {group}")));
            }
            if !gids.insert(spec.gid) {
                return Err(Error(format!("duplicate group gid {}", spec.gid)));
            }
        }
        for (account, spec) in &self.accounts {
            if !self.groups.is_empty() && spec.gid != 0 && !gids.contains(&spec.gid) {
                return Err(Error(format!(
                    "account {account}: primary gid {} is not a declared group",
                    spec.gid
                )));
            }
            if let Some(group) = spec
                .supplementary_groups
                .iter()
                .find(|g| !self.groups.contains_key(*g) && *g != "root")
            {
                return Err(Error(format!(
                    "account {account}: undeclared group {group}"
                )));
            }
        }
        for (path, mode) in &self.static_file_modes {
            if !self.static_files.contains_key(path)
                || !matches!(*mode, 0o644 | 0o755 | 0o600 | 0o700)
            {
                return Err(Error(format!(
                    "invalid mode {mode:o} for static file {path}"
                )));
            }
        }
        if [&self.log_rotation, &self.system_log]
            .into_iter()
            .flatten()
            .any(|r| r.size < 4096 || r.keep == 0 || r.keep > 100)
        {
            return Err(Error(
                "log rotation needs a size of at least 4096 bytes and 1 to 100 old logs".into(),
            ));
        }
        let mut mount_points = BTreeSet::new();
        for fs in &self.file_systems {
            let ok = (fs.mount_point == "/" || root_path(&fs.mount_point))
                && !fs.device.is_empty()
                && !fs
                    .device
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control())
                && name(&fs.fs_type)
                && fs
                    .options
                    .iter()
                    .all(|o| !o.is_empty() && !o.contains(',') && !o.chars().any(char::is_control))
                && fs.check.as_ref().is_none_or(|c| root_path(c));
            if !ok {
                return Err(Error(format!("invalid file system {}", fs.mount_point)));
            }
            if !mount_points.insert(fs.mount_point.as_str()) {
                return Err(Error(format!(
                    "file system {} listed twice",
                    fs.mount_point
                )));
            }
        }
        for swap in &self.swap_devices {
            if !(root_path(swap) || swap.starts_with("LABEL="))
                || swap.contains(char::is_whitespace)
            {
                return Err(Error(format!("invalid swap device {swap}")));
            }
        }
        for (path, secret) in &self.secrets {
            let under = path
                .strip_prefix(SECRETS_DIR)
                .is_some_and(|rest| rest.starts_with('/'));
            if !under || !root_path(path) {
                return Err(Error(format!("secret {path} is not under {SECRETS_DIR}/")));
            }
            if self.account_uid(&secret.owner).is_none() || self.group_gid(&secret.group).is_none()
            {
                return Err(Error(format!(
                    "secret {path}: unknown owner {} or group {}",
                    secret.owner, secret.group
                )));
            }
            if secret.mode > 0o777 || secret.mode & 0o007 != 0 {
                return Err(Error(format!(
                    "secret {path}: mode {:o} gives other accounts access",
                    secret.mode
                )));
            }
        }
        for action in &self.activation {
            if let ActivationAction::CreateDirectory {
                path, owner, group, ..
            }
            | ActivationAction::Copy {
                target: path,
                owner,
                group,
                ..
            } = action
                && (owner
                    .as_ref()
                    .is_some_and(|o| self.account_uid(o).is_none())
                    || group.as_ref().is_some_and(|g| self.group_gid(g).is_none()))
            {
                return Err(Error(format!(
                    "activation of {path}: unknown owner or group"
                )));
            }
        }
        for (id, service) in &self.services {
            if self.account_uid(&service.user).is_none() {
                return Err(Error(format!(
                    "service {id}: user {} is not an account",
                    service.user
                )));
            }
            if self.group_gid(&service.group).is_none() {
                return Err(Error(format!(
                    "service {id}: group {} is not a group",
                    service.group
                )));
            }
            if let Some(path) = service.writable.iter().find(|p| !root_path(p)) {
                return Err(Error(format!("service {id}: invalid writable path {path}")));
            }
            if !service.capabilities.is_empty() && !service.isolated {
                return Err(Error(format!(
                    "service {id}: capabilities are only kept by an isolated service"
                )));
            }
            if let Some(cap) = service
                .capabilities
                .iter()
                .find(|c| !CAPABILITIES.contains(&c.as_str()))
            {
                return Err(Error(format!("service {id}: unknown capability {cap}")));
            }
            if let Some(secret) = service
                .secrets
                .iter()
                .find(|s| !self.secrets.contains_key(*s))
            {
                return Err(Error(format!("service {id}: undeclared secret {secret}")));
            }
            if service
                .working_directory
                .as_ref()
                .is_some_and(|d| d != "/" && !root_path(d))
            {
                return Err(Error(format!("service {id}: invalid working directory")));
            }
            if let Some(container) = &service.container {
                validate_container(id, service, container)?;
            }
            if !service.stop_command.is_empty() && !service.one_shot {
                return Err(Error(format!(
                    "service {id}: only a one-shot service has a stop command"
                )));
            }
            if service
                .stop_command
                .iter()
                .any(|a| a.is_empty() || a.contains('\0'))
            {
                return Err(Error(format!("service {id}: invalid stop command")));
            }
            for (action, argv) in &service.actions {
                if !name(action)
                    || argv.is_empty()
                    || argv.iter().any(|a| a.is_empty() || a.contains('\0'))
                {
                    return Err(Error(format!("service {id}: invalid action {action}")));
                }
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        match self.ir_version {
            1 if self.uses_v2() => {
                return Err(Error(
                    "system manifest IR version 1 cannot use version 2 fields".into(),
                ));
            }
            1 => {}
            2 => self.validate_v2()?,
            _ => return Err(Error("unsupported system manifest IR version".into())),
        }
        if !name(&self.name) {
            return Err(Error("invalid system name".into()));
        }
        for (id, service) in &self.services {
            if !name(id)
                || service.command.is_empty()
                || service
                    .command
                    .iter()
                    .any(|x| x.is_empty() || x.contains('\0'))
                || !name(&service.user)
                || !name(&service.group)
            {
                return Err(Error(format!("invalid service {id}")));
            }
            if service
                .requires
                .iter()
                .any(|dep| !self.services.contains_key(dep))
            {
                return Err(Error(format!("service {id} has missing dependency")));
            }
            if service
                .environment
                .iter()
                .any(|(k, v)| !env_name(k) || v.contains('\0'))
            {
                return Err(Error(format!("invalid environment in service {id}")));
            }
        }
        for package in &self.packages {
            // Package identifiers are recipe names or store basenames
            // (`<hash>-<name>`), which can exceed the 80-byte name limit.
            let bare = package.strip_prefix("/ruix/store/").unwrap_or(package);
            if bare.len() > 255 || !name(&bare[..bare.len().min(80)]) || !name_chars(bare) {
                return Err(Error(format!("invalid package identifier {package}")));
            }
        }
        for path in self.static_files.keys() {
            if !root_path(path) {
                return Err(Error(format!("invalid static file path {path}")));
            }
            if RESERVED_STATIC_FILES.contains(&path.as_str()) {
                return Err(Error(format!(
                    "static file {path} is reserved; it is generated during activation"
                )));
            }
            // A static file cannot also be a parent directory of another one.
            let prefix = format!("{path}/");
            if let Some((child, _)) = self
                .static_files
                .range(prefix.clone()..)
                .next()
                .filter(|(child, _)| child.starts_with(&prefix))
            {
                return Err(Error(format!(
                    "static file {path} is also the parent directory of {child}"
                )));
            }
        }
        let mut uids = BTreeSet::new();
        for (account, spec) in &self.accounts {
            if !name(account) || !account_path(&spec.home) || !account_path(&spec.shell) {
                return Err(Error(format!("invalid account {account}")));
            }
            if spec
                .password
                .as_deref()
                .is_some_and(|h| !valid_password_hash(h))
            {
                return Err(Error(format!(
                    "account {account}: the password must be a crypt(3) hash ($id$...)"
                )));
            }
            if !uids.insert(spec.uid) {
                return Err(Error(format!("duplicate account uid {}", spec.uid)));
            }
        }
        for action in &self.activation {
            match action {
                ActivationAction::CreateDirectory { path, mode, .. } => {
                    if !root_path(path) || *mode > 0o7777 {
                        return Err(Error(format!("invalid create-directory action {path}")));
                    }
                }
                ActivationAction::Link { source, target } => {
                    if !root_path(source) || !root_path(target) {
                        return Err(Error(format!("invalid link action {target}")));
                    }
                }
                ActivationAction::Copy {
                    source,
                    target,
                    mode,
                    ..
                } => {
                    if !root_path(source) || !root_path(target) || *mode > 0o7777 {
                        return Err(Error(format!("invalid copy action {target}")));
                    }
                }
                ActivationAction::KernelSetting { path, value } => {
                    let below = path.starts_with("/proc/sys/") || path.starts_with("/sys/");
                    if !root_path(path) || !below || value.contains('\0') {
                        return Err(Error(format!("invalid kernel setting {path}")));
                    }
                }
                ActivationAction::Exec {
                    name: action_name,
                    argv,
                    inputs,
                    outputs,
                } => {
                    if !name(action_name)
                        || argv.is_empty()
                        || argv.iter().any(|a| a.is_empty() || a.contains('\0'))
                    {
                        return Err(Error(format!("invalid exec action {action_name}")));
                    }
                    for reference in inputs.iter().chain(outputs) {
                        let valid = reference
                            .split_once(':')
                            .is_some_and(|(pkg, out)| name(out) && self.packages.contains(pkg));
                        if !valid {
                            return Err(Error(format!(
                                "exec action {action_name} has invalid reference {reference}"
                            )));
                        }
                    }
                }
            }
        }
        Ok(())
    }
    pub fn canonical_bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        canonical_json(self)
    }
    pub fn id(&self) -> Result<String> {
        Ok(sha256(
            &[
                b"ruix-system-manifest-v1\n".as_slice(),
                &self.canonical_bytes()?,
            ]
            .concat(),
        ))
    }
}
/// Files generated by activation and image assembly (account databases, the
/// installed manifest and the managed-file list); manifests cannot declare them.
pub const RESERVED_STATIC_FILES: [&str; 5] = [
    "/etc/group",
    "/etc/passwd",
    "/etc/ruix/managed-files",
    "/etc/ruix/system.json",
    "/etc/shadow",
];

/// An absolute root-filesystem path with only normal components and no
/// control characters (so it can be listed one path per line).
pub fn root_path(s: &str) -> bool {
    s.len() > 1
        && s.starts_with('/')
        && !s.chars().any(char::is_control)
        && s[1..].split('/').all(|p| !matches!(p, "" | "." | ".."))
}

/// A path written into a colon-separated account database field.
fn account_path(s: &str) -> bool {
    (s == "/" || root_path(s)) && !s.contains(':')
}

/// Rendered `/etc/passwd`, `/etc/group` and `/etc/shadow` for a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountDatabases {
    pub passwd: String,
    pub group: String,
    pub shadow: String,
}

impl SystemManifest {
    /// Render the account databases. A `root` account (uid 0) and a `root`
    /// group (gid 0) are always present. Each gid is named after the account
    /// whose uid equals it, else the alphabetically first account using it;
    /// a name already taken falls back to `group<gid>`. Shadow entries use
    /// the account's declared password hash, else `*`, which matches no
    /// password; key-based logins remain possible.
    /// Callers must validate the manifest first.
    pub fn account_databases(&self) -> AccountDatabases {
        let mut users: Vec<(&str, &AccountSpec)> =
            self.accounts.iter().map(|(n, a)| (n.as_str(), a)).collect();
        let root = AccountSpec {
            uid: 0,
            gid: 0,
            home: "/root".into(),
            shell: "/bin/sh".into(),
            supplementary_groups: BTreeSet::new(),
            password: None,
        };
        if !self.accounts.contains_key("root") && !self.accounts.values().any(|a| a.uid == 0) {
            users.push(("root", &root));
        }
        users.sort_by_key(|(n, a)| (a.uid, *n));
        let mut names = BTreeMap::<u32, String>::from([(0, "root".to_string())]);
        let mut used = BTreeSet::from(["root".to_string()]);
        let mut gids: BTreeSet<u32> = users.iter().map(|(_, a)| a.gid).collect();
        gids.remove(&0);
        if !self.groups.is_empty() {
            // Declared groups (version 2), with supplementary members.
            for (group, spec) in &self.groups {
                names.insert(spec.gid, group.clone());
            }
            gids.clear();
        }
        for gid in gids {
            let owner = users
                .iter()
                .find(|(_, a)| a.uid == gid && a.gid == gid)
                .or_else(|| {
                    users
                        .iter()
                        .filter(|(_, a)| a.gid == gid)
                        .min_by_key(|(n, _)| *n)
                })
                .map(|(n, _)| n.to_string());
            let group = match owner {
                Some(n) if !used.contains(&n) => n,
                _ => format!("group{gid}"),
            };
            used.insert(group.clone());
            names.insert(gid, group);
        }
        let mut passwd = String::new();
        let mut shadow = String::new();
        for (n, a) in &users {
            passwd.push_str(&format!(
                "{n}:x:{}:{}::{}:{}\n",
                a.uid, a.gid, a.home, a.shell
            ));
            shadow.push_str(&format!(
                "{n}:{}:::::::\n",
                a.password.as_deref().unwrap_or("*")
            ));
        }
        let group = names
            .iter()
            .map(|(gid, n)| {
                let members: Vec<&str> = users
                    .iter()
                    .filter(|(_, a)| a.supplementary_groups.contains(n))
                    .map(|(user, _)| *user)
                    .collect();
                format!("{n}:x:{gid}:{}\n", members.join(","))
            })
            .collect();
        AccountDatabases {
            passwd,
            group,
            shadow,
        }
    }
}

fn unique_map<'de, D, V>(deserializer: D) -> std::result::Result<BTreeMap<String, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    use serde::de::{Error as _, MapAccess, Visitor};
    struct MapVisitor<V>(std::marker::PhantomData<V>);
    impl<'de, V: Deserialize<'de>> Visitor<'de> for MapVisitor<V> {
        type Value = BTreeMap<String, V>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object with unique keys")
        }
        fn visit_map<M: MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut out = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, V>()? {
                if out.insert(key.clone(), value).is_some() {
                    return Err(M::Error::custom(format!("duplicate key {key}")));
                }
            }
            Ok(out)
        }
    }
    deserializer.deserialize_map(MapVisitor(std::marker::PhantomData))
}

/// Encode an IR value using the canonical JSON rules used for identities.
pub fn canonical_json(value: &impl Serialize) -> Result<Vec<u8>> {
    let value = serde_json::to_value(value).map_err(|e| Error(e.to_string()))?;
    let mut bytes = Vec::new();
    canonical(&value, &mut bytes)?;
    Ok(bytes)
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn digest(prefix: &str, value: &impl Serialize) -> Result<[u8; 32]> {
    let value = serde_json::to_value(value).map_err(|e| Error(e.to_string()))?;
    let mut bytes = Vec::new();
    canonical(&value, &mut bytes)?;
    let mut h = Sha256::new();
    h.update(prefix.as_bytes());
    h.update(bytes);
    Ok(h.finalize().into())
}
// RFC 8785 ordering compares UTF-16 code units, not Rust's UTF-8 ordering.
fn canonical(v: &serde_json::Value, out: &mut Vec<u8>) -> Result<()> {
    use serde_json::Value;
    match v {
        Value::Object(m) => {
            out.push(b'{');
            let mut keys: Vec<_> = m.keys().collect();
            keys.sort_by_key(|s| s.encode_utf16().collect::<Vec<_>>());
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                out.extend(serde_json::to_vec(k).map_err(|e| Error(e.to_string()))?);
                out.push(b':');
                canonical(&m[*k], out)?;
            }
            out.push(b'}');
        }
        Value::Array(a) => {
            out.push(b'[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                canonical(v, out)?;
            }
            out.push(b']');
        }
        Value::Number(n) if !n.is_i64() && !n.is_u64() => {
            return Err(Error("non-integer JSON number".into()));
        }
        _ => out.extend(serde_json::to_vec(v).map_err(|e| Error(e.to_string()))?),
    }
    Ok(())
}
fn base32(bytes: &[u8]) -> String {
    const A: &[u8] = b"abcdefghijklmnopqrstuvwxyz234567";
    let (mut bits, mut buffer) = (0, 0u32);
    let mut s = String::new();
    for &b in bytes {
        buffer = (buffer << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            s.push(A[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        s.push(A[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    s
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-_.".contains(&b))
}
fn name_chars(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"+-_.".contains(&b))
}
fn env_name(s: &str) -> bool {
    let mut b = s.bytes();
    matches!(b.next(),Some(c) if c.is_ascii_alphabetic() || c==b'_')
        && b.all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
fn safe_path(s: &str) -> bool {
    !s.is_empty()
        && s.split('/')
            .all(|c| !c.is_empty() && c != "." && c != ".." && !c.contains('\0'))
}
impl Derivation {
    /// True when the orchestrator, not a sandboxed executable, produces the output.
    pub fn is_builtin(&self) -> bool {
        self.builder.input == BUILTIN_BUILDER
    }
    pub fn id(&self) -> Result<String> {
        let domain = if self.is_builtin() {
            "ruix-derivation-v5\n"
        } else if !self.phases.is_empty() {
            "ruix-derivation-v4\n"
        } else if self.network {
            "ruix-derivation-v3\n"
        } else if self.mounts.is_empty() {
            "ruix-derivation-v1\n"
        } else {
            "ruix-derivation-v2\n"
        };
        Ok(hex(&digest(domain, self)?))
    }
    pub fn output_path(&self, output: &str) -> Result<String> {
        if !self.outputs.contains_key(output) {
            return Err(Error(format!("unknown output {output}")));
        }
        let r = OutputRef {
            id: self.id()?,
            output: output.into(),
        };
        Ok(format!(
            "/ruix/store/{}-{}-{output}",
            base32(&digest("ruix-output-v1\n", &r)?),
            self.name
        ))
    }
    fn validate_builtin(&self) -> Result<()> {
        if self.inputs.contains_key(BUILTIN_BUILDER) {
            return Err(Error("input label builtin is reserved".into()));
        }
        if !BUILTINS.contains(&self.builder.path.as_str()) {
            return Err(Error(format!("unknown builtin {}", self.builder.path)));
        }
        if self.network
            || !self.mounts.is_empty()
            || !self.phases.is_empty()
            || !self.env.is_empty()
        {
            return Err(Error(
                "builtins take no network, mounts, phases or environment".into(),
            ));
        }
        if self.builder.path == "graft" {
            // graft: the output `original` of a derivation, and pairs
            // old-<i>/new-<i> of derivation outputs (i = 0..n, n >= 1); one
            // ordinary output (`out`, or the original's output name, so an
            // automatic graft's path is as long as the original's); no
            // arguments.
            let pairs = (self.inputs.len().saturating_sub(1)) / 2;
            let expected: BTreeSet<String> = std::iter::once("original".to_string())
                .chain((0..pairs).flat_map(|i| [format!("old-{i}"), format!("new-{i}")]))
                .collect();
            if pairs == 0
                || self.inputs.keys().cloned().collect::<BTreeSet<_>>() != expected
                || self
                    .inputs
                    .values()
                    .any(|i| !matches!(i, Input::Derivation { .. }))
                || self.outputs.len() != 1
                || self.outputs.values().any(|o| *o != Output::Ordinary)
                || !self.args.is_empty()
            {
                return Err(Error(
                    "builtin graft takes derivation inputs original, old-<i> and new-<i>, and one ordinary output"
                        .into(),
                ));
            }
            return Ok(());
        }
        // unpack: one input labelled source, one ordinary output out, and the
        // archive format as the only argument.
        let formats = ["tar", "tar.gz", "tar.xz"];
        if self.inputs.len() != 1
            || !self.inputs.contains_key("source")
            || matches!(self.inputs.get("source"), Some(Input::SeedTree { .. }))
            || self.outputs.len() != 1
            || self.outputs.get("out") != Some(&Output::Ordinary)
            || self.args.len() != 1
            || !formats.contains(&self.args[0].as_str())
        {
            return Err(Error(
                "builtin unpack takes input source, output out and a tar|tar.gz|tar.xz format"
                    .into(),
            ));
        }
        Ok(())
    }
    fn validate(&self) -> Result<()> {
        if !name(&self.name)
            || self.system.is_empty()
            || !self.system.is_ascii()
            || self.system.contains('\0')
        {
            return Err(Error("invalid derivation name or system".into()));
        }
        if self.is_builtin() {
            return self.validate_builtin();
        }
        if !self.inputs.contains_key(&self.builder.input) || !safe_path(&self.builder.path) {
            return Err(Error("invalid builder input or path".into()));
        }
        if matches!(
            self.inputs.get(&self.builder.input),
            Some(Input::Seed { .. } | Input::SeedTree { .. })
        ) && self.builder.path != "self"
        {
            return Err(Error("single-file seed builder path must be self".into()));
        }
        for (destination, mount) in &self.mounts {
            if !matches!(
                destination.as_str(),
                "/lib64/ld-linux-x86-64.so.2"
                    | "/lib/x86_64-linux-gnu"
                    | "/lib/ld-musl-x86_64.so.1"
                    | "/lib/libc.so"
                    | "/bin/sh"
                    | "/etc/resolv.conf"
                    | "/etc/ssl/certs/ca-certificates.crt"
                    | "/tmp/sysroot"
            ) || !self.inputs.contains_key(&mount.input)
                || !safe_path(&mount.path)
                || matches!(
                    self.inputs.get(&mount.input),
                    Some(Input::Seed { .. } | Input::SeedTree { .. })
                ) && mount.path != "self"
            {
                return Err(Error(format!("invalid runtime mount {destination}")));
            }
        }
        if self.network
            && (self.outputs.len() != 1
                || !self
                    .outputs
                    .values()
                    .all(|o| matches!(o, Output::Fixed { .. })))
        {
            return Err(Error(
                "network access requires exactly one fixed output".into(),
            ));
        }
        if self.outputs.is_empty() {
            return Err(Error("derivation has no outputs".into()));
        }
        if !self.phases.is_empty() {
            for phase in &self.phases {
                if !name(&phase.name)
                    || phase.argv.is_empty()
                    || phase.argv.iter().any(|s| s.contains('\0'))
                {
                    return Err(Error(format!("invalid build phase {}", phase.name)));
                }
                for label in &phase.inputs {
                    if !self.inputs.contains_key(label) {
                        return Err(Error(format!(
                            "phase {} references unknown input {label}",
                            phase.name
                        )));
                    }
                }
                if let Some(path) = &phase.working_directory
                    && !valid_phase_path(path, &self.inputs)
                {
                    return Err(Error(format!("invalid phase working directory {path}")));
                }
                for file in &phase.generated_files {
                    if !safe_path(&file.path) || file.contents.contains('\0') {
                        return Err(Error(format!("invalid generated file {}", file.path)));
                    }
                    for part in &file.content_parts {
                        match part {
                            GeneratedFilePart::Literal { text } if text.contains('\0') => {
                                return Err(Error("invalid generated content literal".into()));
                            }
                            GeneratedFilePart::InputPath { input, components }
                                if !self.inputs.contains_key(input)
                                    || components.iter().any(|p| !safe_path(p)) =>
                            {
                                return Err(Error("invalid generated input path".into()));
                            }
                            _ => {}
                        }
                    }
                }
                for operation in &phase.operations {
                    let (path, input) = match operation {
                        BuildOperation::Mkdir { path } | BuildOperation::Symlink { path, .. } => {
                            (path, None)
                        }
                        BuildOperation::CopyTree {
                            input,
                            path,
                            source,
                            ..
                        } => {
                            if !safe_path(source) {
                                return Err(Error(format!("invalid copy-tree source {source}")));
                            }
                            (path, Some(input))
                        }
                        BuildOperation::CopyFile {
                            input,
                            source,
                            path,
                            mode,
                        } => {
                            if !safe_path(source) || mode.is_some_and(|m| m > 0o7777) {
                                return Err(Error(format!(
                                    "invalid copy-file source or mode {source}"
                                )));
                            }
                            (path, Some(input))
                        }
                        BuildOperation::AppletSymlinks { input, path }
                        | BuildOperation::ReplaceOne { input, path, .. } => (path, Some(input)),
                    };
                    if !safe_path(path) {
                        return Err(Error(format!("invalid build operation path {path}")));
                    }
                    if let Some(input) = input
                        && !self.inputs.contains_key(input)
                    {
                        return Err(Error(format!(
                            "build operation references unknown input {input}"
                        )));
                    }
                    if let BuildOperation::ReplaceOne {
                        token, replacement, ..
                    } = operation
                        && (token.is_empty() || token.contains('\0') || replacement.contains('\0'))
                    {
                        return Err(Error("invalid guarded replacement literals".into()));
                    }
                    if let BuildOperation::Symlink { target, .. } = operation
                        && (target.is_empty() || target.contains('\0'))
                    {
                        return Err(Error("invalid symlink target".into()));
                    }
                }
                for env in &phase.derived_env {
                    if !env_name(&env.key)
                        || env.key.starts_with("RUIX_INPUT_")
                        || env.key.starts_with("RUIX_OUTPUT_")
                        || env.key == "RUIX_BUILD_PLATFORM"
                        || env.key == "SOURCE_DATE_EPOCH"
                        || env.format.contains('\0')
                    {
                        return Err(Error(format!(
                            "invalid derived environment variable {}",
                            env.key
                        )));
                    }
                    for path in &env.input_paths {
                        if !self.inputs.contains_key(&path.input)
                            || path.components.iter().any(|p| !safe_path(p))
                        {
                            return Err(Error(format!(
                                "unknown or invalid derived environment input {}",
                                path.input
                            )));
                        }
                    }
                    if env.input_paths.is_empty() {
                        return Err(Error("derived environment requires input paths".into()));
                    }
                }
                for arg in &phase.argv {
                    if let Some(rest) = arg.strip_prefix("@input:") {
                        let (input, path) = rest
                            .split_once('/')
                            .ok_or_else(|| Error("malformed input-relative path".into()))?;
                        if !self.inputs.contains_key(input) || !safe_path(path) {
                            return Err(Error(format!(
                                "unknown or invalid input-relative path {arg}"
                            )));
                        }
                    }
                }
                for label in &phase.outputs {
                    if !self.outputs.contains_key(label) {
                        return Err(Error(format!(
                            "phase {} references unknown output {label}",
                            phase.name
                        )));
                    }
                }
                for path in &phase.input_paths {
                    if !self.inputs.contains_key(&path.input)
                        || path.components.iter().any(|p| !safe_path(p))
                    {
                        return Err(Error(format!(
                            "invalid input-relative path for {}",
                            path.input
                        )));
                    }
                }
                for option in &phase.configure_options.values {
                    if option.key.is_empty()
                        || !option.key.starts_with('-')
                        || option.key.contains('=')
                        || option.key.contains('\0')
                        || option.value.contains('\0')
                    {
                        return Err(Error(format!("invalid configure option {}", option.key)));
                    }
                    if let Some(rest) = option.value.strip_prefix("@input:") {
                        let (input, path) = rest
                            .split_once('/')
                            .ok_or_else(|| Error("malformed configure input path".into()))?;
                        if !self.inputs.contains_key(input) || !safe_path(path) {
                            return Err(Error(format!(
                                "unknown or invalid configure input path {}",
                                option.value
                            )));
                        }
                    }
                }
                let mut destinations = BTreeSet::new();
                for install in &phase.installs {
                    if !self.outputs.contains_key(&install.output)
                        || install.sources.is_empty()
                        || install.sources.len() != install.destinations.len()
                    {
                        return Err(Error(format!(
                            "invalid file installation for output {}",
                            install.output
                        )));
                    }
                    for path in install.sources.iter().chain(&install.destinations) {
                        if !safe_path(path) {
                            return Err(Error(format!("invalid installation path {path}")));
                        }
                    }
                    for dest in &install.destinations {
                        if !destinations.insert((install.output.clone(), dest.clone())) {
                            return Err(Error(format!(
                                "overlapping or ambiguous installation destination {dest}"
                            )));
                        }
                    }
                }
                for (k, v) in &phase.env {
                    if !env_name(k)
                        || k.starts_with("RUIX_INPUT_")
                        || k.starts_with("RUIX_OUTPUT_")
                        || k == "RUIX_BUILD_PLATFORM"
                        || k == "SOURCE_DATE_EPOCH"
                        || v.contains('\0')
                    {
                        return Err(Error(format!("invalid phase environment variable {k}")));
                    }
                }
            }
        }
        for (k, v) in &self.env {
            if !env_name(k)
                || k.starts_with("RUIX_")
                || k == "SOURCE_DATE_EPOCH"
                || v.contains('\0')
            {
                return Err(Error(format!(
                    "invalid or reserved environment variable {k}"
                )));
            }
        }
        if self.args.iter().any(|s| s.contains('\0')) {
            return Err(Error("NUL in argument".into()));
        }
        for (k, v) in &self.inputs {
            if !name(k) {
                return Err(Error(format!("invalid input label {k}")));
            }
            match v {
                Input::Seed { sha256, name: n } | Input::SeedTree { sha256, name: n }
                    if valid_hash(sha256) && name(n) => {}
                Input::Derivation { id, output } if valid_hash(id) && name(output) => (),
                _ => return Err(Error(format!("invalid input {k}"))),
            }
        }
        for (k, v) in &self.outputs {
            if !name(k) || matches!(v, Output::Fixed {sha256} if !valid_hash(sha256)) {
                return Err(Error(format!("invalid output {k}")));
            }
        }
        Ok(())
    }
}
fn valid_phase_path(path: &str, inputs: &BTreeMap<String, Input>) -> bool {
    if let Some(rest) = path.strip_prefix("@input:") {
        if let Some((label, tail)) = rest.split_once('/') {
            return inputs.contains_key(label) && safe_path(tail);
        }
        return inputs.contains_key(rest);
    }
    if path == "@build" {
        return true;
    }
    path.strip_prefix("@build/").is_some_and(safe_path)
}
impl Input {
    pub fn seed_path(&self) -> Result<String> {
        match self {
            Self::Seed { name, .. } | Self::SeedTree { name, .. } => Ok(format!(
                "/ruix/store/{}-{name}",
                base32(&digest("ruix-seed-v1\n", self)?)
            )),
            _ => Err(Error("not a seed".into())),
        }
    }
}
impl BuildPlan {
    /// Keep only `roots`, the derivations they need and those
    /// derivations' sources, so a plan can build a subset of its roots.
    pub fn restrict_to_roots(&mut self, mut roots: Vec<OutputRef>) -> Result<()> {
        // Replacements whose old output the restricted plan still holds
        // stay, with their new outputs as roots.
        if !self.replacements.is_empty() {
            let mut probe = self.clone();
            probe.replacements.clear();
            probe.identities.clear();
            probe.restrict_to_roots(roots.clone())?;
            let kept: BTreeSet<String> = probe
                .derivations
                .iter()
                .map(|d| d.id())
                .collect::<Result<_>>()?;
            for r in &self.replacements {
                if kept.contains(&r.old.id) && !roots.contains(&r.new) {
                    roots.push(r.new.clone());
                }
            }
            roots.sort();
            roots.dedup();
        }
        let by_id: BTreeMap<String, &Derivation> = self
            .derivations
            .iter()
            .map(|d| Ok((d.id()?, d)))
            .collect::<Result<_>>()?;
        let mut needed = BTreeSet::new();
        let mut pending: Vec<String> = roots.iter().map(|r| r.id.clone()).collect();
        while let Some(id) = pending.pop() {
            if !needed.insert(id.clone()) {
                continue;
            }
            if let Some(d) = by_id.get(&id) {
                for input in d.inputs.values() {
                    if let Input::Derivation { id, .. } = input {
                        pending.push(id.clone());
                    }
                }
            }
        }
        let mut kept = Vec::new();
        for d in std::mem::take(&mut self.derivations) {
            if needed.contains(&d.id()?) {
                kept.push(d);
            }
        }
        self.derivations = kept;
        let seeds: BTreeSet<String> = self
            .derivations
            .iter()
            .flat_map(|d| d.inputs.values())
            .filter_map(|input| match input {
                Input::Seed { name, .. } | Input::SeedTree { name, .. } => Some(name.clone()),
                Input::Derivation { .. } => None,
            })
            .collect();
        self.sources.retain(|name, _| seeds.contains(name));
        let ids: BTreeSet<String> = self
            .derivations
            .iter()
            .map(|d| d.id())
            .collect::<Result<_>>()?;
        self.identities.retain(|id, _| ids.contains(id));
        self.replacements
            .retain(|r| roots.contains(&r.new) && ids.contains(&r.old.id));
        self.roots = roots;
        self.validate()
    }

    pub fn validate(&self) -> Result<()> {
        if !(1..=5).contains(&self.ir_version) {
            return Err(Error("unsupported IR version".into()));
        }
        if self.ir_version < 5 && !self.sources.is_empty() {
            return Err(Error("seed sources require IR version 5".into()));
        }
        if !self.replacements.is_empty() || !self.identities.is_empty() {
            let ids: BTreeSet<String> = self
                .derivations
                .iter()
                .map(|d| d.id())
                .collect::<Result<_>>()?;
            for r in &self.replacements {
                if !ids.contains(&r.old.id) || !self.roots.contains(&r.new) {
                    return Err(Error(
                        "a replacement's old output must be in the plan and its new output a root"
                            .into(),
                    ));
                }
            }
            for (id, identity) in &self.identities {
                if !ids.contains(id) || identity.cpe_parts().is_none() {
                    return Err(Error(format!(
                        "invalid security identity for {}",
                        identity.package
                    )));
                }
            }
        }
        let seeds: BTreeMap<&str, (&str, bool)> = self
            .derivations
            .iter()
            .flat_map(|d| d.inputs.values())
            .filter_map(|input| match input {
                Input::Seed { sha256, name } => Some((name.as_str(), (sha256.as_str(), false))),
                Input::SeedTree { sha256, name } => Some((name.as_str(), (sha256.as_str(), true))),
                Input::Derivation { .. } => None,
            })
            .collect();
        for (seed, source) in &self.sources {
            let Some((sha256, tree)) = seeds.get(seed.as_str()) else {
                return Err(Error(format!(
                    "source {seed} does not match a seed input of the plan"
                )));
            };
            if *sha256 != source.sha256 || *tree != source.git.is_some() {
                return Err(Error(format!(
                    "source {seed} does not match a seed input of the plan"
                )));
            }
            if let Some(git) = &source.git {
                if !source.urls.is_empty()
                    || source.content != "source"
                    || !git.url.starts_with("https://")
                    || git.url.bytes().any(|b| b.is_ascii_control() || b == b' ')
                    || !(git.commit.len() == 40 || git.commit.len() == 64)
                    || !git
                        .commit
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                {
                    return Err(Error(format!(
                        "source {seed}: a Git source needs an https URL, a full commit ID, no URLs and content source"
                    )));
                }
                continue;
            }
            if source.urls.is_empty()
                || source.urls.iter().any(|u| {
                    !(u.starts_with("https://") || u.starts_with("http://"))
                        || u.bytes().any(|b| b.is_ascii_control() || b == b' ')
                })
            {
                return Err(Error(format!("source {seed}: invalid URL list")));
            }
            if source.content != "source" && source.content != "binary" {
                return Err(Error(format!(
                    "source {seed}: content must be source or binary"
                )));
            }
        }
        let mut all = BTreeMap::new();
        let mut previous = String::new();
        for d in &self.derivations {
            if self.ir_version < 3 && d.network {
                return Err(Error("network access requires IR version 3".into()));
            }
            if self.ir_version == 1 && !d.mounts.is_empty() {
                return Err(Error("runtime mounts require IR version 2".into()));
            }
            if self.ir_version < 4 && !d.phases.is_empty() {
                return Err(Error("build phases require IR version 4".into()));
            }
            if self.ir_version < 5 && d.is_builtin() {
                return Err(Error("builtin derivations require IR version 5".into()));
            }
            d.validate()
                .map_err(|e| Error(format!("{}: {e}", d.name)))?;
            let id = d.id()?;
            if id <= previous {
                return Err(Error("derivations must be unique and sorted by ID".into()));
            }
            previous = id.clone();
            all.insert(id, d);
        }
        if self.roots.is_empty() || self.roots.windows(2).any(|w| w[0] >= w[1]) {
            return Err(Error("roots must be nonempty, unique and sorted".into()));
        }
        fn visit(
            r: &OutputRef,
            all: &BTreeMap<String, &Derivation>,
            external: &BTreeSet<OutputRef>,
            active: &mut BTreeSet<String>,
            seen: &mut BTreeSet<String>,
        ) -> Result<()> {
            let Some(d) = all.get(&r.id) else {
                if external.contains(r) {
                    return Ok(());
                }
                return Err(Error(format!("missing derivation {}", r.id)));
            };
            if !d.outputs.contains_key(&r.output) {
                return Err(Error(format!("{}: missing output {}", r.id, r.output)));
            }
            if active.contains(&r.id) {
                return Err(Error(format!("dependency cycle at {}", r.id)));
            }
            if seen.contains(&r.id) {
                return Ok(());
            }
            active.insert(r.id.clone());
            for v in d.inputs.values() {
                if let Input::Derivation { id, output } = v {
                    visit(
                        &OutputRef {
                            id: id.clone(),
                            output: output.clone(),
                        },
                        all,
                        external,
                        active,
                        seen,
                    )?;
                }
            }
            active.remove(&r.id);
            seen.insert(r.id.clone());
            Ok(())
        }
        let external = self
            .derivations
            .iter()
            .flat_map(|d| d.inputs.values())
            .filter_map(|input| match input {
                Input::Derivation { id, output } if !all.contains_key(id) => Some(OutputRef {
                    id: id.clone(),
                    output: output.clone(),
                }),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        let (mut active, mut seen) = (BTreeSet::new(), BTreeSet::new());
        for r in &self.roots {
            visit(r, &all, &external, &mut active, &mut seen)?;
        }
        if seen.len() != all.len() {
            return Err(Error("plan contains unreachable derivations".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Derivation {
        Derivation {
            network: false,
            name: "example".into(),
            system: "x86_64-unknown-linux-gnu".into(),
            builder: BuilderRef {
                input: "seed".into(),
                path: "self".into(),
            },
            args: vec!["write".into()],
            env: BTreeMap::new(),
            inputs: BTreeMap::from([(
                "seed".into(),
                Input::Seed {
                    sha256: "a".repeat(64),
                    name: "fixture".into(),
                },
            )]),
            outputs: BTreeMap::from([("out".into(), Output::Ordinary)]),
            mounts: BTreeMap::new(),
            phases: vec![],
        }
    }
    fn sample_manifest() -> SystemManifest {
        SystemManifest {
            ir_version: 1,
            name: "test-system".into(),
            packages: BTreeSet::from(["/ruix/store/pkg".into()]),
            accounts: BTreeMap::new(),
            static_files: BTreeMap::new(),
            activation: vec![],
            services: BTreeMap::from([(
                "daemon".into(),
                ServiceSpec {
                    command: vec!["/bin/daemon".into()],
                    environment: BTreeMap::new(),
                    requires: BTreeSet::new(),
                    user: "root".into(),
                    group: "root".into(),
                    restart_limit: 3,
                    ..Default::default()
                },
            )]),
            provenance: BTreeMap::from([("source".into(), "rev-a".into())]),
            ..Default::default()
        }
    }
    #[test]
    fn system_manifest_canonical_round_trip_and_unknown_fields() {
        let m = sample_manifest();
        let bytes = m.canonical_bytes().unwrap();
        let parsed: SystemManifest = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(parsed, m);
        assert_eq!(parsed.canonical_bytes().unwrap(), bytes);
        assert_eq!(parsed.id().unwrap(), m.id().unwrap());
        let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        value["services"]["daemon"]["mystery"] = serde_json::json!(true);
        assert!(serde_json::from_value::<SystemManifest>(value).is_err());
    }
    #[test]
    fn account_fields_cannot_inject_database_lines() {
        for home in [
            "/x\nevil:x:0:0::/:/bin/sh",
            "/x:/bin/sh",
            "/x\r",
            "relative",
            "/a/../b",
        ] {
            let mut m = sample_manifest();
            m.accounts.insert(
                "alice".into(),
                AccountSpec {
                    uid: 1000,
                    gid: 1000,
                    home: home.into(),
                    shell: "/bin/sh".into(),
                    ..Default::default()
                },
            );
            assert!(m.validate().is_err(), "accepted home {home:?}");
            m.accounts.get_mut("alice").unwrap().home = "/home/alice".into();
            m.accounts.get_mut("alice").unwrap().shell = home.into();
            assert!(m.validate().is_err(), "accepted shell {home:?}");
        }
    }
    #[test]
    fn manifest_validation_covers_packages_files_and_actions() {
        let ok = sample_manifest();
        assert!(ok.validate().is_ok());
        let mut m = ok.clone();
        m.packages.insert("bad/name".into());
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.packages.insert(format!(
            "{}-rustc-1.98.1-x86_64-unknown-linux-gnu",
            "a".repeat(52)
        ));
        assert!(m.validate().is_ok());
        let mut m = ok.clone();
        m.static_files.insert("/etc/passwd".into(), "x".into());
        assert!(m.validate().is_err());
        let mut m = ok.clone();
        m.static_files.insert("/etc/a".into(), "x".into());
        m.static_files.insert("/etc/a/b".into(), "x".into());
        assert!(
            m.validate()
                .unwrap_err()
                .to_string()
                .contains("parent directory")
        );
        let mut m = ok.clone();
        m.static_files.insert("/etc/a\nb".into(), "x".into());
        assert!(m.validate().is_err());
        for action in [
            ActivationAction::CreateDirectory {
                path: "/var/../x".into(),
                mode: 0o755,
                owner: None,
                group: None,
            },
            ActivationAction::CreateDirectory {
                path: "/var/x".into(),
                mode: 0o17777,
                owner: None,
                group: None,
            },
            ActivationAction::Link {
                source: "/etc/x".into(),
                target: "etc/y".into(),
            },
            ActivationAction::Exec {
                name: "e".into(),
                argv: vec![],
                inputs: BTreeSet::new(),
                outputs: BTreeSet::new(),
            },
            ActivationAction::Exec {
                name: "e".into(),
                argv: vec!["x".into()],
                inputs: BTreeSet::from(["missing:out".into()]),
                outputs: BTreeSet::new(),
            },
        ] {
            let mut m = ok.clone();
            m.activation.push(action.clone());
            assert!(m.validate().is_err(), "accepted {action:?}");
        }
        let mut m = ok.clone();
        m.packages.insert("tool".into());
        m.activation.push(ActivationAction::Exec {
            name: "e".into(),
            argv: vec!["x".into()],
            inputs: BTreeSet::from(["tool:out".into()]),
            outputs: BTreeSet::new(),
        });
        assert!(m.validate().is_ok());
    }
    fn v2_manifest() -> SystemManifest {
        let mut m = sample_manifest();
        m.ir_version = 2;
        m.host_name = Some("homelab".into());
        m.groups.insert("cyhm".into(), GroupSpec { gid: 950 });
        m.groups.insert("media".into(), GroupSpec { gid: 960 });
        m.accounts.insert(
            "cyhm".into(),
            AccountSpec {
                uid: 950,
                gid: 950,
                home: "/var/lib/cyhm".into(),
                shell: "/bin/false".into(),
                supplementary_groups: BTreeSet::from(["media".into()]),
                password: None,
            },
        );
        m.secrets.insert(
            "/run/secrets/cyhm/token".into(),
            SecretSpec {
                owner: "cyhm".into(),
                group: "cyhm".into(),
                mode: 0o400,
            },
        );
        m.services.insert(
            "cyhm".into(),
            ServiceSpec {
                command: vec!["/bin/cyhm".into()],
                user: "cyhm".into(),
                group: "cyhm".into(),
                restart_limit: 3,
                isolated: true,
                writable: BTreeSet::from(["/var/lib/cyhm".into()]),
                capabilities: BTreeSet::from(["net_bind_service".into()]),
                secrets: BTreeSet::from(["/run/secrets/cyhm/token".into()]),
                actions: BTreeMap::from([(
                    "check".into(),
                    vec!["/bin/cyhm".into(), "check".into()],
                )]),
                ..Default::default()
            },
        );
        m
    }
    #[test]
    fn version_1_manifests_keep_their_encoding_and_refuse_version_2_fields() {
        let v1 = sample_manifest();
        let bytes = String::from_utf8(v1.canonical_bytes().unwrap()).unwrap();
        for field in ["host_name", "groups", "secrets", "isolated", "file_systems"] {
            assert!(!bytes.contains(field), "{bytes}");
        }
        let mut m = v1.clone();
        m.host_name = Some("x".into());
        assert!(m.validate().unwrap_err().to_string().contains("version 2"));
        let mut m = v1;
        m.services.get_mut("daemon").unwrap().isolated = true;
        assert!(m.validate().is_err());
        let v2 = v2_manifest();
        v2.validate().unwrap();
        let back: SystemManifest = serde_json::from_slice(&v2.canonical_bytes().unwrap()).unwrap();
        assert_eq!(back, v2);
    }
    #[test]
    fn version_2_checks_accounts_secrets_and_sandboxes() {
        let ok = v2_manifest();
        type Change = Box<dyn Fn(&mut SystemManifest)>;
        let cases: Vec<(&str, Change)> = vec![
            (
                "is not an account",
                Box::new(|m| m.services.get_mut("cyhm").unwrap().user = "nobody".into()),
            ),
            (
                "is not a group",
                Box::new(|m| m.services.get_mut("cyhm").unwrap().group = "wheel".into()),
            ),
            (
                "unknown capability",
                Box::new(|m| {
                    m.services
                        .get_mut("cyhm")
                        .unwrap()
                        .capabilities
                        .insert("cap_everything".into());
                }),
            ),
            (
                "undeclared secret",
                Box::new(|m| {
                    m.services
                        .get_mut("cyhm")
                        .unwrap()
                        .secrets
                        .insert("/run/secrets/other".into());
                }),
            ),
            (
                "other accounts",
                Box::new(|m| {
                    m.secrets.get_mut("/run/secrets/cyhm/token").unwrap().mode = 0o404;
                }),
            ),
            (
                "not under",
                Box::new(|m| {
                    let s = m.secrets.remove("/run/secrets/cyhm/token").unwrap();
                    m.secrets.insert("/etc/token".into(), s);
                    m.services.get_mut("cyhm").unwrap().secrets.clear();
                }),
            ),
            (
                "undeclared group",
                Box::new(|m| {
                    m.accounts
                        .get_mut("cyhm")
                        .unwrap()
                        .supplementary_groups
                        .insert("wheel".into());
                }),
            ),
            (
                "not a declared group",
                Box::new(|m| m.accounts.get_mut("cyhm").unwrap().gid = 1234),
            ),
            (
                "invalid host name",
                Box::new(|m| m.host_name = Some("-bad".into())),
            ),
            (
                "invalid kernel argument",
                Box::new(|m| m.kernel_arguments.push("ruix_generation=x".into())),
            ),
            (
                "listed twice",
                Box::new(|m| {
                    let fs = FileSystemSpec {
                        device: "tmpfs".into(),
                        mount_point: "/var/cache".into(),
                        fs_type: "tmpfs".into(),
                        options: vec![],
                        create_mount_point: true,
                        check: None,
                    };
                    m.file_systems.push(fs.clone());
                    m.file_systems.push(fs);
                }),
            ),
        ];
        for (expected, change) in cases {
            let mut m = ok.clone();
            change(&mut m);
            let err = m.validate().unwrap_err().to_string();
            assert!(err.contains(expected), "{expected}: {err}");
        }
    }
    #[test]
    fn declared_groups_list_their_members() {
        let db = v2_manifest().account_databases();
        assert_eq!(db.group, "root:x:0:\ncyhm:x:950:\nmedia:x:960:cyhm\n");
    }
    #[test]
    fn declared_and_changed_passwords() {
        let mut m = sample_manifest();
        m.accounts.insert(
            "alice".into(),
            AccountSpec {
                uid: 1000,
                gid: 1000,
                home: "/home/alice".into(),
                shell: "/bin/sh".into(),
                password: Some("$6$salt$initial".into()),
                ..Default::default()
            },
        );
        m.validate().unwrap();
        let shadow = m.account_databases().shadow;
        assert!(
            shadow.contains("alice:$6$salt$initial:::::::\n"),
            "{shadow}"
        );
        // Not hashes: refused.
        for bad in ["plain", "$6$a:b", "$6$a\nroot::", "", "$6"] {
            m.accounts.get_mut("alice").unwrap().password = Some(bad.into());
            assert!(m.validate().is_err(), "{bad:?}");
        }
        // The running system's hashes win; locked entries do not.
        let old = "root:!:1::::::\nalice:$y$j9T$changed:20000:0:99999:7:::\ngone:$6$x$y:::::::\n";
        let new = "root:*:::::::\nalice:$6$salt$initial:::::::\nbob:*:::::::\n";
        assert_eq!(
            keep_passwords(old, new),
            "root:*:::::::\nalice:$y$j9T$changed:20000:0:99999:7:::\nbob:*:::::::\n"
        );
    }

    #[test]
    fn account_databases_name_groups_and_lock_passwords() {
        let mut m = sample_manifest();
        for (n, uid, gid) in [("alice", 1000, 1000), ("bob", 1001, 1000), ("svc", 74, 500)] {
            m.accounts.insert(
                n.into(),
                AccountSpec {
                    uid,
                    gid,
                    home: format!("/home/{n}"),
                    shell: "/bin/sh".into(),
                    ..Default::default()
                },
            );
        }
        m.validate().unwrap();
        let db = m.account_databases();
        assert_eq!(
            db.passwd,
            "root:x:0:0::/root:/bin/sh\nsvc:x:74:500::/home/svc:/bin/sh\nalice:x:1000:1000::/home/alice:/bin/sh\nbob:x:1001:1000::/home/bob:/bin/sh\n"
        );
        assert_eq!(db.group, "root:x:0:\nsvc:x:500:\nalice:x:1000:\n");
        assert!(db.shadow.lines().all(|l| l.split(':').nth(1) == Some("*")));
        assert_eq!(db.shadow.lines().count(), 4);
    }
    #[test]
    fn identity_and_paths_are_stable_and_input_addressed() {
        let a = sample();
        let id = a.id().unwrap();
        let path = a.output_path("out").unwrap();
        assert_eq!(id.len(), 64);
        assert!(path.starts_with("/ruix/store/"));
        assert_eq!(id, a.clone().id().unwrap());
        assert_eq!(path, a.clone().output_path("out").unwrap());
        let mut changed = a.clone();
        changed.args.push("new".into());
        assert_ne!(id, changed.id().unwrap());
        assert_ne!(path, changed.output_path("out").unwrap());
    }
    #[test]
    fn validates_references_and_rejects_invalid_fields() {
        let d = sample();
        let root = OutputRef {
            id: d.id().unwrap(),
            output: "out".into(),
        };
        let plan = BuildPlan {
            ir_version: 1,
            derivations: vec![d.clone()],
            roots: vec![root],
            sources: Default::default(),
            ..Default::default()
        };
        assert!(plan.validate().is_ok());
        let mut p = plan.clone();
        p.roots[0].id = "0".repeat(64);
        assert!(p.validate().is_err());
        let mut p = plan.clone();
        p.derivations[0].builder.path = "../escape".into();
        assert!(p.validate().is_err());
        let mut p = plan.clone();
        p.derivations[0]
            .env
            .insert("RUIX_OUTPUT".into(), "x".into());
        assert!(p.validate().is_err());
        let mut p = plan;
        p.ir_version = 4;
        assert!(p.validate().is_ok());
    }
    #[test]
    fn canonical_order_uses_utf16() {
        let v = serde_json::json!({"\u{e000}": 1,"\u{10000}":2});
        let mut bytes = vec![];
        canonical(&v, &mut bytes).unwrap();
        assert_eq!(String::from_utf8(bytes).unwrap(), "{\"𐀀\":2,\"\":1}");
    }
    #[test]
    fn rejects_duplicate_map_keys() {
        let d = sample();
        let mut value = serde_json::to_string(&d).unwrap();
        value = value.replace("\"env\":{}", "\"env\":{\"X\":\"1\",\"X\":\"2\"}");
        assert!(serde_json::from_str::<Derivation>(&value).is_err());
    }
    #[test]
    fn runtime_mounts_are_versioned_and_restricted() {
        let d = sample();
        let id = d.id().unwrap();
        let mut with = d.clone();
        with.mounts.insert(
            "/lib64/ld-linux-x86-64.so.2".into(),
            RuntimeMount {
                input: "seed".into(),
                path: "self".into(),
            },
        );
        assert_ne!(id, with.id().unwrap());
        let root = OutputRef {
            id: with.id().unwrap(),
            output: "out".into(),
        };
        let mut plan = BuildPlan {
            ir_version: 1,
            derivations: vec![with],
            roots: vec![root],
            sources: Default::default(),
            ..Default::default()
        };
        assert!(plan.validate().is_err());
        plan.ir_version = 2;
        assert!(plan.validate().is_ok());
        plan.derivations[0].mounts.insert(
            "/etc/passwd".into(),
            RuntimeMount {
                input: "seed".into(),
                path: "self".into(),
            },
        );
        assert!(plan.validate().is_err());
        let json = serde_json::to_value(d).unwrap();
        assert!(json.get("mounts").is_none());
    }
}
