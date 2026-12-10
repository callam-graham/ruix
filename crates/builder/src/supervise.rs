//! Running a sandboxed build process under supervision: its output is
//! copied to the build log (and other sinks) as it arrives, and the
//! process group is killed when the build is silent for too long, runs
//! past its overall time limit, or is cancelled (for example because the
//! daemon client that asked for it disconnected).

use crate::Error;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most a build log keeps; later output is dropped with a note.
pub const MAX_LOG_BYTES: u64 = 64 << 20;

/// How a build is supervised. The default has no limits and no log.
#[derive(Clone, Debug, Default)]
pub struct Control {
    /// Kill the build after this long without output.
    pub max_silent: Option<Duration>,
    /// Kill the build after this long in total.
    pub timeout: Option<Duration>,
    /// Kill the build when this becomes true.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Append the build's output to this file.
    pub log: Option<PathBuf>,
    /// Keep a failed phase build's tree for inspection.
    pub keep_failed: bool,
}

impl Control {
    fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    }
}

/// The build log, shared by a process's output streams and bounded by
/// [`MAX_LOG_BYTES`].
#[derive(Clone)]
pub(crate) struct Log(Option<Arc<Mutex<(File, u64)>>>);

impl Log {
    pub(crate) fn open(control: &Control) -> Result<Self, Error> {
        Ok(Self(match &control.log {
            Some(path) => {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let file = OpenOptions::new().create(true).append(true).open(path)?;
                let len = file.metadata()?.len();
                Some(Arc::new(Mutex::new((file, len))))
            }
            None => None,
        }))
    }

    pub(crate) fn write(&self, bytes: &[u8]) {
        let Some(log) = &self.0 else { return };
        let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
        let (file, len) = &mut *log;
        if *len >= MAX_LOG_BYTES {
            return;
        }
        let room = (MAX_LOG_BYTES - *len) as usize;
        let take = bytes.len().min(room);
        let _ = file.write_all(&bytes[..take]);
        *len += take as u64;
        if take < bytes.len() {
            let _ = file.write_all(b"\n[ruix: log truncated]\n");
            *len = MAX_LOG_BYTES;
        }
    }

    pub(crate) fn note(&self, text: &str) {
        self.write(format!("[ruix: {text}]\n").as_bytes());
    }
}

/// Where one output stream of the process goes besides the log.
pub(crate) enum Sink {
    /// A file (a phase's own stdout or stderr file).
    File(File),
    /// This process's standard error.
    Stderr,
}

impl Sink {
    fn write(&mut self, bytes: &[u8]) {
        let _ = match self {
            Sink::File(f) => f.write_all(bytes),
            Sink::Stderr => std::io::stderr().write_all(bytes),
        };
    }
}

fn pump(
    mut from: impl Read + Send + 'static,
    mut sink: Sink,
    log: Log,
    last: Arc<AtomicU64>,
    start: Instant,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match from.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    last.store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
                    sink.write(&buf[..n]);
                    log.write(&buf[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    })
}

/// Run `cmd` to completion under `control`, copying its standard output
/// and error to `stdout`/`stderr` and to the log.
pub(crate) fn run(
    cmd: &mut Command,
    control: &Control,
    log: &Log,
    stdout: Sink,
    stderr: Sink,
) -> Result<ExitStatus, Error> {
    if control.cancelled() {
        return Err(Error::Cancelled);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let start = Instant::now();
    let mut child = cmd.spawn()?;
    let pgid = child.id() as libc::pid_t;
    let last = Arc::new(AtomicU64::new(0));
    let threads = [
        pump(
            child.stdout.take().expect("piped stdout"),
            stdout,
            log.clone(),
            last.clone(),
            start,
        ),
        pump(
            child.stderr.take().expect("piped stderr"),
            stderr,
            log.clone(),
            last.clone(),
            start,
        ),
    ];
    let outcome = loop {
        if let Some(status) = child.try_wait()? {
            break Ok(status);
        }
        let now = start.elapsed();
        let silent = now.saturating_sub(Duration::from_millis(last.load(Ordering::Relaxed)));
        let stop = if control.cancelled() {
            Some(Error::Cancelled)
        } else if let Some(limit) = control.timeout.filter(|limit| now >= *limit) {
            Some(Error::TimedOut(format!(
                "timed out after {}s",
                limit.as_secs()
            )))
        } else if let Some(limit) = control.max_silent.filter(|limit| silent >= *limit) {
            Some(Error::TimedOut(format!(
                "no output for {}s",
                limit.as_secs()
            )))
        } else {
            None
        };
        if let Some(error) = stop {
            // The sandbox runs in its own process group; bwrap's
            // --die-with-parent takes the sandboxed processes with it.
            unsafe { libc::kill(-pgid, libc::SIGKILL) };
            let _ = child.wait();
            break Err(error);
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    for thread in threads {
        let _ = thread.join();
    }
    if let Err(error) = &outcome {
        log.note(&format!("build stopped: {error}"));
    }
    outcome
}
