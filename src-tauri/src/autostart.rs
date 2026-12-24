//! Starting MultiZilla when you sign in to Windows: the setting "autostart" (on by default,
//! Preferences › General) is a value in the user's own Run key
//! (HKCU\Software\Microsoft\Windows\CurrentVersion\Run), written at every start and when the
//! setting changes, so it follows the program wherever it was installed or moved. The
//! uninstaller removes it (src-tauri/nsis/hooks.nsh). Elsewhere: nothing yet.

#[cfg(windows)]
mod win {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::RegKey;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// the value's name (also in hooks.nsh)
    const NAME: &str = "MultiZilla";

    fn exe() -> Result<String, String> {
        std::env::current_exe().map(|p| p.display().to_string()).map_err(|e| format!("MultiZilla's own path: {e}"))
    }

    pub fn set(on: bool) -> Result<(), String> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu.open_subkey_with_flags(RUN, KEY_READ | KEY_SET_VALUE).map_err(|e| format!(r"Windows registry (HKCU\{RUN}): {e}"))?;
        let exe = exe()?;
        let command = super::command(&exe);
        let now: Option<String> = key.get_value(NAME).ok();
        if on {
            if now.as_deref() != Some(command.as_str()) {
                key.set_value(NAME, &command).map_err(|e| format!(r"Windows registry (HKCU\{RUN}\{NAME}): {e}"))?;
            }
        } else if now.is_some_and(|v| v.to_lowercase().contains(&exe.to_lowercase())) {
            // only when it is this MultiZilla: another copy's entry stays
            key.delete_value(NAME).map_err(|e| format!(r"Windows registry (HKCU\{RUN}\{NAME}): {e}"))?;
        }
        Ok(())
    }
}

/// The command in the Run key.
#[cfg_attr(not(windows), allow(dead_code))]
fn command(exe: &str) -> String {
    format!("\"{exe}\" --autostart")
}

/// Whether the setting is on (absent: on).
pub fn wanted(values: &serde_json::Map<String, serde_json::Value>) -> bool {
    values.get("autostart").and_then(|v| v.as_bool()).unwrap_or(true)
}

/// Makes Windows start MultiZilla at sign-in, or not.
pub fn set(on: bool) -> Result<(), String> {
    #[cfg(windows)]
    return win::set(on);
    #[cfg(not(windows))]
    {
        let _ = on;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn on_unless_switched_off() {
        assert!(wanted(&serde_json::Map::new()));
        assert!(wanted(json!({"autostart": true}).as_object().unwrap()));
        assert!(!wanted(json!({"autostart": false}).as_object().unwrap()));
        assert_eq!(command(r"C:\x\multizilla.exe"), r#""C:\x\multizilla.exe" --autostart"#);
    }
}
