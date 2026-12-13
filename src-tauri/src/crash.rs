//! No silent crashes: a small guard around MultiZilla that starts it again after a crash.
//!
//! `multizilla.exe` as you start it is the guard: it runs itself once more with
//! `--supervised` (that copy is MultiZilla) and waits. When MultiZilla ends with a crash
//! (a panic, a stack overflow, an access violation in TDLib or WebView2, an abort), the guard
//! writes what happened to `crash.json` in the settings folder and starts it again; after
//! three crashes within ten minutes it stops trying. MultiZilla's stderr (where Rust writes
//! "has overflowed its stack" and panic messages, invisible without a console) goes to
//! `crash-stderr.log` next to it. At its next start MultiZilla reads `crash.json`, says in its
//! own tab what happened, and removes it.
//!
//! A normal end, closing from the tray, `taskkill` and the like are not crashes: the guard
//! then ends too. Debug builds (`tauri dev`) and MZ_NO_GUARD=1 run without the guard.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// the argument that makes a copy MultiZilla itself instead of the guard
const SUPERVISED: &str = "--supervised";
/// MultiZilla's exit code for "start me again" (another engine chosen): no crash
pub const RESTART: i32 = 75;
/// at most this many crashes within WINDOW are started again
const MAX_CRASHES: usize = 3;
const WINDOW: Duration = Duration::from_secs(600);

fn report_path() -> PathBuf {
    crate::config::app_dir().join("crash.json")
}

fn stderr_path() -> PathBuf {
    crate::config::app_dir().join("crash-stderr.log")
}

/// The guard, when this process is it: runs MultiZilla until it ends without a crash, then
/// ends the process with its exit code. Returns only in MultiZilla itself.
pub fn guard() {
    // Android starts the app itself (no program to run again; its own crash dialog)
    if cfg!(mobile) || supervised() || cfg!(debug_assertions) || std::env::var_os("MZ_NO_GUARD").is_some_and(|v| v == "1") {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut crashes: Vec<Instant> = Vec::new();
    loop {
        let stderr = std::fs::File::create(stderr_path()).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let status = match Command::new(&exe).args(&args).arg(SUPERVISED).stdin(Stdio::null()).stderr(stderr).status() {
            Ok(s) => s,
            // the guard can't start it: then without the guard, as before
            Err(_) => return,
        };
        if status.code() == Some(RESTART) {
            continue;
        }
        let Some(what) = crash_kind(&status) else {
            std::process::exit(status.code().unwrap_or(0));
        };
        let now = Instant::now();
        crashes.retain(|t| now.duration_since(*t) < WINDOW);
        crashes.push(now);
        let again = crashes.len() <= MAX_CRASHES;
        write_report(&what, &status, crashes.len(), again);
        if !again {
            std::process::exit(status.code().unwrap_or(1));
        }
    }
}

/// Whether this process is MultiZilla under the guard (which starts it again on RESTART).
pub fn supervised() -> bool {
    std::env::args().any(|a| a == SUPERVISED)
}

/// What kind of crash an exit was, or None for a normal end (also a forced one).
fn crash_kind(status: &ExitStatus) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return match sig {
                11 => Some("segmentation fault (SIGSEGV)".into()),
                6 => Some("aborted (SIGABRT)".into()),
                7 => Some("bus error (SIGBUS)".into()),
                4 => Some("illegal instruction (SIGILL)".into()),
                8 => Some("arithmetic error (SIGFPE)".into()),
                // SIGTERM, SIGKILL, SIGINT, SIGHUP: someone ended it
                _ => None,
            };
        }
    }
    let code = status.code()?;
    kind_of_code(code)
}

fn kind_of_code(code: i32) -> Option<String> {
    match code as u32 {
        // Rust: a panic that reached main
        101 => Some("panic".into()),
        // the C runtime's abort()
        3 => Some("abort".into()),
        0xC000_00FD => Some("stack overflow".into()),
        0xC000_0005 => Some("access violation".into()),
        // __fastfail: Rust's abort (a panic that may not unwind), or a broken stack
        0xC000_0409 => Some("abort (fail fast)".into()),
        0xC000_0374 => Some("heap corruption".into()),
        0xC000_001D => Some("illegal instruction".into()),
        0xC000_0094 => Some("division by zero".into()),
        0x8000_0003 => Some("breakpoint".into()),
        // any other exception (NTSTATUS error)
        c if c >= 0xC000_0000 => Some(format!("exception 0x{c:08X}")),
        _ => None,
    }
}

/// The last lines MultiZilla wrote on stderr: the panic message or "has overflowed its stack".
fn stderr_tail() -> Vec<String> {
    let text = std::fs::read(stderr_path()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let lines: Vec<String> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).map(String::from).collect();
    lines[lines.len().saturating_sub(20)..].to_vec()
}

fn write_report(what: &str, status: &ExitStatus, count: usize, restarted: bool) {
    let report = json!({
        "what": what,
        "code": status.code(),
        "when": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "crashes": count,
        "restarted": restarted,
        "stderr": stderr_tail(),
    });
    let _ = crate::config::write_atomic(&report_path(), report.to_string().as_bytes());
}

/// MultiZilla's own part: panics go to multizilla.log (and, as before, to stderr, which the
/// guard keeps).
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        log::error!("panic in thread {thread}: {info}\n{}", std::backtrace::Backtrace::force_capture());
        default(info);
    }));
}

static REPORT: OnceLock<Value> = OnceLock::new();

/// At the start: the report of the crash before this start (once), logged and removed.
pub fn take_report() {
    let path = report_path();
    let Some(v) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
    let _ = std::fs::remove_file(&path);
    log::error!("the previous run crashed: {v}");
    let _ = REPORT.set(v);
}

/// For get_state: what take_report found, if anything.
pub fn report() -> Value {
    REPORT.get().cloned().unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_crashes_from_endings() {
        assert_eq!(kind_of_code(0), None);
        // taskkill /f, or a program that says it failed
        assert_eq!(kind_of_code(1), None);
        assert_eq!(kind_of_code(101).as_deref(), Some("panic"));
        assert_eq!(kind_of_code(0xC000_00FDu32 as i32).as_deref(), Some("stack overflow"));
        assert_eq!(kind_of_code(0xC000_0005u32 as i32).as_deref(), Some("access violation"));
        assert_eq!(kind_of_code(0xC000_0142u32 as i32).as_deref(), Some("exception 0xC0000142"));
    }
}
