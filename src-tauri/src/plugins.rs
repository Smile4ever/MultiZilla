//! Plugins: more chat networks, each as a program of its own (any language) that talks to
//! MultiZilla in JSON lines over its stdin and stdout, a little like a language server in an
//! editor. A plugin that crashes takes nothing else down, and a 32-bit plugin (one that
//! loads libpurple with old Pidgin plugins, say) works next to 64-bit MultiZilla.
//!
//! A plugin is a folder with a `plugin.json`, in `plugins` under the settings folder
//! (%APPDATA%\MultiZilla\plugins) or next to multizilla.exe. The protocol, with an example
//! plugin: docs/plugins.md. Its chats are "<plugin id>:<chat id>" and its network is the id.
//!
//! MultiZilla keeps the messages of this session per chat (as for IRC), so a plugin only
//! has to report what happens; history, editing, reactions and `act` are optional.

use crate::config::{self, Config};
use crate::format;
use crate::model::{Chat, Identity, Message, ReplyTo};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

type R<T> = Result<T, String>;

/// messages kept per chat
const KEEP: usize = 500;
/// how long MultiZilla waits for an answer
const WAIT: Duration = Duration::from_secs(20);
/// a plugin that hasn't answered "start" by then is reported as not responding
const START_WAIT: Duration = Duration::from_secs(10);
/// network ids a plugin can't take
const RESERVED: &[&str] = &["tg", "dc", "irc", "all", "net", "home", "plugin", "plugins"];

/// How a built-in plugin starts: it gets the settings and where its answers and events go
/// (one JSON object per string), and gives back where MultiZilla's questions go.
pub type Starter = fn(Arc<Mutex<Config>>, mpsc::UnboundedSender<String>) -> mpsc::UnboundedSender<String>;

/// Where a plugin comes from, which decides whether it may start without asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// compiled into MultiZilla (IRC, Matrix)
    Builtin,
    /// next to multizilla.exe: placed by the installer, so chosen by installing
    Installed,
    /// in the settings folder: put there by the user (or by another program), so it only
    /// starts once the user has said yes
    User,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Builtin => "builtin",
            Origin::Installed => "installed",
            Origin::User => "user",
        }
    }
}

/// What `plugin.json` says (or a built-in plugin about itself).
#[derive(Clone, Debug)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// program and arguments; a first word that is a file in the plugin's folder runs from there
    pub command: Vec<String>,
    /// fields for Preferences › Plugins: [{"key", "label", "type", "default"}]
    pub settings: Vec<Value>,
    pub dir: PathBuf,
    /// compiled into MultiZilla (IRC): no program, no plugin.json
    pub builtin: Option<Starter>,
    /// one more account of another plugin ("matrix-2" of "matrix"): the same program,
    /// settings and data of its own
    pub account_of: Option<String>,
    pub origin: Origin,
}

impl Manifest {
    pub fn builtin(id: &str, name: &str, description: &str, start: Starter) -> Manifest {
        Manifest {
            id: id.into(),
            name: name.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            description: description.into(),
            command: vec![],
            settings: vec![],
            dir: PathBuf::new(),
            builtin: Some(start),
            account_of: None,
            origin: Origin::Builtin,
        }
    }

    pub fn read(dir: &Path) -> R<Manifest> {
        let text = std::fs::read_to_string(dir.join("plugin.json")).map_err(|e| format!("{}: {e}", dir.display()))?;
        Self::parse(&text, dir)
    }

    pub fn parse(text: &str, dir: &Path) -> R<Manifest> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("{}: plugin.json: {e}", dir.display()))?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        let id = s("id");
        if !valid_id(&id) {
            return Err(format!("{}: plugin.json: id \"{id}\" must be lowercase letters, digits, - or _ (not {})", dir.display(), RESERVED.join(", ")));
        }
        let command: Vec<String> = match v.get("command") {
            Some(Value::String(c)) => vec![c.clone()],
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
            _ => vec![],
        };
        if command.is_empty() || command[0].trim().is_empty() {
            return Err(format!("{}: plugin.json: no \"command\"", dir.display()));
        }
        Ok(Manifest {
            name: Some(s("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
            id,
            version: s("version"),
            description: s("description"),
            command,
            settings: v.get("settings").and_then(Value::as_array).cloned().unwrap_or_default(),
            dir: dir.to_path_buf(),
            builtin: None,
            account_of: None,
            // discover() knows the folder; a plugin.json on its own counts as the user's
            origin: Origin::User,
        })
    }

    /// Account `n` of this plugin, under the id `<plugin>-<n>`.
    fn account(&self, n: u32) -> Manifest {
        let mut m = self.clone();
        m.id = format!("{}-{n}", self.id);
        m.name = format!("{} {n}", self.name);
        m.account_of = Some(self.id.clone());
        m
    }

    fn program(&self) -> PathBuf {
        let local = self.dir.join(&self.command[0]);
        if local.is_file() {
            local
        } else {
            PathBuf::from(&self.command[0])
        }
    }
}

/// Whether a plugin may run when nobody decided about it yet.
fn default_on(origin: Origin) -> bool {
    origin == Origin::Installed
}

pub fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some('a'..='z'))
        && id.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && !RESERVED.contains(&id)
}

/// Where plugins live: the settings folder first, then next to the program.
pub fn folders() -> Vec<PathBuf> {
    let mut out = vec![config::app_dir().join("plugins")];
    if let Some(exe) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("plugins"))) {
        out.push(exe);
    }
    out
}

/// Every plugin found (the first one with an id wins), and what was wrong with the others.
pub fn discover() -> (Vec<Manifest>, Vec<String>) {
    let (mut found, mut bad) = (Vec::<Manifest>::new(), Vec::new());
    for (i, folder) in folders().into_iter().enumerate() {
        // folders(): the settings folder first, then the one next to the program
        let origin = if i == 0 { Origin::User } else { Origin::Installed };
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join("plugin.json").is_file()).collect();
        dirs.sort();
        for dir in dirs {
            match Manifest::read(&dir) {
                Ok(m) if found.iter().any(|f| f.id == m.id) => bad.push(format!("{}: id \"{}\" is already taken", dir.display(), m.id)),
                Ok(m) => found.push(Manifest { origin, ..m }),
                Err(e) => bad.push(e),
            }
        }
    }
    (found, bad)
}

