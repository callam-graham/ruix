# Shells and commands

`base-profile` (`scheme/lib/userland.scm`) is the system profile of
installed systems. Its commands are Rust programs where a good one exists:

| Commands | From |
|---|---|
| `ls`, `cp`, `cat`, `sort`, `date` and the rest of coreutils | uutils coreutils |
| `find`, `xargs`, `diff`, `cmp`, `grep`, `sed` | uutils findutils, diffutils, grep and sed |
| `procs` (processes; `procs --watch` instead of `top`) | procs |
| `edit` (a text editor with menus) | Microsoft Edit |
| `more` | uutils coreutils |
| `ruix-net show` | ruix |
| `sh` | dash (C) |
| `awk`, `tar`, `gzip` | GNU gawk, tar and gzip (C) |
| `mount`, `umount`, `lsblk`, `blkid`, `findmnt`, `fdisk`, `swapon`, `dmesg`, `logger`, `lscpu`, `nsenter` and others | util-linux (C) |
| `ip`, `bridge` | iproute2 (C) |

`edit` cannot search or replace: it needs the ICU library for that, which
its static build cannot load. Use `grep` and `sed`, or an editor from a
[profile](profiles.md) of your own.

Every one is statically linked. [Packages not written in
Rust](reference/non-rust-packages.md) says what could replace the C ones.

There is no `ps`, `top`, `vi`, `less` or `ping`. BusyBox has them, and
`system-profile` makes a profile that includes it, for rescues:

```scheme
(import "channel:ruix/scheme/lib/userland.scm")
(define rescue-profile
  (system-profile "rescue-profile"
                  (cons (list "bin/busybox" "busybox" "bin/busybox") base-profile-links)
                  base-profile-packages))
```

Name it in the system's `packages` and in `openssh-configuration`, and add
it to the definitions. Programs of your own come from
[profiles](profiles.md).

## `/bin/sh`

`/bin/sh` runs scripts, and the commands of `ruix deploy`. It is dash, a
small POSIX shell in C. brush, a POSIX and bash shell in Rust, is packaged
beside it (`brush-0.5.0`) for people to try, and will replace dash once it
can. Version 0.5 cannot: it does not run signal traps, its `kill` sends
SIGKILL when no signal is named, so programs get no chance to stop cleanly,
and `wait` does not return a background command's status. The script
`bootstrap/test-posix-shell.sh` compares the two and is run again for each
brush release.

## Nushell

A person can have Nushell as their login shell:

```scheme
(user-account "alice" 1000 "users" "/home/alice"
              (shell (file-append "nushell-0.118.0" "/bin/nu")))
```

It is not a POSIX shell, so `/bin/sh` stays as it is and scripts are not
affected. Keep `/bin/sh` for root and for every account `ruix deploy` logs in
as: it sends POSIX commands.
