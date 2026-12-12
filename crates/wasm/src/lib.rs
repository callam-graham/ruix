//! ruix's WebAssembly runner (Phase 23). It runs WebAssembly components
//! with Wasmtime, granting each instance only what its service declares:
//!
//! - directories (read-only or writable), mapped to paths of its choosing;
//!   secrets are granted as read-only directories;
//! - environment variables and arguments;
//! - exact socket addresses it may listen on or connect to (no others), and
//!   name lookups only if granted;
//! - hosts it may send HTTP requests to (`wasi:http/outgoing-handler`);
//! - at most `--memory-mib` of memory, and `--timeout-seconds` of running
//!   time (each request's, when serving).
//!
//! `run` runs a command component (`wasi:cli/command`); `serve` serves an
//! HTTP component (`wasi:http/proxy`), one fresh instance per request, on a
//! Unix socket (for ruix-proxy: the service needs no network) or a TCP
//! address. Components are compiled by Cranelift when the runner starts.
//! The runner itself runs in the service's container (Phase 22), so a
//! component is confined twice: by WASI's capabilities and by the
//! container's namespaces, cgroup and seccomp filter.

use hyper::server::conn::http1;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, UnixListener};
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::error::Context;
use wasmtime::{Engine, Result, Store, StoreLimits, StoreLimitsBuilder, bail, format_err};
use wasmtime_wasi::p2::bindings::CommandPre;
use wasmtime_wasi::sockets::SocketAddrUse;
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};
use wasmtime_wasi_http::io::TokioIo;
use wasmtime_wasi_http::p2::bindings::ProxyPre;
use wasmtime_wasi_http::p2::bindings::http::types::Scheme;
use wasmtime_wasi_http::p2::body::HyperOutgoingBody;
use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpHooks, WasiHttpView};

pub const USAGE: &str = "usage: ruix-wasm run COMPONENT [GRANT ...] [-- ARG ...]
       ruix-wasm serve COMPONENT (--unix PATH | --listen ADDR) [GRANT ...]
grants: --dir HOST::GUEST  --dir-ro HOST::GUEST  --env NAME=VALUE
        --allow-listen IP:PORT  --allow-connect IP:PORT  --allow-name-lookup
        --allow-http HOST[:PORT]  --memory-mib N (256)  --timeout-seconds N
serve:  --max-concurrent N (64)";

