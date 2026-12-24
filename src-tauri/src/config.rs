//! Settings and paths.
//!
//! Everything personal stays in the system's user folder (Windows: %APPDATA%\MultiZilla,
//! macOS: ~/Library/Application Support/MultiZilla, Linux: ~/.config/MultiZilla), never in
//! the project folder: the sessions give full access to your accounts.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const APP: &str = "MultiZilla";

/// Android: the app's own settings and cache folders (Tauri knows them; `dirs` doesn't),
/// set once at the start before anything reads the settings.
#[cfg(mobile)]
static MOBILE_DIRS: std::sync::OnceLock<(PathBuf, PathBuf)> = std::sync::OnceLock::new();

#[cfg(mobile)]
pub fn set_mobile_dirs(config: PathBuf, cache: PathBuf) {
    // the plugin programs inherit these: their temporary files and $HOME in the app's folders
    // (std's default temporary folder on Android, /data/local/tmp, is not the app's)
    let tmp = cache.join(APP);
    let _ = fs::create_dir_all(&tmp);
    std::env::set_var("TMPDIR", &tmp);
    std::env::set_var("HOME", &config);
    let _ = MOBILE_DIRS.set((config, cache));
}

/// Temporary files (Android: the app's cache folder).
pub fn temp_base() -> PathBuf {
    #[cfg(mobile)]
    if let Some((_, cache)) = MOBILE_DIRS.get() {
        return cache.clone();
    }
    std::env::temp_dir()
}

pub fn app_dir() -> PathBuf {
    #[cfg(mobile)]
    let base = MOBILE_DIRS.get().map(|(c, _)| c.clone());
    #[cfg(not(mobile))]
    let base: Option<PathBuf> = None;
    let d = base.or_else(dirs::config_dir).unwrap_or_else(|| PathBuf::from(".")).join(APP);
    let _ = fs::create_dir_all(&d);
    d
}

fn config_path() -> PathBuf {
    app_dir().join("config.json")
}

