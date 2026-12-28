//! Discord through the real Discord web app, in a hidden window.
//!
//! The window loads discord.com with agent.js; the agent finds the login and Discord's live
//! events. MultiZilla opens the window for us (`webview_open`, only for discord.com, see
//! plugin.json) and passes on what the agent reports (`webview_message`); we send commands
//! back with `window.__mzcmd({...})` (`webview_eval`). Chats are keyed by their channel id:
//! "dc:<channel id>".
//!
//! With *Connect directly* (the setting "direct", experimental, on by default) the window is only for logging
//! in: native.rs then talks to Discord's gateway and REST API itself and reports the same
//! way the agent does, so everything below works for both.
//!
//! Discord doesn't allow other programs to use your account and can block it for that;
//! the interface says so before you log in.

use crate::format::{self, Names};
use crate::model::{Button, Chat, Identity, Media, Message, Poll, PollOption, Reaction, ReplyTo};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::{mpsc, oneshot};

#[path = "more.rs"]
mod more;
#[path = "native.rs"]
mod native;

const CDN: &str = "https://cdn.discordapp.com";
const PAGE: i64 = 50;
/// Discord's text channels (0) and announcement channels (5)
/// text, announcement, and threads (announcement, public, private): chats of a server
const TEXT_CHANNELS: [i64; 5] = [0, 5, 10, 11, 12];

/// A channel you may not see. The gateway sends those too, named "___hidden___" and with the
/// flag CHANNEL_OBFUSCATED (1 << 17).
fn is_hidden(ch: &Value) -> bool {
    ch.get("flags").and_then(Value::as_u64).unwrap_or(0) & (1 << 17) != 0 || ch.get("name").and_then(Value::as_str) == Some("___hidden___")
}

/// Whether a server's channel is a chat in MultiZilla: a text channel or thread you may see.
fn is_chat(ch: &Value) -> bool {
    TEXT_CHANNELS.contains(&ch.get("type").and_then(Value::as_i64).unwrap_or(-1)) && !is_hidden(ch)
}

#[derive(Default)]
struct State {
    me: Option<Value>,
    friends: HashSet<String>,
    chats: HashMap<String, Chat>,
    /// chats of the batch being loaded (until "ready")
    loading: HashMap<String, Chat>,
    users: HashMap<String, String>,
    channel_names: HashMap<String, String>,
    guild_of: HashMap<String, String>,
    /// channel id → its newest message id: to mark a channel read without opening it
    last_ids: HashMap<String, String>,
    open: HashSet<String>,
    /// your reactions per message, to toggle them
    mine: HashMap<String, Vec<String>>,
    pins: Vec<String>,
    ready: bool,
    /// people you blocked: (id, name)
    blocked: Vec<(String, String)>,
    guild_names: HashMap<String, String>,
    /// server id -> its owner's user id (for the member list)
    guild_owner: HashMap<String, String>,
    /// MultiZilla opened the window for us (and didn't say it closed)
    window: bool,
    /// where the login (discord.token) and the pinned chats (discord_pins.json) are kept
    data: PathBuf,
    /// a private chat is a friend when you wrote there in the last … days (MultiZilla's setting)
    friend_days: i64,
    /// the plugin's setting "direct": Discord without its web app once logged in (native.rs)
    direct_on: bool,
    /// that connection, while it runs
    direct: Option<Arc<native::Direct>>,
    /// this session among your Discord sessions (auth_session_id_hash), to mark it in the list
    session_hash: Option<String>,
}

pub struct Discord {
    /// events and answers for MultiZilla, one JSON object per line
    out: mpsc::UnboundedSender<String>,
    st: Mutex<State>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>,
    next: AtomicU64,
    /// this account's network: "dc", or "dc-2", "dc-3", … for one more account (from
    /// "start"); its chat keys are "<net>:<channel id>"
    net: OnceLock<String>,
}

fn snowflake_time(id: Option<&str>) -> i64 {
    id.and_then(|s| s.parse::<u64>().ok()).map(|v| (((v >> 22) + 1_420_070_400_000) / 1000) as i64).unwrap_or(0)
}

fn iso_time(s: Option<&str>) -> i64 {
    s.and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.timestamp()).unwrap_or(0)
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str().map(String::from).or_else(|| x.as_i64().map(|n| n.to_string())))
}

/// More query parameters on a URL that may have some already (Discord's attachment links
/// carry "?ex=…&is=…&hm=…").
fn with_query(url: &str, q: &str) -> String {
    format!("{url}{}{q}", if url.contains('?') { '&' } else { '?' })
}

/// Writes a file whole or not at all.
fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    #[cfg(unix)]
    {
        // the login: only you
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)
}

impl Discord {
    pub fn new(out: mpsc::UnboundedSender<String>) -> Arc<Discord> {
        Arc::new(Discord {
            out,
            st: Mutex::new(State { friend_days: 14, ..Default::default() }),
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            net: OnceLock::new(),
        })
    }

    /// This account's network ("dc", "dc-2", …).
    pub fn net(&self) -> &str {
        self.net.get().map(String::as_str).unwrap_or("dc")
    }

    /// The chat key of a channel of this account.
    pub fn key(&self, channel: impl std::fmt::Display) -> String {
        format!("{}:{channel}", self.net())
    }

    /// An event or answer for MultiZilla.
    fn send(&self, v: Value) {
        let _ = self.out.send(v.to_string());
    }

    /// The answer to a question of MultiZilla.
    pub fn answer(&self, v: Value) {
        self.send(v);
    }

    /// What the interface needs to hear, as an event of the plugin protocol (MultiZilla
    /// passes it on under the interface's own name).
    fn emit(&self, ev: &str, mut payload: Value) {
        let event = match ev {
            "net-state" => "status",
            "chats" | "typing" | "read" | "reaction" => ev,
            "chats-reset" => "chats_reset",
            "chat-gone" => "chat_gone",
            "message-delete" => "message_delete",
            "me" => "identity",
            "message" | "message-edit" => {
                payload = json!({"message": payload["msg"]});
                if ev == "message" { "message" } else { "message_edit" }
            }
            "dc-unauthorized" => {
                payload = json!({"text": "Discord ended the session. Log in again via MultiZilla › Accounts…."});
                "info"
            }
            other => {
                log::warn!("no plugin event for \"{other}\"");
                return;
            }
        };
        payload["event"] = json!(event);
        self.send(payload);
    }

    // ------------------------------------------------------------ files of its own

    fn token_path(&self) -> PathBuf {
        self.st.lock().unwrap().data.join("discord.token")
    }