/// What a component may use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grants {
    /// (host path, guest path, writable)
    pub dirs: Vec<(PathBuf, String, bool)>,
    pub env: Vec<(String, String)>,
    pub listen: Vec<SocketAddr>,
    pub connect: Vec<SocketAddr>,
    pub name_lookup: bool,
    /// Hosts (`host` or `host:port`) outgoing HTTP requests may go to.
    pub http: Vec<String>,
    pub memory: usize,
    pub timeout: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listen {
    Unix(PathBuf),
    Tcp(SocketAddr),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Run {
        args: Vec<String>,
    },
    Serve {
        listen: Listen,
        max_concurrent: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub component: PathBuf,
    pub mode: Mode,
    pub grants: Grants,
}

impl Config {
    pub fn from_args(args: &[String]) -> Result<Self> {
        let (command, rest) = args.split_first().context(USAGE)?;
        let serve = match command.as_str() {
            "run" => false,
            "serve" => true,
            _ => bail!("{USAGE}"),
        };
        let (component, rest) = rest.split_first().context(USAGE)?;
        let mut grants = Grants {
            dirs: Vec::new(),
            env: Vec::new(),
            listen: Vec::new(),
            connect: Vec::new(),
            name_lookup: false,
            http: Vec::new(),
            memory: 256 << 20,
            timeout: None,
        };
        let (mut unix, mut tcp, mut max_concurrent) = (None, None, 64);
        let mut guest_args = Vec::new();
        let mut rest = rest.iter();
        while let Some(arg) = rest.next() {
            if arg == "--" && !serve {
                guest_args.extend(rest.by_ref().cloned());
                break;
            }
            let mut value = || {
                rest.next()
                    .cloned()
                    .with_context(|| format!("{arg} needs a value"))
            };
            match arg.as_str() {
                "--dir" | "--dir-ro" => {
                    let text = value()?;
                    let (host, guest) = text
                        .split_once("::")
                        .with_context(|| format!("{arg} {text}: expected HOST::GUEST"))?;
                    if !host.starts_with('/') || !guest.starts_with('/') {
                        bail!("{arg} {text}: paths must be absolute");
                    }
                    grants
                        .dirs
                        .push((PathBuf::from(host), guest.to_owned(), arg == "--dir"));
                }
                "--env" => {
                    let text = value()?;
                    let (name, value) = text
                        .split_once('=')
                        .with_context(|| format!("--env {text}: expected NAME=VALUE"))?;
                    grants.env.push((name.to_owned(), value.to_owned()));
                }
                "--allow-listen" | "--allow-connect" => {
                    let text = value()?;
                    let addr: SocketAddr = text
                        .parse::<SocketAddr>()
                        .map_err(|_| format_err!("{arg}: invalid address {text}"))?;
                    if arg == "--allow-listen" {
                        grants.listen.push(addr);
                    } else {
                        grants.connect.push(addr);
                    }
                }
                "--allow-name-lookup" => grants.name_lookup = true,
                "--allow-http" => {
                    let host = value()?.to_ascii_lowercase();
                    if host.is_empty() || host.contains('/') {
                        bail!("--allow-http {host}: expected HOST or HOST:PORT");
                    }
                    grants.http.push(host);
                }
                "--memory-mib" => {
                    let mib: usize = value()?
                        .parse()
                        .map_err(|_| format_err!("--memory-mib: expected a number"))?;
                    grants.memory = mib.max(1) << 20;
                }
                "--timeout-seconds" => {
                    let seconds: u64 = value()?
                        .parse()
                        .map_err(|_| format_err!("--timeout-seconds: expected a number"))?;
                    grants.timeout = Some(Duration::from_secs(seconds.max(1)));
                }
                "--unix" if serve => unix = Some(PathBuf::from(value()?)),
                "--listen" if serve => {
                    let text = value()?;
                    tcp = Some(
                        text.parse::<SocketAddr>()
                            .map_err(|_| format_err!("--listen: invalid address {text}"))?,
                    );
                }
                "--max-concurrent" if serve => {
                    max_concurrent = value()?
                        .parse::<usize>()
                        .map_err(|_| format_err!("--max-concurrent: expected a number"))?
                        .max(1);
                }
                _ => bail!("unknown argument {arg}\n{USAGE}"),
            }
        }
        let mode = if serve {
            let listen = match (unix, tcp) {
                (Some(path), None) => Listen::Unix(path),
                (None, Some(addr)) => Listen::Tcp(addr),
                _ => bail!("serve needs exactly one of --unix and --listen\n{USAGE}"),
            };
            Mode::Serve {
                listen,
                max_concurrent,
            }
        } else {
            Mode::Run { args: guest_args }
        };
        Ok(Config {
            component: PathBuf::from(component),
            mode,
            grants,
        })
    }
}

/// Outgoing HTTP: only to granted hosts.
struct Hooks {
    allowed: Arc<Vec<String>>,
}

impl WasiHttpHooks for Hooks {
    fn send_request(
        &mut self,
        request: http::Request<wasmtime_wasi_http::WasiBody>,
        options: Option<wasmtime_wasi_http::RequestOptions>,
        fut: Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send>,
    ) -> Box<
        dyn Future<
                Output = Result<
                    (
                        http::Response<wasmtime_wasi_http::WasiBody>,
                        Box<dyn Future<Output = Result<(), wasmtime_wasi_http::Error>> + Send>,
                    ),
                    wasmtime_wasi_http::Error,
                >,
            > + Send,
    > {
        let authority = request
            .uri()
            .authority()
            .map(|a| a.as_str().to_ascii_lowercase())
            .unwrap_or_default();
        let host = authority.split(':').next().unwrap_or_default().to_owned();
        let allowed = self.allowed.iter().any(|a| *a == authority || *a == host);
        if !allowed {
            eprintln!("ruix-wasm: refused an HTTP request to {authority} (not granted)");
            return Box::new(async { Err(wasmtime_wasi_http::Error::HttpRequestDenied) });
        }
        _ = fut;
        Box::new(async move {
            use http_body_util::BodyExt;
            let (response, io) = wasmtime_wasi_http::default_send_request(request, options).await?;
            Ok((
                response.map(BodyExt::boxed_unsync),
                Box::new(io) as Box<dyn Future<Output = _> + Send>,
            ))
        })
    }
}

/// One instance's state.
pub struct State {
    wasi: WasiCtx,
    http: WasiHttpCtx,
    table: ResourceTable,
    limits: StoreLimits,
    hooks: Hooks,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl WasiHttpView for State {
    fn http(&mut self) -> WasiHttpCtxView<'_> {
        WasiHttpCtxView {
            ctx: &mut self.http,
            table: &mut self.table,
            hooks: &mut self.hooks,
        }
    }
}

/// The epoch advances every tick; a deadline is a number of ticks.
const TICK: Duration = Duration::from_millis(100);

/// The engine: Cranelift, with epoch interruption for time limits.
pub fn engine() -> Result<Engine> {
    let mut config = wasmtime::Config::new();
    config.epoch_interruption(true);
    let engine = Engine::new(&config)?;
    let ticker = engine.clone();
    std::thread::Builder::new()
        .name("epoch".into())
        .spawn(move || {
            loop {
                std::thread::sleep(TICK);
                ticker.increment_epoch();
            }
        })?;
    Ok(engine)
}

/// A store holding a fresh instance's state, with `grants` applied.
pub fn store(engine: &Engine, grants: &Grants, args: &[String]) -> Result<Store<State>> {
    let mut wasi = WasiCtxBuilder::new();
    wasi.inherit_stdout().inherit_stderr().args(args);
    for (name, value) in &grants.env {
        wasi.env(name, value);
    }
    for (host, guest, writable) in &grants.dirs {
        let perms = if *writable {
            FsPerms::ReadWrite
        } else {
            FsPerms::ReadOnly
        };
        wasi.preopened_dir(host, guest, perms)
            .with_context(|| format!("grant {}", host.display()))?;
    }
    let (listen, connect) = (
        Arc::new(grants.listen.clone()),
        Arc::new(grants.connect.clone()),
    );
    wasi.socket_addr_check(move |addr, use_| {
        let allowed = match use_ {
            SocketAddrUse::TcpBind | SocketAddrUse::TcpListen | SocketAddrUse::TcpAccept => {
                listen.contains(&addr) || (addr.port() == 0 && !connect.is_empty())
            }
            SocketAddrUse::TcpConnect => connect.contains(&addr),
            // No UDP grants yet.
            _ => false,
        };
        if !allowed {
            eprintln!("ruix-wasm: refused {use_:?} on {addr} (not granted)");
        }
        Box::pin(async move { allowed })
    });
    // TCP is usable only with an address granted (each use is still
    // checked above); UDP not at all.
    wasi.allow_tcp(!grants.listen.is_empty() || !grants.connect.is_empty());
    wasi.allow_udp(false);
    wasi.allow_ip_name_lookup(grants.name_lookup);
    let state = State {
        wasi: wasi.build(),
        http: WasiHttpCtx::new(),
        table: ResourceTable::new(),
        limits: StoreLimitsBuilder::new()
            .memory_size(grants.memory)
            .trap_on_grow_failure(true)
            .build(),
        hooks: Hooks {
            allowed: Arc::new(grants.http.clone()),
        },
    };
    let mut store = Store::new(engine, state);
    store.limiter(|state| &mut state.limits);
    match grants.timeout {
        Some(limit) => {
            store.set_epoch_deadline((limit.as_millis() / TICK.as_millis()).max(1) as u64)
        }
        None => store.set_epoch_deadline(u64::MAX),
    }
    store.epoch_deadline_trap();
    Ok(store)
}

fn linker(engine: &Engine, http: bool) -> Result<Linker<State>> {
    let mut linker = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_async(&mut linker)?;
    if http {
        wasmtime_wasi_http::p2::add_only_http_to_linker_async(&mut linker)?;
    }
    Ok(linker)
}

/// Run a command component to completion; its exit status.
pub async fn run(engine: &Engine, config: &Config, args: &[String]) -> Result<u8> {
    let component = Component::from_file(engine, &config.component)
        .with_context(|| format!("compile {}", config.component.display()))?;
    let pre = CommandPre::new(linker(engine, true)?.instantiate_pre(&component)?)?;
    let mut argv = vec![config.component.display().to_string()];
    argv.extend(args.iter().cloned());
    let mut store = store(engine, &config.grants, &argv)?;
    let command = pre.instantiate_async(&mut store).await?;
    match command.wasi_cli_run().call_run(&mut store).await {
        Ok(Ok(())) => Ok(0),
        Ok(Err(())) => Ok(1),
        Err(e) => match e.downcast_ref::<wasmtime_wasi::I32Exit>() {
            Some(exit) => Ok(exit.0.clamp(0, 255) as u8),
            None => Err(e),
        },
    }
}

/// Serves HTTP requests with fresh instances of a component.
pub struct Server {
    pre: ProxyPre<State>,
    grants: Grants,
    slots: tokio::sync::Semaphore,
}

impl Server {
    pub fn new(engine: &Engine, config: &Config) -> Result<Arc<Self>> {
        let component = Component::from_file(engine, &config.component)
            .with_context(|| format!("compile {}", config.component.display()))?;
        let pre = ProxyPre::new(linker(engine, true)?.instantiate_pre(&component)?)?;
        let max = match config.mode {
            Mode::Serve { max_concurrent, .. } => max_concurrent,
            Mode::Run { .. } => 1,
        };
        Ok(Arc::new(Server {
            pre,
            grants: config.grants.clone(),
            slots: tokio::sync::Semaphore::new(max),
        }))
    }

    pub async fn handle(
        self: Arc<Self>,
        request: hyper::Request<hyper::body::Incoming>,
    ) -> Result<hyper::Response<HyperOutgoingBody>> {
        let _slot = self.slots.acquire().await.map_err(|e| format_err!("{e}"))?;
        let mut store = store(self.pre.engine(), &self.grants, &[])?;
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let incoming = store
            .data_mut()
            .http()
            .new_incoming_request(Scheme::Http, request)?;
        let out = store.data_mut().http().new_response_outparam(sender)?;
        let pre = self.pre.clone();
        let task = tokio::task::spawn(async move {
            let proxy = pre.instantiate_async(&mut store).await?;
            proxy
                .wasi_http_incoming_handler()
                .call_handle(store, incoming, out)
                .await
        });
        match receiver.await {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(e)) => Err(format_err!("{e}")),
            Err(_) => {
                let e = match task.await {
                    Ok(Ok(())) => format_err!("the component set no response"),
                    Ok(Err(e)) => e,
                    Err(e) => format_err!("{e}"),
                };
                Err(e.context("the component set no response"))
            }
        }
    }
}

