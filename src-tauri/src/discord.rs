//! Discord through the real Discord web app, in a hidden window.
//!
//! The window loads discord.com with discord_agent.js; the agent finds the login and
//! Discord's live events and talks to us through the command `dc_event` (allowed only for
//! discord.com, see capabilities/discord.json). We send commands back with
//! `window.__mzcmd({...})`. Chats are keyed by their channel id: "dc:<channel id>".
//!
//! Discord doesn't allow other programs to use your account and can block it for that;
//! the interface says so before you log in.

use crate::config::{self, Config};
use crate::format::{self, Names};
use crate::model::{Button, Chat, Identity, Media, Message, Net, Poll, PollOption, Reaction, ReplyTo};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::sync::oneshot;

#[path = "discord_more.rs"]
mod more;

const AGENT: &str = include_str!("discord_agent.js");
const CDN: &str = "https://cdn.discordapp.com";
pub const LABEL: &str = "discord";
const PAGE: i64 = 50;
/// Discord's text channels (0) and announcement channels (5)
const TEXT_CHANNELS: [i64; 2] = [0, 5];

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
    open: HashSet<String>,
    /// your reactions per message, to toggle them
    mine: HashMap<String, Vec<String>>,
    pins: Vec<String>,
    ready: bool,
    /// people you blocked: (id, name)
    blocked: Vec<(String, String)>,
    guild_names: HashMap<String, String>,
}

pub struct Discord {
    app: AppHandle,
    cfg: Arc<Mutex<Config>>,
    st: Mutex<State>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>,
    next: AtomicU64,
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

impl Discord {
    pub fn new(app: AppHandle, cfg: Arc<Mutex<Config>>) -> Arc<Discord> {
        Arc::new(Discord {
            app,
            cfg,
            st: Mutex::new(State { pins: config::read_pins(), ..Default::default() }),
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
        })
    }

    fn emit(&self, ev: &str, payload: Value) {
        let _ = self.app.emit(ev, payload);
    }

    fn state(&self, text: &str, connected: bool) {
        self.emit("net-state", json!({"net": "dc", "text": text, "connected": connected}));
    }

    /// A state text from the agent, with {name} values the frontend fills in after translating.
    fn state_vars(&self, text: &str, vars: Value, connected: bool) {
        self.emit("net-state", json!({"net": "dc", "text": text, "vars": vars, "connected": connected}));
    }

    fn window(&self) -> Option<WebviewWindow> {
        self.app.get_webview_window(LABEL)
    }

    pub fn running(&self) -> bool {
        self.window().is_some()
    }

    // ------------------------------------------------------------ the window

