# D: operating-system, reconfigure/deploy/installers, system tests, documentation

`GUIX/` is Guix master at commit 173a766c468d5e992c000f202337cadd1674815a (2026-12-10); `RUIX/` is this repository at commit 824d3d1. Citations are `path:line` and were checked by reading the line. See [the summary](../guix-comparison.md) for provenance and the ranked shortfalls. Counts come from `grep`/`wc` over the trees.

---

## 1. `operating-system`: system definition, bootloaders, file systems, accounts, networking, service composition, Shepherd vs `ruix-init`

### 1.1 Guix

**The `operating-system` record.** It is defined at `GUIX/gnu/system.scm:243`. Its fields cover:
- the kernel: `kernel` (`:248`), `kernel-arguments` (`:252`), `initrd` (`:263`), `initrd-modules` (`:265`) and `firmware` (`:270`);
- `bootloader`, a `<bootloader-configuration>` (`:256`);
- the machine: `host-name` (`:273`), `mapped-devices` (`:278`), `file-systems` (`:280`) and `swap-devices` (`:281`);
- accounts: `users` (`:286`), `groups` (`:288`) and `skeletons` (`:291`);
- `packages` (`:296`), `timezone` (`:299`), `locale` (`:301`) and `name-service-switch` (`:307`);
- services: `essential-services` (`:310`) and `services` (`:314`);
- `pam-services` (`:319`), `privileged-programs` (`:321`) and `sudoers-file` (`:327`).

`operating-system-default-essential-services` (`GUIX/gnu/system.scm:813`) adds the system, boot, etc, account, privileged-program and other base services.

**Bootloaders.**
- The records are `<bootloader>` (`GUIX/gnu/bootloader.scm:229`) and `<bootloader-configuration>` (`:256`). The configuration has `targets` (`:261`), `menu-entries` (`:266`), `timeout` (`:270`) and `theme` (`:274`).
- GRUB variants:
  - legacy BIOS: `grub-bootloader` (`GUIX/gnu/bootloader/grub.scm:824`) and `grub-minimal-bootloader` (`:833`);
  - UEFI: `grub-efi-bootloader` (`:838`), `grub-efi-removable-bootloader` (`:847`) and the `grub-efi32` variants (`:853`, `:860`);
  - network boot: `grub-efi-netboot-bootloader` (`:876`);
  - `grub-mkrescue-bootloader` (`:884`).
- extlinux (Syslinux): `extlinux-bootloader` and `extlinux-bootloader-gpt` (`GUIX/gnu/bootloader/extlinux.scm:121,129`).
- U-Boot: about 30 board-specific variants (`GUIX/gnu/bootloader/u-boot.scm:195`–`381`).

**File systems and mapped devices.**
- The `<file-system>` record is at `GUIX/gnu/system/file-systems.scm:162`. Its fields are `flags` and `options` (`:168`, `:171`), `mount-may-fail?` (`:175`), `needed-for-boot?` (`:177`), `check?` (fsck, `:179`), `create-mount-point?` (`:185`) and `shepherd-requirements` (`:189`).
- `<mapped-device>` is at `GUIX/gnu/system/mapped-devices.scm:82`. It exports `luks-device-mapping`, `luks-device-mapping-with-options`, `raid-device-mapping` and `lvm-device-mapping` (`:77`–`80`). LUKS supports key files (`:207`).

**Users and groups.**
- `<user-account>` (`GUIX/gnu/system/accounts.scm:70`) has `password` (`:74`), `uid` (`:75`), `supplementary-groups` (`:77`), `home-directory` (`:80`), `create-home-directory?` (`:82`), `shell` (`:84`) and `system?` (`:86`). `<user-group>` is at `:89`.
- `account-activation` (`GUIX/gnu/system/shadow.scm:444`) and `account-service-type` (`:546`) merge the declared accounts with the existing `/etc/passwd`, `/etc/group` and `/etc/shadow`.

**Networking.**
- Static networking uses `<static-networking>`, `<network-address>` and `<network-route>` (`GUIX/gnu/services/base.scm:3292,3305,3329`) and `static-networking-service-type` (`:3689`).
- Other services: `dhcpcd-service-type` (`GUIX/gnu/services/networking.scm:503`), `network-manager-service-type` (`:1687`), `wpa-supplicant-service-type` (`:2226`), `iptables-service-type` (`:2663`), `nftables-service-type` (`:2756`), `ntp-service-type` (`:644`) and `wireguard-service-type` (`GUIX/gnu/services/vpn.scm:1027`).

**Service composition.**
- `<service-type>` (`GUIX/gnu/services.scm:187`) has `extensions` made of `<service-extension>` (`:177`), plus `compose` (`:195`), `extend` (`:199`) and `default-value` (`:203`).
- `fold-services` (`:1393`) folds the extension graph toward a target type. `instantiate-missing-services` (`:1351`) adds defaults for services that are extended but not declared.
- The roots:
  - `system-service-type` (`:474`) builds the system derivation;
  - `boot-service-type` (`:503`);
  - `provenance-service-type` (`:621`) records channels and the configuration file;
  - `activation-service-type` (`:809`);
  - `etc-service-type` (`:949`);
  - `privileged-program-service-type` (`:1114`);
  - `profile-service-type` (`:1147`);
  - `shepherd-root-service-type` (`GUIX/gnu/services/shepherd.scm:161`).
- Extending `shepherd-root-service-type` is how services reach PID 1. 206 `service-extension shepherd-root-service-type` sites exist in `gnu/services/*.scm`.

**Service type count.** Over `gnu/services`, `gnu/home/services`, `gnu/services.scm` and `gnu/home/services.scm`:
- 361 distinct `(define[-public] <name>-service-type` definitions, 67 of them in Home;
- 329 `(service-type` constructor forms in `gnu/services` and `gnu/home/services`;
- only 6 use `define-public`; Guix mostly exports through `#:export`.

