//! The system log (Phase 28), in place of BusyBox's syslogd and klogd:
//! what programs send to `/dev/log` and the kernel's messages, in
//! `/var/log/messages`.
//!
//! Anyone on the machine may write to `/dev/log`, so PID 1 never looks at
//! the messages. It opens the socket, `/dev/kmsg` and the log, and starts
//! itself again as a reader: an account with no rights, in a read-only
//! sandbox, holding only those two and a pipe. The reader writes one line
//! a message to the pipe; a thread of PID 1 copies the pipe to the log,
//! rotating it. A reader that ends is started again, and messages wait in
//! the socket meanwhile.

use crate::sandbox::{Credentials, Prepared};
use ruix_common::{LogRotation, ServiceSpec};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixDatagram;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The argument that makes `steelman` the reader.
pub const READER: &str = "--read-system-log";
/// The reader's account: nobody's, which owns nothing.
const NOBODY: u32 = 65534;
const SOCKET_FD: i32 = 3;
const KERNEL_FD: i32 = 4;
/// The longest message kept.
const LONGEST: usize = 8192;

struct Running {
    rotation: LogRotation,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    stopped: bool,
    reader: Option<libc::pid_t>,
}

static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Start, change or stop the system log to match a manifest (PID 1).
pub fn configure(wanted: Option<LogRotation>) {
    let mut running = lock(&RUNNING);
    if running.as_ref().map(|r| r.rotation) == wanted {
        return;
    }
    if let Some(old) = running.take() {
        let mut state = lock(&old.state);
        state.stopped = true;
        if let Some(pid) = state.reader {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    }
    let Some(rotation) = wanted else { return };
    match start(
        Path::new("/dev/log"),
        Path::new("/var/log/messages"),
        rotation,
    ) {
        Ok(state) => *running = Some(Running { rotation, state }),
        Err(e) => eprintln!("steelman: system log: {e}"),
    }
}

fn start(socket: &Path, log: &Path, rotation: LogRotation) -> io::Result<Arc<Mutex<State>>> {
    // A socket left by another log daemon, or by this one.
    match fs::remove_file(socket) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let programs = UnixDatagram::bind(socket)?;
    fs::set_permissions(socket, fs::Permissions::from_mode(0o666))?;
    // Opened once, so a new reader goes on where the last one ended. A
    // machine whose kernel has none still logs programs' messages.
    let kernel = OpenOptions::new()
        .read(true)
        .open("/dev/kmsg")
        .or_else(|e| {
            eprintln!("steelman: system log: /dev/kmsg: {e}");
            File::open("/dev/null")
        })?;
    if let Some(parent) = log.parent() {
        fs::create_dir_all(parent)?;
    }
    let state = Arc::new(Mutex::new(State::default()));
    let (shared, log) = (state.clone(), log.to_path_buf());
    thread::Builder::new()
        .name("system-log".into())
        .spawn(move || keep_reading(programs.into(), kernel.into(), log, rotation, &shared))?;
    Ok(state)
}

/// Run readers, one after another, until stopped.
fn keep_reading(
    programs: OwnedFd,
    kernel: OwnedFd,
    log: PathBuf,
    rotation: LogRotation,
    state: &Mutex<State>,
) {
    let mut pause = Duration::from_millis(100);
    loop {
        let began = SystemTime::now();
        let result = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o640)
            .open(&log)
            .and_then(|file| {
                let pipe = {
                    // Held over the start, so a stop does not miss it.
                    let mut state = lock(state);
                    if state.stopped {
                        return Ok(());
                    }
                    let (pid, pipe) = spawn(&programs, &kernel)?;
                    state.reader = Some(pid);
                    pipe
                };
                crate::copy_rotating(pipe, file, log.clone(), rotation, 0o640);
                Ok(())
            });
        // The main loop reaps the reader; its number may be used again.
        let mut state = lock(state);
        state.reader = None;
        if state.stopped {
            return;
        }
        drop(state);
        match result {
            Err(e) => eprintln!("steelman: system log: {e}"),
            Ok(()) => eprintln!("steelman: system log: the reader ended; starting another"),
        }
        if began.elapsed().is_ok_and(|t| t > Duration::from_secs(60)) {
            pause = Duration::from_millis(100);
        }
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_secs(30));
    }
}