#[derive(Default)]
struct Proc {
    tx: Option<mpsc::UnboundedSender<String>>,
    pending: HashMap<u64, oneshot::Sender<R<Value>>>,
    next: u64,
    /// one per start: the reader of an older process stops reporting
    generation: u64,
    running: bool,
    connected: bool,
    text: String,
    identity: Option<Identity>,
    /// the process, until it has ended (then None: its number may go to another program)
    pid: Option<u32>,
    exited: Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Default)]
struct State {
    procs: HashMap<String, Proc>,
    chats: HashMap<String, Chat>,
    history: HashMap<String, VecDeque<Message>>,
    /// the history changed since it was last written to disk
    dirty: bool,
    seq: u64,
}

/// IRC and plugin messages, kept between sessions (the last KEEP of each chat).
fn history_path() -> PathBuf {
    config::app_dir().join("history.json")
}

fn load_history() -> HashMap<String, VecDeque<Message>> {
    std::fs::read(history_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<HashMap<String, VecDeque<Message>>>(&b).ok())
        .unwrap_or_default()
}

pub struct Plugins {
    app: AppHandle,
    cfg: Arc<Mutex<Config>>,
    /// never held while taking another lock
    list: Mutex<Vec<Manifest>>,
    problems: Vec<String>,
    st: Mutex<State>,
}