**Shepherd.**
- `<shepherd-service>` (`GUIX/gnu/services/shepherd.scm:231`) has `provision` (`:236`), `requirement` (`:238`), `one-shot?` (`:240`), `respawn?` (default `#t`, `:242`), `respawn-limit` (`:244`), `respawn-delay` (`:246`), `free-form` (`:248`), `start`/`stop` gexps (`:250`, `:252`), `actions` (`:254`), `settings` (`:256`) and `auto-start?` (`:258`).
- Service dependencies are `requirement`. PID 1 resolves them and refuses to stop a service that others depend on.
- Respawn: `respawn?`, `respawn-limit` and `respawn-delay`.
- Socket activation:
  - systemd-style: `make-systemd-constructor` (for example `GUIX/gnu/services/avahi.scm:134`, `GUIX/gnu/services/base.scm:2384`);
  - inetd-style: `make-inetd-constructor` (`GUIX/gnu/services/dict.scm:281`).
  - There are 13 uses in `gnu/services`.
- Timers:
  - `shepherd-timer` (`GUIX/gnu/services/shepherd.scm:286`) takes cron strings or calendar events;
  - `shepherd-timer-service-type` (`:786`) handles one-off `at`-style jobs;
  - `mcron-service-type` (`GUIX/gnu/services/mcron.scm:197`).
- Logging:
  - per-service `#:log-file` (82 uses in `gnu/services`, for example `GUIX/gnu/services/ssh.scm:651`);
  - Shepherd's built-in syslogd, `shepherd-system-log-service-type` (`GUIX/gnu/services/shepherd.scm:885`);
  - `syslog-service-type` (`GUIX/gnu/services/base.scm:1776`).
- Log rotation: `log-rotation-service-type` (`GUIX/gnu/services/admin.scm:203`) uses Shepherd's rotation service with compression, expiry and a size threshold (`:195`–`197`).
- Privilege dropping: services pass `#:user` and `#:group` to the constructors (79 `#:user` uses, for example `GUIX/gnu/services/databases.scm:535`).
- `herd` commands:
  - `status`, `start`, `stop` and `doc` (`GUIX/doc/guix.texi:20958`–`20993`);
  - service-specific actions such as `herd invalidate nscd hosts` (`:21575`) and `herd trigger garbage-collection` (`:22881`);
  - `GUIX/gnu/services/herd.scm` provides `current-services`, `unload-service`, `load-services`, `start-service` and `stop-service` (`:248`, `:280`, `:295`, `:309`, `:314`) for reconfigure.

### 1.2 ruix

**The system IR.** `SystemManifest` (`RUIX/crates/common/src/lib.rs:218`) has only these fields: `ir_version`, `name`, `packages`, `accounts`, `static_files`, `activation`, `services` and `provenance`.

What is not in the IR:
- No kernel, bootloader, file-system, host-name, timezone, locale, network or swap fields. The kernel is a free-form `provenance` string, `"kernel"` (`RUIX/docs/live-systems.md:56`–`62`).
- `AccountSpec` has only `uid`, `gid`, `home` and `shell` (`RUIX/crates/common/src/lib.rs:231`–`236`).
  - There are no group records, supplementary groups or passwords (`RUIX/docs/phase4-runtime.md:7`).
  - Every shadow entry is locked with `*` (test at `RUIX/crates/common/src/lib.rs:1368`, assertion `:1388`).
- `ServiceSpec` (`RUIX/crates/common/src/lib.rs:261`) has `command`, `environment`, `requires`, `user` (`:271`), `group` (`:272`) and `restart_limit` (`:273`).
- The manifest is IR version 1 only (`:278`).

**How systems are written.**
- In Steel, `(system name packages accounts files activation services)` (`RUIX/scheme/core/records.scm:37`). It has `account`, `static-file`, `activate` and `service` constructors (`:39`–`43`), documented in `RUIX/docs/phase3-language.md:157`–`180`.
- The lowering hard-codes two values for every service:
  - `user: "root"` (`RUIX/crates/evaluator/src/lib.rs:854`);
  - `restart_limit: 0` (`:856`), so a Steel-defined service is never respawned.
- `scheme/services/` holds only a README: "Reserved for future Steel definitions." (`RUIX/scheme/services/README.md:1`).
- In practice every QEMU gate script writes its system as JSON from a Python heredoc and loads it with `ruix system import` (`RUIX/bootstrap/test-qemu-homelab.sh:81`–`125`, `RUIX/bootstrap/test-qemu-boot.sh:88`–`106`; likewise `test-qemu-live.sh:79`, `test-qemu-installer.sh:64`, `test-qemu-daemon.sh:101`). That is how they reach `restart_limit: 3` (`RUIX/bootstrap/test-qemu-homelab.sh:109`).

**Composition.**
- `compose_systems` (`RUIX/crates/evaluator/src/lib.rs:905`) merges modules by name (`merge_map`, `:933`).
- A repeated entity must be identical (`RUIX/docs/phase3-language.md:180`).
- There are no service types, no extensions, no default values and no folding. A service cannot add a file to `/etc`, an account or another service's configuration.

**Bootloader.**
- One fixed layout: MBR, a 64 MiB FAT boot partition (`BOOT_MIB`, `RUIX/crates/cli/src/image.rs:46`), Syslinux, and an ext4 root labelled `RUIXROOT` (`RUIX/crates/cli/src/image.rs:1`–`33`).
- Each entry's `APPEND` is hard-coded to `console=ttyS0,115200n8 root=LABEL=RUIXROOT rw ruix_generation=<id>` (`RUIX/crates/cli/src/image.rs:1206`–`1208`). There are no kernel arguments in the IR.
- There is no UEFI support of any kind.

**File systems.**
- The initramfs mounts `/proc`, `/sys` and `/dev`, then finds the ext4 root by label (`RUIX/crates/cli/src/image.rs:345`–`367`).
- The function's comment says it "mounts it read-only, checks it" (`:339`), but the script runs no fsck.
- There are no other mounts: no `/run` or `/tmp` tmpfs and no `devpts` (no `tmpfs` or `devpts` string in `image.rs`, `ruix-init.rs` or the supervisor).
- There is no swap, LUKS, RAID or LVM.
- `set_boot_default` finds the boot partition by stripping digits from the root device and appending `1` (`RUIX/crates/cli/src/system.rs:109`–`127`). So the root must be a plain partition on the same disk.