async fn serve_connection<IO>(server: Arc<Server>, io: IO)
where
    IO: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let service = hyper::service::service_fn(move |request| {
        let server = server.clone();
        async move {
            match server.handle(request).await {
                Ok(response) => Ok::<_, std::convert::Infallible>(response),
                Err(e) => {
                    eprintln!("ruix-wasm: {e:#}");
                    let mut response = hyper::Response::new(HyperOutgoingBody::default());
                    *response.status_mut() = hyper::StatusCode::INTERNAL_SERVER_ERROR;
                    Ok(response)
                }
            }
        }
    });
    let _ = http1::Builder::new()
        .keep_alive(true)
        .serve_connection(TokioIo::new(io), service)
        .await;
}

/// Serve until the process ends.
pub async fn serve(engine: &Engine, config: &Config) -> Result<()> {
    let Mode::Serve { listen, .. } = &config.mode else {
        bail!("not serving");
    };
    let server = Server::new(engine, config)?;
    match listen {
        Listen::Unix(path) => {
            let _ = std::fs::remove_file(path);
            let listener = UnixListener::bind(path)
                .with_context(|| format!("listen on {}", path.display()))?;
            // The proxy, another account, connects to it.
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
            eprintln!(
                "ruix-wasm: serving {} on {}",
                config.component.display(),
                path.display()
            );
            loop {
                let (stream, _) = listener.accept().await?;
                tokio::spawn(serve_connection(server.clone(), stream));
            }
        }
        Listen::Tcp(addr) => {
            let listener = TcpListener::bind(addr)
                .await
                .with_context(|| format!("listen on {addr}"))?;
            eprintln!(
                "ruix-wasm: serving {} on {addr}",
                config.component.display()
            );
            loop {
                let (stream, _) = listener.accept().await?;
                tokio::spawn(serve_connection(server.clone(), stream));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn arguments_parse_and_mistakes_are_refused() {
        let config = Config::from_args(&args(
            "serve /c.wasm --unix /run/app/http.sock --dir-ro /run/secrets/app::/secrets \
             --dir /var/lib/app::/data --env A=1 --allow-connect 10.0.0.1:5432 \
             --allow-http api.example.org --memory-mib 64 --timeout-seconds 5",
        ))
        .unwrap();
        assert_eq!(
            config.mode,
            Mode::Serve {
                listen: Listen::Unix("/run/app/http.sock".into()),
                max_concurrent: 64
            }
        );
        assert_eq!(
            config.grants.dirs[0],
            ("/run/secrets/app".into(), "/secrets".into(), false)
        );
        assert!(config.grants.dirs[1].2);
        assert_eq!(config.grants.memory, 64 << 20);
        let run = Config::from_args(&args("run /c.wasm --env A=1 -- --flag x")).unwrap();
        assert_eq!(
            run.mode,
            Mode::Run {
                args: args("--flag x")
            }
        );
        for bad in [
            "serve /c.wasm",
            "serve /c.wasm --unix /s --listen 127.0.0.1:1",
            "run /c.wasm --dir relative::/x",
            "run /c.wasm --allow-connect nowhere",
            "run /c.wasm --unix /s",
            "start /c.wasm",
        ] {
            assert!(Config::from_args(&args(bad)).is_err(), "{bad}");
        }
    }
}
