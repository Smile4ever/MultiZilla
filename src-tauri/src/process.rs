//! Ending programs MultiZilla started, and whether Windows is shutting down.
//!
//! On Windows this goes through the system itself and not through `taskkill`: while Windows
//! shuts down no new program can start, so taskkill showed "Application Error (0xc0000142)"
//! and MultiZilla waited for it, with the plugins still running and the history not saved.

/// Ends a process and what it started.
#[cfg(not(windows))]
pub fn kill_tree(pid: u32) {
    let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
}

/// Whether the Windows session is ending (shutdown, restart, log off): starting a program
/// then only gives an error window.
#[cfg(not(windows))]
pub fn session_ending() -> bool {
    false
}

#[cfg(windows)]
pub use win::{kill_tree, session_ending};

#[cfg(windows)]
mod win {
    use windows::core::Owned;
    use windows::Win32::Foundation::{FILETIME, HANDLE};
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};

    pub fn session_ending() -> bool {
        unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
    }

    pub fn kill_tree(pid: u32) {
        let Some(root) = Process::open(pid) else { return };
        let all = processes();
        // every handle is open before the first process ends, so no pid is reused meanwhile
        let mut tree = vec![root];
        let mut i = 0;
        while i < tree.len() {
            let (parent, started) = (tree[i].pid, tree[i].started);
            for &(child, _) in all.iter().filter(|(_, p)| *p == parent) {
                if tree.iter().any(|p| p.pid == child) {
                    continue;
                }
                // older than its "parent": that pid belonged to another process before
                if let Some(p) = Process::open(child).filter(|p| p.started >= started) {
                    tree.push(p);
                }
            }
            i += 1;
        }
        for p in &tree {
            if let Err(e) = unsafe { TerminateProcess(*p.handle, 1) } {
                log::debug!("process {}: not ended: {e}", p.pid);
            }
        }
    }

    struct Process {
        pid: u32,
        started: u64,
        handle: Owned<HANDLE>,
    }

    impl Process {
        fn open(pid: u32) -> Option<Self> {
            let handle = unsafe { Owned::new(OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?) };
            let (mut started, mut ended, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            unsafe { GetProcessTimes(*handle, &mut started, &mut ended, &mut kernel, &mut user) }.ok()?;
            let started = (u64::from(started.dwHighDateTime) << 32) | u64::from(started.dwLowDateTime);
            Some(Self { pid, started, handle })
        }
    }

    /// Every process now: (pid, pid of its parent).
    pub(super) fn processes() -> Vec<(u32, u32)> {
        let mut list = Vec::new();
        let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return list };
        let snapshot = unsafe { Owned::new(snapshot) };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = unsafe { Process32FirstW(*snapshot, &mut e) };
        while more.is_ok() {
            list.push((e.th32ProcessID, e.th32ParentProcessID));
            more = unsafe { Process32NextW(*snapshot, &mut e) };
        }
        list
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::time::{Duration, Instant};

    fn wait_for(what: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn ends_a_process_and_its_children() {
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/c", "ping -n 60 127.0.0.1 >nul"]).creation_flags(0x0800_0000);
        let mut parent = cmd.spawn().unwrap();
        let pid = parent.id();
        // its children, without the console host that ends by itself
        let children = || win::processes().into_iter().filter(|(_, p)| *p == pid).map(|(c, _)| c).collect::<Vec<_>>();
        assert!(wait_for(|| children().len() >= 2), "cmd started no ping");
        let started = children();
        kill_tree(pid);
        assert_eq!(parent.wait().unwrap().code(), Some(1));
        assert!(wait_for(|| !win::processes().iter().any(|(p, parent)| *parent == pid && started.contains(p))), "a child is still there");
    }

    #[test]
    fn a_process_that_is_gone_is_no_problem() {
        kill_tree(u32::MAX);
        assert!(!session_ending());
    }
}