    /// Starts the hidden Discord window. Without a saved login it shows itself, so you
    /// can log in there (captcha and two-step verification work as on the website).
    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        if let Some(w) = self.window() {
            if config::read_token().is_none() {
                let _ = w.show();
                let _ = w.set_focus();
            }
            return Ok(());
        }
        let token = config::read_token();
        let mut script = String::new();
        if let Some(t) = &token {
            script.push_str(&format!("window.__mztoken = {};\n", json!(t)));
        }
        script.push_str(AGENT);
        let url = if token.is_some() { "https://discord.com/app" } else { "https://discord.com/login" };
        let w = WebviewWindowBuilder::new(&self.app, LABEL, WebviewUrl::External(url.parse().unwrap()))
            .title("Discord – MultiZilla")
            .inner_size(1000.0, 760.0)
            .visible(token.is_none())
            .initialization_script(&script)
            .build()
            .map_err(|e| e.to_string())?;
        // closing it only hides it: the connection stays
        let hide = w.clone();
        w.on_window_event(move |e| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = e {
                api.prevent_close();
                let _ = hide.hide();
            }
        });
        self.state(tr!("connecting…"), false);
        Ok(())
    }

    pub fn show_window(&self) {
        if let Some(w) = self.window() {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }

    pub fn stop(&self) {
        if let Some(w) = self.window() {
            let _ = w.destroy();
        }
        let mut st = self.st.lock().unwrap();
        st.ready = false;
        st.chats.clear();
        drop(st);
        self.state(tr!("not connected"), false);
        self.emit("chats-reset", json!({"net": "dc"}));
    }

    pub fn logout(&self) {
        self.cmd(json!({"c": "logout"}));
        config::forget_token();
        self.cfg.lock().unwrap().set_network("dc", false);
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
        if let Some(w) = self.window() {
            let _ = w.eval(format!("window.__mzcmd && window.__mzcmd({obj})"));
        }
    }

    /// A command with an answer (rid): waits for the agent's "result"/"history"/"search".
    async fn call(&self, mut obj: Value) -> Result<Value, String> {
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
                config::forget_token();
                self.state(tr!("Discord ended the session: log in again"), false);
                self.emit("dc-unauthorized", json!({}));
            }
            "token" => {
                if let Some(tok) = m.get("token").and_then(Value::as_str) {
                    if config::read_token().as_deref() != Some(tok) {
                        config::save_token(tok);
                    }
                    self.cfg.lock().unwrap().set_network("dc", true);
                }
            }
            "me" => {
                let user = m.get("user").cloned().unwrap_or(Value::Null);
                self.st.lock().unwrap().me = Some(user);
                if let Some(w) = self.window() {
                    let _ = w.hide(); // logged in: the window goes out of sight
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
            "dialogs" => self.on_dialogs(&m),
            "ready" => self.on_ready(),
            "channel" => {
                if let Some(ch) = m.get("channel") {
                    let kind = ch.get("type").and_then(Value::as_i64).unwrap_or(-1);
                    if kind == 1 || kind == 3 {
                        let chat = self.dm_chat(ch);
                        self.st.lock().unwrap().chats.insert(chat.key.clone(), chat.clone());
                        self.emit("chats", json!({"net": "dc", "chats": [chat]}));
                    }
                }
            }
            "gone" => {
                let keys: Vec<String> = {
                    let mut st = self.st.lock().unwrap();
                    let keys: Vec<String> = match (m.get("channelId").and_then(Value::as_str), m.get("guildId").and_then(Value::as_str)) {
                        (Some(ch), _) => vec![Net::Dc.key(ch)],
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
                self.emit("message-delete", json!({"chat": Net::Dc.key(ch), "ids": ids}));
            }
            "reaction" => self.on_reaction(&m),
            "typing" => {
                let ch = s(&m, "channelId").unwrap_or_default();
                let uid = s(&m, "userId").unwrap_or_default();
                let name = self.st.lock().unwrap().users.get(&uid).cloned();
                if let Some(name) = name {
                    self.emit("typing", json!({"chat": Net::Dc.key(ch), "name": name, "typing": true}));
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
                    self.emit("chats", json!({"net": "dc", "chats": changed}));
                }
            }
            "ack" => {
                let key = Net::Dc.key(s(&m, "channelId").unwrap_or_default());
                let chat = {
                    let mut st = self.st.lock().unwrap();
                    st.chats.get_mut(&key).map(|c| {
                        c.unread = 0;
                        c.mentions = 0;
                        c.clone()
                    })
                };
                if let Some(c) = chat {
                    self.emit("chats", json!({"net": "dc", "chats": [c]}));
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

    fn on_dialogs(&self, m: &Value) {
        let channels = m.get("channels").and_then(Value::as_array).cloned().unwrap_or_default();
        if m.get("kind").and_then(Value::as_str) == Some("dm") {
            for ch in &channels {
                let c = self.dm_chat(ch);
                self.st.lock().unwrap().loading.insert(c.key.clone(), c);
            }
        } else if let Some(g) = m.get("guild") {
            for ch in &channels {
                if TEXT_CHANNELS.contains(&ch.get("type").and_then(Value::as_i64).unwrap_or(-1)) {
                    let c = self.guild_chat(g, ch);
                    self.st.lock().unwrap().loading.insert(c.key.clone(), c);
                }
            }
        }
    }

    fn on_ready(&self) {
        let days = self.cfg.lock().unwrap().values.get("friend_days").and_then(|v| v.as_i64()).unwrap_or(14);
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
        self.emit("chats", json!({"net": "dc", "chats": chats}));
        if let Some(who) = self.identity() {
            self.emit("me", json!({"net": "dc", "identity": who}));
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
            json!({"chat": Net::Dc.key(ch), "id": mid, "emoji": emoji, "delta": if add {1} else {-1}, "mine": me}),
        );
    }

    /// A new message moves its chat up and counts as unread.
    fn bump(&self, msg: &Message) {
        let chat = {
            let mut st = self.st.lock().unwrap();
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
            self.emit("chats", json!({"net": "dc", "chats": [c]}));
        }
    }

    // ------------------------------------------------------------ chats

    fn dm_chat(&self, ch: &Value) -> Chat {
        let id = s(ch, "id").unwrap_or_default();
        let recips = ch.get("recipients").and_then(Value::as_array).cloned().unwrap_or_default();
        let kind = ch.get("type").and_then(Value::as_i64).unwrap_or(1);
        let mut st = self.st.lock().unwrap();
        let mut chat = Chat {
            key: Net::Dc.key(&id),
            net: "dc".into(),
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
        let cname = s(ch, "name").unwrap_or_default();
        let mut st = self.st.lock().unwrap();
        st.guild_names.insert(gid.clone(), gname.clone());
        st.guild_of.insert(id.clone(), gid.clone());
        st.channel_names.insert(id.clone(), cname.clone());
        Chat {
            key: Net::Dc.key(&id),
            net: "dc".into(),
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

    pub fn all_chats(&self) -> Vec<Chat> {
        self.st.lock().unwrap().chats.values().cloned().collect()
    }

    /// Discord has no pinned chats: MultiZilla keeps them (discord_pins.json).
    pub fn set_pinned(&self, channel: &str, pinned: bool) {
        let chat = {
            let mut st = self.st.lock().unwrap();
            st.pins.retain(|p| p != channel);
            if pinned {
                st.pins.insert(0, channel.to_string());
            }
            config::save_pins(&st.pins);
            let pins = st.pins.clone();
            st.chats.get_mut(&Net::Dc.key(channel)).map(|c| {
                c.pinned = pinned;
                c.pin_order = pins.iter().position(|p| p == channel).unwrap_or(0) as i64;
                c.clone()
            })
        };
        if let Some(c) = chat {
            self.emit("chats", json!({"net": "dc", "chats": [c]}));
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
            chat: Net::Dc.key(&ch),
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
                // images: Discord's resized preview, the full file on click
                preview: if kind == "photo" { s(a, "proxy_url").map(|u| format!("{u}?width=640&height=480")) } else { None },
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
        // link buttons under bot messages (other buttons need Discord's own client)
        for row in raw.get("components").and_then(Value::as_array).into_iter().flatten() {
            let buttons: Vec<Button> = row
                .get("components")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|c| c.get("type").and_then(Value::as_i64) == Some(2))
                .map(|c| {
                    let url = s(c, "url");
                    Button {
                        text: s(c, "label").or_else(|| c.pointer("/emoji/name").and_then(Value::as_str).map(String::from)).unwrap_or_default(),
                        kind: if url.is_some() { "url" } else { "other" }.into(),
                        data: url.unwrap_or_default(),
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
        let key = Net::Dc.key(channel);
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
        self.st.lock().unwrap().open.remove(&Net::Dc.key(channel));
    }

    pub async fn send_text(&self, channel: &str, text: String, reply_to: Option<String>) -> Result<Message, String> {
        let r = self
            .call(json!({"c": "send", "channelId": channel, "content": text, "replyId": reply_to}))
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
        let key = Net::Dc.key(channel);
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
    fn snowflakes() {
        // 175928847299117063 is Discord's documented example: 2016-04-30 11:18:25.796 UTC
        assert_eq!(snowflake_time(Some("175928847299117063")), 1462015105);
        assert_eq!(snowflake_time(None), 0);
        assert_eq!(iso_time(Some("2016-04-30T11:18:25.796000+00:00")), 1462015105);
    }
}