**Networking.** The initramfs hard-codes QEMU's user-mode network: `ip addr add 10.0.2.15/24 dev eth0` and `ip route add default via 10.0.2.2` (`RUIX/crates/cli/src/image.rs:395`–`397`). There is no DHCP, no host name, no DNS configuration (except a static file) and no firewall.

**Activation.**
- The `ruix-activator` crate implements staged `/etc`, `Link` and `CreateDirectory` actions, and explicitly does not run `Exec` actions (`RUIX/crates/activator/src/lib.rs:22`).
- No other crate depends on it: `ruix_activator` is not referenced outside `crates/activator`, and it is not in any other `Cargo.toml`.
- The live path, the `write_view`/`install_view` functions behind `ruix image` and `ruix system switch`, writes accounts and static files only (`RUIX/crates/cli/src/image.rs:646`–`664`). So manifest `activation` entries (`CreateDirectory`, `Link`, `Exec`) have no effect on a real machine.
- The gate services create their own state directories inside their shell command lines instead (`RUIX/bootstrap/test-qemu-homelab.sh:89`).

**Static files and secrets.**
- Static files have no mode or owner field (`RUIX/crates/activator/src/lib.rs:12`). They are written 0644: under `/etc` by `write_view` (`RUIX/crates/cli/src/image.rs:661`), and elsewhere by `ruix-init`'s writer (`RUIX/crates/supervisor/src/lib.rs:1286`, `1295`).
- The whole manifest, static files included, is:
  - `/etc/ruix/system.json`, written 0644 (`RUIX/crates/cli/src/image.rs:654`–`657`);
  - `manifest.json` (mode 0444) inside the generation's store object (`RUIX/crates/store/src/lib.rs:394`–`399`).
- The homelab gate puts its API token in a static file with the comment "The API token is a secret: a static file, not part of the store." (`RUIX/bootstrap/test-qemu-homelab.sh:101`). It is in fact in the store and readable by every local user.

**Supervisor (`ruix-supervisor` and `ruix-init`).**
- Service dependencies:
  - `requires` gives topological start (`RUIX/crates/supervisor/src/lib.rs:388`, `topological_order` `:1322`) and reverse-order stop (`:744`);
  - a stop is refused while a running service depends on the target (`RUIX/docs/phase4-runtime.md:35`);
  - cycles are rejected at evaluation (`RUIX/crates/evaluator/src/lib.rs` `visit`, after `:870`).
- Respawn:
  - an exponential backoff, 100 ms initial and 5 s maximum (`RUIX/crates/supervisor/src/lib.rs:161`–`162`, `schedule_restart` `:637`–`647`);
  - a per-service `restart_limit`;
  - the budget resets after a 60 s stability window (`:150`, `:163`).
- Readiness: none. "IR v1 has no readiness protocol: surviving this window is startup success" (`:141`); the window is 20 ms by default (`:158`).
- User and group: **ignored.** `CommandSpawner::spawn` builds the command with `Command::new`, `.args`, `.envs`, stdio redirection and `process_group(0)`, and makes no uid or gid change (`RUIX/crates/supervisor/src/lib.rs:228`–`262`). Every service runs as root whatever `user` says.
- Process isolation: each service gets its own process group, which is killed on stop (`RUIX/docs/phase4-runtime.md:41`–`48`). There are no cgroups and no namespaces.
- Logging: stdout and stderr are appended to `<logs>/<id>.log` (`RUIX/crates/supervisor/src/lib.rs:236`–`243`), by default under `/var/log/ruix` (`RUIX/crates/supervisor/src/bin/ruix-init.rs:35`). There is no rotation, size cap, timestamping or syslog.
- Control socket (mode 0600, root, `:1004`): the commands are `status`, `start <name>`, `stop <name>` and `reload <manifest>` (`:1117`–`1160`). There is no `restart`, no custom actions, no `doc`, no log tail, and no enable or disable.
- Shutdown: on SIGTERM, a reverse-order stop, then `kill(-1)`, `sync` and `RB_POWER_OFF` (`RUIX/crates/supervisor/src/bin/ruix-init.rs:90`–`105`).
  - There is no reboot path and no unmount or remount of `/` read-only before power-off.
  - The QEMU gates "reboot" by starting QEMU again (`RUIX/bootstrap/test-qemu-live.sh:205`).
- Socket activation and timers: none in the IR or the supervisor.

