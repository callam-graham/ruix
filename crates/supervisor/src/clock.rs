//! The clock at boot (Phase 28). A machine whose hardware clock is wrong
//! (no battery) must still get the time by NTS, whose certificates are
//! refused at a time years off. So `steelman` remembers the time while the
//! clock is synchronised, and no boot begins before the time remembered;
//! `ruix image` puts the time an image was made there.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Seconds since 1970, in decimal.
pub const FILE: &str = "/var/lib/ruix/clock";
/// How often the time is remembered.
pub const INTERVAL: Duration = Duration::from_secs(600);

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The time to set the clock to, if it is earlier than the one remembered.
fn behind(remembered: &str, now: u64) -> Option<u64> {
    let then: u64 = remembered.trim().parse().ok()?;
    // Not after 2200: a damaged file.
    (then > now && then < 7_258_118_400).then_some(then)
}

/// At boot: set the clock forward to the time remembered.
pub fn restore(file: &Path) -> io::Result<()> {
    let text = match fs::read_to_string(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    if let Some(then) = behind(&text, now()) {
        let time = libc::timespec {
            tv_sec: then as libc::time_t,
            tv_nsec: 0,
        };
        if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &time) } != 0 {
            return Err(io::Error::last_os_error());
        }
        eprintln!("steelman: the clock was behind the time last remembered; set to that");
    }
    Ok(())
}

/// Whether a time service keeps the clock right (the kernel's own note).
fn synchronised() -> bool {
    let mut t: libc::timex = unsafe { std::mem::zeroed() };
    let state = unsafe { libc::adjtimex(&mut t) };
    state >= 0 && state != libc::TIME_ERROR
}

/// Remember the time, unless the clock may be wrong: a clock that was
/// years ahead once must not come back at every boot.
pub fn remember(file: &Path) -> io::Result<()> {
    if synchronised() {
        write(file, now())
    } else {
        Ok(())
    }
}

fn write(file: &Path, time: u64) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let new = file.with_extension("new");
    fs::write(&new, format!("{time}\n"))?;
    fs::rename(&new, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_only_goes_forward_to_a_believable_time() {
        assert_eq!(behind("1798050653\n", 978_307_200), Some(1_798_050_653));
        assert_eq!(behind("1798050653\n", 1_798_050_654), None);
        assert_eq!(behind("99999999999999\n", 0), None);
        assert_eq!(behind("", 0), None);
        assert_eq!(behind("-5", 0), None);
    }

    #[test]
    fn the_time_is_written_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("lib/clock");
        write(&file, 7).unwrap();
        write(&file, 8).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "8\n");
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        restore(&dir.path().join("none")).unwrap();
    }
}