fn spawn(programs: &OwnedFd, kernel: &OwnedFd) -> io::Result<(libc::pid_t, io::PipeReader)> {
    let (reader, writer) = io::pipe()?;
    let credentials = Credentials {
        uid: NOBODY,
        gid: NOBODY,
        groups: Vec::new(),
    };
    let spec = ServiceSpec {
        isolated: true,
        ..Default::default()
    };
    let sandbox = Prepared::new("system-log", &spec, &credentials, None)?;
    // Copies numbered above the two the reader expects, so that putting
    // one in place cannot close the other.
    let high = |fd: &OwnedFd| -> io::Result<OwnedFd> {
        let fd = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    };
    let (programs, kernel) = (high(programs)?, high(kernel)?);
    let mut command = Command::new("/proc/self/exe");
    command
        .arg(READER)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(writer)
        .process_group(0);
    unsafe {
        command.pre_exec(move || {
            crate::reset_child_signals()?;
            for (from, to) in [(&programs, SOCKET_FD), (&kernel, KERNEL_FD)] {
                if libc::dup2(from.as_raw_fd(), to) < 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            sandbox.enter()
        });
    }
    let child = command.spawn()?;
    Ok((child.id() as libc::pid_t, reader))
}

/// The reader: messages from descriptors 3 and 4 to standard output.
pub fn read_messages() -> ExitCode {
    let programs = unsafe { OwnedFd::from_raw_fd(SOCKET_FD) };
    let kernel = unsafe { OwnedFd::from_raw_fd(KERNEL_FD) };
    match read_from(programs, kernel, &mut io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("steelman: system log: {e}");
            ExitCode::FAILURE
        }
    }
}