### 1.3 Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| Declarative OS record | `gnu/system.scm:243` | `crates/common/src/lib.rs:218` | partial | 7 fields. No kernel, bootloader, file-system, host, locale or timezone fields |
| Steel/Scheme system front end | `gnu/system.scm` | `scheme/core/records.scm:37`, `evaluator/src/lib.rs:651` | partial | It exists but forces root and `restart_limit 0`. Gates use JSON instead |
| Bootloaders | `gnu/bootloader/grub.scm:824`–`884`, `extlinux.scm:121`, `u-boot.scm:195`+ | `cli/src/image.rs:1206` | partial | Syslinux with BIOS on MBR only. No UEFI, GRUB, menu or kernel arguments |
| File systems | `gnu/system/file-systems.scm:162` | `cli/src/image.rs:345`–`367` | partial | One ext4 root by label. No fsck, extra mounts, tmpfs or devpts |
| Mapped devices (LUKS, RAID, LVM) | `gnu/system/mapped-devices.scm:77`–`82` | none | missing | |
| Swap | `gnu/system.scm:281` | none | missing | |
| Users | `gnu/system/accounts.scm:70` | `common/src/lib.rs:231` | partial | uid, gid, home and shell only. No passwords, supplementary groups or `system?` |
| Groups | `gnu/system/accounts.scm:89` | `docs/phase4-runtime.md:7` | missing | Groups are derived from account GIDs |
| Networking (static, DHCP, NetworkManager) | `gnu/services/base.scm:3689`, `networking.scm:503,1687` | `cli/src/image.rs:395`–`397` | missing | The QEMU address is hard-coded in the initramfs |
| Firewall | `networking.scm:2663,2756` | none | missing | |
| Service composition (types, extensions, folding) | `gnu/services.scm:177`–`203,1393` | `evaluator/src/lib.rs:905` | different by design (and much weaker) | Name-keyed identical merge only. No extension graph |
| Service library | 361 `*-service-type` definitions | 0 (`scheme/services/README.md:1`) | missing | |
| Activation scripts | `gnu/services.scm:809` | `activator/src/lib.rs:22`; activator unused | missing (in practice) | Manifest `activation` is ignored on real machines |
| Service dependencies | `shepherd.scm:238` | `supervisor/src/lib.rs:388,744` | present | |
| Respawn | `shepherd.scm:242`–`246` | `supervisor/src/lib.rs:637`–`647` | present (JSON only) | Backoff and stability reset. The Steel path forces 0 |
| Run as user or group | `#:user` (`databases.scm:535`) | `supervisor/src/lib.rs:228`–`262` | missing | The field exists but is ignored. All services run as root |
| Readiness | Shepherd constructors (pid files, sockets) | `supervisor/src/lib.rs:141` | missing | A fixed 20 ms survival window |
| Socket activation | `avahi.scm:134`, `dict.scm:281` | none | missing | |
| Timers and cron | `shepherd.scm:286,786`, `mcron.scm:197` | none | missing | |
| Logging | `#:log-file`, `shepherd.scm:885` | `supervisor/src/lib.rs:236`–`243` | partial | Per-service append files. No syslog or kernel log |
| Log rotation | `admin.scm:203` | none | missing | Logs grow without bound |
| `herd` equivalents | `doc/guix.texi:20958`; `services/herd.scm:248`–`314` | `supervisor/src/lib.rs:1117`–`1160` | partial | status, start, stop and reload. No restart, actions or doc |
| Clean shutdown and reboot | Shepherd `root` service | `ruix-init.rs:90`–`105` | partial | Power-off only. No unmount or read-only remount, no reboot |
| Secrets | Out-of-store files (`doc/guix.texi:39345`) | `test-qemu-homelab.sh:101`, `store/src/lib.rs:394`–`399` | missing | Static files are world-readable in the store and `/etc` |

### 1.4 Shortfalls

1. **Services ignore `user` and `group`, so every service runs as root.**
   - Class: security/correctness. Effort: S.
   - Evidence: `RUIX/crates/supervisor/src/lib.rs:228`–`262`; the evaluator also hard-codes `"root"` (`RUIX/crates/evaluator/src/lib.rs:854`).
   - Design: the Rust PID 1 helps here. The fix is `setgroups`, `setgid` and `setuid` in `pre_exec`, all async-signal-safe calls, plus `NoNewPrivs` and an optional `chroot` or working directory.
   - Follow-up: make the Steel `service` form take `user` and `group`, and reject unknown accounts at evaluation.
2. **Secrets in static files are world-readable.**
   - Class: security/correctness. Effort: M.
   - Evidence: `manifest.json` (mode 0444) in the store (`RUIX/crates/store/src/lib.rs:394`–`399`), `/etc/ruix/system.json` at 0644 and static files at 0644 (`RUIX/crates/cli/src/image.rs:654`–`661`). The homelab gate's comment claims the opposite (`RUIX/bootstrap/test-qemu-homelab.sh:101`).
   - Design: static IR hurts, because everything in the IR is content-addressed and public.
   - Follow-up:
     - a `secret-file` form that names an out-of-store source path, the owner and the mode, carried in the IR as a reference only;
     - `mode`, `owner` and `group` fields on static files;
     - make `system.json` 0600, or strip secrets from it.
3. **Manifest activation is a no-op on real machines.**
   - Class: security/correctness. Effort: S–M.
   - Evidence: the activator is unused, and `Exec` actions are never run (`RUIX/crates/activator/src/lib.rs:22`).
   - Follow-up: either wire `ruix-activator` into the `write_view` and `switch` path (`CreateDirectory`, `Link`, `Exec` with declared inputs), or remove `activation` from the IR so users are not misled.
4. **No networking configuration.**
   - Class: user-facing feature. Effort: M.
   - Evidence: the initramfs hard-codes `10.0.2.15/24` via `10.0.2.2` (`RUIX/crates/cli/src/image.rs:395`–`397`), so a ruix image works only under QEMU user networking or on an identical LAN.
   - Follow-up:
     - a `network` IR section: static addresses and routes, DNS, a DHCP client service;
     - set the host name;
     - move address setup out of the initramfs into a supervised one-shot service.
5. **No service composition or service library.**
   - Class: user-facing feature. Effort: L.
   - Evidence: identical-merge only (`RUIX/crates/evaluator/src/lib.rs:905`); 0 service definitions against Guix's 361 service types.
   - Design: Steel to static IR can host a Guix-like extension fold at evaluation time, and the Rust PID 1 never needs to see it. That is a natural fit.
   - Follow-up:
     - a Steel `service-type` with `extensions`, `compose` and `extend` folding into accounts, static files and runtime services;
     - first types: `sshd`, `ntp`, `dhcp`, `log-rotation`, `ruix-daemon`.
6. **The Steel system path is not usable as is.**
   - Class: user-facing feature. Effort: S.
   - Evidence: `restart_limit` is forced to 0 (`RUIX/crates/evaluator/src/lib.rs:856`), and services and accounts cannot name prebuilt v5 recipe outputs without `--roots`. Every gate writes JSON.
   - Follow-up: give the Steel `service` form `restart-limit`, `user` and `group`, and port one gate (homelab) to a `.scm` system.
7. **No log rotation, readiness, timers or socket activation.**
   - Class: user-facing feature. Effort: M each (log rotation S).
   - Design: the Rust supervisor could rotate its own pipe-fed logs, rather than appending to a file descriptor the child owns.
   - Follow-up:
     - pipe service output through the supervisor, with size-based rotation and timestamps;
     - readiness by `notify` fd or TCP port probe;
     - timers as supervised one-shot services with calendar schedules;
     - optional listen-socket passing (`LISTEN_FDS`).
