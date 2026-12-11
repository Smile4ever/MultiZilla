//! What telegram.rs had from MultiZilla itself when it lived there: events for the
//! interface, the settings, and where TDLib keeps its data. Now each of them is a line to
//! MultiZilla (docs/plugins/README.md, *MultiZilla's own plugins*).

use serde::Serialize;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// MultiZilla's settings that Telegram uses (all but friend_days are saved in
/// plugin-data/tg/config.json). MultiZilla sends them with "start" (and again when they
/// change in Preferences); what the plugin changes goes back with a "config" event, and
/// MultiZilla writes the file (it is the only one that does).
pub const KEYS: &[&str] = &["account", "accounts", "account_labels", "account_users", "tg_nets", "friend_days"];

/// MultiZilla on the other end of stdout.
pub struct Host {
    out: mpsc::UnboundedSender<String>,
}

impl Host {
    pub fn new(out: mpsc::UnboundedSender<String>) -> Arc<Host> {
        Arc::new(Host { out })
    }

    /// One line to MultiZilla: an event or an answer.
    pub fn send(&self, v: Value) {
        let _ = self.out.send(v.to_string());
    }

    /// An event for the interface, under the interface's own name ("chats", "tg-auth", …):
    /// MultiZilla passes it on as it is (only for its own plugins).
    pub fn emit<S: Serialize>(&self, ev: &str, payload: S) -> Result<(), String> {
        let payload = serde_json::to_value(payload).map_err(|e| e.to_string())?;
        self.send(json!({"event": "ui", "name": ev, "payload": payload}));
        Ok(())
    }
}

/// Telegram's part of MultiZilla's settings, as telegram.rs used config.json before.
pub struct Config {
    pub values: Map<String, Value>,
    host: Arc<Host>,
}

impl Config {
    pub fn new(host: Arc<Host>) -> Config {
        Config { values: Map::new(), host }
    }

    pub fn get_str(&self, key: &str) -> String {
        self.values.get(key).and_then(Value::as_str).unwrap_or("").to_string()
    }

    /// Takes over what MultiZilla sent (only Telegram's keys).
    pub fn update(&mut self, values: &Value) {
        if let Some(map) = values.as_object() {
            for k in KEYS {
                if let Some(v) = map.get(*k) {
                    self.values.insert(k.to_string(), v.clone());
                }
            }
        }
    }

    /// Sends Telegram's settings to MultiZilla, which saves them.
    pub fn save(&self) -> std::io::Result<()> {
        let values: Map<String, Value> = KEYS.iter().filter_map(|k| self.values.get(*k).map(|v| (k.to_string(), v.clone()))).collect();
        self.host.send(json!({"event": "config", "values": values}));
        Ok(())
    }

    /// Telegram on or off in the networks you use (MultiZilla keeps that list).
    pub fn set_network(&mut self, net: &str, on: bool) {
        self.host.send(json!({"event": "network", "net": net, "on": on}));
    }
}

static SETTINGS_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// MultiZilla's settings folder, from the plugin's data folder (<settings>/plugin-data/tg).
/// TDLib's databases stay where MultiZilla kept them before Telegram became a plugin, so
/// nobody has to log in again.
pub fn set_settings_dir(data_dir: &std::path::Path) {
    if let Some(dir) = data_dir.parent().and_then(|d| d.parent()) {
        *SETTINGS_DIR.lock().unwrap() = Some(dir.to_path_buf());
    }
}

/// TDLib's database and files for one Telegram account ("" = the first one).
pub fn tdlib_dir(account: &str) -> PathBuf {
    let name = if account.is_empty() { "tdlib".to_string() } else { format!("tdlib-{account}") };
    SETTINGS_DIR.lock().unwrap().clone().unwrap_or_else(|| PathBuf::from(".")).join(name)
}
