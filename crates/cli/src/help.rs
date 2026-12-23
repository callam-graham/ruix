//! The command table: `ruix`'s usage text and the manual's generated
//! command reference (`ruix help --markdown`,
//! docs/manual/src/reference/commands.md, which CI keeps current) both
//! come from it.

pub struct CommandDoc {
    /// The command as typed, for the reference's headings.
    pub name: &'static str,
    /// Synopsis lines, without the leading `ruix`.
    pub synopsis: &'static [&'static str],
    pub summary: &'static str,
}

pub struct Group {
    pub title: &'static str,
    pub commands: &'static [CommandDoc],
}

const BUILD_OPTIONS: &str = "[--store <directory>] [--bwrap <path>] [--substitute-urls \"<url> ...\" --trusted-keys <file> | --substitutes <file> | --no-substitutes] [--max-silent-time <seconds>] [--timeout <seconds>] [--keep-failed] [--keep-going] [--source-mirrors \"<template> ...\"] [--no-grafts]";

pub const GROUPS: &[Group] = &[
    Group {
        title: "Building",
        commands: &[
            CommandDoc {
                name: "build",
                synopsis: &["build <module.scm> [build options] [--check]"],
                summary: "Evaluate a module and build (or substitute) its roots, printing each root's store path. Replacements graft dependants unless --no-grafts. --check rebuilds each root in a scratch store and fails if an output differs.",
            },
            CommandDoc {
                name: "challenge",
                synopsis: &[
                    "challenge <store-path | module.scm>... [--store <directory>] [--substitute-urls \"<url> ...\" --trusted-keys <file> | --substitutes <file>]",
                ],
                summary: "Compare local outputs with the content hash each substitute server signs for them; fails if one differs.",
            },
            CommandDoc {
                name: "log",
                synopsis: &["log <store-path | derivation-id> [--store <directory>]"],
                summary: "Print a derivation's kept build log.",
            },
            CommandDoc {
                name: "processes",
                synopsis: &["processes"],
                summary: "List the daemon's client sessions and their builds.",
            },
        ],
    },
    Group {
        title: "Recipes",
        commands: &[
            CommandDoc {
                name: "eval",
                synopsis: &["eval <module.scm>"],
                summary: "Evaluate a module and print its build plan (JSON) without building.",
            },
            CommandDoc {
                name: "check-recipes",
                synopsis: &["check-recipes [--scheme <directory>]"],
                summary: "Lint and evaluate every library, entry module and operating system under scheme/ (lib/, chains/, packages/, systems/).",
            },
            CommandDoc {
                name: "check-repo",
                synopsis: &["check-repo [--scheme <directory>]"],
                summary: "Evaluate the modules under packages/, services/ and chains/.",
            },
            CommandDoc {
                name: "lint",
                synopsis: &[
                    "lint <module.scm>... [--cargo-lock <file>] [--network] [--cve [--baseline <file>]]",
                ],
                summary: "Check a module's sources (https, mirrors, binaries); --network checks every URL answers; --cve checks crates against OSV and packages with a security identity against NVD (CVEs named by vendored patches count as fixed; --baseline lists known CVE and crate advisory IDs).",
            },
            CommandDoc {
                name: "refresh",
                synopsis: &["refresh <module.scm>..."],
                summary: "Report newer upstream releases of the module's crates.io sources.",
            },
            CommandDoc {
                name: "import crates",
                synopsis: &["import crates <Cargo.lock> --name <list> [--origin <text>]"],
                summary: "Write a recipe library pinning a Cargo.lock's crates.io packages.",
            },
            CommandDoc {
                name: "import go-modules",
                synopsis: &[
                    "import go-modules <go.sum> --name <list> [--origin <text>] [--proxy <url>]",
                ],
                summary: "Write a recipe library pinning a go.sum's modules, each checked against its h1: hash.",
            },
            CommandDoc {
                name: "seeds",
                synopsis: &[
                    "seeds [--json] <module.scm> [--store <directory>]",
                    "seeds --inventory [--json] [--store <directory>]",
                ],
                summary: "Report a module's seed closure with recorded provenance, or every registered seed.",
            },
        ],
    },
    Group {
        title: "Channels",
        commands: &[
            CommandDoc {
                name: "pull",
                synopsis: &[
                    "pull [--channels <file>] [--commit <channel>=<commit>]... [--allow-downgrades]",
                    "pull --list-generations | --rollback | --switch-generation <n>",
                ],
                summary: "Fetch and authenticate the channels (signed Git repositories), as a new pull generation.",
            },
            CommandDoc {
                name: "describe",
                synopsis: &["describe [--format text|lock] [--generation <n>]"],
                summary: "Print the channel commits of a pull generation.",
            },
            CommandDoc {
                name: "time-machine",
                synopsis: &[
                    "time-machine [--channels <file>] [--commit <channel>=<commit>]... -- <command>...",
                ],
                summary: "Run a ruix command against other channel commits.",
            },
        ],
    },
    Group {
        title: "Profiles",
        commands: &[
            CommandDoc {
                name: "install",
                synopsis: &[
                    "install <package>... [--channel <name>] [--profile <name>] [build options]",
                ],
                summary: "Add packages (<module.scm> or <module.scm>:<root>) to a profile, as a new profile generation.",
            },
            CommandDoc {
                name: "upgrade",
                synopsis: &["upgrade [<name>...] [--profile <name>]"],
                summary: "Rebuild a profile's packages from their current recipes.",
            },
            CommandDoc {
                name: "remove",
                synopsis: &["remove <name>... [--profile <name>]"],
                summary: "Remove packages from a profile.",
            },
            CommandDoc {
                name: "list-generations",
                synopsis: &[
                    "list-generations | roll-back | switch-generation <n> [--profile <name>]",
                ],
                summary: "List, roll back or switch a profile's generations.",
            },
            CommandDoc {
                name: "delete-generations",
                synopsis: &["delete-generations [<n>...] [--profile <name>]"],
                summary: "Delete profile generations (all but the current one without arguments).",
            },
            CommandDoc {
                name: "shell",
                synopsis: &[
                    "shell [<package>...] [--channel <name>] [--profile <name>] [--container [--network]] [-- <command>...]",
                ],
                summary: "Run a shell or command with packages on PATH, optionally in an isolated container.",
            },
            CommandDoc {
                name: "pack",
                synopsis: &[
                    "pack [<package>...] [--channel <name>] [--profile <name>] --output <file> [--format tarball|oci] [--symlink <path>=<profile path>]... [--entry-point <profile path>] [--tag <name:tag>]",
                ],
                summary: "Write a reproducible tarball or OCI image of packages and their closure.",
            },
        ],
    },
    Group {
        title: "Systems",
        commands: &[
            CommandDoc {
                name: "system build",
                synopsis: &["system build <os.scm> [--dry-run] [build options]"],
                summary: "Evaluate an operating-system, build its packages and create its generation (prints the generation ID). --dry-run lists the packages the store lacks.",
            },
            CommandDoc {
                name: "system import",
                synopsis: &[
                    "system import <manifest.json> --roots <json-file> [--store <directory>]",
                ],
                summary: "Create a generation from a system manifest and its package roots.",
            },
            CommandDoc {
                name: "system describe",
                synopsis: &["system describe <generation> [--cve] [--store <directory>]"],
                summary: "Show a generation's packages, channel commits and grafts; warn about replaced packages still in its closure; --cve checks its packages against NVD.",
            },
            CommandDoc {
                name: "system manifest",
                synopsis: &["system manifest [<generation>] [--store <directory>]"],
                summary: "Print a generation's manifest, or the running system's.",
            },
            CommandDoc {
                name: "image",
                synopsis: &[
                    "image <generation>... --init <file> --output <disk.img> [--store <directory>] [--size-mib <n>] [--tools <directory>] [--ruix <static ruix>] [--kernel <file> --busybox <file>] [--ssh-shim <store-path>] [--grub-efi <BOOTX64.EFI>]",
                    "image select <disk.img> <generation> [--tools <directory> [--store <directory>]]",
                ],
                summary: "Write a bootable disk image holding the generations (the first is the default), or select a generation in an image. The image boots on BIOS machines (Syslinux), and also on UEFI ones when the generation's bootloader names a GRUB package (or --grub-efi gives GRUB's BOOTX64.EFI).",
            },
        ],
    },
    Group {
        title: "Machines",
        commands: &[
            CommandDoc {
                name: "deploy",
                synopsis: &[
                    "deploy <generation> --target <user@host> --secret-key <file> [--port <n>] [--identity <file>] [--ssh-option <option>]... [--store <directory>] [--remote-ruix <path>] [--secrets <directory>] [--no-switch] [--allow-downgrades]",
                ],
                summary: "Send a generation and its missing store paths (and its secrets) over SSH, and switch the machine to it. Refuses channel downgrades.",
            },
            CommandDoc {
                name: "system switch",
                synopsis: &[
                    "system switch <generation> [--store <directory>] [--root <directory>] [--socket <path>] [--no-bootloader] [--no-reload] [--allow-downgrades]",
                ],
                summary: "Switch the running machine to a generation: /etc, changed services and the boot default; rolls back if a service fails.",
            },
            CommandDoc {
                name: "system list-generations",
                synopsis: &["system list-generations [--store <directory>]"],
                summary: "List the machine's generations, numbered in creation order, marking the current and booted ones.",
            },
            CommandDoc {
                name: "system roll-back",
                synopsis: &[
                    "system roll-back [--store <directory>] [--no-bootloader] [--no-reload]",
                ],
                summary: "Switch to the generation before the current one.",
            },
            CommandDoc {
                name: "system delete-generations",
                synopsis: &[
                    "system delete-generations [<number>|<id>...] [--store <directory>] [--no-bootloader]",
                ],
                summary: "Delete generations (not the current or booted one) and prune their boot entries and kernels; then ruix gc collects them.",
            },
            CommandDoc {
                name: "system install",
                synopsis: &[
                    "system install [<generation> <device>] [--store <directory>] [--size-mib <n>] [--yes]",
                ],
                summary: "Install a generation onto a disk (asks before writing unless --yes).",
            },
            CommandDoc {
                name: "system receive",
                synopsis: &[
                    "system receive [--switch] [--store <directory>] [--authorized-keys <file>] [--substitutes <file>] [--allow-downgrades]",
                ],
                summary: "Receive a deployment on stdin (used by deploy).",
            },
            CommandDoc {
                name: "secrets install",
                synopsis: &["secrets install [--root <directory>]"],
                summary: "Install secrets from stdin into the RAM-only /run/secrets (used by deploy --secrets).",
            },
            CommandDoc {
                name: "ctl",
                synopsis: &[
                    "ctl [--socket <path>] status | start <name> | stop <name> | restart <name> | action <name> <action> | poweroff | reboot | halt | suspend",
                ],
                summary: "Talk to steelman, the machine's PID 1, on its control socket.",
            },
            CommandDoc {
                name: "daemon",
                synopsis: &[
                    "daemon [--store <directory>] [--socket <path>] [--substitutes <file>] [--bwrap <path>] [--max-silent-time <seconds>] [--timeout <seconds>]",
                ],
                summary: "Serve a shared store to the machine's users as the unprivileged ruix-daemon account.",
            },
        ],
    },
    Group {
        title: "Store",
        commands: &[
            CommandDoc {
                name: "gc",
                synopsis: &["gc [--dry-run] [--allow-no-roots] [--store <directory>]"],
                summary: "Delete store objects no root keeps.",
            },
            CommandDoc {
                name: "root",
                synopsis: &[
                    "root add <name> <store-path> | remove <name> | list [--store <directory>]",
                ],
                summary: "Manage named GC roots.",
            },
            CommandDoc {
                name: "languages",
                synopsis: &[
                    "languages <system.scm>... --data <file> [--update <document>] [--store <directory>] [--substitute-urls \"<url> ...\" --trusted-keys <file> | --substitutes <file>]",
                ],
                summary: "List the packages in operating systems' run-time closures that are not written in Rust, with what could replace them, from a data file (security/languages.json); fails when it does not describe one. Closures come from the store or the substitutes' info documents, without downloading packages. --update rewrites the tables between a document's markers.",
            },
            CommandDoc {
                name: "linkage",
                synopsis: &[
                    "linkage <store-path | module.scm>... [--closure] [--files] [--store <directory>]",
                ],
                summary: "Report whether outputs are statically linked or load libraries at run time, and against which C library (glibc or musl); --closure covers their whole run-time closure, --files lists every ELF file.",
            },
            CommandDoc {
                name: "serve",
                synopsis: &["serve <directory> [--listen <address:port>]"],
                summary: "Serve a directory's files over HTTP, read-only (GET and HEAD; default 127.0.0.1:8080), as the substitute server does with its published substitutes.",
            },
            CommandDoc {
                name: "wireguard keypair",
                synopsis: &["wireguard keypair --secrets <directory> --interface <name>"],
                summary: "Write a WireGuard interface's private key to <directory>/wireguard/<name>.key (for ruix deploy --secrets) and print its public key. Never replaces an existing key.",
            },
            CommandDoc {
                name: "wireguard peer",
                synopsis: &[
                    "wireguard peer <name> --secrets <directory> --interface <name> --address <address/prefix>[,...] --endpoint <host:port> [--server-public-key <key>] [--allowed-ips <networks>] [--dns <servers>] [--keepalive <seconds>] [--out <directory>] [--qr]",
                ],
                summary: "Make a device's WireGuard keys and a static post-quantum preshared key: write the device's configuration to <out>/<name>.conf, the preshared key to <directory>/wireguard/<interface>/<name>.psk, and print the wireguard-peer to declare; --qr also prints the configuration as a QR code for phone apps. The server's public key comes from the interface's key in <directory> unless given. AllowedIPs defaults to all traffic.",
            },
            CommandDoc {
                name: "wireguard watch",
                synopsis: &[
                    "wireguard watch <interface> --wg <wg> [--interval <seconds>] [--stale <seconds>] [--peer <public-key> <host:port>]... [--rosenpass <service> <host:port>]...",
                ],
                summary: "Follow WireGuard peers named by host name (run by wireguard-service-type): every --interval seconds (30), look up again each --peer without a handshake in the last --stale seconds (135) and change its endpoint when its address moved; restart each --rosenpass service when its peer's addresses change or it has stopped.",
            },
            CommandDoc {
                name: "ddns",
                synopsis: &[
                    "ddns --provider <desec|cloudflare|dyndns2> --hostname <name> --token-file <file> [--server <url>] [--username <name>] [--zone-id <id>] [--interface <name>] [--allow-private] [--ip-url <url>] [--ipv6-interface <name>] [--interval <seconds>] [--allow-http]",
                ],
                summary: "Keep a DNS name at this machine's public address (run by dynamic-dns-service-type): the interface's IPv4 address when it is public (or --allow-private), else the one an HTTPS echo reports (--ip-url, by default the provider's), and a global IPv6 address of --ipv6-interface. Updates deSEC, Cloudflare (--zone-id; the record must exist) or a dyndns2 --server at start and whenever the address changes, checked every --interval seconds (once without). Plain HTTP is refused unless --allow-http.",
            },
            CommandDoc {
                name: "closure",
                synopsis: &["closure <store-path>... [--store <directory>]"],
                summary: "Print the run-time closure of store paths.",
            },
            CommandDoc {
                name: "store verify",
                synopsis: &[
                    "store verify [--repair] [--store <directory>] [--substitute-urls \"<url> ...\" --trusted-keys <file> | --substitutes <file>]",
                ],
                summary: "Check every output and seed against its hash; --repair replaces corrupt ones from substitutes or their origins.",
            },
            CommandDoc {
                name: "store missing",
                synopsis: &["store missing [--store <directory>] [--substitutes <file>]"],
                summary: "Of the store paths on stdin, print those this store lacks and cannot substitute.",
            },
            CommandDoc {
                name: "import-seed",
                synopsis: &[
                    "import-seed <file> <sha256> <name> [--kind source|binary] [--store <directory>]",
                ],
                summary: "Register a local file as a seed.",
            },
            CommandDoc {
                name: "fetch-source",
                synopsis: &[
                    "fetch-source <url> <sha256> <name> [--kind source|binary] [--store <directory>]",
                ],
                summary: "Download and register a source by its SHA-256.",
            },
            CommandDoc {
                name: "unpack-source",
                synopsis: &["unpack-source <archive> <destination> <tar|tar.gz|tar.xz>"],
                summary: "Unpack an archive with ruix's hardened extractor.",
            },
        ],
    },
    Group {
        title: "Substitutes",
        commands: &[
            CommandDoc {
                name: "publish",
                synopsis: &[
                    "publish <store-path>... --secret-key <file> --to <directory> [--part-size <bytes>] [--store <directory>]",
                    "publish --all [--interval <seconds>] --secret-key <file> --to <directory> [--part-size <bytes>] [--store <directory>]",
                ],
                summary: "Write signed substitutes for store paths and their closure (--all: every output of the store). Outputs already in <directory> are skipped. With --interval, publish again after that many seconds, until stopped.",
            },
            CommandDoc {
                name: "substitute-key",
                synopsis: &[
                    "substitute-key generate <name> --secret-out <file>",
                    "substitute-key resign --legacy-key <file> --secret-key <file> <info-file>...",
                ],
                summary: "Generate a post-quantum (ML-DSA-65 + Ed25519) substitute signing key, or re-sign documents signed by a classical key.",
            },
        ],
    },
];