8. **Bootloader and disk coverage.**
   - Class: user-facing feature. Effort: M (UEFI), L (LUKS and LVM in the initramfs).
   - Gaps: BIOS/MBR only, `console=ttyS0` hard-coded, no kernel-argument field, no fsck, no swap, LUKS or extra file systems. Most current servers boot UEFI.
   - Design: x86_64-only keeps the bootloader matrix small.
   - Follow-up: a `boot` IR section (kernel arguments, console, UEFI with a systemd-boot or GRUB EFI stub from the source chain), a `file-systems` list, and an `e2fsck -p` in the initramfs.
9. **Shutdown does not unmount or remount `/` read-only, and there is no reboot.**
   - Class: security/correctness (data integrity). Effort: S.
   - Evidence: `RUIX/crates/supervisor/src/bin/ruix-init.rs:90`–`105`.
   - Follow-up: `remount(/, MS_RDONLY)` after `kill(-1)`; accept SIGINT or a `reboot` control command, calling `RB_AUTOBOOT`.
10. **The control socket lacks `restart` and actions.**
    - Class: convenience. Effort: S.
    - Follow-up: `restart`, `log <svc>` and `describe` commands.

---

## 2. `system reconfigure`, `deploy` and installers

### 2.1 Guix

**`guix system` actions.**
- `GUIX/guix/scripts/system.scm:1244` lists: `build`, `container`, `vm`, `vm-image`, `image`, `disk-image`, `reconfigure`, `init`, `extension-graph`, `shepherd-graph`, `list-generations`, `describe`, `delete-generations`, `roll-back`, `switch-generation`, `search`, `edit`, `docker-image` and `installer`.
- Their dispatch is at `:1420`–`1464` (`list-generations` `:1420`, `describe` `:1427`, `delete-generations` `:1450`, `switch-generation` `:1458`, `roll-back` `:1464`).
- `roll-back-system` and `switch-to-system-generation` (`:360`, `:369`) reinstall the bootloader (`:389`).

**Options.** `--allow-downgrades` (`:1111`), `--image-type` (`:1120`), `--image-size` (`:1128`), `--network` (`:1132`), `--no-bootloader` (`:1135`), `--volatile` and `--persistent` (`:1141`, `:1144`), `--skip-checks` (`:1162`), `--share` and `--expose` (`:1166`, `:1171`), and `--no-kexec` (`:1033`).

**`describe`.** It prints the generation's channels and its configuration file (`:537`–`545`), from `provenance-service-type` (`GUIX/gnu/services.scm:621`).

**Reconfigure.**
- `switch-to-system` (`GUIX/guix/scripts/system/reconfigure.scm:118`), then `upgrade-shepherd-services` (`:204`), then `install-bootloader` (`:341`).
- `check-forward-update` (`:425`) refuses channel downgrades unless `--allow-downgrades`.
- Service upgrade: `shepherd-service-upgrade` computes `to-unload` and `to-restart` (`GUIX/gnu/services/shepherd.scm:675`–`720`). The generated program only loads the new service files, unloads obsolete services and starts new ones (`GUIX/guix/scripts/system/reconfigure.scm:177`–`182`). Changed running services are not restarted automatically, and there is no service-level rollback on failure.

**Image types.** `GUIX/gnu/system/image.scm:240`–`309` defines `mbr-raw`, `mbr-hybrid-raw`, `efi-raw`, `efi32-raw`, `qcow2`, `qcow2-gpt`, `iso9660`, `uncompressed-iso9660`, `docker`, `tarball`, `wsl2` and `raw-with-offset`.

**`guix deploy`.**
- The `<machine>` record (`GUIX/gnu/machine.scm:91`) has an `environment` and a `configuration`.
- `machine-ssh-configuration` (`GUIX/gnu/machine/ssh.scm:87`) has `host-name`, `build-locally?` (`:94`), `authorize?` (`:96`), `allow-downgrades?` (`:98`), `safety-checks?` (`:100`), `port`, `identity` and `host-key` (`:113`).
- Sanity checks before switching:
  - file systems exist (`:218`);
  - the initrd has the needed modules (`:294`);
  - the target system type matches (`:361`);
  - the combined check is `:374`.
- `deploy-managed-host` (`:493`) and `roll-back-managed-host` (`:576`) do the work.
- The CLI (`GUIX/guix/scripts/deploy.scm`) has `--roll-back` (`:90`) and `--execute` (`:93`), and rolls back automatically when a deploy error demands it (`:186`–`189`).
- Cloud environments: `GUIX/gnu/machine/digital-ocean.scm` and `hetzner.scm`.

**Installer.**
- A guided installer with steps (`GUIX/gnu/installer.scm:238`–`351`): locale, welcome, timezone, keymap, hostname, network, substitutes, user, kernel, services, partition, final.
- It has a newt text UI (`GUIX/gnu/installer/newt/`, including `partition.scm` and `wifi.scm`) and parted-based partitioning (`GUIX/gnu/installer/parted.scm`). The top-level installer modules total 4,935 lines.
- It produces a `config.scm` that `guix system init` installs. Encrypted and RAID installs are tested (`GUIX/gnu/tests/install.scm:702`, `:816`, `:2142`).

### 2.2 ruix

**Commands.**
- `ruix system build`: compose Steel modules and create a generation (`RUIX/crates/cli/src/main.rs:708`–`737`).
- `ruix system import <manifest.json> --roots <roots.json>` (`:602`).
- `switch`, `describe`, `install` and `receive` (`:586`–`595`).
- `ruix deploy` (`:597`).
- `ruix image` and `image select` (`:477`–`482`).

**Switch.**
- `ruix system switch <generation>` takes a generation ID already in the store, not a configuration file (`RUIX/crates/cli/src/system.rs:262`). Building and switching are separate steps.
- `switch_to` (`:199`–`259`):
  1. checks the generation's kernel;
  2. writes the root view;
  3. installs `/etc` and `/ruix/current`;
  4. sends `reload` to `ruix-init`.
