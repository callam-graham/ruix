# Design decisions: where ruix differs from Guix and NixOS

Guix is ruix's architectural reference, and NixOS shares its model. This
document records where ruix deliberately does something else, and why.
Keep it short and current. Add an entry whenever a decision is made, and
mark entries that a later decision replaces instead of deleting them.
Evidence for Guix's behaviour is in [the Guix comparison](guix-comparison.md).

Each entry gives the decision, what Guix and NixOS do, the reason, and the
cost.

## Language and evaluation

**Steel evaluates to a static, versioned IR.**
- *Guix:* Guile code builds derivations and also runs inside builds (G-expressions).
- *NixOS:* the Nix language evaluates to `.drv` files.
- *Why:* definitions stay data. The Rust side never runs Scheme, channel files cannot run code, and a whole plan can be inspected (`ruix eval`) or checked (`ruix check-recipes`) without building.
- *Cost:* build logic lives in shell templates (`scheme/lib/bash`), not in Scheme build phases. Every new kind of plan feature needs an IR change.

**Rust owns the store, builder, daemon and supervisor.**
- *Guix:* Guile tools with a C++ daemon inherited from Nix; Shepherd (Guile) is PID 1.
- *NixOS:* the C++ Nix daemon; systemd.
- *Why:* one memory-safe language for everything that runs privileged or as PID 1. The supervisor never runs Steel.

## Store and builds

**Sources are fetched by ruix itself, not by builds** (IR v5).
- *Guix:* `builtin:download` runs outside the build chroot as a build user, and fixed-output derivations such as `git-fetch` run package code with network, inside the sandbox.
- *NixOS:* fixed-output derivations run fetcher code with network.
- *Why:* no recipe code ever runs with network access, and a source's identity is its SHA-256.
- *Cost:* each fetch method is Rust code in ruix: HTTP(S), and since Phase 14 Git commits (fetched with the host's `git`, pinned by the tree's `ruix-tree-v1` hash).
- *Since Phase 14:*
  - Archives are unpacked inside the build sandbox, by `ruix` itself, with only the archive and the output visible.
  - Sources come from content-addressed mirrors (GitHub releases, by SHA-256) when upstream fails, as Guix falls back to its own servers and Software Heritage.

**Reused outputs are re-hashed against their recorded content hash.**
- *Guix and NixOS:* a root-owned, read-only store is trusted once registered; `--verify` checks on request.
- *Why:* a ruix store may belong to an ordinary user, who could change its files.
- *Cost:* disk reads on every reuse and every GC.
- *Expected to change:* once the daemon owns the system store, the fast path can trust it and leave full checks to a verify command.

**Two store modes; the daemon comes first** (priority decided 2026-12-10).
- With the daemon (`ruix daemon`), all users share `/ruix/store`, as in Guix and multi-user Nix. This is the primary target: an installed ruix system.
- Without it, each user has an unprivileged store of their own, similar to Nix's single-user install but per user. Guix has no equivalent. This mode stays supported, for using ruix on other distributions without root, but it is secondary.
- *Why:* ruix stays usable on any Linux host without root.

**Signed substitutes are tied to the derivation and published statically.**
- *Guix:* a `guix publish` server, and narinfo signatures that do not require the deriver.
- *NixOS:* a binary cache (often S3) with signed narinfo.
- *Why:* a document signed for one derivation cannot be replayed for another, and GitHub releases need no server.

**The builder audits ELF binaries before running anything.** Each binary's interpreter and libraries must come from declared inputs. Any unknown store hash found in an output fails the build, and there is no unsandboxed fallback.
- *Guix:* the `validate-runpath` build phase and the daemon's reference scan.
- *Why:* undeclared dependencies are found early, and the boundaries hold.

## Bootstrap and platform