    fn read_token(&self) -> Option<String> {
        std::fs::read_to_string(self.token_path()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
    }

    fn save_token(&self, token: &str) {
        let path = self.token_path();
        if let Err(e) = write_atomic(&path, token.trim().as_bytes()) {
            log::warn!("{}: {e}", path.display());
        }
    }

    fn forget_token(&self) {
        let _ = std::fs::remove_file(self.token_path());
    }

    fn save_pins(&self, pins: &[String]) {
        let path = self.st.lock().unwrap().data.join("discord_pins.json");
        if let Ok(text) = serde_json::to_string(pins) {
            let _ = write_atomic(&path, text.as_bytes());
        }
    }

    /// The start: where its files are, and MultiZilla's settings it needs. The login and pins
    /// of MultiZilla 0.4 (in the settings folder) move into the plugin's own folder once.
    fn setup(&self, p: &Value) {
        let data = p["data_dir"].as_str().map(PathBuf::from).unwrap_or_default();
        let _ = std::fs::create_dir_all(&data);
        // which account: "net", or else the name of data_dir (<settings>/plugin-data/dc-2)
        let net = p["net"].as_str().map(String::from).or_else(|| data.file_name().map(|n| n.to_string_lossy().into_owned()));
        if let Some(n) = net.filter(|n| mz_core::is_dc(n)) {
            let _ = self.net.set(n);
        }
        // data_dir is <settings>/plugin-data/dc; MultiZilla 0.4 kept these in the settings
        // folder itself, for the first account only
        let first = self.net() == "dc";
        if let Some(settings) = data.parent().and_then(|d| d.parent()).filter(|_| first) {
            for f in ["discord.token", "discord_pins.json"] {
                let (old, new) = (settings.join(f), data.join(f));
                if old.is_file() && !new.exists() {
                    if let Err(e) = std::fs::rename(&old, &new) {
                        log::warn!("{f}: {e}");
                    }
                }
            }
        }
        // ids as text; older versions also wrote numbers
        let pins: Vec<String> = std::fs::read(data.join("discord_pins.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
            .map(|v| {
                v.into_iter()
                    .filter_map(|x| match x {
                        Value::String(s) => Some(s),
                        Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut st = self.st.lock().unwrap();
        st.data = data;
        st.pins = pins;
        st.friend_days = p["config"]["friend_days"].as_i64().unwrap_or(14);
        // on unless switched off in Preferences
        // Android: always directly; the web app would need its window (an activity of its own)
        // open the whole time
        st.direct_on = cfg!(target_os = "android") || p["settings"]["direct"].as_bool().unwrap_or(true);
    }

    /// The web app's client properties (X-Super-Properties), kept for the direct connection.
    fn props_path(&self) -> PathBuf {
        self.st.lock().unwrap().data.join("super_properties")
    }

    fn direct(&self) -> Option<Arc<native::Direct>> {
        self.st.lock().unwrap().direct.clone()
    }

    /// Discord straight from this program (native.rs): the login window closes, its reports
    /// arrive here as the agent's would.
    fn start_direct(self: &Arc<Self>, token: String) {
        if self.direct().is_some() {
            return;
        }
        if std::mem::replace(&mut self.st.lock().unwrap().window, false) {
            self.send(json!({"event": "webview_close"}));
        }
        let props = std::fs::read_to_string(self.props_path()).ok().filter(|p| !p.trim().is_empty());
        let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
        match native::Direct::start(token, props, tx) {
            Ok(d) => self.st.lock().unwrap().direct = Some(d),
            Err(e) => {
                self.state(&e, false);
                return;
            }
        }
        log::info!("discord: direct connection, without the web app");
        let me = self.clone();
        tokio::spawn(async move {
            while let Some(v) = rx.recv().await {
                me.on_report(&v);
            }
        });
    }

    fn stop_direct(&self) {
        if let Some(d) = self.st.lock().unwrap().direct.take() {
            d.shutdown();
        }
    }

    /// Discord's window: for the login, or (connected directly) for a captcha or a call.
    fn open_window(&self, url: &str, visible: bool) {
        let token = self.read_token();
        let init = token.as_ref().map(|t| format!("window.__mztoken = {};\n", json!(t))).unwrap_or_default();
        self.st.lock().unwrap().window = true;
        // one more account ("dc-2"): "Discord 2", so the two windows can be told apart
        let title = match self.net().strip_prefix("dc-") {
            Some(n) => format!("Discord {n} – MultiZilla"),
            None => "Discord – MultiZilla".to_string(),
        };
        self.send(json!({"event": "webview_open", "url": url, "init": init, "script": "agent.js",
            "title": title, "width": 1000, "height": 760, "visible": visible}));
    }

    /// What MultiZilla asks (docs/plugins/README.md), with Discord's own operations through `act`.
    pub async fn handle(self: &Arc<Self>, method: &str, p: &Value) -> Result<Value, String> {
        let chat = p["chat"].as_str().unwrap_or("").to_string();
        let st = |k: &str| p[k].as_str().unwrap_or("").to_string();
        match method {
            "start" => {
                if p.get("data_dir").is_some() {
                    self.setup(p);
                }
                // MultiZilla starting up opens no login window by itself: only you asking to log in
                self.start(p["login"].as_bool().unwrap_or(false));
                Ok(Value::Null)
            }
            "open_chat" | "load_older" => {
                let before = Some(st("before")).filter(|b| !b.is_empty() && method == "load_older");
                let (msgs, more) = self.open_chat(&chat, before).await?;
                Ok(json!({"messages": msgs, "more": more}))
            }
            "close_chat" => {
                self.close_chat(&chat);
                Ok(Value::Null)
            }
            "send" => {
                // "@silent …" as in Discord's own client, or MultiZilla's /silent
                let text = st("text");
                let (text, silent) = match text.strip_prefix("@silent ") {
                    Some(rest) => (rest.to_string(), true),
                    None => (text, p["silent"].as_bool().unwrap_or(false)),
                };
                Ok(json!(self.send_text(&chat, text, p["reply_to"].as_str().map(String::from), silent).await?))
            }
            "edit" => Ok(json!(self.edit_text(&chat, &st("id"), st("text")).await?)),
            "delete" => {
                let ids = p["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                self.delete(&chat, ids).await.map(|_| Value::Null)
            }
            "react" => self.react(&chat, &st("id"), &st("emoji"), p["add"].as_bool().unwrap_or(true)).await.map(|_| Value::Null),
            "mark_read" => {
                // no ids: read up to the newest message (marking many chats read at once)
                let given = p["ids"].as_array().and_then(|a| a.last()).and_then(Value::as_str).map(String::from);
                let last = given.or_else(|| self.st.lock().unwrap().last_ids.get(&chat).cloned());
                if let Some(last) = last {
                    self.mark_read(&chat, &last);
                }
                Ok(Value::Null)
            }
            "typing" => {
                self.typing(&chat);
                Ok(Value::Null)
            }
            "set_pinned" => {
                self.set_pinned(&chat, p["pinned"].as_bool().unwrap_or(false));
                Ok(Value::Null)
            }
            "set_muted" => self.act("mute", Some(&chat), &json!({"seconds": p["seconds"]})).await.map(|_| Value::Null),
            "pin_message" => self.pin_message(&chat, &st("id"), p["pin"].as_bool().unwrap_or(true)).await.map(|_| Value::Null),
            "act" => {
                let op = st("op");
                match op.as_str() {
                    "show_window" => {
                        self.show_window();
                        Ok(Value::Null)
                    }
                    "logout" => {
                        self.logout();
                        Ok(Value::Null)
                    }
                    _ => self.act(&op, Some(chat.as_str()).filter(|c| !c.is_empty()), &p["args"]).await,
                }
            }
            other => Err(crate::actions::not_possible("Discord", other)),
        }
    }

    fn state(&self, text: &str, connected: bool) {
        self.emit("net-state", json!({"net": self.net(), "text": text, "connected": connected}));
    }

    /// A state text from the agent, with {name} values the frontend fills in after translating.
    fn state_vars(&self, text: &str, vars: Value, connected: bool) {
        self.emit("net-state", json!({"net": self.net(), "text": text, "vars": vars, "connected": connected}));
    }

    pub fn running(&self) -> bool {
        let st = self.st.lock().unwrap();
        st.window || st.direct.is_some()
    }

    // ------------------------------------------------------------ the window

    /// Asks MultiZilla for the hidden Discord window. Without a saved login it shows itself,
    /// so you can log in there (captcha and two-step verification work as on the website).
    pub fn start(self: &Arc<Self>, login: bool) {
        let token = self.read_token();
        // no saved login, and nobody asked to log in (MultiZilla starting): say so, and wait.
        // On Android a window can't be hidden: the login page came up at every start.
        if token.is_none() && !login {
            self.state(tr!("not logged in: MultiZilla › Add an account… › Discord"), false);
            return;
        }
        // connected directly: the window only for logging in
        if let Some(t) = token.clone().filter(|_| self.st.lock().unwrap().direct_on) {
            self.start_direct(t);
            return;
        }
        if self.running() {
            if token.is_none() {
                self.send(json!({"event": "webview_show"}));
            }
            return;
        }
        let url = if token.is_some() { "https://discord.com/app" } else { "https://discord.com/login" };
        self.open_window(url, token.is_none());
        self.state(tr!("connecting…"), false);
    }

    pub fn show_window(&self) {
        let (window, direct) = {
            let st = self.st.lock().unwrap();
            (st.window, st.direct.is_some())
        };
        // connected directly there is no window until you ask for it
        if direct && !window {
            self.open_window("https://discord.com/app", true);
        } else {
            self.send(json!({"event": "webview_show"}));
        }
    }

    /// MultiZilla closed the window (or it crashed): we are not connected any more, unless
    /// we are connected directly and the window was only for a look.
    pub fn window_closed(&self) {
        let was = std::mem::replace(&mut self.st.lock().unwrap().window, false);
        if was && self.direct().is_none() {
            self.stop();
        }
    }

    pub fn stop(&self) {
        if std::mem::replace(&mut self.st.lock().unwrap().window, false) {
            self.send(json!({"event": "webview_close"}));
        }
        self.stop_direct();
        let mut st = self.st.lock().unwrap();
        st.ready = false;
        st.chats.clear();
        drop(st);
        self.state(tr!("not connected"), false);
        self.emit("chats-reset", json!({"net": self.net()}));
    }

    pub fn logout(&self) {
        self.cmd(json!({"c": "logout"}));
        self.forget_token();
        self.stop();
    }

    pub fn identity(&self) -> Option<Identity> {
        let st = self.st.lock().unwrap();
        st.me.as_ref().map(|me| Identity {
            name: s(me, "global_name").or_else(|| s(me, "username")).unwrap_or_default(),
            username: s(me, "username"),
            phone: s(me, "phone"),
            email: s(me, "email"),
            id: s(me, "id").unwrap_or_default(),
        })
    }

    fn cmd(&self, obj: Value) {
        if let Some(d) = self.direct() {
            tokio::spawn(async move {
                if let Err(e) = d.call(&obj).await {
                    log::warn!("discord: {}: {e}", obj["c"]);
                }
            });
        } else if self.st.lock().unwrap().window {
            self.send(json!({"event": "webview_eval", "js": format!("window.__mzcmd && window.__mzcmd({obj})")}));
        }
    }

    /// A command with an answer (rid): waits for the agent's "result"/"history"/"search".
    async fn call(&self, mut obj: Value) -> Result<Value, String> {
        if let Some(d) = self.direct() {
            return match obj["c"].as_str() {
                Some("finduser") => Ok(self.find_users(obj["query"].as_str().unwrap_or(""))),
                _ => d.call(&obj).await,
            };
        }
        if !self.running() {
            return Err("Discord is not connected".into());
        }
        let rid = self.next.fetch_add(1, Ordering::Relaxed);
        obj["rid"] = json!(rid);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(rid, tx);
        self.cmd(obj);
        match tokio::time::timeout(std::time::Duration::from_secs(60), rx).await {
            Ok(Ok(r)) => r,
            _ => {
                self.pending.lock().unwrap().remove(&rid);
                Err("Discord didn't answer".into())
            }
        }
    }

    fn resolve(&self, rid: Option<u64>, r: Result<Value, String>) {
        if let Some(tx) = rid.and_then(|rid| self.pending.lock().unwrap().remove(&rid)) {
            let _ = tx.send(r);
        }
    }

    // ------------------------------------------------------------ events of the agent

    pub fn on_event(self: &Arc<Self>, payload: &str) {
        let Ok(m) = serde_json::from_str::<Value>(payload) else { return };
        let t = m.get("t").and_then(Value::as_str).unwrap_or("");
        // connected directly, the window is only for a look: its agent reports nothing else
        if self.direct().is_some() && !matches!(t, "log" | "token" | "props") {
            return;
        }
        self.on_report(&m);
    }

    /// A report of the agent, or of the direct connection in the same form.
    fn on_report(self: &Arc<Self>, m: &Value) {
        let m = m.clone();
        let t = m.get("t").and_then(Value::as_str).unwrap_or("");
        let rid = m.get("rid").and_then(Value::as_u64);
        match t {
            "log" => log::info!("discord agent: {}", m.get("msg").and_then(Value::as_str).unwrap_or("")),
            "state" => self.state_vars(
                m.get("text").and_then(Value::as_str).unwrap_or(""),
                m.get("vars").cloned().unwrap_or(Value::Null),
                m.get("connected").and_then(Value::as_bool).unwrap_or(false),
            ),
            "fatal" => self.state(tr!("Discord changed: live updates don't work"), false),
            "unauthorized" => {
                self.stop_direct();
                self.forget_token();
                self.state(tr!("Discord ended the session: log in again"), false);
                self.emit("dc-unauthorized", json!({}));
            }
            "token" => {
                if let Some(tok) = m.get("token").and_then(Value::as_str) {
                    if self.read_token().as_deref() != Some(tok) {
                        self.save_token(tok);
                    }
                    // logged in: from now on without the web app, if so set
                    if self.st.lock().unwrap().direct_on {
                        self.start_direct(tok.to_string());
                    }
                }
            }
            // the web app's client properties, for the direct connection to look the same
            "props" => {
                if let Some(p) = m.get("value").and_then(Value::as_str) {
                    let path = self.props_path();
                    if std::fs::read_to_string(&path).ok().as_deref() != Some(p) {
                        if let Err(e) = write_atomic(&path, p.as_bytes()) {
                            log::warn!("{}: {e}", path.display());
                        }
                    }
                }
            }
            "read_states" => self.on_read_states(&m),
            "mutes" => self.on_mutes(&m),
            "guild_added" => {
                if let Some(g) = m.get("guild") {
                    let chats: Vec<Chat> = m
                        .get("channels")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|ch| is_chat(ch))
                        .map(|ch| self.guild_chat(g, ch))
                        .collect();
                    let mut st = self.st.lock().unwrap();
                    for c in &chats {
                        st.chats.insert(c.key.clone(), c.clone());
                    }
                    drop(st);
                    if !chats.is_empty() {
                        self.emit("chats", json!({"net": self.net(), "chats": chats}));
                    }
                }
            }
            "me" => {
                let user = m.get("user").cloned().unwrap_or(Value::Null);
                let window = {
                    let mut st = self.st.lock().unwrap();
                    st.me = Some(user);
                    // which of your sessions this is (connected directly: READY says so)
                    if let Some(h) = s(&m, "session") {
                        st.session_hash = Some(h);
                    }
                    st.window && st.direct.is_none()
                };
                if window {
                    self.send(json!({"event": "webview_hide"})); // logged in: the window goes out of sight
                }
            }
            "relationships" => {
                let list = m.get("list").and_then(Value::as_array).cloned().unwrap_or_default();
                let friends = list
                    .iter()
                    .filter(|r| r.get("type").and_then(Value::as_i64) == Some(1))
                    .filter_map(|r| r.get("user").and_then(|u| s(u, "id")))
                    .collect();
                let blocked = list
                    .iter()
                    .filter(|r| r.get("type").and_then(Value::as_i64) == Some(2))
                    .filter_map(|r| {
                        let u = r.get("user")?;
                        Some((s(u, "id")?, s(u, "global_name").or_else(|| s(u, "username")).unwrap_or_default()))
                    })
                    .collect();
                let mut st = self.st.lock().unwrap();
                st.friends = friends;
                st.blocked = blocked;
            }
            // a friend or block added or removed (here, in Discord's app or elsewhere)
            "relationship" => {
                let Some(id) = s(&m, "id") else { return };
                let add = m.get("add").and_then(Value::as_bool).unwrap_or(false);
                let kind = m.get("type").and_then(Value::as_i64);
                let mut st = self.st.lock().unwrap();
                st.friends.remove(&id);
                st.blocked.retain(|(u, _)| *u != id);
                if add && kind == Some(1) {
                    st.friends.insert(id);
                } else if add && kind == Some(2) {
                    let u = m.get("user").cloned().unwrap_or(Value::Null);
                    let name = s(&u, "global_name").or_else(|| s(&u, "username")).or_else(|| st.users.get(&id).cloned()).unwrap_or_default();
                    st.blocked.push((id, name));
                }
            }
            "dialogs" => self.on_dialogs(&m),
            "ready" => self.on_ready(),
            "channel" => {
                if let Some(ch) = m.get("channel") {
                    let kind = ch.get("type").and_then(Value::as_i64).unwrap_or(-1);
                    let chat = if kind == 1 || kind == 3 {
                        Some(self.dm_chat(ch))
                    } else if let (true, Some(gid)) = (is_chat(ch), s(ch, "guild_id")) {
                        // a new channel of a server, or a thread you started or joined
                        let name = self.st.lock().unwrap().guild_names.get(&gid).cloned().unwrap_or_default();
                        Some(self.guild_chat(&json!({"id": gid, "name": name}), ch))
                    } else {
                        None
                    };
                    if let Some(chat) = chat {
                        self.st.lock().unwrap().chats.insert(chat.key.clone(), chat.clone());
                        self.emit("chats", json!({"net": self.net(), "chats": [chat]}));
                    }
                }
            }
            // a server's channel changed: did you get to see it, or no longer?
            "channel_update" => {
                let Some(ch) = m.get("channel") else { return };
                let Some(id) = s(ch, "id").filter(|_| ch.get("guild_id").is_some()) else { return };
                let known = self.st.lock().unwrap().chats.contains_key(&self.key(&id));
                if known && is_hidden(ch) {
                    self.on_report(&json!({"t": "gone", "channelId": id}));
                } else if !known && is_chat(ch) {
                    self.on_report(&json!({"t": "channel", "channel": ch}));
                }
            }
            "gone" => {
                let keys: Vec<String> = {
                    let mut st = self.st.lock().unwrap();
                    let keys: Vec<String> = match (m.get("channelId").and_then(Value::as_str), m.get("guildId").and_then(Value::as_str)) {
                        (Some(ch), _) => vec![self.key(ch)],
                        (None, Some(g)) => st.chats.values().filter(|c| c.guild.as_deref() == Some(g)).map(|c| c.key.clone()).collect(),
                        _ => vec![],
                    };
                    for k in &keys {
                        st.chats.remove(k);
                    }
                    keys
                };
                for key in keys {
                    self.emit("chat-gone", json!({"chat": key}));
                }
            }
            "message" => {
                if let Some(raw) = m.get("msg") {
                    let msg = self.convert(raw);
                    self.bump(&msg);
                    self.emit("message", json!({"msg": msg}));
                }
            }
            "edit" => {
                if let Some(raw) = m.get("msg") {
                    if raw.get("author").is_some() {
                        let msg = self.convert(raw);
                        self.emit("message-edit", json!({"msg": msg}));
                    }
                }
            }
            "delete" => {
                let ch = s(&m, "channelId").unwrap_or_default();
                let ids: Vec<String> = m
                    .get("ids")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                self.emit("message-delete", json!({"chat": self.key(ch), "ids": ids}));
            }
            "reaction" => self.on_reaction(&m),
            "typing" => {
                let ch = s(&m, "channelId").unwrap_or_default();
                let uid = s(&m, "userId").unwrap_or_default();
                let name = self.st.lock().unwrap().users.get(&uid).cloned().or_else(|| s(&m, "name"));
                if let Some(name) = name {
                    self.emit("typing", json!({"chat": self.key(ch), "name": name, "typing": true}));
                }
            }
            "presence" => {
                let uid = s(&m, "userId").unwrap_or_default();
                let online = matches!(m.get("status").and_then(Value::as_str), Some("online" | "idle" | "dnd"));
                let changed: Vec<Chat> = {
                    let mut st = self.st.lock().unwrap();
                    st.chats
                        .values_mut()
                        .filter(|c| c.user_id.as_deref() == Some(uid.as_str()) && c.online != online)
                        .map(|c| {
                            c.online = online;
                            c.clone()
                        })
                        .collect()
                };
                if !changed.is_empty() {
                    self.emit("chats", json!({"net": self.net(), "chats": changed}));
                }
            }
            "ack" => {
                let key = self.key(s(&m, "channelId").unwrap_or_default());
                let chat = {
                    let mut st = self.st.lock().unwrap();
                    st.chats.get_mut(&key).map(|c| {
                        c.unread = 0;
                        c.mentions = 0;
                        c.clone()
                    })
                };
                if let Some(c) = chat {
                    self.emit("chats", json!({"net": self.net(), "chats": [c]}));
                }
                self.emit("read", json!({"chat": key, "unread": 0}));
            }
            "history" => self.resolve(rid, Ok(json!({"msgs": m.get("msgs"), "more": m.get("more")}))),
            "search" => self.resolve(rid, Ok(json!({"msgs": m.get("msgs")}))),
            "result" => {
                if m.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                    self.resolve(rid, Ok(m.get("data").cloned().unwrap_or(Value::Null)));
                } else {
                    let msg = m.get("msg").and_then(Value::as_str).unwrap_or("Discord error").to_string();
                    self.resolve(rid, Err(msg));
                }
            }
            _ => {}
        }
    }

    /// What you read where (direct connection, at the start): unread private chats, and
    /// mentions everywhere. Discord tells the last message read; a newer last message in the
    /// chat counts as unread.
    fn on_read_states(&self, m: &Value) {
        let mut st = self.st.lock().unwrap();
        for e in m.get("entries").and_then(Value::as_array).into_iter().flatten() {
            let Some(id) = s(e, "id") else { continue };
            let Some(c) = st.loading.get_mut(&self.key(&id)) else { continue };
            let read = snowflake_time(e.get("last_message_id").and_then(Value::as_str));
            let mentions = e.get("mention_count").and_then(Value::as_i64).unwrap_or(0);
            let newer = read > 0 && c.rank > read;
            c.mentions = mentions;
            c.unread = if c.guild.is_none() && newer { mentions.max(1) } else { mentions };
        }
    }

    /// Muted servers and channels (direct connection, at the start).
    fn on_mutes(&self, m: &Value) {
        let list = |k: &str| -> HashSet<String> {
            m.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
        };
        let (guilds, channels) = (list("guilds"), list("channels"));
        let mut st = self.st.lock().unwrap();
        for c in st.loading.values_mut() {
            if channels.contains(&c.id) || c.guild.as_ref().is_some_and(|g| guilds.contains(g)) {
                c.muted = true;
            }
        }
    }

    /// People by name among those MultiZilla saw (direct connection: no Discord stores to ask).
    fn find_users(&self, query: &str) -> Value {
        let q = query.trim().trim_start_matches('@').to_lowercase();
        if q.is_empty() {
            return json!([]);
        }
        let st = self.st.lock().unwrap();
        let mut hits: Vec<(u8, String, String)> = st
            .users
            .iter()
            .filter_map(|(id, name)| {
                let n = name.to_lowercase();
                let rank = if n == q { 0 } else if n.starts_with(&q) { 1 } else if n.contains(&q) { 2 } else { return None };
                Some((rank, id.clone(), name.clone()))
            })
            .collect();
        hits.sort();
        json!(hits.into_iter().take(12).map(|(_, id, name)| json!({"id": id, "name": name})).collect::<Vec<_>>())
    }

    fn on_dialogs(&self, m: &Value) {
        let channels = m.get("channels").and_then(Value::as_array).cloned().unwrap_or_default();
        if m.get("kind").and_then(Value::as_str) == Some("dm") {
            for ch in &channels {
                let c = self.dm_chat(ch);
                self.st.lock().unwrap().loading.insert(c.key.clone(), c);
            }
        } else if let Some(g) = m.get("guild") {
            for ch in &channels {
                if is_chat(ch) {
                    let c = self.guild_chat(g, ch);
                    self.st.lock().unwrap().loading.insert(c.key.clone(), c);
                }
            }
        }
    }

    fn on_ready(&self) {
        let days = self.st.lock().unwrap().friend_days;
        let chats: Vec<Chat> = {
            let mut st = self.st.lock().unwrap();
            let loading: Vec<Chat> = st.loading.drain().map(|(_, c)| c).collect();
            for mut c in loading {
                if let Some(uid) = &c.user_id {
                    c.contact = st.friends.contains(uid);
                    // a real friend: on your friend list and active in the last days
                    c.friend = c.contact && chrono::Utc::now().timestamp() - c.rank <= days * 86400;
                }
                st.chats.insert(c.key.clone(), c);
            }
            st.ready = true;
            st.chats.values().cloned().collect()
        };
        self.emit("chats", json!({"net": self.net(), "chats": chats}));
        if let Some(who) = self.identity() {
            self.emit("me", json!({"net": self.net(), "identity": who}));
        }
        self.state(tr!("connected"), true);
    }

    fn on_reaction(&self, m: &Value) {
        let ch = s(m, "channelId").unwrap_or_default();
        let mid = s(m, "messageId").unwrap_or_default();
        let e = m.get("emoji").cloned().unwrap_or(Value::Null);
        let name = s(&e, "name").unwrap_or_else(|| "★".into());
        let emoji = if s(&e, "id").is_some() { format!(":{name}:") } else { name };
        let add = m.get("add").and_then(Value::as_bool).unwrap_or(false);
        let me = m.get("me").and_then(Value::as_bool).unwrap_or(false);
        if me {
            let mut st = self.st.lock().unwrap();
            let mine = st.mine.entry(format!("{ch}/{mid}")).or_default();
            mine.retain(|x| x != &emoji);
            if add {
                mine.push(emoji.clone());
            }
        }
        self.emit(
            "reaction",
            json!({"chat": self.key(ch), "id": mid, "emoji": emoji, "delta": if add {1} else {-1}, "mine": me}),
        );
    }

    /// A new message moves its chat up and counts as unread.
    fn bump(&self, msg: &Message) {
        let chat = {
            let mut st = self.st.lock().unwrap();
            if let Some(ch) = st.chats.get(&msg.chat).map(|c| c.id.clone()) {
                st.last_ids.insert(ch, msg.id.clone());
            }
            let open = st.open.contains(&msg.chat);
            st.chats.get_mut(&msg.chat).map(|c| {
                c.rank = msg.date;
                if msg.out {
                    c.sent = c.sent.max(msg.date);
                }
                c.last_text = msg.snippet(80);
                if !msg.out && !open {
                    c.unread += 1;
                    if msg.mentioned {
                        c.mentions += 1;
                    }
                }
                if msg.out {
                    c.friend = c.user_id.is_some();
                }
                c.clone()
            })
        };
        if let Some(c) = chat {
            self.emit("chats", json!({"net": self.net(), "chats": [c]}));
        }
    }

    // ------------------------------------------------------------ chats

    fn dm_chat(&self, ch: &Value) -> Chat {
        let id = s(ch, "id").unwrap_or_default();
        let recips = ch.get("recipients").and_then(Value::as_array).cloned().unwrap_or_default();
        let kind = ch.get("type").and_then(Value::as_i64).unwrap_or(1);
        let mut st = self.st.lock().unwrap();
        if let Some(last) = s(ch, "last_message_id") {
            st.last_ids.insert(id.clone(), last);
        }
        let mut chat = Chat {
            key: self.key(&id),
            net: self.net().into(),
            id: id.clone(),
            rank: snowflake_time(ch.get("last_message_id").and_then(Value::as_str)),
            can_send: true,
            ..Default::default()
        };
        if kind == 1 && !recips.is_empty() {
            let u = &recips[0];
            let uid = s(u, "id").unwrap_or_default();
            let name = s(u, "global_name").or_else(|| s(u, "username")).unwrap_or_default();
            st.users.insert(uid.clone(), name.clone());
            chat.title = name;
            chat.kind = if u.get("bot").and_then(Value::as_bool).unwrap_or(false) { "bot" } else { "private" }.into();
            chat.username = s(u, "username");
            chat.photo = s(u, "avatar").map(|a| format!("{CDN}/avatars/{uid}/{a}.png?size=160"));
            chat.user_id = Some(uid);
        } else {
            let names: Vec<String> =
                recips.iter().filter_map(|r| s(r, "global_name").or_else(|| s(r, "username"))).collect();
            chat.title = s(ch, "name").filter(|n| !n.is_empty()).unwrap_or_else(|| names.join(", "));
            chat.kind = "group".into();
            chat.photo = s(ch, "icon").map(|i| format!("{CDN}/channel-icons/{id}/{i}.png?size=160"));
        }
        chat.pinned = st.pins.contains(&id);
        chat.pin_order = st.pins.iter().position(|p| p == &id).unwrap_or(0) as i64;
        st.channel_names.insert(id, chat.title.clone());
        chat
    }

    fn guild_chat(&self, g: &Value, ch: &Value) -> Chat {
        let id = s(ch, "id").unwrap_or_default();
        let gid = s(g, "id").unwrap_or_default();
        let gname = s(g, "name").unwrap_or_default();
        let mut cname = s(ch, "name").unwrap_or_default();
        let mut st = self.st.lock().unwrap();
        // a thread: under its channel ("#general › the thread")
        let thread = matches!(ch.get("type").and_then(Value::as_i64), Some(10..=12));
        if let Some(parent) = s(ch, "parent_id").filter(|_| thread).and_then(|p| st.channel_names.get(&p).cloned()) {
            cname = format!("{parent} › {cname}");
        }
        st.guild_names.insert(gid.clone(), gname.clone());
        if let Some(o) = s(g, "owner_id") {
            st.guild_owner.insert(gid.clone(), o);
        }
        st.guild_of.insert(id.clone(), gid.clone());
        st.channel_names.insert(id.clone(), cname.clone());
        if let Some(last) = s(ch, "last_message_id") {
            st.last_ids.insert(id.clone(), last);
        }
        Chat {
            key: self.key(&id),
            net: self.net().into(),
            id: id.clone(),
            title: format!("{gname} › #{cname}"),
            kind: if ch.get("type").and_then(Value::as_i64) == Some(5) { "channel" } else { "group" }.into(),
            rank: snowflake_time(ch.get("last_message_id").and_then(Value::as_str)),
            photo: s(g, "icon").map(|i| format!("{CDN}/icons/{gid}/{i}.png?size=160")),
            server: Some(gname),
            guild: Some(gid),
            pinned: st.pins.contains(&id),
            pin_order: st.pins.iter().position(|p| p == &id).unwrap_or(0) as i64,
            can_send: true,
            ..Default::default()
        }
    }

    /// Discord has no pinned chats: MultiZilla keeps them (discord_pins.json).
    pub fn set_pinned(&self, channel: &str, pinned: bool) {
        let chat = {
            let mut st = self.st.lock().unwrap();
            st.pins.retain(|p| p != channel);
            if pinned {
                st.pins.insert(0, channel.to_string());
            }
            let pins = st.pins.clone();
            drop(st);
            self.save_pins(&pins);
            let mut st = self.st.lock().unwrap();
            st.chats.get_mut(&self.key(channel)).map(|c| {
                c.pinned = pinned;
                c.pin_order = pins.iter().position(|p| p == channel).unwrap_or(0) as i64;
                c.clone()
            })
        };
        if let Some(c) = chat {
            self.emit("chats", json!({"net": self.net(), "chats": [c]}));
        }
    }

    // ------------------------------------------------------------ messages

    fn names_of(&self, raw: &Value) -> Names {
        let st = self.st.lock().unwrap();
        let mut n = Names { users: st.users.clone(), channels: st.channel_names.clone(), ..Default::default() };
        drop(st);
        for u in raw.get("mentions").and_then(Value::as_array).into_iter().flatten() {
            if let (Some(id), Some(name)) = (s(u, "id"), s(u, "global_name").or_else(|| s(u, "username"))) {
                n.users.insert(id, name);
            }
        }
        n
    }

    fn nick(&self, author: &Value) -> String {
        let name = author
            .get("member")
            .and_then(|m| s(m, "nick"))
            .or_else(|| s(author, "global_name"))
            .or_else(|| s(author, "username"))
            .unwrap_or_else(|| "?".into());
        if let Some(id) = s(author, "id") {
            self.st.lock().unwrap().users.entry(id).or_insert_with(|| name.clone());
        }
        name
    }

    fn convert(&self, raw: &Value) -> Message {
        let ch = s(raw, "channel_id").unwrap_or_default();
        let id = s(raw, "id").unwrap_or_default();
        let author = raw.get("author").cloned().unwrap_or(Value::Null);
        let me_id = self.st.lock().unwrap().me.as_ref().and_then(|m| s(m, "id")).unwrap_or_default();
        let sender_id = s(&author, "id");
        let mut msg = Message {
            chat: self.key(&ch),
            id: id.clone(),
            date: iso_time(raw.get("timestamp").and_then(Value::as_str)),
            sender: self.nick(&author),
            out: sender_id.as_deref() == Some(me_id.as_str()),
            sender_id,
            kind: "msg".into(),
            edited: raw.get("edited_timestamp").map(|v| !v.is_null()).unwrap_or(false),
            pinned: raw.get("pinned").and_then(Value::as_bool).unwrap_or(false),
            ..Default::default()
        };
        let typ = raw.get("type").and_then(Value::as_i64).unwrap_or(0);
        if typ != 0 && typ != 19 {
            msg.kind = match typ {
                7 => "join",
                2 => "part",
                _ => "service",
            }
            .into();
            msg.text = raw.get("content").and_then(Value::as_str).unwrap_or("").to_string();
            msg.html = format::escape(&msg.text);
            return msg;
        }
        let names = self.names_of(raw);
        let mut content = raw.get("content").and_then(Value::as_str).unwrap_or("").to_string();
        let mut atts = raw.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut embeds = raw.get("embeds").and_then(Value::as_array).cloned().unwrap_or_default();
        if let Some(snap) = raw.get("message_snapshots").and_then(Value::as_array).and_then(|a| a.first()) {
            if content.is_empty() {
                let sm = snap.get("message").cloned().unwrap_or(Value::Null);
                content = sm.get("content").and_then(Value::as_str).unwrap_or("").to_string();
                atts = sm.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
                embeds = sm.get("embeds").and_then(Value::as_array).cloned().unwrap_or_default();
                msg.forwarded = Some(String::new());
            }
        }
        msg.html = format::dc_html(&content, &names);
        msg.text = format::dc_plain(&content, &names);
        let me_mentioned = raw
            .get("mentions")
            .and_then(Value::as_array)
            .map(|a| a.iter().any(|u| s(u, "id").as_deref() == Some(me_id.as_str())))
            .unwrap_or(false);
        msg.mentioned = !msg.out && (me_mentioned || raw.get("mention_everyone").and_then(Value::as_bool).unwrap_or(false));
        if let Some(r) = raw.get("referenced_message").filter(|r| !r.is_null()) {
            let snippet = format::dc_plain(r.get("content").and_then(Value::as_str).unwrap_or(""), &self.names_of(r));
            let snippet: String = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
            msg.reply = Some(ReplyTo {
                id: s(r, "id").unwrap_or_default(),
                sender: self.nick(r.get("author").unwrap_or(&Value::Null)),
                snippet: snippet.chars().take(60).collect(),
            });
        } else if let Some(r) = raw.get("message_reference") {
            msg.reply = s(r, "message_id").map(|id| ReplyTo { id, ..Default::default() });
        }
        for r in raw.get("reactions").and_then(Value::as_array).into_iter().flatten() {
            let e = r.get("emoji").cloned().unwrap_or(Value::Null);
            let name = s(&e, "name").unwrap_or_else(|| "★".into());
            let emoji = if s(&e, "id").is_some() { format!(":{name}:") } else { name };
            let mine = r.get("me").and_then(Value::as_bool).unwrap_or(false);
            if mine {
                self.st.lock().unwrap().mine.entry(format!("{ch}/{id}")).or_default().push(emoji.clone());
            }
            msg.reactions.push(Reaction { emoji, count: r.get("count").and_then(Value::as_i64).unwrap_or(1), mine, who: vec![] });
        }
        for a in &atts {
            let ctype = s(a, "content_type").unwrap_or_default();
            let kind = if ctype.starts_with("image/gif") {
                "gif"
            } else if ctype.starts_with("image/") {
                "photo"
            } else if ctype.starts_with("video/") {
                "video"
            } else if ctype.starts_with("audio/") {
                if a.get("waveform").is_some() { "voice" } else { "audio" }
            } else {
                "file"
            };
            let url = s(a, "url");
            msg.media.push(Media {
                kind: kind.into(),
                name: s(a, "filename").unwrap_or_default(),
                size: a.get("size").and_then(Value::as_i64).unwrap_or(0),
                width: a.get("width").and_then(Value::as_i64).unwrap_or(0) as i32,
                height: a.get("height").and_then(Value::as_i64).unwrap_or(0) as i32,
                duration: a.get("duration_secs").and_then(Value::as_f64).unwrap_or(0.0) as i32,
                // images: Discord's resized preview, the full file on click; videos: the first
                // frame as a picture from Discord's media proxy, as Discord shows it
                preview: match kind {
                    "photo" => s(a, "proxy_url").map(|u| with_query(&u, "width=640&height=480")),
                    "video" => s(a, "proxy_url").map(|u| with_query(&u, "format=jpeg")),
                    _ => None,
                },
                path: url.clone(),
                file: url,
                mime: Some(ctype),
                waveform: a
                    .get("waveform")
                    .and_then(Value::as_str)
                    .and_then(|w| base64::Engine::decode(&base64::engine::general_purpose::STANDARD, w).ok())
                    .map(|b| b.iter().map(|x| x / 8).collect()),
                ..Default::default()
            });
        }
        if msg.media.is_empty() {
            for e in &embeds {
                // a video Discord passes on itself (a GIF from Tenor, a link to an .mp4): the
                // video, with its picture as preview; a GIF then plays by itself
                let video = e.get("video").and_then(|v| s(v, "proxy_url").map(|u| (v, u)));
                if let Some((v, u)) = video {
                    let gif = s(e, "type").as_deref() == Some("gifv");
                    let poster = e.get("thumbnail").and_then(|t| s(t, "proxy_url").or_else(|| s(t, "url")));
                    msg.media.push(Media {
                        kind: if gif { "gif" } else { "video" }.into(),
                        width: v.get("width").and_then(Value::as_i64).unwrap_or(0) as i32,
                        height: v.get("height").and_then(Value::as_i64).unwrap_or(0) as i32,
                        preview: poster.or_else(|| Some(with_query(&u, "format=jpeg"))),
                        path: Some(u.clone()),
                        file: Some(u),
                        mime: Some("video/mp4".into()),
                        ..Default::default()
                    });
                    break;
                }
                let img = e.get("image").or_else(|| e.get("thumbnail"));
                if let Some(img) = img {
                    if let Some(u) = s(img, "proxy_url").or_else(|| s(img, "url")) {
                        let is_video = s(e, "type").as_deref() == Some("gifv");
                        msg.media.push(Media {
                            kind: if is_video { "gif" } else { "photo" }.into(),
                            width: img.get("width").and_then(Value::as_i64).unwrap_or(0) as i32,
                            height: img.get("height").and_then(Value::as_i64).unwrap_or(0) as i32,
                            preview: Some(u.clone()),
                            path: Some(u.clone()),
                            file: Some(u),
                            ..Default::default()
                        });
                        break;
                    }
                }
            }
        }
        if let Some(p) = raw.get("poll").filter(|p| !p.is_null()) {
            let counts = p.pointer("/results/answer_counts").and_then(Value::as_array).cloned().unwrap_or_default();
            let count = |aid: &str| counts.iter().find(|c| s(c, "id").as_deref() == Some(aid));
            let options: Vec<PollOption> = p
                .get("answers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|a| {
                    let aid = s(a, "answer_id").unwrap_or_default();
                    let c = count(&aid);
                    PollOption {
                        text: a.pointer("/poll_media/text").and_then(Value::as_str).unwrap_or("").into(),
                        votes: c.and_then(|c| c.get("count")).and_then(Value::as_i64).unwrap_or(0),
                        chosen: c.and_then(|c| c.get("me_voted")).and_then(Value::as_bool).unwrap_or(false),
                        id: aid,
                        ..Default::default()
                    }
                })
                .collect();
            let total: i64 = options.iter().map(|o| o.votes).sum();
            let options = options
                .into_iter()
                .map(|mut o| {
                    o.percent = if total > 0 { o.votes * 100 / total } else { 0 };
                    o
                })
                .collect();
            let question = p.pointer("/question/text").and_then(Value::as_str).unwrap_or("").to_string();
            msg.text = format!("📊 {question}");
            msg.poll = Some(Poll {
                question,
                options,
                total,
                multiple: p.get("allow_multiselect").and_then(Value::as_bool).unwrap_or(false),
                anonymous: false,
                quiz: false,
                closed: p.pointer("/results/is_finalized").and_then(Value::as_bool).unwrap_or(false)
                    || iso_time(p.get("expiry").and_then(Value::as_str)) < chrono::Utc::now().timestamp() && p.get("expiry").map(|e| !e.is_null()).unwrap_or(false),
            });
        }
        // buttons under bot messages: links, and the bot's own ones (an interaction, with what
        // it needs in `data`: the button's custom_id, the bot and the message's flags)
        let app = s(raw, "application_id").or_else(|| raw.pointer("/author/id").and_then(Value::as_str).map(String::from)).unwrap_or_default();
        let flags = raw.get("flags").and_then(Value::as_i64).unwrap_or(0);
        for row in raw.get("components").and_then(Value::as_array).into_iter().flatten() {
            let buttons: Vec<Button> = row
                .get("components")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|c| c.get("type").and_then(Value::as_i64) == Some(2))
                .map(|c| {
                    let text = s(c, "label").or_else(|| c.pointer("/emoji/name").and_then(Value::as_str).map(String::from)).unwrap_or_default();
                    let disabled = c.get("disabled").and_then(Value::as_bool).unwrap_or(false);
                    match (s(c, "url"), s(c, "custom_id")) {
                        (Some(url), _) => Button { text, kind: "url".into(), data: url },
                        (None, Some(id)) if !disabled => Button { text, kind: "callback".into(), data: json!({"c": id, "a": app, "f": flags}).to_string() },
                        _ => Button { text, kind: "other".into(), data: String::new() },
                    }
                })
                .collect();
            if !buttons.is_empty() {
                msg.buttons.push(buttons);
            }
        }
        for st in raw.get("sticker_items").and_then(Value::as_array).into_iter().flatten() {
            if msg.media.is_empty() {
                let sid = s(st, "id").unwrap_or_default();
                let u = format!("{CDN}/stickers/{sid}.png?size=160");
                msg.media.push(Media {
                    kind: "sticker".into(),
                    name: s(st, "name").unwrap_or_default(),
                    width: 160,
                    height: 160,
                    preview: Some(u.clone()),
                    path: Some(u),
                    ..Default::default()
                });
            }
        }
        msg
    }

    fn channel(key_id: &str) -> String {
        key_id.to_string()
    }

    pub async fn open_chat(&self, channel: &str, before: Option<String>) -> Result<(Vec<Message>, bool), String> {
        let key = self.key(channel);
        if before.is_none() {
            self.st.lock().unwrap().open.insert(key);
        }
        let mut o = json!({"c": "open", "channelId": Self::channel(channel), "limit": PAGE});
        if let Some(b) = before {
            o["before"] = json!(b);
        }
        let r = self.call(o).await?;
        let raw = r.get("msgs").and_then(Value::as_array).cloned().unwrap_or_default();
        let more = r.get("more").and_then(Value::as_bool).unwrap_or(false);
        let msgs = raw.iter().rev().map(|m| self.convert(m)).collect();
        Ok((msgs, more))
    }

    pub fn close_chat(&self, channel: &str) {
        self.st.lock().unwrap().open.remove(&self.key(channel));
    }

    pub async fn send_text(&self, channel: &str, text: String, reply_to: Option<String>, silent: bool) -> Result<Message, String> {
        let r = self
            .call(json!({"c": "send", "channelId": channel, "content": text, "replyId": reply_to, "silent": silent}))
            .await?;
        Ok(self.convert(&r))
    }

    pub async fn edit_text(&self, channel: &str, id: &str, text: String) -> Result<Message, String> {
        let r = self.call(json!({"c": "edit", "channelId": channel, "messageId": id, "content": text})).await?;
        Ok(self.convert(&r))
    }

    pub async fn delete(&self, channel: &str, ids: Vec<String>) -> Result<(), String> {
        for id in ids {
            self.call(json!({"c": "delete", "channelId": channel, "messageId": id})).await?;
        }
        Ok(())
    }

    /// Your reaction on or off; Discord allows several reactions per message.
    pub async fn react(&self, channel: &str, id: &str, emoji: &str, add: bool) -> Result<(), String> {
        if emoji.starts_with(':') {
            return Err("custom emoji can't be used here".into());
        }
        self.call(json!({"c": "react", "channelId": channel, "messageId": id, "emojiName": emoji, "add": add}))
            .await
            .map(|_| ())
    }

    pub fn mark_read(&self, channel: &str, last_id: &str) {
        let key = self.key(channel);
        if let Some(c) = self.st.lock().unwrap().chats.get_mut(&key) {
            c.unread = 0;
            c.mentions = 0;
        }
        self.cmd(json!({"c": "ack", "channelId": channel, "messageId": last_id}));
    }

    pub fn typing(&self, channel: &str) {
        self.cmd(json!({"c": "typing", "channelId": channel}));
    }

    pub async fn pin_message(&self, channel: &str, id: &str, pin: bool) -> Result<(), String> {
        self.call(json!({"c": "pin", "channelId": channel, "messageId": id, "pin": pin})).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_query_parameters() {
        assert_eq!(with_query("https://media.discordapp.net/a/v.mp4?ex=1&hm=2", "format=jpeg"), "https://media.discordapp.net/a/v.mp4?ex=1&hm=2&format=jpeg");
        assert_eq!(with_query("https://media.discordapp.net/a/v.mp4", "format=jpeg"), "https://media.discordapp.net/a/v.mp4?format=jpeg");
    }

    #[test]
    fn channels_you_may_not_see() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let d = Discord::new(tx);
        let hidden = json!({"id": "51", "type": 0, "guild_id": "5", "name": "___hidden___", "flags": 1 << 17});
        let seen = json!({"id": "51", "type": 0, "guild_id": "5", "name": "secret", "flags": 0});
        assert!(is_hidden(&hidden) && !is_chat(&hidden));
        assert!(is_chat(&seen) && !is_chat(&json!({"id": "52", "type": 2, "name": "voice"})));
        d.on_report(&json!({"t": "dialogs", "kind": "guild", "guild": {"id": "5", "name": "S"},
            "channels": [{"id": "50", "type": 0, "name": "general"}, hidden]}));
        assert_eq!(d.st.lock().unwrap().loading.len(), 1);
        // access given, then taken away again
        let keys = || d.st.lock().unwrap().chats.keys().cloned().collect::<Vec<_>>();
        d.on_report(&json!({"t": "channel_update", "channel": hidden}));
        assert!(keys().is_empty());
        d.on_report(&json!({"t": "channel_update", "channel": seen}));
        assert_eq!(keys(), vec![d.key("51")]);
        d.on_report(&json!({"t": "channel_update", "channel": hidden}));
        assert!(keys().is_empty());
        let mut last = String::new();
        while let Ok(l) = rx.try_recv() {
            last = l;
        }
        assert!(last.contains("chat_gone"), "{last}");
    }

    #[test]
    fn snowflakes() {
        // 175928847299117063 is Discord's documented example: 2016-04-30 11:18:25.796 UTC
        assert_eq!(snowflake_time(Some("175928847299117063")), 1462015105);
        assert_eq!(snowflake_time(None), 0);
        assert_eq!(iso_time(Some("2016-04-30T11:18:25.796000+00:00")), 1462015105);
    }
}