- On a service start failure, `ruix-init` restores the previous services (`RUIX/crates/supervisor/src/lib.rs:848`, rollback restart `:953`), and `switch` restores the previous `/etc` and `current` (`RUIX/crates/cli/src/system.rs:233`–`248`).
- Unchanged services keep their processes; changed or removed services, and their dependents, are restarted (`RUIX/docs/live-systems.md:40`–`50`).
- On success it mounts the boot partition, adds a Syslinux entry, copies the kernel and sets `DEFAULT` (`RUIX/crates/cli/src/system.rs:131`–`187`).
- There is no downgrade or forward-update check.

**System generations.**
- There is no `ruix system list-generations`, `roll-back` or `delete-generations`. Rollback is `ruix system switch <old-id>`, or `ruix image select` for the next boot (`RUIX/crates/cli/src/main.rs:478`).
- `ruix delete-generations` is for user profiles (`RUIX/docs/live-systems.md:159`–`162`). `Store::unroot_generation` exists but is not called from the CLI (grep).
- `set_boot_default` only adds Syslinux entries and kernel files to the 64 MiB FAT partition (`RUIX/crates/cli/src/system.rs:156`–`177`, `RUIX/crates/cli/src/image.rs:46`) and never removes either. A few kernel-changing generations can fill the partition.

**Describe.** `ruix system describe <id>` (`RUIX/crates/cli/src/system.rs:736`–`782`) prints packages, profile, kernel, closure size and grafts. It does not print channels, commit or the source configuration file.

**Deploy.** `ruix deploy <generation> --target --secret-key [--port --identity --ssh-option --remote-ruix --no-switch]` (`RUIX/crates/cli/src/system.rs:433`–`470`):
1. asks the target for missing paths (`ruix store missing`, `:327`);
2. packs them as signed substitutes;
3. streams a tar of `system.json`, roots, closure and substitutes into `ruix system receive --switch` (`:358`, `:560`–`575`).

The target verifies each signature against `/etc/ruix/authorized-keys` (`RUIX/docs/live-systems.md:87`–`92`). Limits:
- one machine and one generation per invocation;
- no machine list, parallelism, sanity checks, `--roll-back` or build-on-target;
- no cloud provisioning.

**Images.**
- `ruix image` writes one raw MBR disk, with Syslinux and SeaBIOS, FAT and ext4 (`RUIX/crates/cli/src/image.rs:1`–`33`). It can include `/sbin/ruix` and several generations.
- `ruix pack` produces tarballs and OCI images of profiles (AGENTS.md), not of systems.
- There are no ISO, qcow2, EFI, VM or system-container image types.

**Installer.**
- An installer is an ordinary image that carries the target generation. `ruix system install [<generation> <disk>] [--size-mib] [--yes]` writes the fixed layout to a whole disk (`RUIX/crates/cli/src/system.rs:654`; `RUIX/docs/live-systems.md:101`–`126`).
- It refuses the running disk and asks for the disk path as confirmation.
- There is no partitioning choice, no dual boot, no network, user or locale configuration, and no generation of a configuration file: the target system must be built in advance.

### 2.3 Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| Reconfigure from a config | `guix/scripts/system/reconfigure.scm:118,204,341` | `cli/src/system.rs:199`–`262` | partial | Switches to a prebuilt generation ID. Build and switch are separate |
| Live service upgrade | `reconfigure.scm:177`–`182` | `supervisor/src/lib.rs:848` | present (ruix stronger) | ruix restarts changed services and rolls back on failure; Guix does neither |
| Downgrade protection | `reconfigure.scm:425` | none | missing | |
| `list-generations`, `roll-back`, `switch-generation` (system) | `system.scm:1420,1458,1464` | `system switch <id>`, `image select` | partial | No listing or "previous" shortcut |
| `delete-generations` (system) | `system.scm:1450` | none (`unroot_generation` not exposed) | missing | The boot partition is never pruned |
| `describe` | `system.scm:537`–`545` | `cli/src/system.rs:736` | partial | No channels or config-file provenance |
| `init` (install onto a mounted target) | `system.scm:1244` | `system install` (`cli/src/system.rs:654`) | partial | Whole disk, fixed layout |
| `vm`, `container` | `system.scm:1244` | none | missing | `ruix shell --container` is for profiles |
| Image types | `gnu/system/image.scm:240`–`309` | `cli/src/image.rs` | partial | Raw MBR/BIOS only |
| `deploy` over SSH | `gnu/machine/ssh.scm:493` | `cli/src/system.rs:433` | partial | Single host. Signed closure transfer and target-side rollback |
| Deploy sanity checks and `--roll-back` | `ssh.scm:374,576`; `deploy.scm:90,186` | none | missing | |
| Cloud environments | `gnu/machine/digital-ocean.scm`, `hetzner.scm` | none | missing | |
| Guided installer | `gnu/installer.scm:238`–`351` | `cli/src/system.rs:654` | partial | Prompts for generation and disk only |
| Encrypted or RAID install | `gnu/tests/install.scm:702,816` | none | missing | |

### 2.4 Shortfalls

1. **System generations cannot be deleted, and the boot partition is never pruned.**
   - Class: security/correctness (an upgrade eventually fails). Effort: S.
   - Evidence: `RUIX/crates/cli/src/system.rs:156`–`177`, 64 MiB at `RUIX/crates/cli/src/image.rs:46`.
   - Follow-up:
     - `ruix system delete-generations` (unroot, remove the root view, rewrite `syslinux.cfg`, remove unused `vmlinuz-*`);
     - `ruix system list-generations` and `roll-back`.
2. **No one-step `reconfigure <config.scm>`.**
   - Class: user-facing feature. Effort: S–M.
   - Today a user has to compose (or hand-write JSON), import and switch.
   - Design: the static IR helps, because evaluation and build can run anywhere and `switch` stays a pure store operation.
   - Follow-up: `ruix system reconfigure <system.scm>` that builds, creates the generation and switches.
3. **Deploy lacks multi-machine files, sanity checks and rollback.**
   - Class: user-facing feature. Effort: M.
   - Follow-up:
     - a Steel `machine` list (host, port, key, generation);
     - before switching, check that the target's boot disk and partition match and that the kernel exists;
     - `--roll-back`;
     - a downgrade check comparing channel commits in provenance.
4. **No forward-update (downgrade) check on `switch` or `deploy`.**
   - Class: security/correctness (rollback attacks via an old signed generation). Effort: S once channel provenance is recorded in the manifest.
