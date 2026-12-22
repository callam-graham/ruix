# Packages not written in Rust

ruix's long-term aim is a system written entirely in Rust. This catalog
lists every package on a running ruix system that is not, what could
replace it, and when. Update it in the same change that adds, replaces or
removes a package.

**Scope.** The run-time closures of the seven example systems
(`scheme/systems/`), taken on 2026-12-22 from the references in the
published substitutes, then the packages no example system uses. Programs
used only to build packages (GCC, Perl, Python, Meson and so on) and the
bootstrap chain are out of scope.

**Status**

| Status | Meaning |
|---|---|
| **28** | replaced in Phase 28 |
| **next** | a usable Rust replacement exists, or ruix can write a small one; not scheduled |
| **watch** | a Rust project exists but is not ready, or would need substantial work around it |
| **none** | no realistic Rust replacement known |
| **data** | not a program (fonts, tables, firmware) |

Versions of the Rust projects were read from their GitHub releases on
2026-12-22. A named candidate has not been tested in ruix unless it says so.

## Every system

| Package | Language | Used for | Rust candidate | Status |
|---|---|---|---|---|
| linux 6.12.121 (three configurations) | C | the kernel | none; Linux itself accepts Rust drivers | none |
| busybox 1.38.0, -ntpd, -passwd | C | shell, commands, network setup, DHCP, NTP, logging, module loading, `passwd` | see [BusyBox](#busybox-by-role) | 28 |
| musl 1.2.6 | C | C library of static programs and of OpenSSH | relibc (Redox's; Linux is not its main target) | watch |
| openssh 10.6p2 | C | remote login, `ruix deploy` | russh 0.66 is a library with post-quantum key exchange and host keys; a server would have to be written on it | watch |
| openssl 3.5.10 | C | OpenSSH's cryptography | goes with OpenSSH | watch |
| setgroups-shim | C (ruix's own, one file) | preloaded into `sshd`: makes `setgroups` do nothing. Written for demonstrations in user namespaces; it weakens `sshd` on real systems | none needed: removed | 28 |
| e2fsprogs 1.47.4 | C | making and checking ext4 | none mature enough to write a root file system | none |
| mtools 4.0.50 | C | writing the FAT boot partition | the `fatfs` crate, inside `ruix image` | next |
| syslinux 6.03 | C, assembly | BIOS boot | the `bootloader` crate boots Rust kernels, not Linux; ends with BIOS support | none |

## Routers, VPN and build hosts

| Package | Language | Used for | Rust candidate | Status |
|---|---|---|---|---|
| glibc 2.44 | C | C library of dynamic programs | none (relibc is not ABI-compatible) | none |
| nftables 1.1.7, libnftnl, libmnl | C | the firewall | ruix can send its rules over netlink itself (the `nftables` crate only runs `nft`) | next |
| wireguard-tools | C | configuring WireGuard | ruix can use netlink itself, as Defguard's wireguard-rs 0.12 does | next |
| dnsmasq 2.93 | C | DHCP and DNS for the LAN | hickory-dns 0.26 for DNS; a DHCP server from ruix's own DHCP code (Phase 28 step 4) | next |
| unbound 1.26.3, expat | C | resolving with DNSSEC | hickory-dns 0.26's recursor; it had a DNSSEC validation bypass in 2026 | watch |
| bubblewrap 0.13.1 | C | the build sandbox | `steelman`'s own sandbox and container code | next |
| grub 2.14 | C | UEFI boot | a small UEFI loader in Rust, or the kernel's EFI stub with no loader | watch |

## The desktop

| Package | Language | Used for | Rust candidate | Status |
|---|---|---|---|---|
| foot 1.29, fcft, tllist | C | terminal | Alacritty 0.17 (needs OpenGL; works with software Mesa) | next |
| fuzzel 1.15 | C | launcher | walker 2.17 (needs GTK 4), anyrun (in maintenance mode) | watch |
| dbus 1.16 | C | system and session buses | busd 0.9; its README says alpha, not ready for production | watch |
| seatd 0.9 | C | hands display and input devices to the session | a small daemon speaking libseat's protocol | next |
| linux-pam 1.7, libxcrypt | C | checking passwords | none (greetd and sudo-rs both call C's PAM) | none |
| pipewire 1.6, wireplumber 0.5, Lua, alsa-lib | C | sound, screen capture | none | none |
| mesa 26.3 | C, C++, some Rust | OpenGL and Vulkan | none | none |
| llvm 23.1, spirv-tools | C++ | Mesa's shader compilers | goes when Mesa's drivers do without | none |
| elfutils | C | Mesa's reading of ELF | the `object` crate, inside Mesa only | none |
| libdrm, libdisplay-info, libepoxy | C | display access | Smithay has Rust bindings, which still load these | watch |
| wayland 1.26 | C | libwayland; Mesa needs it | `wayland-rs` has a pure Rust backend; Mesa cannot use it | watch |
| libinput 1.33, libevdev, mtdev | C | input devices | none | none |
| libudev-zero 1.0 | C | device lookup for libinput and Mesa | a libudev written in Rust with hotplug events, which ruix lacks today | next |
| libxkbcommon 1.13 | C | keyboard layouts | none adopted by Smithay | watch |
| pixman, cairo, pango, glib, fribidi | C | 2D drawing and text layout for niri, foot and fuzzel | none compatible; niri uses pango and cairo directly | none |
| freetype | C | reading fonts | Google's Fontations | watch |
| harfbuzz | C++ | shaping text | HarfRust 0.16 | watch |
| fontconfig | C | finding fonts | none compatible | watch |
| libpng, libffi, expat, pcre2 | C | libraries of the above | go with their users | watch |
| zlib 1.4 | C | compression library | zlib-rs 0.6, which builds as a C library | next |
| openssl 3.5.10-gnu | C | Xwayland's SHA-1, Unbound's cryptography | goes with those two | watch |
| Xwayland 26.1, xkbcomp and 16 X11 libraries | C | X programs | none; goes when no X program is needed | none |
| DejaVu fonts, Adwaita cursors, xkeyboard-config, glibc locales | – | fonts, cursors, tables | – | data |
| linux-firmware | – | device firmware (blobs) | – | data |

Other systems also hold ca-certificates (data) and the `core-profile`,
`desktop-profile` and `image-tools-profile` packages, which are only links.

The X11 libraries are libX11, libXau, libXext, libXfont2, libXxf86vm,
libfontenc, libxcb, libxcvt, libxkbfile, libxshmfence, xcb-util, -cursor,
-image and -renderutil, and the headers xorgproto and xtrans (with
xcb-proto, XML).

**Build tools that should not be there.** The desktop's closure also holds
GCC (three builds, with gmp, mpfr and mpc), binutils, Python, GNU coreutils, sed, bash 2.05b, gperf and
pkgconf, with their libraries. Nothing runs them: they are left-over
references in package outputs. GCC is named by niri, greetd, Mesa, LLVM,
SPIRV-Tools, elfutils, gperf and xwayland-satellite (some need its
libstdc++ or libgcc_s, which should be an output of their own); Python by
scripts and `.pc` files of GLib, LLVM, libinput and the X11 libraries.
Phase 28 step 1 removes them.

## C inside Rust packages

These programs are Rust, with C libraries among the crates in their lock
files. A lock file also lists optional crates, so step 1 confirms which are
compiled in.

| Package | C code | Rust candidate | Status |
|---|---|---|---|
| ruix (and `steelman`) | aws-lc (TLS, ML-DSA, ML-KEM), SQLite, zstd, xz | RustCrypto's `ml-dsa` and `ml-kem` (not audited), Limbo/Turso for SQLite, `ruzstd` (mainly decompression) | watch |
| ruix-web, ruix-wasm, cyhm | aws-lc or ring | as above | watch |
| rosenpass 0.2.3 | liboqs, libsodium | `libcrux`, which its repository already refers to | watch |
| selah | aws-lc or ring, zstd, lz4 | as above; `lz4_flex` | watch |
| surrealdb | aws-lc, ring, jemalloc, mimalloc, zstd, lz4 | as above | watch |
| greetd | PAM | see linux-pam | none |
| niri, xwayland-satellite | bindings to the desktop libraries above | see each library | watch |

## Packaged, but in no example system

| Package | Language | Rust candidate | Status |
|---|---|---|---|
| kmod 34.4 (used while building kernels) | C | ruix's own module loader (Phase 28 step 5) for running systems | 28 |
| sqlite 3.55 | C | Turso/Limbo | watch |
| bzip2 1.0.8, xz 5.8.5 | C | libbzip2-rs 0.2, which builds as a C library; none complete for xz | next, watch |
| json-c 0.19 | C | none needed (a worked example) | none |
| age 1.4 | Go | rage | next |
| pebble 2.10 (ACME test server) | Go | none; tests only | none |
| python-idna, hello, time | Python, C | none needed (worked examples) | none |
| selah's web interface | a prebuilt file from its release | built in selah's own repository | watch |

## BusyBox by role

| Role | Rust replacement in Phase 28 | If it falls short |
|---|---|---|
| ls, cp, mv, cat, sort, date and the rest of coreutils | uutils coreutils 0.13 | – |
| find, xargs | uutils findutils 0.11 | – |
| diff, cmp | uutils diffutils 0.6 | – |
| grep | uutils grep 0.2 | GNU grep |
| sed | uutils sed 0.3 | GNU sed |
| awk | uutils awk (no numbered release yet) | onetrue-awk (C) |
| tar, gzip | uutils tar (no numbered release yet) | GNU tar and gzip |
| ps, top, free, kill | uutils procps (0.0.1); procs 0.14 and bottom 0.15 for people | procps-ng (C) |
| mount, umount, dmesg, lsblk | uutils util-linux (0.0.1) | util-linux (C) |
| vi | Microsoft Edit 2.0 or Helix (last release July 2025) | – |
| less | to be chosen in step 1 | less (C) |
| `/bin/sh` | brush 0.5, once it passes ruix's trial | **dash (C) until then** |
| login shell | Nushell 0.118, chosen per user | the POSIX shell stays the default |
| ntpd | ntpd-rs 1.9 (2.0 is in beta) | – |
| syslogd, klogd | `steelman` | – |
| ip, udhcpc | ruix's own network service | iproute2 (C) for people to use |
| modprobe, uevent | ruix's own module loader | kmod (C) |
| passwd | shadow-rs 0.6, only `passwd` | the passwd-only BusyBox |
| su | sudo-rs 0.2.16 | – |
| the initramfs | stays BusyBox for now | – |
