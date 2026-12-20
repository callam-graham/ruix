# The graphical desktop

ruix's desktop (Phase 27) is the [niri](https://github.com/niri-wm/niri)
Wayland compositor, started by greetd after a text login, on the desktop
kernel (`hardware.md`). Everything is built from source against glibc:

| Part | Packages | Library |
|---|---|---|
| Graphics | Wayland and its protocols, libdrm, Mesa (AMD's radeonsi, virgl and softpipe), libinput, libevdev, mtdev, libudev-zero, seatd, libdisplay-info, pixman, libxkbcommon with xkeyboard-config | `scheme/lib/graphics.scm` |
| Text | FreeType, HarfBuzz, Fontconfig, GLib, cairo, FriBidi, Pango, the DejaVu fonts | `scheme/lib/text.scm` |
| Session | niri, foot (terminal), fuzzel (launcher), greetd with agreety, Linux-PAM, libxcrypt | `scheme/lib/session.scm` |

`scheme/systems/desktop.scm` is a complete example, and
`scheme/chains/desktop.scm` builds the stack (CI stage `desktop`).

Not there yet: Intel graphics (iris) and llvmpipe, which need LLVM;
PipeWire (sound and screen sharing); Xwayland for X11 programs; a cursor
theme (niri draws its built-in cursor); Compose tables (dead keys do not
compose); and devices plugged in after the session starts (libudev-zero
needs a uevent broadcaster for that).

## A desktop system

```scheme
(import "../lib/linux-desktop.scm")
(import "../lib/session.scm")
(import "../lib/services/desktop.scm")

(operating-system
  (host-name "desktop")
  (kernel "linux-6.12.121-desktop")
  (packages (list "desktop-profile"))
  (definitions linux-desktop session ...)
  (groups (list (user-group "users" 100)))
  (users (list (user-account "alice" 1000 "users" "/home/alice"
                             (shell "/ruix/current/profile/bin/sh")
                             (supplementary-groups "seat")
                             (password "$6$..."))))
  (services
   (list (service seatd-service-type)
         (service greetd-service-type (greetd-configuration (greetd-users "alice")))
         ...)))
```

- `desktop-profile` is the system profile: the core programs, niri,
  foot, fuzzel and the fonts.
- `seatd-service-type` runs seatd, which opens the display and input
  devices for the session (there is no logind). People who log in need
  the `seat` group.
- `greetd-service-type` runs greetd on the first virtual terminal. Its
  greeter, agreety, asks for a name and password (PAM's `pam_unix`;
  see Passwords in [Operating systems and services](systems.md)) and starts
  the session as that person.

`greetd-configuration` takes:

| Option | Meaning |
|---|---|
| `(greetd-users "alice" ...)` | who gets a runtime directory, `/run/user/<name>` (`XDG_RUNTIME_DIR`), made at boot |
| `(niri-config "text")` | niri's configuration, as `/etc/niri/config.kdl`; without it, niri writes its default to `~/.config/niri/config.kdl` on first start |
| `(greetd-session "command")` | another session command instead of niri |
| `(greetd-vt 2)` | another virtual terminal |
| `(niri-software-rendering)` | let niri render with Mesa's software renderer, for virtual machines whose GPU has no 3D acceleration (niri refuses it otherwise; a ruix patch) |

The session script, `/etc/greetd/session`, sets `XDG_RUNTIME_DIR`,
`XDG_SESSION_TYPE=wayland`, `LIBSEAT_BACKEND=seatd`, `LANG` (`C.UTF-8`
unless set; `LOCPATH` names `glibc-locales-2.44`, which has `C.UTF-8` and
`en_US.UTF-8`) and `PATH` (the system profile first) and runs the
command. Its errors, and niri's log, go to
`/run/user/<name>/session.log`.

Passwords are set by root (`passwd alice`): BusyBox's `passwd` is not
setuid in the store, so people cannot change their own yet. A password
changed that way is kept across deployments and reboots.

To try the desktop in QEMU without a 3D-capable host, give the machine
`-vga none -device virtio-gpu-pci -device virtio-keyboard-pci` and the
system `(niri-software-rendering)`; `bootstrap/test-qemu-desktop.sh` does
this (its record and screenshot are in `docs/phase27-records/`).

niri's default configuration opens Alacritty with Mod+T; ruix has foot
instead:

```kdl
binds {
    Mod+T { spawn "foot"; }
    Mod+D { spawn "fuzzel"; }
}
```

## Rust programs against glibc

niri loads Mesa's EGL and GBM libraries, so it cannot be a static musl
program like ruix's other Rust packages. `(link-against-glibc)` in
`cargo-package` builds a program for `x86_64-unknown-linux-gnu` with
rustc and cargo running on glibc (`rustc-1.98.1-gnu`,
`scheme/lib/rust-glibc.scm`, which the recipe's file imports: built by
x.py from R4's rustc against `llvm-23.1.8`, CI stage `desktop-rust`),
linked dynamically against glibc by the glibc GCC. Build scripts and
procedural macros are glibc programs too: with `llvm-23.1.8` among
`build-inputs`, bindgen finds libclang (`LIBCLANG_PATH`) and glibc's and
the inputs' headers (`BINDGEN_EXTRA_CLANG_ARGS`). With pkgconf among
`build-inputs`, crates find their C libraries through pkg-config, and
`ruix linkage` reports the program as dynamic.

LLVM 23 with Clang, SPIRV-Tools and the SPIR-V translator are in
`scheme/lib/llvm.scm` (CI stage `desktop-llvm`).