/// The usage text.
pub fn usage() -> String {
    let mut text = String::from("usage:");
    let mut first = true;
    for group in GROUPS {
        for command in group.commands {
            for line in command.synopsis {
                text.push_str(if first { " ruix " } else { "       ruix " });
                text.push_str(&line.replace("[build options]", BUILD_OPTIONS));
                text.push('\n');
                first = false;
            }
        }
    }
    text.push_str("       ruix help [--markdown]\n");
    text.push_str(
        "       (`ruix help --markdown` is the manual's command reference; eval, build, seeds,\n",
    );
    text.push_str(
        "        system build and check-recipes take --channel <name> to read a pulled channel)",
    );
    text
}

/// The manual's command reference.
pub fn markdown() -> String {
    let mut text = String::from(
        "# Command reference\n\n\
         <!-- Generated by `ruix help --markdown` from crates/cli/src/help.rs; CI fails if it is stale. -->\n\n\
         Every command takes `--store <directory>` where it uses a store (default `.ruix`, or `/ruix` for the\n\
         `system` commands on a machine). The recipe commands (`eval`, `build`, `seeds`, `system build`,\n\
         `check-recipes`) take `--channel <name>` to read a pulled channel's recipes.\n\n\
         **Build options** (`build`, `system build`, `install`, `upgrade`, `shell`, `pack`):\n\n```text\n",
    );
    for option in BUILD_OPTIONS.split("] [") {
        text.push_str(option.trim_matches(|c| c == '[' || c == ']'));
        text.push('\n');
    }
    text.push_str("```\n");
    for group in GROUPS {
        text.push_str(&format!("\n## {}\n", group.title));
        for command in group.commands {
            text.push_str(&format!("\n### `ruix {}`\n\n```text\n", command.name));
            for line in command.synopsis {
                text.push_str(&format!("ruix {line}\n"));
            }
            text.push_str(&format!("```\n\n{}\n", command.summary));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_synopsis_and_summary() {
        let mut names = std::collections::BTreeSet::new();
        for group in GROUPS {
            for command in group.commands {
                assert!(!command.synopsis.is_empty() && !command.summary.is_empty());
                assert!(names.insert(command.name), "{} twice", command.name);
                for line in command.synopsis {
                    assert!(
                        line.starts_with(command.name.split(' ').next().unwrap()),
                        "{line}"
                    );
                }
            }
        }
        assert!(usage().starts_with("usage: ruix build "));
        assert!(markdown().contains("### `ruix system build`"));
    }
}
