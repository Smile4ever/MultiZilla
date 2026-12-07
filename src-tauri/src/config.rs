//! Settings and paths.
//!
//! Everything personal stays in the system's user folder (Windows: %APPDATA%\MultiZilla,
//! macOS: ~/Library/Application Support/MultiZilla, Linux: ~/.config/MultiZilla), never in
//! the project folder: the sessions give full access to your accounts. The files are the
//! same as in the Python version, so settings, the Discord login and pins carry over.

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const APP: &str = "MultiZilla";

pub fn app_dir() -> PathBuf {
    let d = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join(APP);
    let _ = fs::create_dir_all(&d);
    d
}

/// TDLib's database and files for one Telegram account ("" = the first one).
pub fn tdlib_dir(account: &str) -> PathBuf {
    let name = if account.is_empty() { "tdlib".to_string() } else { format!("tdlib-{account}") };
    app_dir().join(name)
}

fn config_path() -> PathBuf {
    app_dir().join("config.json")
}

/// The defaults; keys and meanings as in the Python version (config.py).
pub fn defaults() -> Map<String, Value> {
    let v = json!({
        "api_id": null,
        "api_hash": null,
        "language": "en",
        "scheme": "Standaard",
        "font_size": 10,
        "show_time": true,
        "show_users": true,
        "show_header": true,
        "open_chats": [],
        "window": null,
        "sash": 170,
        "notify": true,
        "friend_days": 14,
        "tray": true,
        "minimize_to_tray": false,
        "close_to_tray": false,
        "auto_open_private": false,
        "keep_deleted": false,
        "emoji_style": "windows",
        "map_only_telegram": false,
        "spell_check": true,
        "stalk_words": [],
        "notify_online": {},
        "collapse_msgs": true,
        "font_face": "standaard",
        "time_format": "datum",
        "sidebar_right": false,
        "active_chat": null,
        "pinned_tabs": [],
        "spell_langs": null,
        "networks": null,
        "tab_dblclick": "none",
        "account": "",
        "accounts": [""],
        "account_labels": {},
    });
    v.as_object().cloned().unwrap_or_default()
}

pub struct Config {
    pub values: Map<String, Value>,
    pub is_new: bool,
}

impl Config {
    pub fn load() -> Config {
        let path = config_path();
        let mut values = defaults();
        let is_new = !path.exists();
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(&text) {
                for (k, v) in saved {
                    values.insert(k, v);
                }
            }
        }
        Config { values, is_new }
    }

    pub fn save(&self) -> std::io::Result<()> {
        write_atomic(&config_path(), serde_json::to_string_pretty(&self.values)?.as_bytes())
    }

    pub fn get_str(&self, key: &str) -> String {
        self.values.get(key).and_then(Value::as_str).unwrap_or("").to_string()
    }

    /// The networks you use; settings without that choice (older ones): Telegram.
    pub fn networks(&self) -> Vec<String> {
        match self.values.get("networks") {
            Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            _ => vec!["tg".into()],
        }
    }

    pub fn set_network(&mut self, net: &str, on: bool) {
        let mut nets = self.networks();
        let has = nets.iter().any(|n| n == net);
        if has == on {
            return;
        }
        if on {
            nets.push(net.into());
        } else {
            nets.retain(|n| n != net);
        }
        nets.sort_by_key(|n| n != "tg");
        self.values.insert("networks".into(), json!(nets));
        let _ = self.save();
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}

/// api_id and api_hash from telegram.config (lines "key value", also "=" or ":"), in the
/// settings folder or next to the program. None without a valid file.
pub fn read_keyfile() -> Option<(i32, String)> {
    let mut places = vec![app_dir().join("telegram.config")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            places.push(dir.join("telegram.config"));
        }
    }
    places.into_iter().find_map(|p| fs::read_to_string(p).ok().and_then(|t| parse_keyfile(&t)))
}

pub fn parse_keyfile(text: &str) -> Option<(i32, String)> {
    let re = regex::Regex::new(r##"(?im)^\s*(api_id|api_hash)\s*[=:\s]\s*['"]?([^\s'"#]+)"##).ok()?;
    let (mut id, mut hash) = (None, None);
    for c in re.captures_iter(text.trim_start_matches('\u{feff}')) {
        match c[1].to_lowercase().as_str() {
            "api_id" => id = c[2].parse::<i32>().ok(),
            _ => hash = Some(c[2].to_string()),
        }
    }
    match (id, hash) {
        (Some(i), Some(h)) if h.len() == 32 => Some((i, h)),
        _ => None,
    }
}

// ------------------------------------------------------------------ Discord files

fn token_path() -> PathBuf {
    app_dir().join("discord.token")
}

pub fn read_token() -> Option<String> {
    fs::read_to_string(token_path()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

pub fn save_token(token: &str) {
    let path = token_path();
    if write_atomic(&path, token.trim().as_bytes()).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600)); // only you
        }
    }
}

pub fn forget_token() {
    let _ = fs::remove_file(token_path());
}

/// Discord chats pinned in MultiZilla (Discord has no pinned chats), most recent first.
pub fn read_pins() -> Vec<String> {
    fs::read_to_string(app_dir().join("discord_pins.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok())
        .map(|v| {
            v.into_iter()
                .filter_map(|x| match x {
                    Value::String(s) => Some(s),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_pins(pins: &[String]) {
    if let Ok(text) = serde_json::to_string(pins) {
        let _ = write_atomic(&app_dir().join("discord_pins.json"), text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyfile_formats() {
        let h = "0123456789abcdef0123456789abcdef";
        assert_eq!(parse_keyfile(&format!("api_id 123\napi_hash {h}\n")), Some((123, h.into())));
        assert_eq!(parse_keyfile(&format!("API_ID = '123'\napi_hash: \"{h}\"")), Some((123, h.into())));
        assert_eq!(parse_keyfile("api_id 123\napi_hash short"), None);
        assert_eq!(parse_keyfile(""), None);
    }
}