fn read_from(programs: OwnedFd, kernel: OwnedFd, out: &mut impl Write) -> io::Result<()> {
    let programs = UnixDatagram::from(programs);
    let mut kernel = File::from(kernel);
    let mut buffer = [0u8; LONGEST];
    let mut kernel_open = true;
    loop {
        let entry = |fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // A negative descriptor is not waited for.
        let mut waited = [
            entry(programs.as_raw_fd()),
            entry(if kernel_open { kernel.as_raw_fd() } else { -1 }),
        ];
        if unsafe { libc::poll(waited.as_mut_ptr(), 2, -1) } < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        if waited[1].revents != 0 {
            match kernel.read(&mut buffer) {
                Ok(0) => kernel_open = false, // not a kernel log
                Ok(n) => {
                    if let Some(line) = kernel_line(&buffer[..n], uptime()) {
                        out.write_all(line.as_bytes())?;
                    }
                }
                Err(e) => match e.raw_os_error() {
                    // Older messages were overwritten before being read.
                    Some(libc::EPIPE) => out.write_all(
                        line(now(), "kern.warn", "kernel: some messages were lost").as_bytes(),
                    )?,
                    Some(libc::EINTR | libc::EAGAIN) => {}
                    _ => return Err(e),
                },
            }
        }
        if waited[0].revents != 0 {
            let n = programs.recv(&mut buffer)?;
            if let Some(line) = program_line(&buffer[..n], now()) {
                out.write_all(line.as_bytes())?;
            }
        }
    }
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// The clock kernel messages carry.
fn uptime() -> Duration {
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

const FACILITIES: [&str; 24] = [
    "kern", "user", "mail", "daemon", "auth", "syslog", "lpr", "news", "uucp", "cron", "authpriv",
    "ftp", "ntp", "audit", "alert", "clock", "local0", "local1", "local2", "local3", "local4",
    "local5", "local6", "local7",
];
const SEVERITIES: [&str; 8] = [
    "emerg", "alert", "crit", "err", "warn", "notice", "info", "debug",
];

fn priority(number: usize) -> String {
    let facility = FACILITIES.get(number >> 3).copied().unwrap_or("user");
    format!("{facility}.{}", SEVERITIES[number & 7])
}

/// A time as `2026-12-22T18:30:53Z`.
fn timestamp(since_1970: Duration) -> String {
    let seconds = since_1970.as_secs();
    let (days, rest) = (seconds / 86400, seconds % 86400);
    // Howard Hinnant's civil_from_days, for days after 1970.
    let z = days + 719_468;
    let era = z / 146_097;
    let of_era = z % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

fn line(time: Duration, priority: &str, text: &str) -> String {
    format!("{} {priority} {text}\n", timestamp(time))
}

/// A message's text on one line: control characters (a line break would
/// let a program write a line in another's name; an escape sequence would
/// reach the terminal of whoever reads the log) are written as `\x0a`.
fn clean(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    let text = text.trim_end_matches(['\n', '\r', '\0', ' ']);
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\t' {
            out.push(' ');
        } else if c.is_control() {
            out.push_str(&format!("\\x{:02x}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// `<N>` at the start of a message: the priority and what follows.
fn split_priority(message: &[u8]) -> Option<(usize, &[u8])> {
    let end = message.iter().take(5).position(|b| *b == b'>')?;
    let number = message[..end].strip_prefix(b"<")?;
    let number: usize = std::str::from_utf8(number)
        .ok()
        .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))?
        .parse()
        .ok()?;
    (number < 192).then_some((number, &message[end + 1..]))
}

/// The time the C library's `syslog` puts first, `Dec 22 18:30:53 `, which
/// says less than the time the message came.
fn without_time(text: &[u8]) -> &[u8] {
    match text.get(..16) {
        Some(t)
            if t[3] == b' '
                && t[6] == b' '
                && t[9] == b':'
                && t[12] == b':'
                && t[15] == b' '
                && t[..3].iter().all(u8::is_ascii_alphabetic) =>
        {
            &text[16..]
        }
        _ => text,
    }
}

/// The log's line for a program's message.
fn program_line(message: &[u8], time: Duration) -> Option<String> {
    let (number, text) = split_priority(message).unwrap_or((13, message)); // user.notice
    // Facility 0 is the kernel's own; a program does not speak for it.
    let number = if number < 8 { number + 8 } else { number };
    let text = clean(without_time(text));
    (!text.is_empty()).then(|| line(time, &priority(number), &text))
}

/// The log's line for a record of /dev/kmsg: `prio,sequence,µs,flags;text`,
/// then lines of details, each beginning with a space.
fn kernel_line(record: &[u8], uptime: Duration) -> Option<String> {
    let split = record.iter().position(|b| *b == b';')?;
    let mut fields = std::str::from_utf8(&record[..split]).ok()?.split(',');
    let number: usize = fields.next()?.parse().ok()?;
    let at = Duration::from_micros(fields.nth(1)?.parse().ok()?);
    let text = record[split + 1..].split(|b| *b == b'\n').next()?;
    // The kernel escapes unprintable bytes itself, as `\x0a`.
    let text = clean(text);
    let time = now().saturating_sub(uptime.saturating_sub(at));
    let from = if number < 8 { "kernel: " } else { "" };
    (!text.is_empty()).then(|| line(time, &priority(number), &format!("{from}{text}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(message: &[u8]) -> String {
        program_line(message, Duration::from_secs(1_798_050_653)).unwrap()
    }

    #[test]
    fn programs_messages_are_one_line_each() {
        assert_eq!(
            said(b"<86>Dec 22 18:30:53 sshd[12]: Accepted key\n\0"),
            "2026-12-23T18:30:53Z authpriv.info sshd[12]: Accepted key\n"
        );
        assert_eq!(
            said(b"no priority"),
            "2026-12-23T18:30:53Z user.notice no priority\n"
        );
        // Forged lines, terminal codes and other bytes stay text.
        let forged = said(b"<13>x: a\n2026-01-01T00:00:00Z auth.info su: root\x1b[2J\xff");
        assert_eq!(forged.matches('\n').count(), 1);
        assert!(forged.contains("a\\x0a2026") && forged.contains("\\x1b[2J"));
        // Not the kernel's facility, and no such priority.
        assert!(said(b"<2>x").contains(" user.crit x"));
        assert!(said(b"<999>x").contains(" user.notice <999>x"));
        assert!(said(b"<+9>x").contains(" user.notice <+9>x"));
        assert_eq!(program_line(b"<13>\n", Duration::ZERO), None);
        assert_eq!(program_line(b"", Duration::ZERO), None);
    }

    #[test]
    fn kernel_messages_are_read_with_their_time() {
        let up = Duration::from_secs(100);
        let line = kernel_line(b"4,339,40000000,-;usb 1-1: new\n SUBSYSTEM=usb\n", up).unwrap();
        assert!(
            line.ends_with(" kern.warn kernel: usb 1-1: new\n"),
            "{line}"
        );
        let expected = timestamp(now() - Duration::from_secs(60));
        let before = timestamp(now() - Duration::from_secs(61));
        assert!(line.starts_with(&expected) || line.starts_with(&before));
        // steelman's own notes there, and what is no record.
        assert!(
            kernel_line(b"30,1,2,-;svc: up\n", up)
                .unwrap()
                .contains(" daemon.info svc")
        );
        for bad in [&b""[..], b";", b"x,1,2;y", b"4,1;y", b"4,1,2,-;\n"] {
            assert_eq!(kernel_line(bad, up), None);
        }
    }

    #[test]
    fn times_are_right() {
        for (seconds, text) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (1_735_689_599, "2024-12-31T23:59:59Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
        ] {
            assert_eq!(timestamp(Duration::from_secs(seconds)), text);
        }
    }

    #[test]
    fn random_messages_do_not_panic() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let start = b"<13>Dec 22 18:30:53 a: b;4,1,2,-;";
        for _ in 0..50_000 {
            let from = random() as usize % start.len();
            let mut m = start[from..].to_vec();
            for _ in 0..random() % 20 {
                m.push(random() as u8);
            }
            if let Some(line) = program_line(&m, Duration::ZERO) {
                assert_eq!(line.matches('\n').count(), 1);
            }
            kernel_line(&m, Duration::ZERO);
        }
    }

    #[test]
    fn the_reader_copies_messages_to_its_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        let socket = UnixDatagram::bind(&path).unwrap();
        let (mut output, writer) = io::pipe().unwrap();
        thread::spawn(move || {
            let kernel = File::open("/dev/null").unwrap();
            let _ = read_from(socket.into(), kernel.into(), &mut { writer });
        });
        let sender = UnixDatagram::unbound().unwrap();
        sender.send_to(b"<14>one", &path).unwrap();
        sender.send_to(b"<14>two\nthree", &path).unwrap();
        let mut text = String::new();
        let mut buffer = [0u8; 512];
        while text.matches('\n').count() < 2 {
            let n = output.read(&mut buffer).unwrap();
            text.push_str(std::str::from_utf8(&buffer[..n]).unwrap());
        }
        assert!(text.contains("user.info one\n") && text.contains("two\\x0athree\n"));
    }
}