/// The part of a chat key after "<plugin>:".
fn local(key: &str) -> &str {
    key.split_once(':').map(|(_, id)| id).unwrap_or(key)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A chat as a plugin reports it.
pub fn chat_from(net: &str, v: &Value) -> Option<Chat> {
    let id = id_of(v.get("id")?)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
    let i = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
    let b = |k: &str| v.get(k).and_then(Value::as_bool);
    let kind = s("kind").filter(|k| ["private", "group", "channel", "bot"].contains(&k.as_str())).unwrap_or_else(|| "private".into());
    Some(Chat {
        key: format!("{net}:{id}"),
        net: net.to_string(),
        title: s("title").filter(|t| !t.is_empty()).unwrap_or_else(|| id.clone()),
        username: s("username"),
        user_id: s("user_id"),
        unread: i("unread"),
        mentions: i("mentions"),
        muted: b("muted").unwrap_or(false),
        pinned: b("pinned").unwrap_or(false),
        archived: b("archived").unwrap_or(false),
        rank: i("rank"),
        last_text: s("last_text").unwrap_or_default(),
        // only a web address: a plugin has no business pointing at files on this computer
        photo: s("photo").filter(|p| p.starts_with("https://")),
        contact: b("contact").unwrap_or(false),
        friend: b("friend").unwrap_or(false),
        online: b("online").unwrap_or(false),
        server: s("server"),
        can_send: b("can_send").unwrap_or(true),
        id,
        kind,
        ..Default::default()
    })
}

/// Ids may come as text or as a number.
fn id_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A message as a plugin reports it. Plain text only: MultiZilla makes the HTML itself
/// (links clickable), so a plugin can't put markup or scripts in the window.
pub fn message_from(net: &str, chat_id: &str, v: &Value, seq: u64) -> Message {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
    let text = s("text").unwrap_or_default();
    let kind = s("kind").filter(|k| ["msg", "join", "part", "service"].contains(&k.as_str())).unwrap_or_else(|| "msg".into());
    Message {
        chat: format!("{net}:{chat_id}"),
        id: v.get("id").and_then(id_of).unwrap_or_else(|| format!("local-{seq}")),
        date: v.get("date").and_then(Value::as_i64).filter(|d| *d > 0).unwrap_or_else(now),
        sender_id: v.get("sender_id").and_then(id_of),
        sender: s("sender").unwrap_or_default(),
        out: v.get("out").and_then(Value::as_bool).unwrap_or(false),
        html: format::linkify(&text),
        text,
        kind,
        edited: v.get("edited").and_then(Value::as_bool).unwrap_or(false),
        mentioned: v.get("mentioned").and_then(Value::as_bool).unwrap_or(false),
        reply: v.get("reply_to").and_then(id_of).map(|id| ReplyTo { id, sender: String::new(), snippet: String::new() }),
        read: true,
        ..Default::default()
    }
}

impl Plugins {
    pub fn new(app: AppHandle, cfg: Arc<Mutex<Config>>) -> Arc<Self> {
        let (found, problems) = discover();
        // the built-in ones first: their ids are reserved, so nothing found can take them
        let mut list: Vec<Manifest> = [crate::irc::manifest(), crate::matrix::manifest()].into_iter().chain(found).collect();
        // more accounts of a plugin, as config.json lists them: [{"id": "matrix-2", "of": "matrix"}]
        let accounts = cfg.lock().unwrap().values.get("plugin_accounts").and_then(Value::as_array).cloned().unwrap_or_default();
        for a in accounts {
            let (Some(id), Some(of)) = (a["id"].as_str(), a["of"].as_str()) else { continue };
            let n = id.strip_prefix(of).and_then(|r| r.strip_prefix('-')).and_then(|n| n.parse::<u32>().ok());
            let base = list.iter().find(|m| m.id == of && m.account_of.is_none()).cloned();
            match (n, base) {
                (Some(n), Some(b)) if !list.iter().any(|m| m.id == id) => list.push(b.account(n)),
                _ => log::warn!("plugin account {id} of {of}: skipped"),
            }
        }
        for p in &problems {
            log::warn!("plugin: {p}");
        }
        for m in &list {
            log::info!("plugin {} ({}) in {}", m.id, m.name, m.dir.display());
        }
        // what was said before: back from disk (unless switched off in Preferences); ids that
        // MultiZilla makes up itself start from the clock, so they don't meet the old ones
        let keep = cfg.lock().unwrap().values.get("keep_history").and_then(Value::as_bool).unwrap_or(true);
        let st = State { history: if keep { load_history() } else { HashMap::new() }, seq: now() as u64 * 1000, ..Default::default() };
        let me = Arc::new(Plugins { app, cfg, list: Mutex::new(list), problems, st: Mutex::new(st) });
        let saver = Arc::downgrade(&me);
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                match saver.upgrade() {
                    Some(p) => p.save_history(),
                    None => break,
                }
            }
        });
        me
    }

    /// Writes the history when it changed; switched off, the file goes away.
    pub fn save_history(&self) {
        let keep = self.cfg.lock().unwrap().values.get("keep_history").and_then(Value::as_bool).unwrap_or(true);
        if !keep {
            let _ = std::fs::remove_file(history_path());
            return;
        }
        let data = {
            let mut st = self.st.lock().unwrap();
            if !st.dirty {
                return;
            }
            st.dirty = false;
            serde_json::to_vec(&st.history)
        };
        match data {
            Ok(d) => {
                if let Err(e) = config::write_atomic(&history_path(), &d) {
                    log::warn!("history: {e}");
                }
            }
            Err(e) => log::warn!("history: {e}"),
        }
    }

    fn all(&self) -> Vec<Manifest> {
        self.list.lock().unwrap().clone()
    }

    fn emit(&self, ev: &str, payload: Value) {
        let _ = self.app.emit(ev, payload);
    }

    fn manifest(&self, id: &str) -> Option<Manifest> {
        self.list.lock().unwrap().iter().find(|m| m.id == id).cloned()
    }

    /// One more account of a plugin (Matrix, …): its new id, switched off until it has
    /// settings.
    pub fn add_account(&self, of: &str) -> R<String> {
        let base = self.manifest(of).filter(|m| m.account_of.is_none() && m.id != crate::irc::ID && !m.settings.is_empty());
        let base = base.ok_or_else(|| format!("{of}: {}", tr!("no more than one account")))?;
        let m = {
            let mut list = self.list.lock().unwrap();
            let n = (2..).find(|n| !list.iter().any(|m| m.id == format!("{of}-{n}"))).unwrap_or(2);
            let m = base.account(n);
            list.push(m.clone());
            m
        };
        let mut cfg = self.cfg.lock().unwrap();
        let mut accounts = cfg.values.get("plugin_accounts").and_then(Value::as_array).cloned().unwrap_or_default();
        accounts.push(json!({"id": m.id, "of": of}));
        cfg.values.insert("plugin_accounts".into(), json!(accounts));
        let mut all = cfg.values.get("plugins").cloned().filter(Value::is_object).unwrap_or(json!({}));
        all[&m.id] = json!({"enabled": false, "settings": {}});
        cfg.values.insert("plugins".into(), all);
        cfg.save().map_err(|e| e.to_string())?;
        Ok(m.id)
    }

    /// An account away: logged out (if the plugin knows "logout"), stopped, its session
    /// and chats gone. One more account disappears entirely; the plugin's first account
    /// is left empty and switched off, ready to start over.
    pub async fn remove_account(self: &Arc<Self>, id: &str) -> R<()> {
        let m = self.manifest(id).ok_or_else(|| format!("no plugin {id}"))?;
        if id == crate::irc::ID {
            return Err("IRC has servers, not accounts".into());
        }
        let _ = tokio::time::timeout(Duration::from_secs(5), self.call(id, "act", json!({"op": "logout", "chat": null, "args": {}}))).await;
        self.stop(id);
        let _ = std::fs::remove_dir_all(config::app_dir().join("plugin-data").join(id));
        {
            let mut st = self.st.lock().unwrap();
            let prefix = format!("{id}:");
            st.chats.retain(|k, _| !k.starts_with(&prefix));
            st.history.retain(|k, _| !k.starts_with(&prefix));
            st.dirty = true;
            if let Some(p) = st.procs.get_mut(id) {
                p.identity = None;
            }
        }
        self.emit("chats-reset", json!({"net": id}));
        {
            let mut cfg = self.cfg.lock().unwrap();
            let mut all = cfg.values.get("plugins").cloned().filter(Value::is_object).unwrap_or(json!({}));
            if m.account_of.is_some() {
                if let Some(o) = all.as_object_mut() {
                    o.remove(id);
                }
                let accounts: Vec<Value> = cfg
                    .values
                    .get("plugin_accounts")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter(|x| x["id"] != id).cloned().collect())
                    .unwrap_or_default();
                cfg.values.insert("plugin_accounts".into(), json!(accounts));
            } else {
                all[id] = json!({"enabled": false, "settings": {}});
            }
            cfg.values.insert("plugins".into(), all);
            cfg.save().map_err(|e| e.to_string())?;
        }
        if m.account_of.is_some() {
            self.list.lock().unwrap().retain(|x| x.id != id);
            self.st.lock().unwrap().procs.remove(id);
        }
        Ok(())
    }

    /// Forgets the chats and kept messages whose keys start with `prefix` (an IRC server
    /// that was removed: "irc:libera/"); the interface drops them too.
    pub fn forget(&self, prefix: &str) {
        {
            let mut st = self.st.lock().unwrap();
            st.chats.retain(|k, _| !k.starts_with(prefix));
            st.history.retain(|k, _| !k.starts_with(prefix));
            st.dirty = true;
        }
        let net = prefix.split(':').next().unwrap_or("");
        self.emit("chats-reset", json!({"net": net, "prefix": prefix}));
    }

    /// The plugin a chat key ("<id>:…") or network id belongs to.
    pub fn owns(&self, key_or_net: &str) -> Option<String> {
        let net = key_or_net.split(':').next().unwrap_or("");
        self.manifest(net).map(|m| m.id.clone())
    }

    /// This plugin's part of config.json: {"enabled": bool, "settings": {…}}
    fn conf(&self, id: &str) -> Value {
        self.cfg.lock().unwrap().values.get("plugins").and_then(|p| p.get(id)).cloned().unwrap_or(Value::Null)
    }

    /// Someone said on or off for this plugin (the question, Preferences, the wizard).
    fn decided(&self, id: &str) -> bool {
        self.conf(id).get("enabled").is_some_and(Value::is_boolean)
    }

    /// On as decided; without a decision only what the installer placed. A built-in one
    /// (Matrix) waits until you switch it on, and one in the settings folder until the user
    /// said yes to it.
    fn enabled(&self, id: &str) -> bool {
        let origin = self.manifest(id).map(|m| m.origin).unwrap_or(Origin::User);
        self.conf(id).get("enabled").and_then(Value::as_bool).unwrap_or(default_on(origin))
    }

    /// The user's answer to "activate this new plugin?": stored, then started or stopped.
    pub fn decide(self: &Arc<Self>, id: &str, enable: bool) -> R<()> {
        let m = self.manifest(id).ok_or_else(|| format!("no plugin {id}"))?;
        {
            let mut cfg = self.cfg.lock().unwrap();
            let mut all = cfg.values.get("plugins").cloned().filter(Value::is_object).unwrap_or(json!({}));
            if !all[id].is_object() {
                all[id] = json!({});
            }
            all[id]["enabled"] = json!(enable);
            cfg.values.insert("plugins".into(), all);
            let mut seen = cfg.values.get("plugin_versions").cloned().filter(Value::is_object).unwrap_or(json!({}));
            seen[id] = json!(m.version);
            cfg.values.insert("plugin_versions".into(), seen);
            cfg.save().map_err(|e| e.to_string())?;
        }
        if enable {
            self.start(id)
        } else {
            self.stop(id);
            Ok(())
        }
    }

    /// A plugin program that has a newer (or older) version than last time: said once in
    /// MultiZilla's tab, then remembered.
    fn note_version(&self, m: &Manifest) {
        if m.builtin.is_some() || m.account_of.is_some() || m.version.is_empty() {
            return;
        }
        let before = {
            let mut cfg = self.cfg.lock().unwrap();
            let mut seen = cfg.values.get("plugin_versions").cloned().filter(Value::is_object).unwrap_or(json!({}));
            let before = seen.get(&m.id).and_then(Value::as_str).map(String::from);
            if before.as_deref() == Some(m.version.as_str()) {
                return;
            }
            seen[&m.id] = json!(m.version);
            cfg.values.insert("plugin_versions".into(), seen);
            if let Err(e) = cfg.save() {
                log::warn!("plugin {}: version not saved: {e}", m.id);
            }
            before
        };
        if let Some(old) = before {
            self.info_vars(&m.id, tr!("updated: {old} → {new}"), json!({"old": old, "new": m.version}));
        }
    }

    /// For Preferences › Plugins and the start of the interface.
    pub fn describe(&self) -> Value {
        // settings before state: never hold one lock while taking the other one
        let all = self.all();
        let conf: HashMap<String, (bool, Value, bool)> = all
            .iter()
            .map(|m| (m.id.clone(), (self.enabled(&m.id), self.conf(&m.id).get("settings").cloned().unwrap_or(json!({})), self.decided(&m.id))))
            .collect();
        let st = self.st.lock().unwrap();
        let list: Vec<Value> = all
            .iter()
            .map(|m| {
                let p = st.procs.get(&m.id);
                json!({
                    "id": m.id, "name": m.name, "version": m.version, "description": m.description, "builtin": m.builtin.is_some(),
                    "origin": m.origin.as_str(), "decided": conf[&m.id].2,
                    // nobody said yes or no yet to a plugin the user (or another program) put there
                    "new": m.origin == Origin::User && m.account_of.is_none() && !conf[&m.id].2,
                    "account_of": m.account_of,
                    "dir": m.dir, "settings": m.settings, "enabled": conf[&m.id].0,
                    "values": conf[&m.id].1,
                    "running": p.is_some_and(|p| p.running),
                    "connected": p.is_some_and(|p| p.connected),
                    "text": p.map(|p| p.text.clone()).unwrap_or_default(),
                })
            })
            .collect();
        json!({"plugins": list, "problems": self.problems, "folder": folders()[0]})
    }

    pub fn identities(&self) -> serde_json::Map<String, Value> {
        let st = self.st.lock().unwrap();
        let all = self.all();
        all.iter().map(|m| (m.id.clone(), json!(st.procs.get(&m.id).and_then(|p| p.identity.clone())))).collect()
    }

    pub fn all_chats(&self) -> Vec<Chat> {
        self.st.lock().unwrap().chats.values().cloned().collect()
    }

    /// Starts every plugin that is switched on (IRC has its own rules: start_networks).
    pub fn start_all(self: &Arc<Self>) {
        for m in self.all() {
            if m.id != crate::irc::ID && self.enabled(&m.id) {
                if let Err(e) = self.start(&m.id) {
                    self.info(&m.id, &e);
                }
            }
        }
    }

        fn status(&self, id: &str, text: &str, connected: bool) {
        if let Some(p) = self.st.lock().unwrap().procs.get_mut(id) {
            p.text = text.to_string();
            p.connected = connected;
        }
        self.emit("net-state", json!({"net": id, "text": text, "connected": connected}));
    }

    fn info(&self, id: &str, text: &str) {
        self.info_vars(id, text, Value::Null);
    }

    /// As info, with values for the {placeholders} of a text that the interface translates.
    fn info_vars(&self, id: &str, text: &str, vars: Value) {
        let name = self.manifest(id).map(|m| m.name.clone()).unwrap_or_else(|| id.to_string());
        // the interface translates the text (built-in plugins send English from tr!)
        self.emit("irc-info", json!({"name": name, "text": text, "vars": vars}));
    }

    /// (Re)starts one plugin.
    pub fn start(self: &Arc<Self>, id: &str) -> R<()> {
        let m = self.manifest(id).ok_or_else(|| format!("no plugin {id}"))?;
        self.stop(id);
        self.note_version(&m);
        match m.builtin {
            Some(starter) => self.start_builtin(id, starter),
            None => self.start_process(&m)?,
        }
        self.status(id, tr!("starting…"), false);

        let settings = self.conf(id).get("settings").cloned().unwrap_or(json!({}));
        let data = config::app_dir().join("plugin-data").join(id);
        let _ = std::fs::create_dir_all(&data);
        let language = self.cfg.lock().unwrap().values.get("language").cloned().unwrap_or(json!("en"));
        let generation = self.st.lock().unwrap().procs.get(id).map(|p| p.generation).unwrap_or(0);
        let answered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let me = self.clone();
        let pid = id.to_string();
        let done = answered.clone();
        tauri::async_runtime::spawn(async move {
            let params = json!({"settings": settings, "data_dir": data, "language": language, "version": env!("CARGO_PKG_VERSION")});
            let r = me.call(&pid, "start", params).await;
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Err(e) = r {
                me.info(&pid, &e);
            }
        });
        // the watchdog: a plugin that hangs while starting is named, not just slow
        let me = self.clone();
        let pid = id.to_string();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(START_WAIT).await;
            if !answered.load(std::sync::atomic::Ordering::SeqCst) && me.current(&pid, generation) {
                me.hangs(&pid, "start");
            }
        });
        Ok(())
    }

    /// A plugin doesn't answer: say which one, in the status bar and MultiZilla's tab.
    fn hangs(&self, id: &str, method: &str) {
        log::warn!("plugin {id}: no answer to \"{method}\"");
        self.status(id, tr!("not responding"), false);
        self.info(id, &format!("does not answer (\"{method}\", {} s). Stop or restart it in Preferences › Networks & accounts.", if method == "start" { START_WAIT.as_secs() } else { WAIT.as_secs() }));
    }

    /// The bookkeeping of a new start: its generation.
    fn register(&self, id: &str, tx: mpsc::UnboundedSender<String>, pid: Option<u32>, exited: Arc<std::sync::atomic::AtomicBool>) -> u64 {
        let mut st = self.st.lock().unwrap();
        let p = st.procs.entry(id.to_string()).or_default();
        p.generation += 1;
        p.tx = Some(tx);
        p.running = true;
        p.pid = pid;
        p.exited = exited;
        p.generation
    }

    /// A built-in plugin: the same lines, over channels.
    fn start_builtin(self: &Arc<Self>, id: &str, starter: Starter) {
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        let tx = starter(self.cfg.clone(), out_tx);
        let generation = self.register(id, tx, None, Arc::default());
        let me = self.clone();
        let pid = id.to_string();
        tauri::async_runtime::spawn(async move {
            while let Some(l) = out_rx.recv().await {
                if !me.current(&pid, generation) {
                    break;
                }
                match serde_json::from_str::<Value>(&l) {
                    Ok(v) => me.on_line(&pid, v),
                    Err(e) => log::warn!("plugin {pid}: not JSON ({e}): {l}"),
                }
            }
            if me.current(&pid, generation) {
                me.ended(&pid);
            }
        });
    }

    /// A plugin program: JSON lines over its stdin and stdout.
    fn start_process(self: &Arc<Self>, m: &Manifest) -> R<()> {
        let id = m.id.as_str();
        let mut cmd = tokio::process::Command::new(m.program());
        cmd.args(&m.command[1..])
            .current_dir(&m.dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console window for the plugin
        let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", m.command.join(" ")))?;
        let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let exited = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let generation = self.register(id, tx, child.id(), exited.clone());

        // writer: one JSON object per line
        let mut stdin = stdin.ok_or("no stdin")?;
        tauri::async_runtime::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
        });
        // what the plugin writes on stderr goes to MultiZilla's log
        if let Some(err) = stderr {
            let pid = id.to_string();
            tauri::async_runtime::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    log::info!("plugin {pid}: {l}");
                }
            });
        }
        // reader: answers and events, until the plugin ends
        let me = self.clone();
        let pid = id.to_string();
        let stdout = stdout.ok_or("no stdout")?;
        tauri::async_runtime::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                if !me.current(&pid, generation) {
                    break;
                }
                match serde_json::from_str::<Value>(&l) {
                    Ok(v) => me.on_line(&pid, v),
                    Err(_) if l.trim().is_empty() => {}
                    Err(e) => log::warn!("plugin {pid}: not JSON ({e}): {l}"),
                }
            }
            let code = child.wait().await.ok().and_then(|s| s.code());
            exited.store(true, std::sync::atomic::Ordering::SeqCst);
            if me.current(&pid, generation) {
                me.ended(&pid);
                log::warn!("plugin {pid} ended (exit code {code:?})");
                me.info(&pid, &format!("stopped (exit code {})", code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())));
            }
        });
        Ok(())
    }

    fn current(&self, id: &str, generation: u64) -> bool {
        self.st.lock().unwrap().procs.get(id).is_some_and(|p| p.generation == generation)
    }

    /// The process is gone: open questions fail, its chats stay (greyed in the status bar).
    fn ended(&self, id: &str) {
        let pending: Vec<_> = {
            let mut st = self.st.lock().unwrap();
            let Some(p) = st.procs.get_mut(id) else { return };
            p.tx = None;
            p.running = false;
            p.drain_pending()
        };
        for w in pending {
            let _ = w.send(Err(tr!("The plugin stopped.").into()));
        }
        self.status(id, tr!("not connected"), false);
    }

    /// Asks the plugin to stop, and ends it after `grace` if it is still there.
    pub fn stop(&self, id: &str) {
        if let Some(end) = self.ask_stop(id) {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(3));
                end();
            });
        }
    }

    /// MultiZilla quits: every plugin gets half a second, then it is ended.
    pub fn stop_all(&self) {
        let ends: Vec<_> = self.all().iter().filter_map(|m| self.ask_stop(&m.id)).collect();
        if !ends.is_empty() {
            std::thread::sleep(Duration::from_millis(500));
        }
        for end in ends {
            end();
        }
    }

    /// Sends "stop" and closes its stdin; what ends the process if it doesn't go by itself.
    fn ask_stop(&self, id: &str) -> Option<impl FnOnce()> {
        let (pid, exited) = {
            let mut st = self.st.lock().unwrap();
            let p = st.procs.get_mut(id).filter(|p| p.running)?;
            if let Some(tx) = &p.tx {
                let _ = tx.send(json!({"method": "stop"}).to_string());
            }
            p.generation += 1; // its reader stops reporting
            (p.pid.take(), p.exited.clone())
        };
        self.ended(id); // drops tx: the writer ends and the plugin's stdin closes
        let pid = pid?;
        Some(move || {
            if !exited.load(std::sync::atomic::Ordering::SeqCst) {
                kill(pid);
            }
        })
    }

    /// A question to the plugin; its answer (`result`) or its `error`.
    pub async fn call(&self, id: &str, method: &str, params: Value) -> R<Value> {
        let rx = {
            let mut st = self.st.lock().unwrap();
            let p = st.procs.get_mut(id).filter(|p| p.running).ok_or(tr!("The plugin is not running."))?;
            p.next += 1;
            let n = p.next;
            let (tx, rx) = oneshot::channel();
            p.pending.insert(n, tx);
            p.tx.as_ref().ok_or(tr!("The plugin is not running."))?.send(json!({"id": n, "method": method, "params": params}).to_string()).map_err(|e| e.to_string())?;
            rx
        };
        match tokio::time::timeout(WAIT, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(tr!("The plugin stopped.").into()),
            Err(_) => {
                if method != "start" {
                    self.hangs(id, method); // "start" has its own, earlier watchdog
                }
                let name = self.manifest(id).map(|m| m.name.clone()).unwrap_or_else(|| id.to_string());
                Err(format!("{name}: {method}: {}", tr!("the plugin did not answer")))
            }
        }
    }

    /// Something to tell the plugin; no answer expected.
    fn tell(&self, id: &str, method: &str, params: Value) {
        if let Some(tx) = self.st.lock().unwrap().procs.get(id).and_then(|p| p.tx.as_ref()) {
            let _ = tx.send(json!({"method": method, "params": params}).to_string());
        }
    }

    /// Another account of the same plugin that is this same person (by their id): then the
    /// one to remove, always an extra account (Matrix 2, …), never the plugin's first.
    fn same_account(&self, id: &str, who: &str) -> Option<String> {
        let list = self.all();
        let family = |m: &Manifest| m.account_of.clone().unwrap_or_else(|| m.id.clone());
        let me = list.iter().find(|m| m.id == id)?;
        let st = self.st.lock().unwrap();
        let other = list.iter().find(|m| {
            m.id != id && family(m) == family(me) && st.procs.get(&m.id).and_then(|p| p.identity.as_ref()).is_some_and(|i| i.id == who)
        })?;
        Some(if me.account_of.is_some() { id.to_string() } else { other.id.clone() })
    }

    fn on_line(&self, id: &str, v: Value) {
        // an answer
        if let Some(n) = v.get("id").and_then(Value::as_u64).filter(|_| v.get("event").is_none()) {
            let waiter = self.st.lock().unwrap().procs.get_mut(id).and_then(|p| p.pending.remove(&n));
            if let Some(w) = waiter {
                let r = match v.get("error") {
                    Some(e) if !e.is_null() => Err(e.as_str().map(String::from).unwrap_or_else(|| e.to_string())),
                    _ => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                };
                let _ = w.send(r);
            }
            return;
        }
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        match s("event").as_str() {
            "status" => self.status(id, &s("text"), v.get("connected").and_then(Value::as_bool).unwrap_or(false)),
            "identity" => {
                let name = s("name");
                let me = Identity {
                    id: Some(s("id")).filter(|i| !i.is_empty()).unwrap_or_else(|| name.clone()),
                    username: Some(s("username")).filter(|u| !u.is_empty()),
                    name,
                    ..Default::default()
                };
                if let Some(p) = self.st.lock().unwrap().procs.get_mut(id) {
                    p.identity = Some(me.clone());
                }
                // the same account twice (Matrix and Matrix 2 as one person) is no use: the
                // extra one goes again, logged out, and MultiZilla says why
                if let Some(extra) = self.same_account(id, &me.id) {
                    self.info(&extra, tr!("That account is already in MultiZilla; the second one is removed again."));
                    let app = self.app.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Some(a) = app.try_state::<crate::App>() {
                            if let Err(e) = a.plugins.remove_account(&extra).await {
                                log::warn!("removing {extra}: {e}");
                            }
                        }
                    });
                    return;
                }
                self.emit("me", json!({"net": id, "identity": me}));
            }
            "chat" => {
                let Some(c) = v.get("chat").and_then(|c| chat_from(id, c)) else {
                    log::warn!("plugin {id}: chat without id");
                    return;
                };
                let c = {
                    let mut st = self.st.lock().unwrap();
                    // what the plugin leaves out, MultiZilla keeps from before
                    let old = st.chats.get(&c.key).cloned();
                    let mut c = c;
                    if let Some(o) = old {
                        let has = |k: &str| v["chat"].get(k).is_some();
                        if !has("rank") { c.rank = o.rank; }
                        c.sent = c.sent.max(o.sent);
                        if !has("last_text") { c.last_text = o.last_text; }
                        if !has("unread") { c.unread = o.unread; }
                        if !has("mentions") { c.mentions = o.mentions; }
                    }
                    st.chats.insert(c.key.clone(), c.clone());
                    c
                };
                self.emit("chats", json!({"net": id, "chats": [c]}));
            }
            "chat_gone" => {
                let key = format!("{id}:{}", v.get("chat").and_then(id_of).unwrap_or_default());
                let mut st = self.st.lock().unwrap();
                st.chats.remove(&key);
                st.history.remove(&key);
                st.dirty = true;
                drop(st);
                self.emit("chat-gone", json!({"chat": key}));
            }
            "message" => {
                let m = v.get("message").cloned().unwrap_or(Value::Null);
                if let Some(chat) = m.get("chat").and_then(id_of) {
                    self.add_message(id, &chat, &m, true);
                } else {
                    log::warn!("plugin {id}: message without chat");
                }
            }
            "message_edit" => {
                let m = v.get("message").cloned().unwrap_or(Value::Null);
                let Some(chat) = m.get("chat").and_then(id_of) else { return };
                let msg = message_from(id, &chat, &m, 0);
                {
                    let mut st = self.st.lock().unwrap();
                    if let Some(old) = st.history.get_mut(&msg.chat).and_then(|h| h.iter_mut().find(|o| o.id == msg.id)) {
                        *old = msg.clone();
                        st.dirty = true;
                    }
                }
                self.emit("message-edit", json!({"msg": msg}));
            }
            "message_delete" => {
                let chat = format!("{id}:{}", v.get("chat").and_then(id_of).unwrap_or_default());
                let ids: Vec<String> = v.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(id_of).collect()).unwrap_or_default();
                {
                    let mut st = self.st.lock().unwrap();
                    if let Some(h) = st.history.get_mut(&chat) {
                        h.retain(|m| !ids.contains(&m.id));
                        st.dirty = true;
                    }
                }
                self.emit("message-delete", json!({"chat": chat, "ids": ids}));
            }
            "info" => self.info(id, &s("text")),
            "open_url" => {
                // only web pages: a plugin must not start programs or open files this way
                let url = s("url");
                if url.starts_with("https://") || url.starts_with("http://") {
                    use tauri_plugin_opener::OpenerExt;
                    if let Err(e) = self.app.opener().open_url(&url, None::<&str>) {
                        self.info(id, &format!("{url}: {e}"));
                    }
                } else {
                    log::warn!("plugin {id}: open_url refused for \"{url}\"");
                }
            }
            "log" => log::info!("plugin {id}: {}", s("text")),
            other => log::warn!("plugin {id}: unknown event \"{other}\""),
        }
    }

    /// A message into the kept history and to the interface; a chat it doesn't know yet
    /// appears with the chat id as its title.
    fn add_message(&self, id: &str, chat: &str, v: &Value, count_unread: bool) -> Message {
        let (msg, c) = {
            let mut st = self.st.lock().unwrap();
            st.seq += 1;
            let msg = message_from(id, chat, v, st.seq);
            let c = st.chats.entry(msg.chat.clone()).or_insert_with(|| {
                chat_from(id, &json!({"id": chat})).unwrap_or_default()
            });
            c.rank = c.rank.max(msg.date);
            if msg.out {
                c.sent = c.sent.max(msg.date);
            }
            c.last_text = msg.snippet(80);
            if count_unread && !msg.out && msg.kind == "msg" {
                c.unread += 1;
                if msg.mentioned || c.kind == "private" || c.kind == "bot" {
                    c.mentions += 1;
                }
            }
            let c = c.clone();
            st.dirty = true;
            let h = st.history.entry(msg.chat.clone()).or_default();
            if let Some(old) = h.iter_mut().find(|o| o.id == msg.id) {
                *old = msg.clone();
            } else {
                h.push_back(msg.clone());
                while h.len() > KEEP {
                    h.pop_front();
                }
            }
            (msg, c)
        };
        self.emit("chats", json!({"net": id, "chats": [c]}));
        self.emit("message", json!({"msg": msg}));
        msg
    }

    fn messages(&self, id: &str, chat: &str, v: &Value) -> Vec<Message> {
        let mut st = self.st.lock().unwrap();
        v.as_array()
            .map(|a| {
                a.iter()
                    .map(|m| {
                        st.seq += 1;
                        message_from(id, chat, m, st.seq)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    // ------------------------------------------------------------ what the interface asks

    pub async fn open_chat(&self, key: &str) -> R<(Vec<Message>, bool)> {
        let (id, chat) = (self.owns(key).ok_or("no plugin")?, local(key).to_string());
        if let Some(c) = self.st.lock().unwrap().chats.get_mut(key) {
            c.unread = 0;
            c.mentions = 0;
        }
        // the plugin's own history if it has one; otherwise what came in this session
        match self.call(&id, "open_chat", json!({"chat": chat})).await {
            Ok(r) if r.get("messages").is_some_and(Value::is_array) => {
                let msgs = self.messages(&id, &chat, &r["messages"]);
                let more = r.get("more").and_then(Value::as_bool).unwrap_or(false);
                let mut st = self.st.lock().unwrap();
                st.dirty = true;
                let h = st.history.entry(key.to_string()).or_default();
                for m in &msgs {
                    if !h.iter().any(|o| o.id == m.id) {
                        h.push_back(m.clone());
                    }
                }
                h.make_contiguous().sort_by_key(|m| m.date);
                while h.len() > KEEP {
                    h.pop_front();
                }
                Ok((h.iter().cloned().collect(), more))
            }
            Ok(_) | Err(_) => Ok((self.st.lock().unwrap().history.get(key).map(|h| h.iter().cloned().collect()).unwrap_or_default(), false)),
        }
    }

    pub async fn load_older(&self, key: &str, before: &str) -> R<(Vec<Message>, bool)> {
        let (id, chat) = (self.owns(key).ok_or("no plugin")?, local(key).to_string());
        match self.call(&id, "load_older", json!({"chat": chat, "before": before})).await {
            Ok(r) => Ok((self.messages(&id, &chat, r.get("messages").unwrap_or(&Value::Null)), r.get("more").and_then(Value::as_bool).unwrap_or(false))),
            Err(_) => Ok((vec![], false)),
        }
    }

    /// Sends; the plugin answers with the message as sent (or null: MultiZilla shows it as is).
    pub async fn send_text(&self, key: &str, text: String, reply_to: Option<String>) -> R<Message> {
        let (id, chat) = (self.owns(key).ok_or("no plugin")?, local(key).to_string());
        let r = self.call(&id, "send", json!({"chat": chat, "text": text, "reply_to": reply_to})).await?;
        let v = if r.is_object() {
            r
        } else {
            let me = self.st.lock().unwrap().procs.get(&id).and_then(|p| p.identity.clone());
            json!({"text": text, "out": true, "sender": me.as_ref().map(|i| i.name.clone()).unwrap_or_default(),
                   "sender_id": me.map(|i| i.id), "reply_to": reply_to})
        };
        let mut v = v;
        v["out"] = json!(true);
        Ok(self.add_message(&id, &chat, &v, false))
    }

    /// Edit, delete, react, pin… : passed on as they are; a plugin that can't answers with an error.
    pub async fn ask(&self, key: &str, method: &str, mut params: Value) -> R<Value> {
        let id = self.owns(key).ok_or("no plugin")?;
        if key.contains(':') {
            params["chat"] = json!(local(key));
        }
        let op = params.get("op").and_then(Value::as_str).unwrap_or("");
        // "unsupported": MultiZilla says what isn't possible, and where
        let r = self.call(&id, method, params.clone()).await.map_err(|e| {
            if e.trim().eq_ignore_ascii_case("unsupported") {
                let name = self.manifest(&id).map(|m| m.name).unwrap_or_else(|| id.clone());
                crate::actions::not_possible(&name, if method == "act" { op } else { method })
            } else {
                e
            }
        })?;
        // "join", "query", "open_user" answer with a chat: the interface wants its whole key
        if method == "act" && ["join", "query", "open_user"].contains(&op) {
            if let Some(c) = r.as_str().filter(|c| !c.starts_with(&format!("{id}:"))) {
                return Ok(json!(format!("{id}:{c}")));
            }
        }
        Ok(r)
    }

    pub fn mark_read(&self, key: &str, ids: &[String]) {
        let Some(id) = self.owns(key) else { return };
        if let Some(c) = self.st.lock().unwrap().chats.get_mut(key) {
            c.unread = 0;
            c.mentions = 0;
        }
        self.tell(&id, "mark_read", json!({"chat": local(key), "ids": ids}));
    }

    pub fn notify(&self, key: &str, method: &str) {
        if let Some(id) = self.owns(key) {
            self.tell(&id, method, json!({"chat": local(key)}));
        }
    }
}

/// Ends a process and what it started.
fn kill(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).creation_flags(0x0800_0000).status();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
}

impl Proc {
    fn drain_pending(&mut self) -> Vec<oneshot::Sender<R<Value>>> {
        self.pending.drain().map(|(_, w)| w).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_round_trip() {
        // what history.json holds comes back the same; fields it lacks get their defaults
        let m = message_from("irc", "libera/#rust", &json!({"id": "17", "text": "hi **there**", "sender": "ann", "out": true, "date": 1_700_000_000}), 1);
        let mut h: HashMap<String, VecDeque<Message>> = HashMap::new();
        h.entry(m.chat.clone()).or_default().push_back(m.clone());
        let back: HashMap<String, VecDeque<Message>> = serde_json::from_slice(&serde_json::to_vec(&h).unwrap()).unwrap();
        let b = &back[&m.chat][0];
        assert_eq!((b.id.as_str(), b.text.as_str(), b.sender.as_str(), b.out, b.date), ("17", "hi **there**", "ann", true, 1_700_000_000));
        let old: Message = serde_json::from_str(r#"{"id": "1", "text": "from an older version"}"#).unwrap();
        assert_eq!(old.text, "from an older version");
        assert!(old.media.is_empty());
    }

    #[test]
    fn ids() {
        assert!(valid_id("echo"));
        assert!(valid_id("my-net_2"));
        assert!(!valid_id("tg"));
        assert!(!valid_id("Echo"));
        assert!(!valid_id("2fast"));
        assert!(!valid_id("a:b"));
        assert!(!valid_id(""));
    }

    #[test]
    fn only_installed_plugins_start_unasked() {
        assert!(default_on(Origin::Installed));
        assert!(!default_on(Origin::User));
        assert!(!default_on(Origin::Builtin));
        // a plugin.json read on its own is the user's until discover() says otherwise
        let m = Manifest::parse(r#"{"id": "echo", "command": "x"}"#, Path::new("x")).unwrap();
        assert_eq!(m.origin, Origin::User);
        // more accounts of a plugin come from the same place
        assert_eq!(Manifest { origin: Origin::Installed, ..m }.account(2).origin, Origin::Installed);
    }

    #[test]
    fn one_more_account() {
        fn start(_: Arc<Mutex<Config>>, _: mpsc::UnboundedSender<String>) -> mpsc::UnboundedSender<String> {
            mpsc::unbounded_channel().0
        }
        let m = Manifest::builtin("matrix", "Matrix", "", start).account(2);
        assert_eq!((m.id.as_str(), m.name.as_str(), m.account_of.as_deref()), ("matrix-2", "Matrix 2", Some("matrix")));
        assert!(valid_id(&m.id));
    }

    #[test]
    fn manifest() {
        let m = Manifest::parse(r#"{"id": "echo", "name": "Echo", "command": ["python", "echo.py"]}"#, Path::new("x")).unwrap();
        assert_eq!(m.command, vec!["python", "echo.py"]);
        assert_eq!(m.name, "Echo");
        let m = Manifest::parse(r#"{"id": "solo", "command": "solo.exe"}"#, Path::new("x")).unwrap();
        assert_eq!(m.name, "solo");
        assert!(Manifest::parse(r#"{"id": "dc", "command": "x"}"#, Path::new("x")).is_err());
        assert!(Manifest::parse(r#"{"id": "nocmd"}"#, Path::new("x")).is_err());
    }

    #[test]
    fn chats_and_messages() {
        let c = chat_from("echo", &json!({"id": 42, "title": "Bot", "kind": "bot", "photo": "C:/secret.png"})).unwrap();
        assert_eq!(c.key, "echo:42");
        assert_eq!(c.kind, "bot");
        assert!(c.photo.is_none());
        assert!(c.can_send);
        assert!(chat_from("echo", &json!({"title": "no id"})).is_none());

        let m = message_from("echo", "42", &json!({"text": "<b>hi</b> https://x.org", "sender": "Bot", "kind": "weird"}), 7);
        assert_eq!(m.chat, "echo:42");
        assert_eq!(m.id, "local-7");
        assert_eq!(m.kind, "msg");
        assert!(!m.html.contains("<b>"));
        assert!(m.html.contains("href"));
    }
}
