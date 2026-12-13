//! irc:// and ircs:// links: MultiZilla started with one (or started again with one, which
//! the single instance passes on) opens that channel or person. On Windows MultiZilla can be
//! the program for such links: the installer asks (src-tauri/nsis/hooks.nsh), and
//! Preferences › Networks & accounts › IRC switches it, in the user's own part of the
//! registry (HKCU\Software\Classes\irc and \ircs), as the installer does.

use std::sync::Mutex;

/// The link MultiZilla was started with, until the interface takes it.
static START: Mutex<Option<String>> = Mutex::new(None);

/// An irc:// or ircs:// link among the arguments.
pub fn in_args<S: AsRef<str>>(args: &[S]) -> Option<String> {
    args.iter().map(|a| a.as_ref().trim()).find(|a| {
        let l = a.to_ascii_lowercase();
        l.starts_with("irc://") || l.starts_with("ircs://")
    }).map(String::from)
}

/// Remembers the link of this start (if any) for `take`.
pub fn keep_start_link() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    *START.lock().unwrap() = in_args(&args);
}

/// The link of this start, once.
pub fn take() -> Option<String> {
    START.lock().unwrap().take()
}

#[cfg(windows)]
mod win {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const SCHEMES: [&str; 2] = ["irc", "ircs"];
    /// no console window flashing up for reg.exe
    const NO_WINDOW: u32 = 0x0800_0000;

    fn reg(args: &[&str]) -> Result<String, String> {
        let out = Command::new("reg").args(args).creation_flags(NO_WINDOW).output().map_err(|e| format!("reg: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        if out.status.success() {
            Ok(text)
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }

    fn exe() -> Result<String, String> {
        std::env::current_exe().map(|p| p.display().to_string()).map_err(|e| e.to_string())
    }

    /// The command that opens links, as the installer writes it.
    fn command(exe: &str) -> String {
        format!("\"{exe}\" \"%1\"")
    }

    /// Whether irc:// opens this MultiZilla.
    pub fn registered() -> bool {
        let Ok(exe) = exe() else { return false };
        reg(&["query", r"HKCU\Software\Classes\irc\shell\open\command", "/ve"])
            .map(|out| out.to_lowercase().contains(&exe.to_lowercase()))
            .unwrap_or(false)
    }

    pub fn set(on: bool) -> Result<(), String> {
        let exe = exe()?;
        for scheme in SCHEMES {
            let key = format!(r"HKCU\Software\Classes\{scheme}");
            if on {
                reg(&["add", &key, "/ve", "/d", "URL:IRC Protocol", "/f"])?;
                reg(&["add", &key, "/v", "URL Protocol", "/d", "", "/f"])?;
                reg(&["add", &format!(r"{key}\DefaultIcon"), "/ve", "/d", &format!("\"{exe}\",0"), "/f"])?;
                reg(&["add", &format!(r"{key}\shell\open\command"), "/ve", "/d", &command(&exe), "/f"])?;
            } else {
                // only when it is ours: another IRC program's registration stays
                let ours = reg(&["query", &format!(r"{key}\shell\open\command"), "/ve"]).is_ok_and(|o| o.to_lowercase().contains(&exe.to_lowercase()));
                if ours {
                    reg(&["delete", &key, "/f"])?;
                }
            }
        }
        Ok(())
    }
}

/// Whether MultiZilla opens irc:// links (Windows; elsewhere the desktop decides: false).
pub fn registered() -> bool {
    #[cfg(windows)]
    return win::registered();
    #[cfg(not(windows))]
    false
}

pub fn set(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    return win::set(on);
    #[cfg(not(windows))]
    {
        let _ = on;
        Err(crate::actions::not_possible(std::env::consts::OS, "irc_links"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_link() {
        assert_eq!(in_args(&["--demo", "irc://irc.libera.chat/#rust"]), Some("irc://irc.libera.chat/#rust".into()));
        assert_eq!(in_args(&["IRCS://x/y"]), Some("IRCS://x/y".into()));
        assert_eq!(in_args(&["--lang", "nl"]), None);
    }
}
