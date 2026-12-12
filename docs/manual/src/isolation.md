# Service isolation: sandboxes, containers and WebAssembly

ruix confines every service, and lets you choose how tightly. There are
three layers, each adding to the one before:

| Layer | Declared with | What the service can reach |
|---|---|---|
| **Sandbox** (every service unless `(no-sandbox)`) | `steelman-service` | the whole file system, read-only except its writable paths; a private `/tmp`; only its kept capabilities; no privilege gain |
| **Container** | `(container ...)` | only its own store closure and declared paths; its own PIDs, host name and (by default) no network; cgroup limits; a system call filter |
| **WebAssembly component** | `wasm-service-type` | only what it is granted, one directory, variable, address or host at a time; memory and time limits per instance; and the container around the runner |

This chapter explains how containers and WebAssembly services work, and
walks through writing, packaging and deploying a component. The options
themselves are listed in [Operating systems and services](systems.md).

## How a container is built

`steelman` (ruix's PID 1) builds each container itself, without a
container runtime or images: the store is the image.

1. **The closure.** `ruix system build` records, for each container, the
   run-time closure of the store paths its service names (its command,
   environment, actions). Only those store paths will be visible.
2. **The cgroup.** `steelman` creates `/sys/fs/cgroup/services/<name>`
   and writes the declared limits (`memory.max`, `pids.max`,
   `cpu.weight`); the service's processes all live in it.
3. **The namespaces.** The new process gets its own mount, PID, IPC, UTS
   (host name: the service's name) and cgroup namespaces, and its own
   network namespace with only a loopback interface unless
   `(host-network)`.
4. **The root.** A fresh tmpfs becomes the root, holding: the closure's
   store paths; the declared readable, writable and secret paths (bound
   from the machine); a minimal `/dev`; a new `/proc`; a private `/tmp`;
   an `/etc` with only `passwd`, `group` and `hosts` (and the resolver
   configuration with the machine's network); and the musl loader, for
   the bootstrap's BusyBox and OpenSSH. Everything is read-only and
   `nosuid` except the writable paths and `/tmp`. The machine's own root
   is detached: nothing else of it is reachable.
5. **The process tree.** A small init of `steelman`'s becomes PID 1 of the
   container and starts the service as PID 2 (a PID 1 would ignore
   `steelman`'s SIGTERM). When the service exits, the init exits with its
   status and the kernel ends anything left in the container.
6. **The service.** It switches to its account, keeps only its declared
   capabilities, sets `no_new_privs`, and installs the system call filter,
   which refuses calls that change the kernel or the machine, mount file
   systems, create namespaces, trace other processes, or use large kernel
   interfaces services rarely need (BPF, perf, keyrings, `io_uring`).

Containers have no virtual network interfaces. A web service is reached
through a Unix socket in a directory another service may read, so most
backends need no network at all; the reverse proxy is the one container
facing the network.

## How a WebAssembly service runs

A WebAssembly component is a program compiled for a sandboxed virtual
machine: it cannot make system calls at all, only call the interfaces
(WASI) its host gives it. `ruix-wasm`, ruix's runner, embeds Wasmtime and
gives each component only the interfaces and resources its service
declares.

A request to a WebAssembly HTTP service travels like this:

```text
client ──TLS 1.3, X25519MLKEM768──▶ ruix-proxy            (container, the machine's network)
                                      │  Unix socket /run/hello/http.sock
                                      ▼
                                    ruix-wasm serve       (container, no network, account "hello")
                                      │  a fresh instance per request
                                      ▼
                                    hello_http.wasm       (sees only its grants)
```

- **Instances.** For an HTTP component (the `wasi:http/proxy` world),
  `ruix-wasm` compiles the component once at start (with Cranelift), then
  creates a new instance for every request, so no state leaks between
  requests. Keep state in a granted directory. A command component
  (`wasi:cli/command`) runs once, as a one-shot service.
- **Grants.** The instance sees:
  - the directories granted to it, at the paths it is told (for example
    `/var/lib/hello` on the machine as `/data`), read-only or writable;
  - its secrets, read-only at `/secrets`;
  - its environment variables;
  - the TCP addresses it may connect to or listen on (TCP is off
    otherwise; UDP always), DNS lookups if granted, and the hosts it may
    send HTTP requests to.

  Anything else fails inside the component as an error (a file "not
  found", a connection "permission denied", an HTTP request "denied"),
  and the runner logs the refused address or host.
- **Limits.** Each instance has a memory limit (`(wasm-memory-mib n)`,
  128 MiB by default) and a time limit (`(wasm-timeout-seconds n)`, 30
  seconds per request). An instance over a limit is stopped and its
  request answered with 500; the next request gets a fresh instance. The
  container adds a limit for the whole service (`(wasm-container-memory-mib
  n)`, 512 MiB) and its task limit.
- **Two walls.** The runner itself is an ordinary service in a container:
  its own account, no capabilities, the system call filter, only its
  closure (the runner and the component) and the granted paths. A flaw in
  the WebAssembly sandbox would still leave an attacker in that container.

## Writing a component

Components are usually written in Rust, for the `wasm32-wasip2` target.
An HTTP handler needs only the `wasi` crate (the WASI 0.2 bindings):

```toml
# Cargo.toml
[package]
name = "hello"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
wasi = "0.14"
```

```rust
// src/lib.rs
use wasi::exports::http::incoming_handler::Guest;
use wasi::http::types::{Fields, IncomingRequest, OutgoingBody, OutgoingResponse, ResponseOutparam};

struct Component;
wasi::http::proxy::export!(Component);

impl Guest for Component {
    fn handle(request: IncomingRequest, out: ResponseOutparam) {
        let text = format!("hello from {}", request.path_with_query().unwrap_or_default());
        let response = OutgoingResponse::new(Fields::new());
        let body = response.body().unwrap();
        ResponseOutparam::set(out, Ok(response));
        let stream = body.write().unwrap();
        stream.blocking_write_and_flush(text.as_bytes()).unwrap();
        drop(stream);
        OutgoingBody::finish(body, None).unwrap();
    }
}
```

Inside the handler the standard library works as usual for what is
granted: `std::fs` on granted directories, `std::env::var`, and
`std::net::TcpStream` to granted addresses. Try it on your own machine
with `rustup target add wasm32-wasip2`, `cargo build --release --target
wasm32-wasip2` and `ruix-wasm serve target/wasm32-wasip2/release/hello.wasm
--listen 127.0.0.1:8080 --env NAME=value`. `crates/wasm/tests/components/`
in the ruix repository has two complete examples.

## Packaging it

ruix builds components from source with its own WebAssembly toolchain
(LLVM with the WebAssembly target, clang and lld, wasi-libc, and rustc
with the `wasm32-wasip2` standard library, all built from the
bootstrap's pinned sources). Pin the crates and write the recipe:

```console
$ ruix import crates Cargo.lock --name hello-crates > scheme/lib/hello-crates.scm
$ ruix lint --cve --cargo-lock Cargo.lock
```

```scheme
(import "channel:ruix/scheme/lib/wasm-build-system.scm")
(import "hello-crates.scm")

(define hello
  (wasm-component-package "hello-0.1.0" "hello-0.1.0.tar.gz" "<sha256>"
                          (list "<url of the source archive>")
                          hello-crates))
```

The component lands in `lib/wasm/hello.wasm` of the package's output, and
the crate's tests run in the build under `ruix-wasm`.
`scheme/packages/hello-http.scm` is the worked example.

## Deploying it

Add the runner, the package and the service to the system, and route a
host name to it:

```scheme
(import "channel:ruix/scheme/lib/ruix-wasm.scm")
(import "channel:ruix/scheme/lib/services/wasm.scm")

(definitions linux-server image-tools ruix-web ruix-wasm hello)

(service wasm-service-type
         (wasm-service-configuration "hello" 980
           (file-append "hello-0.1.0" "/lib/wasm/hello.wasm")
           (wasm-environment (list (list "NAME" "value")))
           (wasm-directories (list "/var/lib/hello" "/data"))))
(service reverse-proxy-service-type
         (reverse-proxy-configuration
          (list (proxy-route "hello.example.org" (unix-backend "/run/hello" "http.sock")))))
```

Then build and deploy as usual (`ruix system build`, `ruix deploy`). Use
the server kernel (`linux-6.12.121-server`) for containers' memory limits.

## Troubleshooting

- `ruix ctl status` on the machine shows whether the service runs, and
  why it does not (a missing secret, for example).
- The runner's output is in `/var/log/ruix/<name>.log`: refused
  addresses and HTTP hosts (`refused TcpConnect on 10.0.0.1:5432 (not
  granted)`), and traps with the component's backtrace (a memory or time
  limit, or a panic).
- An HTTP response of 500 with nothing else means the instance trapped;
  502 from the proxy means the runner is not listening.
- A file the component cannot open is usually outside its grants: grant
  the directory, and use the guest path you chose in the component.

## Current limits

- Only components (WASI 0.2); not core WebAssembly modules, and not yet
  WASI 0.3.
- No UDP; TCP only to listed addresses; no listening on Unix sockets from
  inside the component (the runner serves HTTP for it).
- HTTP/1.1 between the proxy and the runner.
- Components are compiled when the service starts, which takes a few
  seconds for large ones.
- WASI 0.2 reports a command's exit status only when the component
  supports `exit-with-code` (recent Rust does); otherwise any failure is 1.