**Per-step source bootstrap following live-bootstrap, on musl.**
- *Guix:* its own Mes-based bootstrap, using glibc and a Guile binary seed.
- *NixOS:* bootstrap tarballs.
- *Why:* the smallest trust root ruix can reach, checked against live-bootstrap's published checksums and reported by `ruix seeds`.
- *Cost:* the bootstrap runs i386 code, so build hosts need IA32 emulation.

**Static linking against musl.**
- *Guix and NixOS:* dynamic glibc.
- *Why:* small closures that don't depend on loader configuration.
- *Cost:* a library fix needs every dependant rebuilt, and grafts cannot patch code compiled into another binary.

**x86_64 only** (decided 2026-12-10). ARM may come later, at low priority.

## Cryptography

**Post-quantum asymmetric cryptography everywhere** (decided 2026-12-10; Phase 14 migrated signatures and TLS).
- *Guix:* OpenPGP channel keys, and Ed25519 or ECDSA substitute keys.
- *NixOS:* Ed25519 binary-cache keys.
- *Plan:* every signature and key exchange ruix controls uses a post-quantum algorithm, as a hybrid with a classical one while the post-quantum standards are young:
  - substitutes: ML-DSA-65 plus Ed25519 (the IETF composite construction; `ruix-crypto`, with ML-DSA from libcrux, pinned exactly);
  - channel commits and SSH host and user keys: OpenSSH's `mldsa44-ed25519`;
  - SSH key exchange: `mlkem768x25519-sha256`;
  - TLS for downloads: rustls with aws-lc-rs, preferring X25519MLKEM768 (falling back to X25519 where a server, such as github.com today, does not offer it);
  - secrets: ML-KEM-768 plus X25519.
- *Why:* data and signatures made today must stay safe against future quantum computers, and a hybrid stays secure if either algorithm holds.
- *Cost:* larger keys and signatures. GitHub does not yet verify `mldsa44-ed25519` commit signatures, which doesn't matter because `ruix pull` does the verifying.

## Channels

**Channels are signed with SSH keys.**
- *Guix:* OpenPGP keys, kept in a keyring branch.
- *NixOS:* no channel authentication; it relies on the Git host.
- *Why:* simpler, using the keys developers already have.
- *Cost:* commits made through GitHub's web interface are refused.

## System

**`steelman` is the PID 1 supervisor** (renamed from `ruix-init`, decided 2026-12-10).
- *Guix:* Shepherd.
- *NixOS:* systemd.
- *Why:* a small Rust supervisor reading a static manifest. Live switches restart only changed services, as NixOS does, and roll back automatically if a service fails, which neither Guix nor NixOS does.

**Boot uses Syslinux with BIOS and an MBR.**
- *Guix:* GRUB and others, with UEFI.
- *NixOS:* systemd-boot or GRUB.
- *Why:* the simplest image that QEMU's gates can test.
- *Expected to change* when real hardware needs UEFI.

**Secrets stay out of the store** (decided 2026-12-10; implemented in Phase 15).
- *Guix and NixOS:* a file path outside the store by convention. NixOS users commonly add agenix or sops-nix.
- *ruix:* the system declares each secret's path under `/run/secrets`, owner, group and mode (never readable by other accounts). `ruix deploy --secrets <dir>` streams the contents over SSH straight into `/run/secrets`, a ramfs (RAM only, never swapped). A service lists the secrets it needs and is not started until they are present.
- *Consequence:* after a reboot, secrets are gone until the next deploy; the services needing them wait. Encrypted secrets in the channel (agenix-style, post-quantum) are planned to remove that step.

**Account IDs are explicit** (decided 2026-12-11).
- *Guix:* system accounts get IDs allocated at activation, recorded on the machine.
- *NixOS:* a mix of fixed IDs and stateful allocation.
- *Why:* the manifest alone determines who owns what, so file ownership never depends on the order accounts were first created. Service types declare their accounts' IDs (cyhm uses 950); a clash is an evaluation error.

