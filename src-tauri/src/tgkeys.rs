//! Telegram's API key lives in environment variables, never in the settings:
//! MZ_TELEGRAM_API_ID and MZ_TELEGRAM_API_HASH. The Telegram plugin reads them when it
//! starts (MultiZilla's process environment is passed on to it), and falls back to the key
//! built into it at compile time (the same names, see plugins/telegram).
//!
//! On Windows they are user variables (HKCU\Environment): MultiZilla reads them from the
//! registry at the start, so a key set after Explorer started still counts, and the login's
//! "keys" step writes them there. Elsewhere an environment variable can't be set for good
//! from a program, so the login explains how to set them.

use serde_json::{Map, Value};

pub const ID: &str = "MZ_TELEGRAM_API_ID";
pub const HASH: &str = "MZ_TELEGRAM_API_HASH";

/// A key as the user types it: a positive number and 32 hexadecimal characters.
pub fn valid(api_id: i64, api_hash: &str) -> Result<(), String> {
    if api_id <= 0 || api_id > i32::MAX as i64 {
        return Err("api_id is a positive number".into());
    }
    if api_hash.len() != 32 || !api_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("api_hash has 32 characters (0-9, a-f)".into());
    }
    Ok(())
}

#[cfg(windows)]
fn set_env(name: &str, value: &str) {
    // only at the start and from the login step, before or between plugin starts
    std::env::set_var(name, value);
}

fn in_env(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.trim().is_empty())
}

#[cfg(windows)]
fn environment_key() -> std::io::Result<winreg::RegKey> {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey("Environment").map(|(k, _)| k)
}

#[cfg(windows)]
fn from_registry(name: &str) -> Option<String> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey("Environment").ok()?;
    key.get_value::<String, _>(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// At the start: the user variables from the registry into MultiZilla's environment, so the
/// Telegram plugin gets them even when MultiZilla was started before they were set.
pub fn load() {
    #[cfg(windows)]
    for name in [ID, HASH] {
        if !in_env(name) {
            if let Some(v) = from_registry(name) {
                set_env(name, &v);
            }
        }
    }
}

/// Saves the key the user entered in the login: as user variables on Windows, and in
/// MultiZilla's own environment for the plugin. Elsewhere: an error that says what to do.
pub fn save(api_id: i64, api_hash: &str) -> Result<(), String> {
    valid(api_id, api_hash)?;
    #[cfg(windows)]
    {
        let key = environment_key().map_err(|e| format!("Windows registry (HKCU\\Environment): {e}"))?;
        key.set_value(ID, &api_id.to_string()).map_err(|e| format!("{ID}: {e}"))?;
        key.set_value(HASH, &api_hash.to_string()).map_err(|e| format!("{HASH}: {e}"))?;
        set_env(ID, &api_id.to_string());
        set_env(HASH, api_hash);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err(format!("Set the environment variables {ID} and {HASH} (for example in ~/.profile) and start MultiZilla again."))
    }
}

/// Settings of MultiZilla 0.6 and older kept the key ("api_id", "api_hash"): they go. On
/// Windows the key moves to the user variables first, unless those already hold one.
/// True when the settings changed (and must be saved).
pub fn take_from_settings(values: &mut Map<String, Value>) -> bool {
    let id = values.remove("api_id");
    let hash = values.remove("api_hash");
    let changed = id.is_some() || hash.is_some();
    if let (Some(id), Some(hash)) = (id.as_ref().and_then(Value::as_i64), hash.as_ref().and_then(Value::as_str)) {
        let have = in_env(ID) && in_env(HASH);
        if !have && valid(id, hash).is_ok() {
            match save(id, hash) {
                Ok(()) => log::info!("Telegram: API key moved from the settings to {ID} and {HASH}"),
                Err(e) => log::warn!("Telegram: API key removed from the settings, not kept: {e}"),
            }
        } else {
            log::info!("Telegram: API key removed from the settings");
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_key_is_a_number_and_32_hex_characters() {
        assert!(valid(12345, "0123456789abcdef0123456789ABCDEF").is_ok());
        assert!(valid(0, "0123456789abcdef0123456789abcdef").is_err());
        assert!(valid(12345, "0123456789abcdef0123456789abcdeg").is_err());
        assert!(valid(12345, "short").is_err());
    }

    #[test]
    fn settings_without_a_key_stay_as_they_are() {
        let mut v = json!({"language": "nl", "api_id": null, "api_hash": null}).as_object().cloned().unwrap();
        // nulls (the old defaults) go too, without touching the environment
        assert!(take_from_settings(&mut v));
        assert_eq!(Value::Object(v.clone()), json!({"language": "nl"}));
        assert!(!take_from_settings(&mut v));
    }
}