5. **Images: no UEFI, ISO or qcow2; no `system vm` or `container`.**
   - Class: user-facing feature. Effort: M.
   - Design: musl/static and x86_64-only keep the image tool set small (R6 tools from the source chain).
6. **The installer has no partitioning or configuration.**
   - Class: user-facing feature. Effort: L for a guided installer; M for a scripted `--layout` option.
   - Follow-up: first, an `install` that accepts a target `system.scm` and a partition layout description.
7. **`describe` lacks channel and config provenance.**
   - Class: convenience. Effort: S.
   - Follow-up: record `ruix describe --format lock` output and the config file hash in `provenance` at build time.

---

## 3. System tests

### 3.1 Guix

**The framework.**
- `<system-test>` (`GUIX/gnu/tests.scm:297`) and `all-system-tests` (`:344`).
- `make check-system` builds `etc/manifests/system-tests.scm` (`GUIX/Makefile.am:737`–`739`; `GUIX/etc/manifests/system-tests.scm:66`). It accepts `TESTS="basic mcron"` (`GUIX/doc/contributing.texi:436`).

**The marionette** (`GUIX/gnu/build/marionette.scm`):
- `make-marionette` (`:99`) starts a QEMU VM with a control channel;
- `marionette-eval` (`:178`) runs Scheme inside the guest;
- `wait-for-tcp-port` (`:223`);
- `wait-for-screen-text` (`:369`) uses OCR for installer UI tests.

**Counts.**
- 174 `%test-*` definitions in 50 `gnu/tests/*.scm` files.
- Examples: `install.scm` 25 tests (including the GUI installer `:2128`, an encrypted GUI install `:2142`, RAID root `:702` and encrypted root `:816`); `networking.scm` 15 (`%test-static-networking` `:131`); `base.scm` 13 (`%test-basic-os` `:669`); `reconfigure.scm` 4 (`%test-switch-to-system` `:365`, `%test-upgrade-services` `:371`, `%test-install-bootloader` `:384`).
- Plus 76 `tests/*.scm` and 29 `tests/*.sh` unit and integration tests for the core.

### 3.2 ruix

**Gate scripts.** There are 10 `bootstrap/test-*.sh` gate scripts, 1,540 lines in total:
- `test-pid1-supervisor.sh`: PID and mount namespace;
- five QEMU scripts: `test-qemu-boot.sh`, `-live.sh`, `-daemon.sh`, `-installer.sh` and `-homelab.sh`;
- `test-source-chain.sh`, `test-substitute-trust.sh`, `test-channel.sh` and `test-user-profiles.sh`.

The QEMU scripts:
- build JSON manifests in Python;
- boot with SeaBIOS and a serial console (KVM, or TCG as a fallback: `RUIX/bootstrap/test-qemu-boot.sh:108`–`113`);
- assert over SSH and the serial log.

What they cover (`RUIX/docs/live-systems.md:174`–`178`): two-generation rollback, live switch and failed-switch rollback, deploy, daemon multi-user and substitute refusal, the installer, and the homelab service with a graft.

**Cargo tests.**
- 180 `#[test]` functions in the workspace.
- 44 are in 15 integration-test files under `crates/{cli,source,store}/tests/`.
- 21 are supervisor tests in `RUIX/crates/supervisor/src/tests.rs`, among them: restart limit (`:297`), backoff (`:308`), stability reset (`:348`), log append (`:418`) and reconfigure (`:616`).

**CI.**
- `ci.yml` runs `cargo test --workspace` with Bubblewrap (`RUIX/.github/workflows/ci.yml:54`).
- `channel.yml` and `profiles.yml` run their gates.
- `chain.yml`, `reproduce.yml` and `reproduce-r4.yml` build the source chain.
- No workflow runs any `test-qemu-*.sh`. Their passes are recorded as logs committed by hand (`RUIX/docs/phase11-records/*.log`, `RUIX/docs/phase12-records/homelab-gate.log`, `RUIX/docs/security-update-records/qemu-*.log`).

### 3.3 Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| VM test framework | `gnu/build/marionette.scm:99,178` | `bootstrap/test-qemu-*.sh` | partial | Bash, SSH and serial grep. No in-guest evaluation or reusable library |
| Test registry and runner | `gnu/tests.scm:344`, `Makefile.am:737` | none (separate scripts) | missing | |
| Number of system tests | 174 | 5 QEMU scenarios (+1 namespace) | partial | |
| Per-service tests | e.g. `gnu/tests/ssh.scm:235` | homelab and sshd inside the gates | partial | |
| Installer UI tests (OCR) | `marionette.scm:369`; `install.scm:2128` | `test-qemu-installer.sh` (CLI only) | partial | |
| System tests in CI | `etc/manifests/system-tests.scm` (Cuirass) | not in `.github/workflows` | missing | Run by hand and logged |
| Unit tests for runtime and activation | `tests/*.scm` | `supervisor/src/tests.rs` (21), `activator` (3) | present | |

### 3.4 Shortfalls

1. **QEMU gates are not in CI.**
   - Class: security/correctness (regressions in boot, switch and rollback go unnoticed). Effort: S–M.
   - GitHub's ubuntu runners have `/dev/kvm` on larger runners and TCG otherwise.
   - Follow-up: a `system-tests.yml` running `test-qemu-boot` and `test-qemu-live` on the latest substitutes, weekly and on changes to `crates/{supervisor,cli}`.
2. **No reusable test harness or registry.**
   - Class: convenience. Effort: M.
   - Each script re-implements the image build, the SSH wait and serial parsing.
   - Design: a Rust harness (QEMU and SSH driver, `ruix ctl` over a forwarded socket) fits the Rust runtime better than porting the marionette.
   - Follow-up: a `ruix-systest` crate and a `cargo test --test system -- --ignored` target, with per-service scenarios.
3. **Missing negative-path system tests.**
   - Class: security/correctness. Effort: S each.
   - Cases: services running as non-root (would currently fail), secret file modes, a power cycle during a switch, a full boot partition, and network configuration.

---

## 4. Documentation

### 4.1 Guix

