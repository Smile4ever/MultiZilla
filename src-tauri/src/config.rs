//! Settings and paths.
//!
//! Everything personal stays in the system's user folder (Windows: %APPDATA%\MultiZilla,
//! macOS: ~/Library/Application Support/MultiZilla, Linux: ~/.config/MultiZilla), never in
//! the project folder: the sessions give full access to your accounts.

use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const APP: &str = "MultiZilla";

pub fn app_dir() -> PathBuf {
    let d = dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join(APP);
    let _ = fs::create_dir_all(&d);
    d
}

fn config_path() -> PathBuf {
    app_dir().join("config.json")
}

/// The defaults.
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

    // -------------------------------------------------------------- IRC servers
    // `irc_servers`: [{"name": "Libera", "host": "irc.libera.chat", …}]; the IRC plugin
    // (plugins/irc) gets them with "start".

    fn irc_servers(&self) -> Vec<Value> {
        self.values.get("irc_servers").and_then(Value::as_array).cloned().unwrap_or_default()
    }

    /// Servers in the settings: then IRC starts with the other networks.
    pub fn has_irc_servers(&self) -> bool {
        self.irc_servers().iter().any(|s| s.get("host").and_then(Value::as_str).is_some_and(|h| !h.trim().is_empty()))
    }

    /// A server out of the settings, by its id (the server part of its chat keys,
    /// "libera-chat"): whether it was there.
    pub fn remove_irc_server(&mut self, id: &str) -> bool {
        let list = self.irc_servers();
        let id_of = |s: &Value| {
            let host = s.get("host").and_then(Value::as_str).unwrap_or("").trim();
            mz_core::slug(s.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or(host))
        };
        let keep: Vec<Value> = list.iter().filter(|s| id_of(s) != id).cloned().collect();
        if keep.len() == list.len() {
            return false;
        }
        self.values.insert("irc_servers".into(), Value::Array(keep));
        true
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}

// ------------------------------------------------------------------ Discord

/// Whether Discord has a saved login: in the plugin's own folder, or still where
/// MultiZilla 0.4 kept it (the plugin moves it at its first start).
pub fn discord_logged_in() -> bool {
    let has = |p: PathBuf| fs::read_to_string(p).is_ok_and(|t| !t.trim().is_empty());
    has(app_dir().join("plugin-data").join("dc").join("discord.token")) || has(app_dir().join("discord.token"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_an_irc_server_by_its_id() {
        let mut cfg = Config { values: serde_json::Map::new(), is_new: false };
        assert!(!cfg.has_irc_servers());
        cfg.values.insert(
            "irc_servers".into(),
            json!([{"name": "Libera Chat", "host": "irc.libera.chat"}, {"name": "", "host": "irc.oftc.net"}]),
        );
        assert!(cfg.has_irc_servers());
        assert!(!cfg.remove_irc_server("libera"));
        assert!(cfg.remove_irc_server("irc-oftc-net"));
        assert!(cfg.remove_irc_server("libera-chat"));
        assert_eq!(cfg.values["irc_servers"], json!([]));
        assert!(!cfg.has_irc_servers());
    }
}

