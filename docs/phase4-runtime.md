# Phase 4 activation and supervisor control

## Activation

`ruix-activator::activate` applies a validated manifest under an alternate root. It stages `/etc/passwd`, `/etc/group`, static file contents, and declared `Link` actions in a sibling directory, installs the staged `/etc`, then calls the retained-generation selector. A link target must be below `/etc/`; its source is interpreted below the selected profile, so the installed symlink follows future atomic profile selections. If preparation or selection fails, the selected profile remains (or is restored to) the previous generation and the returned error names the failed step. This staging protects the selected generation; arbitrary activation side effects are not a universal transaction.

The current account IR has a name, UID, GID, home, and shell per account and no separate group records. Activation writes one passwd entry per account and one group entry per distinct GID. A group's name is the first account name in sorted manifest order with that GID. Password fields are locked (`x`); no secrets are placed in the manifest.

## Control socket

`ruix-supervisor::serve_control(path, supervisor)` serves one newline-terminated command per Unix stream connection:

- `status` returns one line per service with its state, restart count, and last failure.
- `start <name>` starts a service when its prerequisites are running.
- `stop <name>` stops it when no running service depends on it.

Malformed commands and engine errors return `error: <message>`. The socket is created with mode `0600`, owned by the server's effective user. `ruix-supervisor::control` is the synchronous client; `ruix ctl [--socket PATH] ...` exposes it in the CLI. `ruix-init` serves this socket on a dedicated thread while its main thread polls signals and reaps managed service children. SIGINT is ignored; SIGTERM initiates reverse-order shutdown. Arbitrary adopted grandchildren are not yet reaped by the PID 1 loop.

## Service process ownership

`CommandSpawner` starts each service in a new process group (the child PID is
the process group ID). Children inherit that group, and stop, shutdown, or a
startup failure sends `SIGKILL` to the group before waiting for the direct
child. This provides bounded cleanup for ordinary descendant processes without
requiring cgroup delegation. It does not constrain a service that can move
itself into another process group/session; production privilege separation and
cgroup enforcement remain future work. Injectable spawners own equivalent
cleanup behavior.