**The manual.** `GUIX/doc/guix.texi` is 60,409 lines: 22 chapters, 114 sections, 106 subsections, 444 `@deftp` and 443 `@defvar` reference entries. Among its chapters:
- Installation (`:780`) and System Installation (`:2328`);
- Getting Started (`:3082`);
- Package Management (`:3281`);
- Channels (`:5848`);
- Development (`:6664`);
- Programming Interface (`:8327`);
- Utilities (`:14247`);
- System Configuration (`:18761`, about 35,000 lines, which document every service type);
- System Troubleshooting (`:54177`);
- Home Configuration (`:54294`);
- Creating System Images (`:59090`);
- Security Updates (`:59899`);
- Bootstrapping (`:60014`).

**Cookbook.** `GUIX/doc/guix-cookbook.texi` is 6,817 lines, with:
- a Scheme crash course (`:267`);
- a packaging tutorial (`:556`);
- system recipes: kernel customisation (`:2411`), the image API (`:2636`) and Linode and Kimsufi servers (`:3210`, `:3453`);
- containers (`:4070`).

**Contributing guide.** `GUIX/doc/contributing.texi` is 3,864 lines: building from Git (`:134`), running the test suite (`:324`), packaging guidelines (`:1125`), coding style (`:2041`), submitting patches (`:2185`), commit access (`:2712`), deprecation policy (`:3093`), writing documentation (`:3337`) and translating (`:3382`).

**i18n.**
- The manual in 7 languages (`po/doc/guix-manual.*.po`) and the cookbook in 10 (`po/doc/guix-cookbook.*.po`).
- 36 `.po` files for program messages (`po/guix/`) and 25 for package descriptions (`po/packages/`).

### 4.2 ruix

**Developer documents.**
- `RUIX/docs/*.md` holds 15 developer and phase documents (2,824 lines), plus the 1,798-line `plan.md`, the 204-line `AGENTS.md` (agent guidance, mostly one long paragraph) and the 199-line `bootstrap/README.md`.
- `RUIX/README.md` (41 lines) is out of date: "The current work is Phase 7" (`:27`), although Phase 12 has passed.
- `RUIX/docs/phase4-runtime.md:85`–`97` is out of date as well:
  - it says the first image command failed, "the boot assertions have not passed" and "No two-generation rollback gate was attempted", although AGENTS.md records the Phase 5 rollback gate as passed;
  - it shows a host-specific `/home/hermes/...` path (`:71`).

**Steel forms.**
- The only description is in phase documents: `RUIX/docs/phase2.md`, `RUIX/docs/phase3-language.md:157`–`180` (the `system` forms) and `RUIX/docs/ir-v5.md:62`–`75` (allowed forms).
- There is no single reference listing every constructor and builtin with its arguments: `package`, `derivation`, `unpack`, `include-text`, `graft`, `system`, `service` and so on. `scheme/core/records.scm` is the de facto reference.

**CLI.**
- There is no `--help`: there are 0 matches for `"--help"` or `"help"` in `RUIX/crates/cli/src/main.rs`. There are no man pages.
- The one usage string (`RUIX/crates/cli/src/main.rs:320`) lists 42 command lines.

**Manual and install guide.**
- There is no user manual, getting-started guide, install guide, cookbook, contributing guide or translations.
- The roadmap records this ("The Guix manual | developer documents only", `RUIX/docs/roadmap-after-phase7.md:27`) and plans an mdBook manual and a generated command reference (`:238`–`245`). None exists: there is no `book/` directory.
- `docs/live-systems.md` is the closest thing to an operator guide. It assumes the reader builds a static musl `ruix` and writes manifests by hand.

**What a new user lacks:**
1. how to get a ruix binary and a store (substitute URLs and the trusted key);
2. how to write a system in Steel (no example `system.scm` exists in the repository, and every working example is Python-generated JSON in a test script);
3. how to install onto real hardware (UEFI is not supported, and the network is hard-coded);
4. a command reference;
5. a package-writing tutorial for v5 recipes;
6. troubleshooting: logs live under `/var/log/ruix`, and `ruix ctl status`;
7. how to roll back and clean up generations.

### 4.3 Status

| Sub-feature | Guix ref | ruix ref | Status | Note |
|---|---|---|---|---|
| User manual | `doc/guix.texi` (60,409 lines) | none (`docs/roadmap-after-phase7.md:27`) | missing | |
| Install guide | `doc/guix.texi:780,2328` | `docs/live-systems.md:101`–`126` (developer level) | missing | |
| Language and API reference | `doc/guix.texi:8327` | `docs/phase3-language.md`, `docs/ir-v5.md` | partial | Spread across phase documents |
| CLI reference and `--help` | per-command `--help`; Utilities chapter `:14247` | `cli/src/main.rs:320` | partial | One global usage string |
| Cookbook | `doc/guix-cookbook.texi` | none | missing | |
| Contributing guide | `doc/contributing.texi` | `AGENTS.md` (agent-oriented) | partial | |
| i18n | `po/` (7 and 10 doc languages) | none | missing | Not a priority |
| Up-to-date status | — | `README.md:27`, `docs/phase4-runtime.md:89`–`97` | partial | Out-of-date text |

### 4.4 Shortfalls

1. **No user manual or getting-started path.**
   - Class: user-facing feature. Effort: L.
   - Follow-up: the planned mdBook (`RUIX/docs/roadmap-after-phase7.md:238`–`245`). Start with "install from substitutes", "write a `system.scm`", "deploy and roll back", with one complete example system in `scheme/systems/`.
2. **No Steel forms reference.**
   - Class: user-facing feature. Effort: S–M.
   - Design: static IR helps. The forms are a closed set checked in Rust, so a reference can be generated from `records.scm` and the evaluator's builtin table.
3. **No `--help` or command reference.**
   - Class: convenience. Effort: S (derive from a clap-style table or the existing usage strings).
4. **Out-of-date README and Phase 4 document.**
   - Class: convenience. Effort: S.
   - Follow-up: update `RUIX/README.md:20`–`36` and remove the out-of-date section from `RUIX/docs/phase4-runtime.md:85`–`97`.