**Services run as root only when they say so** (decided 2026-12-11).
- *Guix:* a Shepherd service runs as root unless it changes user itself.
- *NixOS:* systemd units run as root unless they set `User=`.
- *Why:* a `steelman-service` must name its `(user ...)`; there is no default. Services are also sandboxed by default (private mount namespace, read-only system except declared writable paths, private `/tmp`, an empty capability bounding set apart from declared capabilities, `no_new_privs`); `(no-sandbox)` opts out (OpenSSH's server, which must switch accounts).

**`steelman` follows BusyBox's PID 1 signals** (decided 2026-12-11).
- SIGTERM and Ctrl-Alt-Del reboot, SIGUSR2 powers off, SIGUSR1 halts, so the machine's `reboot`, `poweroff` and `halt` work. Before Phase 15, SIGTERM powered off.

**The `operating-system` form follows Guix, with Steel's limits** (decided 2026-12-11).
- Fields and the service model (service types, extensions, compose and extend, folded to root types) are Guix's.
- *Differences:* packages are referred to by name (`(file-append "cyhm-1.0.0" "/bin/cyhm")`), since recipes declare packages rather than binding package objects; records with many optional fields take options (`(user "cyhm")`) instead of Guix's keyword syntax; the system profile is one profile package for now.

**Builds and services run unprivileged by default** (decided 2026-12-10; builds done in Phase 14, services in Phase 15).
- *Builds:* the daemon runs as its own account (`ruix-daemon`), which is Guix's preferred mode. A root helper keeps only the job of creating per-user profile directories. Root itself changes the daemon's store only through the daemon.
- *Services:* run as their declared accounts with sandboxing. A service has to opt in to running as root.

**Generations are numbered by creation, and downgrades are refused** (decided 2026-12-11).
- *Guix:* numbered system generations; `reconfigure` and `deploy` refuse channel commits that are not descendants of the running ones.
- *ruix:* the same check, against the channel commits recorded in each generation's provenance. The machine usually has no channel repositories, so `ruix deploy` checks on the deploying machine.
- `delete-generations` also removes the deleted generations' boot entries and kernels from the boot partition.

**Services log through `steelman`, rotated by size** (decided 2026-12-11).
- *Guix:* Shepherd log files, rotated by `rottlog`/`log-rotation-service-type`.
- *NixOS:* the systemd journal.
- *Why:* plain files under `/var/log/ruix` that need no extra service; `steelman` rotates them itself. System messages (`/dev/log`, `/dev/kmsg`) are written by `steelman` too since Phase 28, to `/var/log/messages`; an unprivileged child parses them, never PID 1.

**Authenticated time by default** (decided 2026-12-22, replacing BusyBox's `ntpd`).
- *Guix:* `ntp-service-type` runs ntpd against pool.ntp.org, without authentication.
- *ruix:* ntpd-rs, as its own account with only `CAP_SYS_TIME`, asks NTS servers; servers without NTS must be named with `(plain-ntp-servers ...)`. NTS needs valid certificates, so a roughly right clock: `steelman` saves the time while the clock is synchronised and restores it at boot, forward only.
- *Cost:* the default servers are a short fixed list rather than a pool. The TLS key exchange is hybrid post-quantum only with servers that support it; what it protects is the time of day, which is not secret.

**Vulnerability matching is done by ruix, against NVD** (decided 2026-12-11).
- *Guix:* `guix lint -c cve` matches package names and versions against NVD's feeds.
- *ruix:* packages declare a CPE name (`security-identity`); NVD's API returns every CVE for the product, and ruix matches each CVE's versions and ranges itself. CVEs named by a vendored patch count as fixed. Known open ones live in `security/cve-baseline.txt`, so the weekly check fails only on new ones.

**Test suites run in the build** (decided 2026-12-11; Phase 19).
- *Guix:* every build system has a check phase, on by default; `#:tests? #f` turns it off.
- *ruix:* the same for new packages (`gnu-package` runs `make check` in the build), and turning tests off takes a written reason (`without-tests`), recorded in the build. The recorded bootstrap packages keep separate `<name>-check` derivations, since a test step would change their recorded outputs.

**glibc and dynamic linking for packages; pure Rust, statically linked, for ruix's own programs** (decided 2026-12-11; Phase 20).
- *Guix:* glibc, dynamic linking, each binary's library paths fixed to store paths (RUNPATH), checked at build time.
- *ruix:* the same for packages, so library fixes can be grafted and software written for glibc (including, later, desktop applications) works. Until Phase 20 everything was static against musl, which stays for the bootstrap. ruix's own programs and the maintainer's Rust services avoid C dependencies where they can and link their (CVE-checked) Rust crates statically. A linkage report says which store outputs are static and which load libraries at run time.
- Library paths are trimmed after installation to the directories a file actually loads from (as Nix's `patchelf --shrink-rpath`), so a C program's closure is itself and glibc, not the compiler.
- Over the long run, memory-safe libraries are the aim; no Rust C library is mature enough to replace glibc yet.

**Build systems call the language tools directly, offline** (Phase 21).
- *Guix:* one build system per language (cmake, meson, cargo, pyproject, go), each with a check phase; Python packages are built by calling the PEP 517 backend from a small script, and inputs are propagated through search paths.
- *ruix:* the same shape. Python wheels are built by the backend and unpacked by ruix's own helper (no pip); a package's run-time dependencies are recorded in a `.pth` file in its `site-packages`, so they enter its closure and its scripts find them without wrappers. Rust crates and Go modules are pinned file by file (`ruix import crates`, `ruix import go-modules`, the latter checking every file against `go.sum`) instead of Guix's one package per crate or module; Go reads them from a local module proxy directory, so Go checks them against `go.sum` again. Rust and Go programs are statically linked; C and C++ link against glibc. Interpreter lines are rewritten to store paths, as Guix's patch-shebangs phases do. Node's ecosystem is left out for now.
- Builds see their inputs' run-time closures (as in Guix and Nix), not only the inputs themselves. Package builds declare `RUIX_SANDBOX_ETC=1` for a minimal `/etc/passwd`, `/etc/group` and `/etc/hosts`; it is opt-in, rather than for every build as in Guix, so the recorded bootstrap's outputs cannot change. Builds still run as uid 0 in a user namespace, so test cases that take that for real root (changing ownership, setting groups) are skipped with a recorded reason, where Guix's unprivileged build users let them skip themselves.

**Services as containers, assembled by steelman itself** (Phase 22).
- *Guix:* `guix shell --container` and the least-authority wrappers (`least-authority-wrapper`, used by some Shepherd services) run a program in new namespaces with only its closure and declared mappings visible; resource limits come from the Shepherd's own options.
- *ruix:* a service declares `(container ...)` and `steelman` builds it without a helper program: its own mount, PID, IPC, UTS, cgroup and (unless it uses the machine's) network namespaces, a root holding only the closure `ruix system build` recorded plus declared paths, a cgroup v2 group with its memory, task and CPU limits, and a seccomp filter (close to Docker's default) that the service may relax call by call. The service runs as PID 2 under a small init, so `steelman`'s signals reach it as they would outside. There is no image format and no container runtime: the store is the image. Containers do not get virtual network interfaces; backends are reached through Unix sockets in directories the proxy may read, so most need no network at all.

**ruix's own reverse proxy and ACME client** (Phase 22).
- *Guix:* packages nginx and certbot (with an nginx service and a certbot service using HTTP-01 or hooks).
- *ruix:* two small Rust programs in the ruix repository, each in its own container: `ruix-proxy` (TLS 1.3, post-quantum hybrid key exchange required by default, Unix-socket backends, certificates reread from a directory) and `ruix-acme` (DNS-01 through Cloudflare's API, the only holder of the DNS token). Keeping the DNS credential out of the Internet-facing process is the point of the split. Certificates stay ECDSA until public CAs issue ML-DSA ones; the proxy speaks HTTP/1.1 only for now.

**A server kernel separate from the recorded bootstrap kernel** (Phase 22).
- R2.12's kernel (x86_64_defconfig with user namespaces) has recorded outputs, so it is not changed for new features; `linux-6.12.121-server` adds what servers need on top of its configuration (so far memory cgroups, for containers' memory limits). Phase 25 revisits kernels for real hardware.

**WebAssembly services through ruix's own runner** (Phase 23).
- *Guix:* packages Wasmtime and other runtimes as programs; there is no service type for WebAssembly components.
- *ruix:* `ruix-wasm`, a small runner embedding Wasmtime as a library, and `wasm-service-type`. Grants are exact: directories (read-only or writable), environment variables, secrets, the TCP addresses a component may connect to or listen on (Wasmtime's own command line can only allow all networking or none), name lookups and HTTP hosts, with memory and time limits per instance. HTTP components are served on a Unix socket for the reverse proxy, so they need no network, with a fresh instance per request. The runner runs inside a Phase 22 container (defence in depth).
- Components are built from source by ruix's own WebAssembly toolchain: LLVM with the WebAssembly target, clang and lld, wasi-libc, and rustc 1.98.1 rebuilt with the `wasm32-wasip2` standard library and `wasm-component-ld`, all from R4's pinned sources (no wasi-sdk binaries). R4's own LLVM and rustc stay as recorded.

**Firmware blobs are allowed** (decided 2026-12-11).
- *Guix:* only free software; firmware blobs are refused (the linux-libre kernel strips them; the separate nonguix channel provides them).
- *ruix:* firmware blobs are packaged (as binary sources, which `ruix seeds` and `ruix lint` report as such), so ruix runs on common hardware: Wi-Fi, GPUs, CPU microcode.

**CPU microcode is a field of the system, per generation** (decided 2026-12-25).
- *Guix:* no microcode (it is not free software); nonguix's `microcode-initrd` wraps the `initrd` procedure and puts microcode in front of each system's initrd.
- *NixOS:* `hardware.cpu.amd.updateMicrocode` and `hardware.cpu.intel.updateMicrocode` prepend it to the initrd.
- *ruix:* `(microcode (list ...))` names packages, and ruix writes the archive the kernel reads (an uncompressed cpio) itself, as a file of its own on the boot partition, named by its content. The initramfs stays one file shared by all generations, generations share equal microcode, and a rollback brings back the previous one. Files that are not microcode are refused, since the kernel would ignore them silently. Loading into a running system is left off, as in the kernel's defaults: features may change under running programs.
- The boot partition of new images grew from 64 to 256 MiB, as Intel's microcode is 19 MiB per version.

**Kernel modules: built in for servers, loadable for desktops** (decided 2026-12-11).
- Modules come only with the desktop kernel (`linux-6.12.121-desktop`, Phase 25), installed in its own output and loaded only from the read-only store (`/lib/modules` links there); the server kernel has every driver its machines use built in and installs none. Servers can turn module loading off after boot (`kernel-module-lock-service-type`, `kernel.modules_disabled`); desktops load modules on demand (`kernel-modules-service-type`: coldplug at boot, then kernel uevents). Modules are not signed for now: a signing key in the build would break bit-for-bit reproducibility (Guix does not sign them either).

**One image boots on BIOS and UEFI machines** (Phase 25, 2026-12-18).
- *Guix:* `grub-bootloader` or `grub-efi-bootloader`, one or the other; `grub-install` registers a UEFI boot entry.
- *ruix:* Syslinux stays the BIOS loader; naming GRUB in `syslinux-bootloader` adds GRUB's `BOOTX64.EFI` at the removable-media path on the same FAT partition, typed as an EFI system partition in the MBR. ruix writes GRUB's `grub.cfg` from `syslinux.cfg` whenever it changes the boot menu, so both loaders list the same generations and default. No firmware boot entry is written, so installing is the same on either firmware. Secure Boot is not supported yet.

**A substitute server is a published directory over HTTP** (Phase 25, 2026-12-18).
- *Guix:* `guix publish` signs store items on request and serves them over HTTP.
- *ruix:* `substitute-server-service-type` runs `ruix publish --all` every few minutes into a directory with the layout GitHub releases have, and `ruix serve` (a read-only static file server; ruix's BusyBox has no `httpd`) serves it. Clients trust it by its post-quantum public key in `ruix-daemon-configuration`, as they trust the GitHub releases; HTTP needs no TLS because every output is accepted only with a trusted signature and its content hash.

**No hypervisor layer** (decided 2026-12-11).
- The homelab runs its services directly on one or a few ruix machines, isolated as ruix service containers behind a reverse proxy, instead of virtual machines under Proxmox.

**The firewall is part of the operating-system and fails closed** (Phase 24, 2026-12-17).
- *Guix:* `nftables-service-type` loads a ruleset file the user writes (a default one allows SSH), as a Shepherd service.
- *ruix:* `firewall-service-type` generates the nftables ruleset from declared rules, and other service types add their own (WireGuard opens its ports). It is loaded at activation, before any service starts. If it fails to load, a fallback ruleset is loaded instead, allowing only loopback and replies.

**WireGuard peers are declared, with Rosenpass for post-quantum keys** (Phase 24, 2026-12-17; `docs/mesh-review.md`).
- *Guix:* `wireguard-service-type` declares peers too, but with classical keys only.
- *ruix:* a peer with a `rosenpass-peer` gets its WireGuard preshared key from Rosenpass. Until the first exchange the preshared key is random, so the tunnel carries nothing without the post-quantum key. There is no coordination server: each machine's operating-system lists its own peers, delivered like the rest of its configuration (signed channel, `ruix deploy`). None that were reviewed (innernet, Headscale, NetBird, Nebula) supports a post-quantum exchange.

**Every WireGuard peer must have a post-quantum preshared key** (Phase 25, 2026-12-18).
- *Guix:* a peer's `preshared-key` is optional.
- *ruix:* a `wireguard-interface` is refused at evaluation if a peer has neither Rosenpass (`rosenpass-peer`) nor a static preshared key (`preshared-key`, a secret). Devices that cannot run Rosenpass, such as phones, use a static key, made with `ruix wireguard peer`, which also writes the device's configuration and a QR code for it.

**Several interfaces are one networking service** (Phase 25, 2026-12-18).
- *Guix:* `static-networking-service-type` declares addresses, links (VLANs, bridges) and routes; DHCP is a separate service type.
- *ruix:* `networking-service-type` declares interfaces (named by MAC address), VLANs, bridges, static addresses and routes, and which interfaces use DHCP, each of those getting its own client service. It also turns on forwarding for routers.

**Dynamic DNS and endpoint re-resolution are ruix's own commands** (Phase 25b, 2026-12-19).
- *Guix:* no dynamic DNS service; WireGuard endpoints are looked up once, when the interface comes up (wireguard-tools' `reresolve-dns.sh` is not used).
- *ruix:* `dynamic-dns-service-type` runs `ruix ddns` (deSEC, Cloudflare, dyndns2), with ruix's post-quantum-preferring TLS and no extra client package (no ddclient or inadyn, which bring Perl or their own TLS stacks). An interface with peers named by host name runs `ruix wireguard watch`, which re-resolves a peer only while it has no recent handshake (as `reresolve-dns.sh` does) and also restarts Rosenpass, which resolves its peers once at start. Such interfaces come up without those endpoints rather than failing while DNS is not ready.

**The desktop has no logind and no udev daemon** (Phase 27, 2026-12-19).
- *Guix:* GNOME and other desktops run elogind (logind without systemd) for seats and eudev for devices; login managers are GDM or SDDM.
- *ruix:* seatd hands the display and input devices to the session (libseat), libudev-zero answers libinput's and Mesa's udev questions from `/sys` and `/dev` without a daemon, and greetd with its text greeter logs people in through PAM. Fewer and smaller privileged parts; devices plugged in during a session need a uevent broadcaster, which comes later.

**Rust programs that load glibc libraries link against glibc** (Phase 27, 2026-12-19; revised 2026-12-20).
- *Guix:* every Rust program is built for the glibc target.
- *ruix:* Rust programs stay static against musl, except those that load glibc libraries (niri loads Mesa's), built with `(link-against-glibc)` by a second rustc and cargo that run on glibc (`rustc-1.98.1-gnu`, against the desktop's LLVM 23). A glibc standard library under the musl compiler (Xargo-style, the first approach) left build scripts and proc macros musl, and a musl build script cannot load the glibc libclang that bindgen needs.

**Set-user-ID programs live on a tmpfs of their own** (Phase 27, 2026-12-20).
- *Guix:* `privileged-programs` copies programs set-user-ID to `/run/privileged/bin` at activation.
- *ruix:* the same place and service (`privileged-program-service-type`), but `/run` is mounted nosuid, so `steelman` mounts `/run/privileged` as a separate tmpfs that allows set-user-ID files (still nodev). The programs are `passwd` from shadow-rs and `su` from sudo-rs (Phase 28), each built alone.

**Device files get their groups from the module loader** (Phase 27, 2026-12-20).
- *Guix:* udev rules give sound cards to the audio group (and logind grants the session's seat).
- *ruix:* with no udev, `kernel-modules-service-type`'s uevent handler, which already loads modules for new devices, also applies `(device-group "snd" "audio")`: the device files under `/dev/snd` go to the group audio, at boot and when added.

**Networking is ruix's own program** (Phase 28, 2026-12-22).
- *Guix:* `static-networking` through Guile's netlink library, and ISC's dhclient or dhcpcd for DHCP.
- *ruix:* `ruix-net` (Rust, `crates/net`) sets links, addresses and routes over netlink and takes DHCP leases, as sandboxed services outside PID 1. The service types only write its configuration file.
- *Why:* no shell scripts between the declaration and the kernel, a DHCP client that parses hostile messages in memory-safe code, and one small program instead of three.

**No BusyBox on installed systems** (Phase 28, 2026-12-22).
- *Guix:* GNU coreutils and friends in every profile.
- *ruix:* `base-profile` has uutils' Rust commands, and C programs only where those fall short (dash, gawk, tar, gzip, util-linux, iproute2). The initramfs keeps BusyBox. `ruix-devices` loads kernel modules and handles uevents instead of kmod and udev.

## Direction

**Rust first, C by exception** (the maintainer's long-term aim, recorded 2026-12-22).
- *Guix and NixOS:* GNU and other C programs by default.
- *ruix:* aims at a system written entirely in Rust, over the long term. A Rust project is preferred even when its C equivalent has the longer track record. C stays where no Rust project works well enough, or where a failure would defeat rollback itself.
- *Why:* memory safety for everything that runs privileged or reads the network. Frequent updates and easy rollback make younger projects affordable.
- *Cost:* more breakage and incomplete compatibility with GNU options. The exceptions are tracked in [the catalog of packages not written in Rust](https://github.com/callam-graham/ruix/blob/main/docs/non-rust-packages.md).

**ruix as an orchestrator of WebAssembly services** (the maintainer's long-term aim, recorded 2026-12-11).
For maximum security, ruix should grow into a system that runs as many
services as possible as WebAssembly components: each one a memory-safe
sandbox that can reach only the files, sockets and secrets its declaration
grants, inside a ruix service container (defence in depth), run by a
WebAssembly runtime written in Rust (Wasmtime). It stays optional: native
services, containers and WebAssembly components are declared the same way
and mix freely in one system. It favours services written for it (mostly
the maintainer's own, in Rust), so packaged software keeps running natively.
Apps written for ruix use a component where the work fits WASI and run
natively in a container where it does not (devices, threads, C
libraries, long-lived connections); they are not forced into WebAssembly,
and parts can move to it as WASI grows (decided 2026-12-12; the manual's
"Building apps for ruix").