/// The defaults.
pub fn defaults() -> Map<String, Value> {
    let v = json!({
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
        // "own": MultiZilla's notification window in the corner; "system": Windows' own
        "notify_style": "own",
        // "emesene": the classic smileys; "system": the system's emoji
        "emoticons": "emesene",
        // once a day, a look on GitHub for a newer release (Preferences › General)
        "update_check": true,
        // Windows starts MultiZilla when you sign in (src-tauri/src/autostart.rs)
        "autostart": true,
        // groups not opened for this many days fold away under "Rarely read" (0: never)
        "rare_days": 28,
        // Discord servers unfolded in the chat list (folded by default)
        "open_servers": [],
        "friend_days": 14,
        "tray": true,
        "minimize_to_tray": false,
        // the web engine of the interface: "webview" (the system's) or "servo" (Windows,
        // experimental); read at the start
        "engine": "webview",
        "close_to_tray": false,
        "auto_open_private": false,
        "keep_deleted": false,
        "emoji_style": "windows",
        "map_only_telegram": false,
        "spell_check": true,
        "stalk_words": [],
        "notify_online": [],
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

// ------------------------------------------------------------------ one file per plugin
//
// In memory (and for the interface) the settings are one map, as they always were: the
// plugins' blocks under "plugins", Telegram's and IRC's keys among MultiZilla's own. On disk
// config.json keeps only MultiZilla's own settings; each plugin's part goes to
// plugin-data/<id>/config.json: its block ("enabled", "settings"), its own keys below, the
// version it last ran ("version_seen") and, for one more account of a plugin, "account_of".

/// Settings that belong to one plugin: (key in the settings map, plugin, key in its file).
/// "api_id" and "api_hash" only to read settings of 0.6 and older: tgkeys takes them out.
const PLUGIN_KEYS: &[(&str, &str, &str)] = &[
    ("api_id", "tg", "api_id"),
    ("api_hash", "tg", "api_hash"),
    ("account", "tg", "account"),
    ("accounts", "tg", "accounts"),
    ("account_labels", "tg", "account_labels"),
    ("account_users", "tg", "account_users"),
    ("tg_nets", "tg", "nets"),
    ("irc_servers", "irc", "servers"),
    ("irc_joins", "irc", "joins"),
];

/// A plugin's file name in its data folder (plugins must not use it themselves).
const PLUGIN_FILE: &str = "config.json";

fn plugin_file(id: &str) -> PathBuf {
    app_dir().join("plugin-data").join(id).join(PLUGIN_FILE)
}

/// A plugin id that can be a folder name (and nothing else, such as "..").
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The settings map split in MultiZilla's own part and one part per plugin. A plugin key
/// that still has its default stays out, so a plugin you don't use gets no file.
fn split(values: &Map<String, Value>) -> (Map<String, Value>, BTreeMap<String, Map<String, Value>>) {
    let defaults = defaults();
    let mut app = values.clone();
    let mut per: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    if let Some(Value::Object(blocks)) = app.remove("plugins") {
        for (id, block) in blocks {
            if let Value::Object(b) = block {
                per.entry(id).or_default().extend(b);
            }
        }
    }
    for (key, id, name) in PLUGIN_KEYS {
        if let Some(v) = app.remove(*key) {
            if defaults.get(*key).unwrap_or(&Value::Null) != &v {
                per.entry(id.to_string()).or_default().insert(name.to_string(), v);
            }
        }
    }
    if let Some(Value::Object(seen)) = app.remove("plugin_versions") {
        for (id, v) in seen {
            per.entry(id).or_default().insert("version_seen".into(), v);
        }
    }
    if let Some(Value::Array(accounts)) = app.remove("plugin_accounts") {
        for a in accounts {
            if let (Some(id), Some(of)) = (a["id"].as_str(), a["of"].as_str()) {
                per.entry(id.to_string()).or_default().insert("account_of".into(), json!(of));
            }
        }
    }
    (app, per)
}

/// The plugins' parts back into the settings map (the reverse of split).
fn join(values: &mut Map<String, Value>, per: BTreeMap<String, Map<String, Value>>) {
    let mut blocks = Map::new();
    let mut seen = Map::new();
    let mut accounts = Vec::new();
    for (id, mut part) in per {
        for (key, of, name) in PLUGIN_KEYS {
            if *of == id {
                if let Some(v) = part.remove(*name) {
                    values.insert(key.to_string(), v);
                }
            }
        }
        if let Some(v) = part.remove("version_seen") {
            seen.insert(id.clone(), v);
        }
        if let Some(of) = part.remove("account_of") {
            accounts.push(json!({"id": id, "of": of}));
        }
        if !part.is_empty() {
            blocks.insert(id, Value::Object(part));
        }
    }
    for (key, v) in [("plugins", Value::Object(blocks)), ("plugin_versions", Value::Object(seen)), ("plugin_accounts", Value::Array(accounts))] {
        if v.as_object().is_some_and(|o| !o.is_empty()) || v.as_array().is_some_and(|a| !a.is_empty()) {
            values.insert(key.into(), v);
        }
    }
}

/// The plugins' files in plugin-data: id → its part.
fn read_plugin_files() -> BTreeMap<String, Map<String, Value>> {
    let mut out = BTreeMap::new();
    let Ok(entries) = fs::read_dir(app_dir().join("plugin-data")) else { return out };
    for e in entries.flatten() {
        let id = e.file_name().to_string_lossy().to_string();
        let path = e.path().join(PLUGIN_FILE);
        if !valid_id(&id) || !path.is_file() {
            continue;
        }
        match fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())) {
            Ok(Value::Object(part)) => {
                out.insert(id, part);
            }
            Ok(_) => log::warn!("settings of {id}: {} is not a JSON object", path.display()),
            Err(e) => log::warn!("settings of {id}: {}: {e}", path.display()),
        }
    }
    out
}

pub struct Config {
    pub values: Map<String, Value>,
    pub is_new: bool,
    /// The plugins whose file the last load or save saw: a plugin that is gone from the
    /// settings since then loses its file.
    files: BTreeSet<String>,
    /// config.json still had plugin settings of its own (MultiZilla 0.5 and older).
    moved: bool,
}

impl Config {
    pub fn load() -> Config {
        let path = config_path();
        let is_new = !path.exists();
        let mut per = read_plugin_files();
        let files = per.keys().cloned().collect();
        let mut app = Map::new();
        let mut moved = false;
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(Value::Object(saved)) = serde_json::from_str::<Value>(&text) {
                // plugin settings still in config.json win over the files: an older
                // MultiZilla wrote them after this one did
                let (own, old) = split(&saved);
                moved = !old.is_empty();
                for (id, part) in old {
                    per.entry(id).or_default().extend(part);
                }
                app = own;
            }
        }
        let mut values = defaults();
        values.extend(app);
        join(&mut values, per);
        Config { values, is_new, files, moved }
    }

    /// Settings that came from an older config.json are written into the plugins' own
    /// files now, once (only MultiZilla itself does this, not the guard).
    pub fn save_if_moved(&mut self) {
        if !self.moved {
            return;
        }
        match self.save() {
            Ok(()) => log::info!("settings: each plugin's part moved from config.json to plugin-data/<id>/{PLUGIN_FILE}"),
            Err(e) => log::warn!("settings: plugin parts not moved: {e}"),
        }
    }

    /// config.json, then each plugin's file (only the ones that changed).
    pub fn save(&mut self) -> std::io::Result<()> {
        let (app, per) = split(&self.values);
        write_atomic(&config_path(), serde_json::to_string_pretty(&app)?.as_bytes())?;
        for (id, part) in &per {
            if !valid_id(id) {
                log::warn!("settings of \"{id}\" not saved: not a valid plugin id");
                continue;
            }
            let path = plugin_file(id);
            let text = serde_json::to_string_pretty(part)?;
            if fs::read_to_string(&path).is_ok_and(|t| t == text) {
                continue;
            }
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            write_atomic(&path, text.as_bytes())?;
        }
        for id in self.files.iter().filter(|id| !per.contains_key(*id)) {
            let _ = fs::remove_file(plugin_file(id));
        }
        self.files = per.keys().filter(|id| valid_id(id)).cloned().collect();
        self.moved = false;
        Ok(())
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

/// Whether one more Discord account ("dc-2", …) has a saved login in its own folder.
pub fn discord_account_logged_in(net: &str) -> bool {
    fs::read_to_string(app_dir().join("plugin-data").join(net).join("discord.token")).is_ok_and(|t| !t.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_an_irc_server_by_its_id() {
        let mut cfg = Config { values: serde_json::Map::new(), is_new: false, files: BTreeSet::new(), moved: false };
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

    /// A config.json of MultiZilla 0.5: everything in one map.
    fn old_style() -> Map<String, Value> {
        json!({
            "language": "nl",
            "networks": ["tg", "irc"],
            "api_id": 123,
            "api_hash": "0123456789abcdef0123456789abcdef",
            "accounts": [""],
            "tg_nets": {"work": "tg-2"},
            "irc_servers": [{"name": "Libera", "host": "irc.libera.chat"}],
            "irc_joins": true,
            "plugins": {"matrix": {"enabled": true, "settings": {"homeserver": "matrix.org"}}, "matrix-2": {"enabled": false, "settings": {}}},
            "plugin_versions": {"weather": "1.2"},
            "plugin_accounts": [{"id": "matrix-2", "of": "matrix"}],
        })
        .as_object()
        .cloned()
        .unwrap()
    }

    #[test]
    fn each_plugin_gets_its_own_part() {
        let (app, per) = split(&old_style());
        assert_eq!(Value::Object(app), json!({"language": "nl", "networks": ["tg", "irc"]}));
        // "accounts" still has its default: it stays out
        assert_eq!(
            Value::Object(per["tg"].clone()),
            json!({"api_id": 123, "api_hash": "0123456789abcdef0123456789abcdef", "nets": {"work": "tg-2"}})
        );
        assert_eq!(Value::Object(per["irc"].clone()), json!({"servers": [{"name": "Libera", "host": "irc.libera.chat"}], "joins": true}));
        assert_eq!(Value::Object(per["matrix-2"].clone()), json!({"enabled": false, "settings": {}, "account_of": "matrix"}));
        assert_eq!(Value::Object(per["weather"].clone()), json!({"version_seen": "1.2"}));
    }

    #[test]
    fn the_parts_join_into_the_same_settings() {
        let old = old_style();
        let (app, per) = split(&old);
        let mut values = app;
        join(&mut values, per);
        let mut expected = old;
        expected.remove("accounts"); // a default: on load it comes from defaults()
        assert_eq!(Value::Object(values), Value::Object(expected));
    }

    #[test]
    fn a_plugin_id_is_a_plain_folder_name() {
        assert!(valid_id("matrix-2") && valid_id("tg") && valid_id("my_plugin"));
        assert!(!valid_id("") && !valid_id("..") && !valid_id("a/b") && !valid_id("a\\b"));
    }
}

