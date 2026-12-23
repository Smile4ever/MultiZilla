//! Signal, a plugin program of MultiZilla's own (plugins/signal): the JSON protocol of
//! docs/plugins/README.md over stdin and stdout, Signal itself through presage.
//!
//! Linking: Add an account saves `linked` and starts the plugin; without a registration in
//! its store it asks Signal for a link and sends it as a QR code (`login` events) until the
//! phone has scanned it. From then on the store (plugin-data/signal/signal.db3: keys,
//! contacts, groups, messages) is all it needs.
//!
//! Chats: "<service id>" for a person (the ACI, a UUID), "g<hex>" for a group (its public
//! group identifier, never the group's secret master key). A message's id is its sent
//! timestamp in milliseconds, as Signal itself refers to messages (replies, reactions,
//! edits, deletions).

use crate::format::{self, Entity};
use crate::history;
use futures::{channel::oneshot, future, StreamExt};
use presage::libsignal_service::configuration::SignalServers;
use presage::libsignal_service::content::{Content, ContentBody};
use presage::libsignal_service::prelude::{GroupMasterKey, GroupSecretParams};
use presage::libsignal_service::protocol::{Aci, ServiceId};
use presage::manager::Registered;
use presage::model::messages::Received;
use presage::proto::{
    body_range, data_message, receipt_message, sync_message, typing_message, AttachmentPointer, BodyRange, DataMessage, EditMessage,
    GroupContextV2, ReceiptMessage, SyncMessage, TypingMessage,
};
use presage::libsignal_service::sender::AttachmentSpec;
use presage::store::{ContentExt, ContentsStore, StateStore, Thread};
use presage::Manager;
use presage_store_sqlite::{OnNewIdentity, SqliteConnectOptions, SqliteStore};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;
use tokio::sync::mpsc;

type R<T> = Result<T, String>;
type Mgr = Manager<SqliteStore, Registered>;

/// pictures up to this size are downloaded by themselves, to show in the chat
const AUTO_DOWNLOAD: u32 = 10 * 1024 * 1024;
/// messages per page of history
const PAGE: u64 = 50;
/// the attachment flags of Signal's protocol
const VOICE: u32 = 1;
const GIF: u32 = 8;
/// a data message that only changes the disappearing-messages timer
const TIMER_UPDATE: u32 = 2;
/// the largest attachment Signal takes
const MAX_UPLOAD: u64 = 100 * 1024 * 1024;

#[derive(Default)]
struct State {
    /// disappearing messages: "chat ts" -> when it goes (ms); a message from someone else
    /// starts its timer once read, until then it waits in `expiring` with its seconds
    /// (both kept in expiry.json across restarts)
    expire_at: HashMap<String, u64>,
    expiring: HashMap<String, u32>,
    /// (chat, message) -> person -> their reaction (Signal allows one per person)
    reactions: HashMap<(String, String), HashMap<String, String>>,
    data: PathBuf,
    /// one per start: the loops of an older start stop by themselves
    generation: u64,
    /// the first batch of waiting messages is in: sending is safe now (presage asks for that)
    synced: bool,
    me: Option<Aci>,
    /// "g<hex>" -> the group's master key
    groups: HashMap<String, [u8; 32]>,
    /// service id -> a name to show
    names: HashMap<String, String>,
    /// file id -> where Signal keeps it
    files: HashMap<String, AttachmentPointer>,
    fetching: HashSet<String>,
    /// chat -> messages from others not read yet (sender, id): their read receipts go out
    /// once MultiZilla marks them read (kept in unread.json across restarts)
    unread: HashMap<String, Vec<(String, u64)>>,
    /// from the history the phone handed over: names of people and groups that the store
    /// doesn't know (kept in history.json)
    old_names: HashMap<String, String>,
    old_groups: HashMap<String, ([u8; 32], String)>,
}

impl State {
    /// A read message's timer starts now.
    fn start_expiry(&mut self, chat: &str, ts: u64) -> bool {
        let key = format!("{chat} {ts}");
        match self.expiring.remove(&key) {
            Some(secs) => {
                self.expire_at.insert(key, now_ms() + secs as u64 * 1000);
                true
            }
            None => false,
        }
    }

    /// Whether a message's time is up.
    fn expired(&self, chat: &str, ts: u64, now: u64) -> bool {
        self.expire_at.get(&format!("{chat} {ts}")).is_some_and(|&at| at <= now)
    }

    /// Records a person's reaction (None: taken back); gives the one it replaces.
    fn reacted(&mut self, chat: &str, msg: &str, who: &str, emoji: Option<String>) -> Option<String> {
        let by = self.reactions.entry((chat.to_string(), msg.to_string())).or_default();
        match emoji {
            Some(e) => by.insert(who.to_string(), e),
            None => by.remove(who),
        }
    }

    /// A message's reactions as the plugin protocol has them: [{emoji, count, mine}].
    fn reactions_of(&self, chat: &str, msg: &str, me: &str) -> Vec<Value> {
        let Some(by) = self.reactions.get(&(chat.to_string(), msg.to_string())) else { return vec![] };
        let mut list: Vec<(String, usize, bool)> = vec![];
        for (who, e) in by {
            match list.iter_mut().find(|(x, ..)| x == e) {
                Some(r) => {
                    r.1 += 1;
                    r.2 |= who == me;
                }
                None => list.push((e.clone(), 1, who == me)),
            }
        }
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        list.into_iter().map(|(emoji, count, mine)| json!({"emoji": emoji, "count": count, "mine": mine})).collect()
    }
}

pub struct Signal {
    out: mpsc::UnboundedSender<String>,
    st: RefCell<State>,
    mgr: RefCell<Option<Mgr>>,
    this: Weak<Signal>,
}

pub fn spawn(out: mpsc::UnboundedSender<String>) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let sg = Rc::new_cyclic(|this| Signal { out, st: RefCell::new(State::default()), mgr: RefCell::new(None), this: this.clone() });
    tokio::task::spawn_local(async move {
        while let Some(line) = rx.recv().await {
            let Ok(q) = serde_json::from_str::<Value>(&line) else { continue };
            let method = q.get("method").and_then(Value::as_str).unwrap_or("").to_string();
            if method == "stop" {
                break;
            }
            let params = q.get("params").cloned().unwrap_or(Value::Null);
            // answers may take a moment (the network): one task each, so messages keep flowing
            let sg = sg.clone();
            tokio::task::spawn_local(async move {
                let r = sg.handle(&method, &params).await;
                if let Some(n) = q.get("id") {
                    let answer = match r {
                        Ok(v) => json!({"id": n, "result": v}),
                        Err(e) => json!({"id": n, "error": e}),
                    };
                    let _ = sg.out.send(answer.to_string());
                }
            });
        }
        sg.st.borrow_mut().generation += 1;
        // the store's connections closed before the program ends
        let store = sg.mgr.borrow().as_ref().map(|m| m.store().clone());
        if let Some(s) = store {
            use presage::store::Store;
            let _ = s.close().await;
        }
    });
    tx
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    (0..s.len()).step_by(2).map(|i| s.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok())).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A group's chat id: its public identifier, which doesn't give the group away.
fn group_chat(master_key: &[u8; 32]) -> String {
    let params = GroupSecretParams::derive_from_master_key(GroupMasterKey::new(*master_key));
    format!("g{}", hex(&params.get_group_identifier()))
}

/// The chat of a message: the person, or the group.
fn chat_of(thread: &Thread) -> String {
    match thread {
        Thread::Contact(id) => id.service_id_string(),
        Thread::Group(key) => group_chat(key),
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// What kind of media an attachment is, as MultiZilla names them.
fn media_kind(a: &AttachmentPointer) -> &'static str {
    let mime = a.content_type.as_deref().unwrap_or("");
    let flags = a.flags.unwrap_or(0);
    if flags & VOICE != 0 {
        "voice"
    } else if flags & GIF != 0 || mime == "image/gif" {
        "gif"
    } else if mime.starts_with("image/") {
        "photo"
    } else if mime.starts_with("video/") {
        "video"
    } else if mime.starts_with("audio/") {
        "audio"
    } else {
        "file"
    }
}

/// The disappearing timer a stored message carries (seconds), if any.
fn expire_of(c: &Content) -> Option<u32> {
    let dm = match &c.body {
        ContentBody::DataMessage(d) => d,
        ContentBody::SynchronizeMessage(SyncMessage { content: Some(sync_message::Content::Sent(sync_message::Sent { message: Some(d), .. })), .. }) => d,
        _ => return None,
    };
    // the notice that the timer changed stays, as in Signal
    if dm.flags.unwrap_or(0) & TIMER_UPDATE != 0 {
        return None;
    }
    dm.expire_timer.filter(|&s| s > 0)
}

/// A timer as Signal's apps write it: 30s, 5m, 8h, 1d, 4w.
fn span(secs: u32) -> String {
    let s = secs as u64;
    match s {
        0 => "0".into(),
        _ if s.is_multiple_of(604800) => format!("{}w", s / 604800),
        _ if s.is_multiple_of(86400) => format!("{}d", s / 86400),
        _ if s.is_multiple_of(3600) => format!("{}h", s / 3600),
        _ if s.is_multiple_of(60) => format!("{}m", s / 60),
        _ => format!("{s}s"),
    }
}

/// A file name's extension for an attachment.
fn ext_for(a: &AttachmentPointer) -> String {
    if let Some(e) = a.file_name.as_deref().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_lowercase()).filter(|e| e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric())) {
        return e;
    }
    match a.content_type.as_deref().unwrap_or("") {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "video/mp4" => "mp4",
        "audio/aac" => "aac",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "application/pdf" => "pdf",
        _ => "bin",
    }
    .to_string()
}

/// The content type Signal expects for a file, from its name.
fn mime_of(name: &str) -> &'static str {
    let ext = std::path::Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "m4a" | "aac" => "audio/aac",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// The id MultiZilla gets for a file: the start of its digest (unique per upload).
fn file_id(a: &AttachmentPointer, ts: u64, index: usize) -> String {
    match a.digest.as_deref().filter(|d| d.len() >= 16) {
        Some(d) => hex(&d[..16]),
        None => format!("{ts}-{index}"),
    }
}

/// Signal's text with its ranges as MultiZilla's text and entities: mentions (a U+FFFC in
/// the text) become "@name", styles keep their place. Offsets are UTF-16 units on both sides.
fn text_of(body: &str, ranges: &[BodyRange], name: impl Fn(&str) -> String) -> (String, Vec<Entity>) {
    let mut mentions: Vec<(u32, String)> = ranges
        .iter()
        .filter_map(|r| match &r.associated_value {
            Some(body_range::AssociatedValue::MentionAci(aci)) => Some((r.start(), format!("@{}", name(aci)))),
            _ => None,
        })
        .collect();
    mentions.sort_by_key(|m| m.0);
    // the text with names in, and how far each original position moved
    let mut out = String::new();
    let mut ents = Vec::new();
    let mut moved: Vec<(u32, i64)> = Vec::new();
    let (mut pos, mut delta) = (0u32, 0i64);
    for c in body.chars() {
        if c == '\u{FFFC}' {
            if let Some((_, at)) = mentions.iter().find(|(s, _)| *s == pos) {
                let offset = (pos as i64 + delta) as usize;
                out.push_str(at);
                let len = format::u16_len(at);
                ents.push(Entity { offset, length: len, kind: "mention".into(), url: None });
                delta += len as i64 - 1;
                moved.push((pos + 1, delta));
                pos += 1;
                continue;
            }
        }
        out.push(c);
        pos += c.len_utf16() as u32;
    }
    let at = |p: u32| p as i64 + moved.iter().rev().find(|(from, _)| *from <= p).map(|(_, d)| *d).unwrap_or(0);
    for r in ranges {
        let Some(body_range::AssociatedValue::Style(s)) = r.associated_value else { continue };
        let kind = match body_range::Style::try_from(s) {
            Ok(body_range::Style::Bold) => "bold",
            Ok(body_range::Style::Italic) => "italic",
            Ok(body_range::Style::Strikethrough) => "strike",
            Ok(body_range::Style::Monospace) => "code",
            Ok(body_range::Style::Spoiler) => "spoiler",
            _ => continue,
        };
        let (start, end) = (at(r.start()), at(r.start() + r.length()));
        if end > start && start >= 0 {
            ents.push(Entity { offset: start as usize, length: (end - start) as usize, kind: kind.into(), url: None });
        }
    }
    ents.sort_by_key(|e| e.offset);
    (out, ents)
}

/// MultiZilla's formatting as Signal's ranges (what Signal can show).
fn ranges_of(ents: &[Entity]) -> Vec<BodyRange> {
    ents.iter()
        .filter_map(|e| {
            let style = match e.kind.as_str() {
                "bold" => body_range::Style::Bold,
                "italic" => body_range::Style::Italic,
                "strike" => body_range::Style::Strikethrough,
                "code" | "pre" => body_range::Style::Monospace,
                "spoiler" => body_range::Style::Spoiler,
                _ => return None,
            };
            Some(BodyRange { start: Some(e.offset as u32), length: Some(e.length as u32), associated_value: Some(body_range::AssociatedValue::Style(style as i32)) })
        })
        .collect()
}

/// What MultiZilla typed: the plain text and its formatting.
fn typed(p: &Value) -> (String, Vec<Entity>) {
    match p["plain"].as_str() {
        Some(plain) => (plain.to_string(), format::entities_from_json(&p["entities"])),
        None => (p["text"].as_str().unwrap_or("").to_string(), vec![]),
    }
}

/// What a received content means for MultiZilla.
enum Seen {
    Message(Value),
    Edit(Value),
    Delete { chat: String, ids: Vec<String> },
    Reaction { chat: String, id: String, emoji: String, delta: i32, mine: bool },
    Typing { chat: String, name: String, typing: bool },
    Nothing,
}

impl Signal {
    fn event(&self, kind: &str, mut fields: Value) {
        fields["event"] = json!(kind);
        let _ = self.out.send(fields.to_string());
    }

    fn status(&self, text: &str, connected: bool) {
        self.event("status", json!({"text": text, "connected": connected}));
    }

    fn info(&self, text: &str) {
        self.event("info", json!({"text": text}));
    }

    fn log(&self, text: &str) {
        self.event("log", json!({"text": text}));
    }

    /// Who reacted: you for what your devices sent, otherwise the sender.
    fn reactor(&self, c: &Content) -> String {
        match &c.body {
            ContentBody::SynchronizeMessage(_) => self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default(),
            _ => c.metadata.sender.service_id_string(),
        }
    }

    fn current(&self, generation: u64) -> bool {
        self.st.borrow().generation == generation
    }

    fn manager(&self) -> R<Mgr> {
        self.mgr.borrow().clone().ok_or_else(|| tr!("Signal is not linked yet: link it in Add an account.").to_string())
    }

    /// The manager once the first waiting messages are in (presage: sending before that may
    /// be refused by the other side), or after 20 seconds anyway.
    async fn ready(&self) -> R<Mgr> {
        let m = self.manager()?;
        for _ in 0..80 {
            if self.st.borrow().synced {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Ok(m)
    }

    fn name_of(&self, id: &str) -> String {
        let st = self.st.borrow();
        if st.me.is_some_and(|me| ServiceId::from(me).service_id_string() == id) {
            return tr!("you").to_string();
        }
        st.names.get(id).cloned().unwrap_or_else(|| id.chars().take(8).collect())
    }

    fn thread_of(&self, chat: &str) -> R<Thread> {
        if let Some(key) = self.st.borrow().groups.get(chat) {
            return Ok(Thread::Group(*key));
        }
        if chat.starts_with('g') && !chat.contains('-') {
            return Err(format!("Signal: unknown group {chat}"));
        }
        ServiceId::parse_from_service_id_string(chat).map(Thread::Contact).ok_or_else(|| format!("Signal: not a chat: {chat}"))
    }

    // ------------------------------------------------------------ what MultiZilla asks

    async fn handle(self: &Rc<Self>, method: &str, p: &Value) -> R<Value> {
        let chat = p["chat"].as_str().unwrap_or("").to_string();
        let ts = |k: &str| p[k].as_str().and_then(|s| s.parse::<u64>().ok()).or_else(|| p[k].as_u64());
        match method {
            "start" => {
                let generation = {
                    let mut st = self.st.borrow_mut();
                    st.generation += 1;
                    st.synced = false;
                    st.data = p["data_dir"].as_str().map(PathBuf::from).unwrap_or_default();
                    st.generation
                };
                let settings = p["settings"].clone();
                let me = self.clone();
                tokio::task::spawn_local(async move { me.begin(settings, generation).await });
                Ok(Value::Null)
            }
            "open_chat" => self.history(&chat, None).await,
            "load_older" => self.history(&chat, ts("before")).await,
            "send" => self.send(&chat, &typed(p), ts("reply_to")).await,
            "edit" => {
                let id = ts("id").ok_or("Signal: which message?")?;
                self.edit(&chat, id, &typed(p)).await.map(|_| Value::Null)
            }
            "delete" => {
                let ids: Vec<u64> = p["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64())).collect();
                self.delete(&chat, &ids, p["revoke"].as_bool().unwrap_or(false)).await.map(|_| Value::Null)
            }
            "react" => {
                let id = ts("id").ok_or("Signal: which message?")?;
                self.react(&chat, id, p["emoji"].as_str().unwrap_or(""), p["add"].as_bool().unwrap_or(true)).await.map(|_| Value::Null)
            }
            "typing" => {
                // only to a person: a group would get it from every member's device
                if let Ok(Thread::Contact(to)) = self.thread_of(&chat) {
                    let m = self.manager()?;
                    let body = ContentBody::TypingMessage(TypingMessage { timestamp: Some(now_ms()), action: Some(typing_message::Action::Started as i32), group_id: None });
                    let mut m = m;
                    let _ = m.send_message(to, body, now_ms()).await;
                }
                Ok(Value::Null)
            }
            "mark_read" => {
                let ids: Vec<u64> = p["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64())).collect();
                self.mark_read(&chat, &ids).await;
                Ok(Value::Null)
            }
            "close_chat" => Ok(Value::Null),
            "download" => self.fetch(p["file"].as_str().unwrap_or("")).await.map(|p| json!(p.to_string_lossy())),
            "act" => self.act(p["op"].as_str().unwrap_or(""), p["chat"].as_str(), &p["args"]).await,
            _ => Err(crate::actions::not_possible("Signal", method)),
        }
    }

    async fn act(self: &Rc<Self>, op: &str, chat: Option<&str>, args: &Value) -> R<Value> {
        match op {
            "files" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("files"))?;
                let paths: Vec<PathBuf> = args["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect();
                let reply = args["reply"].as_str().and_then(|s| s.parse().ok()).or_else(|| args["reply"].as_u64());
                self.send_files(chat, &paths, args["caption"].as_str().unwrap_or(""), reply, false).await
            }
            // a voice message: the recording as Ogg Opus, marked as a voice note
            "voice" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("voice"))?;
                let path = PathBuf::from(args["path"].as_str().unwrap_or(""));
                let ogg = if matches!(path.extension().and_then(|e| e.to_str()), Some("ogg" | "oga" | "opus" | "m4a" | "aac")) {
                    path
                } else {
                    let ogg = path.with_extension("ogg");
                    let (src, dst) = (path.clone(), ogg.clone());
                    tokio::task::spawn_blocking(move || mz_core::voice::webm_to_ogg(&src, &dst)).await.map_err(err)??;
                    ogg
                };
                let reply = args["reply"].as_str().and_then(|s| s.parse().ok()).or_else(|| args["reply"].as_u64());
                self.send_files(chat, &[ogg], "", reply, true).await
            }
            // /autodelete: disappearing messages (seconds, 0: off)
            "autodelete" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("autodelete"))?;
                let secs = args["seconds"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
                self.set_timer(chat, secs).await
            }
            "members" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("members"))?;
                let Thread::Group(key) = self.thread_of(chat)? else { return Ok(json!([])) };
                let m = self.manager()?;
                let group = m.store().group(key).await.map_err(err)?.ok_or("Signal: group not found")?;
                let q = args["query"].as_str().unwrap_or("").to_lowercase();
                Ok(json!(group
                    .members
                    .iter()
                    .map(|mb| {
                        let id = ServiceId::from(mb.aci).service_id_string();
                        let role = if format!("{:?}", mb.role).eq_ignore_ascii_case("administrator") { "admin" } else { "member" };
                        json!({"user": id, "name": self.name_of(&id), "role": role, "online": false})
                    })
                    .filter(|v| q.is_empty() || v["name"].as_str().unwrap_or("").to_lowercase().contains(&q))
                    .collect::<Vec<_>>()))
            }
            "info" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("info"))?;
                match self.thread_of(chat)? {
                    Thread::Group(key) => {
                        let m = self.manager()?;
                        let g = m.store().group(key).await.map_err(err)?.ok_or("Signal: group not found")?;
                        Ok(json!({"description": g.description, "members": g.members.len(), "can_members": true}))
                    }
                    Thread::Contact(id) => {
                        let m = self.manager()?;
                        let c = m.store().contact_by_id(&id).await.map_err(err)?;
                        let phone = c.and_then(|c| c.phone_number).map(|p| p.to_string());
                        Ok(json!({"description": phone}))
                    }
                }
            }
            // "/query Ann": a person among the contacts, as a chat
            "find" | "query" | "open_user" => {
                let q = args["query"].as_str().or_else(|| args["nick"].as_str()).or_else(|| args["user"].as_str()).unwrap_or("").trim().to_lowercase();
                if q.is_empty() {
                    return Err(crate::actions::nobody_found(""));
                }
                let m = self.manager()?;
                let contacts: Vec<_> = m.store().contacts().await.map_err(err)?.flatten().collect();
                let digits: String = q.chars().filter(char::is_ascii_digit).collect();
                let hit = contacts.into_iter().find(|c| {
                    c.name.to_lowercase().contains(&q)
                        || c.uuid.to_string() == q
                        || (digits.len() >= 6 && c.phone_number.as_ref().is_some_and(|p| p.to_string().contains(&digits)))
                });
                let c = hit.ok_or_else(|| crate::actions::nobody_found(&q))?;
                let id = ServiceId::from(Aci::from(c.uuid)).service_id_string();
                self.event("chat", json!({"chat": {"id": id, "title": self.name_of(&id), "kind": "private", "contact": true}}));
                Ok(json!(id))
            }
            // the user removes this account: this computer is unlinked at Signal too
            "logout" => {
                if let Ok(m) = self.manager() {
                    if let Err(e) = m.unlink_self().await {
                        self.log(&format!("unlink: {e}"));
                    }
                }
                self.st.borrow_mut().generation += 1;
                *self.mgr.borrow_mut() = None;
                Ok(Value::Null)
            }
            _ => Err(crate::actions::not_possible("Signal", op)),
        }
    }

    // ------------------------------------------------------------ linking and running

    async fn begin(self: Rc<Self>, settings: Value, generation: u64) {
        let data = self.st.borrow().data.clone();
        if let Err(e) = std::fs::create_dir_all(data.join("media")) {
            self.status(&format!("{}: {e}", data.display()), false);
            return;
        }
        let unread = std::fs::read(data.join("unread.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        self.st.borrow_mut().unread = unread;
        self.load_old_names();
        self.load_expiry();
        let options = SqliteConnectOptions::new().filename(data.join("signal.db3")).create_if_missing(true).foreign_keys(true);
        let store = match SqliteStore::open_with_options(options, OnNewIdentity::Trust).await {
            Ok(s) => s,
            Err(e) => {
                self.status(&format!("{}: {e}", data.join("signal.db3").display()), false);
                return;
            }
        };
        if store.is_registered().await {
            match Manager::load_registered(store).await {
                Ok(m) => return self.run(m, generation).await,
                Err(e) => {
                    self.status(&format!("{e}"), false);
                    return;
                }
            }
        }
        if settings["linked"].as_bool() != Some(true) {
            self.status(tr!("not linked: link it in Add an account"), false);
            return;
        }
        self.link(store, settings["device_name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or("MultiZilla").trim().to_string(), generation).await;
    }

    /// Links this computer: the QR code until the phone scanned it, then running.
    async fn link(self: Rc<Self>, store: SqliteStore, name: String, generation: u64) {
        self.status(tr!("waiting for the QR code to be scanned"), false);
        let (tx, rx) = oneshot::channel::<url::Url>();
        let me = self.clone();
        let show = async move {
            if let Ok(url) = rx.await {
                me.event(
                    "login",
                    json!({"text": tr!("On your phone, open Signal › Settings › Linked devices › Link new device, and scan this QR code."), "qr": history::with_sync(url).to_string()}),
                );
            }
        };
        let (linked, ()) = future::join(Manager::link_secondary_device(store, SignalServers::Production, name, tx), show).await;
        if !self.current(generation) {
            return;
        }
        match linked {
            Ok(m) => {
                self.event("login", json!({"done": true}));
                self.info(tr!("linked: this computer is one of your Signal devices now."));
                // the phone hands over its messages when the user chose to
                if let Some(key) = m.registration_data().ephemeral_backup_key() {
                    let me = self.clone();
                    let mm = m.clone();
                    tokio::task::spawn_local(async move { me.import_history(mm, key, generation).await });
                }
                self.run(m, generation).await;
            }
            Err(e) => {
                self.log(&format!("linking: {e}"));
                self.event("login", json!({"text": tr!("Linking didn't work: {error}. Try again with a new QR code."), "vars": {"error": e.to_string()}, "error": true}));
                self.status(tr!("not linked: link it in Add an account"), false);
            }
        }
    }

    /// Connected: who we are, the chats, then the messages as they come (again after a
    /// dropped connection).
    async fn run(self: Rc<Self>, m: Mgr, generation: u64) {
        let aci = Aci::from(m.registration_data().service_ids.aci);
        self.st.borrow_mut().me = Some(aci);
        *self.mgr.borrow_mut() = Some(m.clone());
        let phone = m.registration_data().phone_number.to_string();
        self.event("identity", json!({"name": phone, "username": phone, "id": ServiceId::from(aci).service_id_string()}));
        {
            // the profile's name, when Signal gives it
            let me = self.clone();
            let mut pm = m.clone();
            tokio::task::spawn_local(async move {
                if let Ok(p) = pm.retrieve_profile().await {
                    if let Some(n) = p.name {
                        let full = [n.given_name, n.family_name.unwrap_or_default()].join(" ").trim().to_string();
                        if !full.is_empty() {
                            let phone = pm.registration_data().phone_number.to_string();
                            me.event("identity", json!({"name": full, "username": phone, "id": ServiceId::from(aci).service_id_string()}));
                        }
                    }
                }
            });
        }
        self.load_chats(&m).await;
        tokio::task::spawn_local(self.clone().sweep(m.clone(), generation));
        let mut wait = 2u64;
        while self.current(generation) {
            self.status(tr!("connecting…"), false);
            let mut rm = m.clone();
            match rm.receive_messages().await {
                Ok(stream) => {
                    wait = 2;
                    let mut stream = std::pin::pin!(stream);
                    while let Some(r) = stream.next().await {
                        if !self.current(generation) {
                            return;
                        }
                        match r {
                            Received::QueueEmpty => {
                                let first = !std::mem::replace(&mut self.st.borrow_mut().synced, true);
                                self.status(tr!("connected"), true);
                                if first {
                                    // contacts and groups from the phone's storage, then the list again
                                    if let Err(e) = m.sync_from_storage_service().await {
                                        self.log(&format!("storage service: {e}"));
                                    }
                                    self.load_chats(&m).await;
                                }
                            }
                            Received::Content(c) => self.received(&m, &c).await,
                            Received::DecryptionError(from) => {
                                self.log(&format!("a message from {} could not be decrypted", from.service_id_string()));
                            }
                        }
                    }
                }
                Err(e) => {
                    let text = e.to_string();
                    self.log(&format!("receive: {text}"));
                    if text.contains("401") || text.contains("403") || text.to_lowercase().contains("unauthorized") {
                        self.status(tr!("unlinked by the phone: link it again in Add an account"), false);
                        return;
                    }
                }
            }
            if !self.current(generation) {
                return;
            }
            self.st.borrow_mut().synced = false;
            self.status(tr!("not connected"), false);
            tokio::time::sleep(Duration::from_secs(wait)).await;
            wait = (wait * 2).min(60);
        }
    }

    /// Every group you are in and every person you have messages with, as chats.
    async fn load_chats(&self, m: &Mgr) {
        let me = self.st.borrow().me;
        let store = m.store();
        if let Ok(contacts) = store.contacts().await {
            let mut st = self.st.borrow_mut();
            for c in contacts.flatten() {
                let id = ServiceId::from(Aci::from(c.uuid)).service_id_string();
                let name = if c.name.trim().is_empty() { c.phone_number.map(|p| p.to_string()).unwrap_or_default() } else { c.name.clone() };
                if !name.is_empty() {
                    st.names.insert(id, name);
                }
            }
        }
        let mut chats = vec![];
        if let Ok(groups) = store.groups().await {
            for (key, g) in groups.flatten() {
                if me.is_some_and(|me| !g.is_member(&me)) {
                    continue;
                }
                let id = group_chat(&key);
                self.st.borrow_mut().groups.insert(id.clone(), key);
                chats.push((Thread::Group(key), json!({"id": id, "title": g.title, "kind": "group"})));
            }
        }
        // groups only the handed-over history knows (the store learns them with their next message)
        let old: Vec<(String, [u8; 32], String)> = self.st.borrow().old_groups.iter().map(|(id, (k, t))| (id.clone(), *k, t.clone())).collect();
        for (id, key, title) in old {
            if chats.iter().any(|(_, c)| c["id"] == json!(id)) {
                continue;
            }
            self.st.borrow_mut().groups.insert(id.clone(), key);
            chats.push((Thread::Group(key), json!({"id": id, "title": title, "kind": "group"})));
        }
        let names: Vec<(String, String)> = self.st.borrow().names.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (id, name) in names {
            if let Some(sid) = ServiceId::parse_from_service_id_string(&id) {
                chats.push((Thread::Contact(sid), json!({"id": id, "title": name, "kind": "private", "contact": true})));
            }
        }
        for (thread, mut chat) in chats {
            // the newest message: the preview and the place in the list; a person without
            // messages is not a chat yet (/query finds them)
            let last = store.messages(&thread, ..).await.ok().and_then(|mut it| it.find_map(|c| c.ok().and_then(|c| self.preview(&c).map(|t| (c.timestamp(), t)))));
            match last {
                Some((ts, text)) => {
                    chat["rank"] = json!(ts / 1000);
                    chat["last_text"] = json!(text);
                }
                None if matches!(thread, Thread::Contact(_)) => continue,
                None => {}
            }
            self.event("chat", json!({"chat": chat}));
        }
    }

    /// The preview line of a stored message, if it is one to show.
    fn preview(&self, c: &Content) -> Option<String> {
        let dm = match &c.body {
            ContentBody::DataMessage(d) => d,
            ContentBody::SynchronizeMessage(SyncMessage { content: Some(sync_message::Content::Sent(sync_message::Sent { message: Some(d), .. })), .. }) => d,
            _ => return None,
        };
        if dm.reaction.is_some() || dm.delete.is_some() {
            return None;
        }
        match (&dm.body, dm.attachments.first()) {
            (Some(b), _) if !b.is_empty() => Some(b.clone()),
            (_, Some(a)) => Some(a.file_name.clone().unwrap_or_else(|| format!("[{}]", media_kind(a)))),
            _ => None,
        }
    }

    // ------------------------------------------------------------ messages in

    async fn received(&self, m: &Mgr, c: &Content) {
        // read on the phone or another device: no receipt from here any more
        if let ContentBody::SynchronizeMessage(SyncMessage { read, .. }) = &c.body {
            if !read.is_empty() {
                self.forget_unread(|sender, ts| read.iter().any(|r| r.timestamp == Some(ts) && r.sender_aci.as_deref().is_none_or(|a| a == sender)));
            }
        }
        // typing: a group names itself by its public id (presage would give every typing
        // message the sender's own chat)
        if let ContentBody::TypingMessage(t) = &c.body {
            let sender = c.metadata.sender.service_id_string();
            let chat = t.group_id.as_deref().map(|g| format!("g{}", hex(g))).unwrap_or_else(|| sender.clone());
            self.emit(Seen::Typing { chat, name: self.name_of(&sender), typing: t.action() == typing_message::Action::Started });
            return;
        }
        let Ok(thread) = Thread::try_from(c) else { return };
        let chat = chat_of(&thread);
        // a group or person MultiZilla doesn't know yet
        if let Thread::Group(key) = thread {
            let known = self.st.borrow().groups.contains_key(&chat);
            if !known {
                self.st.borrow_mut().groups.insert(chat.clone(), key);
                let title = m.store().group(key).await.ok().flatten().map(|g| g.title).unwrap_or_default();
                self.event("chat", json!({"chat": {"id": chat, "title": title, "kind": "group"}}));
            }
        }
        let seen = self.seen(&chat, c);
        // Signal keeps one reaction per person: a new one replaces that person's old one
        if let Seen::Reaction { chat, id, emoji, delta, mine } = &seen {
            let who = self.reactor(c);
            let old = self.st.borrow_mut().reacted(chat, id, &who, (*delta > 0).then(|| emoji.clone()));
            if *delta > 0 {
                match old {
                    // the same again (another device of theirs): nothing new
                    Some(o) if o == *emoji => return,
                    Some(o) => self.emit(Seen::Reaction { chat: chat.clone(), id: id.clone(), emoji: o, delta: -1, mine: *mine }),
                    None => {}
                }
            }
        }
        if let Seen::Message(msg) = &seen {
            if let Thread::Contact(id) = &thread {
                let id = id.service_id_string();
                self.event("chat", json!({"chat": {"id": id, "title": self.name_of(&id), "kind": "private", "contact": true}}));
            }
            let out = msg["out"].as_bool().unwrap_or(true);
            self.track_expiry(&chat, c, out, false);
            if !out && matches!(c.body, ContentBody::DataMessage(_)) {
                let sender = c.metadata.sender.service_id_string();
                self.st.borrow_mut().unread.entry(chat.clone()).or_default().push((sender, c.timestamp()));
                self.save_unread();
            }
        }
        self.emit(seen);
    }

    fn emit(&self, seen: Seen) {
        match seen {
            Seen::Message(m) => self.event("message", json!({"message": m})),
            Seen::Edit(m) => self.event("message_edit", json!({"message": m})),
            Seen::Delete { chat, ids } => self.event("message_delete", json!({"chat": chat, "ids": ids})),
            Seen::Reaction { chat, id, emoji, delta, mine } => self.event("reaction", json!({"chat": chat, "id": id, "emoji": emoji, "delta": delta, "mine": mine})),
            Seen::Typing { chat, name, typing } => self.event("typing", json!({"chat": chat, "name": name, "typing": typing})),
            Seen::Nothing => {}
        }
    }

    /// What a content means: a message, an edit, a deletion, a reaction, …
    fn seen(&self, chat: &str, c: &Content) -> Seen {
        let sender = c.metadata.sender.service_id_string();
        let me = self.st.borrow().me.map(|a| ServiceId::from(a).service_id_string());
        let (dm, out, ts) = match &c.body {
            ContentBody::DataMessage(d) => (d, me.as_deref() == Some(sender.as_str()), c.timestamp()),
            ContentBody::SynchronizeMessage(SyncMessage { content: Some(sync_message::Content::Sent(sync_message::Sent { message: Some(d), timestamp, .. })), .. }) => {
                (d, true, timestamp.unwrap_or_else(|| c.timestamp()))
            }
            ContentBody::SynchronizeMessage(SyncMessage { content: Some(sync_message::Content::Sent(sync_message::Sent { edit_message: Some(e), .. })), .. }) | ContentBody::EditMessage(e @ EditMessage { .. }) => {
                let Some(d) = &e.data_message else { return Seen::Nothing };
                let mut msg = self.message_json(chat, d, e.target_sent_timestamp.unwrap_or(0), &sender, matches!(c.body, ContentBody::SynchronizeMessage(_)) || me.as_deref() == Some(sender.as_str()));
                msg["edited"] = json!(true);
                return Seen::Edit(msg);
            }
            ContentBody::CallMessage(call) if call.offer.is_some() => {
                return Seen::Message(json!({
                    "chat": chat, "id": format!("call-{}", c.timestamp()), "date": c.timestamp() / 1000, "kind": "service",
                    "sender": self.name_of(&sender), "sender_id": sender,
                    "text": tr!("calls you on Signal: answer on your phone (calls don't work in MultiZilla)"),
                }))
            }
            _ => return Seen::Nothing,
        };
        if let Some(r) = &dm.reaction {
            let Some(target) = r.target_sent_timestamp else { return Seen::Nothing };
            return Seen::Reaction { chat: chat.into(), id: target.to_string(), emoji: r.emoji.clone().unwrap_or_default(), delta: if r.remove() { -1 } else { 1 }, mine: out };
        }
        if let Some(d) = &dm.delete {
            return match d.target_sent_timestamp {
                Some(t) => Seen::Delete { chat: chat.into(), ids: vec![t.to_string()] },
                None => Seen::Nothing,
            };
        }
        if dm.flags.unwrap_or(0) & TIMER_UPDATE != 0 {
            let secs = dm.expire_timer.unwrap_or(0);
            let text = if secs == 0 { tr!("turned disappearing messages off").to_string() } else { tr!("set disappearing messages to {time}").replace("{time}", &span(secs)) };
            return Seen::Message(json!({"chat": chat, "id": ts.to_string(), "date": ts / 1000, "kind": "service", "sender": self.name_of(&sender), "sender_id": sender, "out": out, "text": text}));
        }
        if dm.body.as_deref().unwrap_or("").is_empty() && dm.attachments.is_empty() && dm.sticker.is_none() {
            return Seen::Nothing;
        }
        Seen::Message(self.message_json(chat, dm, ts, &sender, out))
    }

    /// A message as the plugin protocol has it.
    fn message_json(&self, chat: &str, dm: &DataMessage, ts: u64, sender: &str, out: bool) -> Value {
        let (text, ents) = text_of(dm.body.as_deref().unwrap_or(""), &dm.body_ranges, |aci| self.name_of(aci));
        let me = self.st.borrow().me.map(|a| a.service_id_string());
        let mentioned = !out && me.is_some_and(|me| dm.body_ranges.iter().any(|r| matches!(&r.associated_value, Some(body_range::AssociatedValue::MentionAci(a)) if *a == me)));
        let mut media = vec![];
        let sticker = dm.sticker.as_ref().and_then(|s| s.data.as_ref()).map(|a| (a, true));
        for (i, (a, is_sticker)) in dm.attachments.iter().map(|a| (a, false)).chain(sticker).enumerate() {
            let id = file_id(a, ts, i);
            let path = self.media_path(&id, &ext_for(a));
            self.st.borrow_mut().files.insert(id.clone(), a.clone());
            let kind = if is_sticker { "sticker" } else { media_kind(a) };
            let mut e = json!({
                "kind": kind, "file": id, "name": a.file_name.clone().unwrap_or_default(), "mime": a.content_type.clone().unwrap_or_default(),
                "size": a.size, "width": a.width, "height": a.height,
            });
            if path.is_file() {
                e["path"] = json!(path.to_string_lossy());
            } else if matches!(kind, "photo" | "gif" | "sticker") && a.size.unwrap_or(0) <= AUTO_DOWNLOAD {
                self.fetch_soon(&id);
            }
            media.push(e);
        }
        let mut msg = json!({
            "chat": chat, "id": ts.to_string(), "date": ts / 1000, "sender": if out { tr!("you").to_string() } else { self.name_of(sender) },
            "sender_id": sender, "out": out, "text": text, "entities": format::entities_to_json(&ents), "mentioned": mentioned,
        });
        if !media.is_empty() {
            msg["media"] = json!(media);
        }
        if let Some(q) = dm.quote.as_ref().and_then(|q| q.id) {
            msg["reply_to"] = json!(q.to_string());
        }
        msg
    }

    // ------------------------------------------------------------ history

    async fn history(&self, chat: &str, before: Option<u64>) -> R<Value> {
        let thread = self.thread_of(chat)?;
        let m = self.manager()?;
        let range = ..before.unwrap_or(u64::MAX);
        let mut list: Vec<Content> = m.store().messages(&thread, presage::store::MessagesQueryParams::from(range).limit(PAGE * 2)).await.map_err(err)?.flatten().collect();
        let more = list.len() as u64 >= PAGE * 2;
        list.reverse();
        // oldest first; edits and deletions change what came before them
        let mut out: Vec<Value> = vec![];
        for c in &list {
            match self.seen(chat, c) {
                Seen::Reaction { id, emoji, delta, .. } => {
                    let who = self.reactor(c);
                    self.st.borrow_mut().reacted(chat, &id, &who, (delta > 0).then_some(emoji));
                }
                Seen::Message(msg) => {
                    self.track_expiry(chat, c, msg["out"].as_bool().unwrap_or(true), true);
                    out.push(msg)
                }
                Seen::Edit(msg) => {
                    if let Some(old) = out.iter_mut().find(|o| o["id"] == msg["id"]) {
                        *old = msg;
                    }
                }
                Seen::Delete { ids, .. } => out.retain(|o| !ids.iter().any(|i| o["id"] == *i)),
                _ => {}
            }
        }
        // disappeared messages: the sweep deletes them from the store
        let now = now_ms();
        out.retain(|o| !o["id"].as_str().and_then(|i| i.parse().ok()).is_some_and(|ts| self.st.borrow().expired(chat, ts, now)));
        let start = out.len().saturating_sub(PAGE as usize);
        let mut page = out.split_off(start);
        let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
        for msg in &mut page {
            let id = msg["id"].as_str().unwrap_or("").to_string();
            let list = self.st.borrow().reactions_of(chat, &id, &me);
            if !list.is_empty() {
                msg["reactions"] = json!(list);
            }
        }
        Ok(json!({"messages": page, "more": more || start > 0}))
    }

    // ------------------------------------------------------------ messages out

    /// A data message for this chat: a group's messages carry the group.
    async fn data_message(&self, m: &Mgr, thread: &Thread, ts: u64) -> DataMessage {
        let mut dm = DataMessage { timestamp: Some(ts), ..Default::default() };
        if let Thread::Group(key) = thread {
            let revision = m.store().group(*key).await.ok().flatten().map(|g| g.revision).unwrap_or(0);
            dm.group_v2 = Some(GroupContextV2 { master_key: Some(key.to_vec()), revision: Some(revision), group_change: None });
        }
        dm
    }

    async fn deliver(&self, m: &mut Mgr, thread: &Thread, body: ContentBody, ts: u64) -> R<()> {
        match thread {
            Thread::Contact(to) => m.send_message(*to, body, ts).await.map(|_| ()).map_err(|e| format!("Signal: {e}")),
            Thread::Group(key) => m.send_message_to_group(key, body, ts).await.map(|_| ()).map_err(|e| format!("Signal: {e}")),
        }
    }

    /// Who wrote a message of this chat (for a reply or a reaction: Signal names the author).
    async fn author_of(&self, m: &Mgr, thread: &Thread, id: u64) -> Option<(String, String)> {
        let c = m.store().message(thread, id).await.ok().flatten()?;
        let text = self.preview(&c).unwrap_or_default();
        let me = self.st.borrow().me;
        let author = match &c.body {
            ContentBody::SynchronizeMessage(_) => me.map(|a| a.service_id_string())?,
            _ => c.metadata.sender.raw_uuid().to_string(),
        };
        Some((author, text))
    }

    async fn send(&self, chat: &str, (text, ents): &(String, Vec<Entity>), reply_to: Option<u64>) -> R<Value> {
        let thread = self.thread_of(chat)?;
        let mut m = self.ready().await?;
        let ts = now_ms();
        let mut dm = self.data_message(&m, &thread, ts).await;
        dm.body = Some(text.clone());
        dm.body_ranges = ranges_of(ents);
        if let Some(id) = reply_to {
            if let Some((author, quoted)) = self.author_of(&m, &thread, id).await {
                dm.quote = Some(data_message::Quote { id: Some(id), author_aci: Some(author), text: Some(quoted), ..Default::default() });
            }
        }
        self.deliver(&mut m, &thread, ContentBody::DataMessage(dm), ts).await?;
        let mut msg = json!({"id": ts.to_string(), "date": ts / 1000, "out": true, "sender": tr!("you"), "text": text, "entities": format::entities_to_json(ents)});
        if let Some(id) = reply_to {
            msg["reply_to"] = json!(id.to_string());
        }
        Ok(msg)
    }

    async fn edit(&self, chat: &str, id: u64, (text, ents): &(String, Vec<Entity>)) -> R<()> {
        let thread = self.thread_of(chat)?;
        let mut m = self.ready().await?;
        let ts = now_ms();
        let mut dm = self.data_message(&m, &thread, ts).await;
        dm.body = Some(text.clone());
        dm.body_ranges = ranges_of(ents);
        let body = ContentBody::EditMessage(EditMessage { target_sent_timestamp: Some(id), data_message: Some(dm) });
        self.deliver(&mut m, &thread, body, ts).await
    }

    async fn delete(&self, chat: &str, ids: &[u64], revoke: bool) -> R<()> {
        let thread = self.thread_of(chat)?;
        let mut m = self.ready().await?;
        for &id in ids {
            if revoke {
                let ts = now_ms();
                let mut dm = self.data_message(&m, &thread, ts).await;
                dm.delete = Some(data_message::Delete { target_sent_timestamp: Some(id) });
                self.deliver(&mut m, &thread, ContentBody::DataMessage(dm), ts).await?;
            }
            // gone here too, also when only for you
            let mut store = m.store().clone();
            let _ = store.delete_message(&thread, id).await;
        }
        Ok(())
    }

    async fn react(&self, chat: &str, id: u64, emoji: &str, add: bool) -> R<()> {
        let thread = self.thread_of(chat)?;
        let mut m = self.ready().await?;
        let (author, _) = self.author_of(&m, &thread, id).await.ok_or_else(|| tr!("Signal no longer has that message on this computer.").to_string())?;
        let ts = now_ms();
        let mut dm = self.data_message(&m, &thread, ts).await;
        dm.reaction = Some(data_message::Reaction { emoji: Some(emoji.to_string()), remove: Some(!add), target_author_aci: Some(author), target_sent_timestamp: Some(id), ..Default::default() });
        self.deliver(&mut m, &thread, ContentBody::DataMessage(dm), ts).await
    }

    /// Files as one message (with the caption as its text), as Signal sends an album.
    async fn send_files(&self, chat: &str, paths: &[PathBuf], caption: &str, reply_to: Option<u64>, voice: bool) -> R<Value> {
        let thread = self.thread_of(chat)?;
        if paths.is_empty() {
            return Ok(json!([]));
        }
        let mut m = self.ready().await?;
        let mut specs = vec![];
        for path in paths {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
            let size = tokio::fs::metadata(path).await.map_err(|e| format!("{}: {e}", path.display()))?.len();
            if size > MAX_UPLOAD {
                return Err(json!({"text": tr!("{name} is larger than Signal allows (100 MB)."), "vars": {"name": name}}).to_string());
            }
            let bytes = tokio::fs::read(path).await.map_err(|e| format!("{}: {e}", path.display()))?;
            let spec = if voice {
                // as Signal's apps send a voice note: no file name, the voice flag
                AttachmentSpec { content_type: mime_of(&name).into(), length: bytes.len(), voice_note: Some(true), ..Default::default() }
            } else {
                AttachmentSpec { content_type: mime_of(&name).into(), length: bytes.len(), file_name: Some(name), ..Default::default() }
            };
            specs.push((spec, bytes));
        }
        let local: Vec<(PathBuf, usize)> = paths.iter().cloned().zip(specs.iter().map(|(_, b)| b.len())).collect();
        let uploaded = m.upload_attachments(specs).await.map_err(|e| format!("Signal: {e}"))?;
        let mut attachments = vec![];
        for (r, (path, _)) in uploaded.into_iter().zip(&local) {
            attachments.push(r.map_err(|e| format!("{}: {e}", path.display()))?);
        }
        let ts = now_ms();
        let mut dm = self.data_message(&m, &thread, ts).await;
        if !caption.trim().is_empty() {
            dm.body = Some(caption.to_string());
        }
        dm.attachments = attachments;
        if let Some(id) = reply_to {
            if let Some((author, quoted)) = self.author_of(&m, &thread, id).await {
                dm.quote = Some(data_message::Quote { id: Some(id), author_aci: Some(author), text: Some(quoted), ..Default::default() });
            }
        }
        // a copy where downloads go, so that the message shows it without fetching it back
        for (i, ((path, len), a)) in local.iter().zip(&dm.attachments).enumerate() {
            if *len as u32 <= AUTO_DOWNLOAD {
                let _ = tokio::fs::copy(path, self.media_path(&file_id(a, ts, i), &ext_for(a))).await;
            }
        }
        self.deliver(&mut m, &thread, ContentBody::DataMessage(dm.clone()), ts).await?;
        let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
        let mut msg = self.message_json(chat, &dm, ts, &me, true);
        if let Some(id) = reply_to {
            msg["reply_to"] = json!(id.to_string());
        }
        Ok(json!([msg]))
    }

    // ------------------------------------------------------------ history from before linking

    fn load_old_names(&self) {
        let path = self.st.borrow().data.join("history.json");
        let Some(v) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
        let mut st = self.st.borrow_mut();
        for (id, name) in v["names"].as_object().into_iter().flatten() {
            if let Some(n) = name.as_str() {
                st.old_names.insert(id.clone(), n.to_string());
                st.names.entry(id.clone()).or_insert_with(|| n.to_string());
            }
        }
        for (id, g) in v["groups"].as_object().into_iter().flatten() {
            if let Some(key) = g["key"].as_str().and_then(unhex).and_then(|k| <[u8; 32]>::try_from(k).ok()) {
                st.old_groups.insert(id.clone(), (key, g["title"].as_str().unwrap_or("").to_string()));
            }
        }
    }

    fn save_old_names(&self) {
        let st = self.st.borrow();
        let groups: serde_json::Map<String, Value> = st.old_groups.iter().map(|(id, (k, t))| (id.clone(), json!({"key": hex(k), "title": t}))).collect();
        let path = st.data.join("history.json");
        if let Err(e) = std::fs::write(&path, json!({"names": st.old_names, "groups": groups}).to_string()) {
            self.log(&format!("{}: {e}", path.display()));
        }
    }

    /// Right after linking: waits for the phone's archive of the chats ("Transfer message
    /// history" on the phone), then puts its messages in the store.
    async fn import_history(self: Rc<Self>, m: Mgr, key: [u8; 32], generation: u64) {
        self.info(tr!("Message history: waiting for your phone. Choose \"Transfer message history\" there to get your earlier messages here."));
        let r = self.fetch_history(&m, key).await;
        if !self.current(generation) {
            return;
        }
        match r {
            Ok(Some((messages, chats))) => {
                self.load_chats(&m).await;
                self.event("info", json!({"text": tr!("Message history from your phone: {n} messages in {chats} chats."), "vars": {"n": messages, "chats": chats}}));
            }
            Ok(None) => self.info(tr!("Message history: your phone didn't send it. Chats start with the messages from now on.")),
            Err(e) => {
                self.log(&format!("message history: {e}"));
                self.event("info", json!({"text": tr!("Message history from your phone didn't come through: {error}. Chats start with the messages from now on."), "vars": {"error": e}}));
            }
        }
    }

    /// The archive into the store: (messages, chats), or None when the phone sent none.
    async fn fetch_history(&self, m: &Mgr, key: [u8; 32]) -> R<Option<(usize, usize)>> {
        let aci = Aci::from(m.registration_data().service_ids.aci);
        // the account's password is only in the registration data's serialised form
        let password = serde_json::to_value(m.registration_data()).ok().and_then(|v| v["password"].as_str().map(String::from)).ok_or("no password in the registration")?;
        let (cdn, at) = match history::wait(&aci, m.device_id(), &password, Duration::from_secs(30 * 60)).await? {
            history::Archive::At(cdn, at) => (cdn, at),
            history::Archive::None(why) => {
                self.log(&format!("message history: none ({why})"));
                return Ok(None);
            }
        };
        self.info(tr!("Message history: downloading it from Signal…"));
        let file = history::download(cdn, &at).await?;
        let device = m.device_id();
        let imported = tokio::task::spawn_blocking(move || history::decrypt(&key, &aci, &file).and_then(|data| history::read(&data, aci, device, now_ms())))
            .await
            .map_err(err)??;
        let store = m.store();
        let mut chats = HashSet::new();
        let mut saved = 0;
        for (thread, content) in imported.messages {
            // a message that already came in since linking stays as it is
            if store.message(&thread, content.timestamp()).await.ok().flatten().is_some() {
                continue;
            }
            match store.save_message(&thread, content).await {
                Ok(()) => {
                    saved += 1;
                    chats.insert(chat_of(&thread));
                }
                Err(e) => self.log(&format!("message history: {e}")),
            }
        }
        {
            let mut st = self.st.borrow_mut();
            for (id, name) in imported.names {
                st.names.entry(id.clone()).or_insert_with(|| name.clone());
                st.old_names.insert(id, name);
            }
            for (k, title) in imported.groups {
                st.old_groups.insert(group_chat(&k), (k, title));
            }
        }
        self.save_old_names();
        Ok(Some((saved, chats.len())))
    }

    // ------------------------------------------------------------ read

    fn save_unread(&self) {
        let st = self.st.borrow();
        let path = st.data.join("unread.json");
        if let Err(e) = std::fs::write(&path, json!(st.unread).to_string()) {
            self.log(&format!("{}: {e}", path.display()));
        }
    }

    /// Drops what `read` says was read; the rest stays.
    fn forget_unread(&self, read: impl Fn(&str, u64) -> bool) -> Vec<(String, u64)> {
        let mut gone = vec![];
        {
            let mut st = self.st.borrow_mut();
            let mut started = vec![];
            for (chat, list) in st.unread.iter_mut() {
                let (r, keep): (Vec<_>, Vec<_>) = list.drain(..).partition(|(s, t)| read(s, *t));
                *list = keep;
                started.extend(r.iter().map(|(_, t)| (chat.clone(), *t)));
                gone.extend(r);
            }
            st.unread.retain(|_, l| !l.is_empty());
            for (chat, ts) in started {
                st.start_expiry(&chat, ts);
            }
        }
        if !gone.is_empty() {
            self.save_unread();
            self.save_expiry();
        }
        gone
    }

    /// Read in MultiZilla (up to the newest of `ids`, or all): a read receipt to each sender
    /// when read receipts are on in Signal, and "read" to your other devices, so that the
    /// phone doesn't show them as unread.
    async fn mark_read(&self, chat: &str, ids: &[u64]) {
        let upto = ids.iter().max().copied().unwrap_or(u64::MAX);
        let read: Vec<(String, u64)> = {
            let mut st = self.st.borrow_mut();
            let Some(list) = st.unread.get_mut(chat) else { return };
            let (r, keep): (Vec<_>, Vec<_>) = list.drain(..).partition(|(_, t)| *t <= upto);
            *list = keep;
            for (_, ts) in &r {
                st.start_expiry(chat, *ts);
            }
            r
        };
        if read.is_empty() {
            return;
        }
        self.save_unread();
        self.save_expiry();
        let Ok(mut m) = self.ready().await else { return };
        let now = now_ms();
        if m.settings().read_receipts {
            let mut by: HashMap<&str, Vec<u64>> = HashMap::new();
            for (s, t) in &read {
                by.entry(s.as_str()).or_default().push(*t);
            }
            for (to, ts) in by {
                let Some(to) = ServiceId::parse_from_service_id_string(to) else { continue };
                let body = ContentBody::ReceiptMessage(ReceiptMessage { r#type: Some(receipt_message::Type::Read as i32), timestamp: ts });
                if let Err(e) = m.send_message(to, body, now).await {
                    self.log(&format!("read receipt to {}: {e}", to.service_id_string()));
                }
            }
        }
        let Some(me) = self.st.borrow().me else { return };
        let sync = SyncMessage {
            read: read.iter().map(|(s, t)| sync_message::Read { sender_aci: Some(s.clone()), timestamp: Some(*t), ..Default::default() }).collect(),
            ..Default::default()
        };
        if let Err(e) = m.send_message(me, ContentBody::SynchronizeMessage(sync), now).await {
            self.log(&format!("read on your other devices: {e}"));
        }
    }

    // ------------------------------------------------------------ disappearing messages

    fn load_expiry(&self) {
        let path = self.st.borrow().data.join("expiry.json");
        let v = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(Value::Null);
        let mut st = self.st.borrow_mut();
        st.expire_at = serde_json::from_value(v["at"].clone()).unwrap_or_default();
        st.expiring = serde_json::from_value(v["waiting"].clone()).unwrap_or_default();
    }

    fn save_expiry(&self) {
        let st = self.st.borrow();
        let path = st.data.join("expiry.json");
        if let Err(e) = std::fs::write(&path, json!({"at": st.expire_at, "waiting": st.expiring}).to_string()) {
            self.log(&format!("{}: {e}", path.display()));
        }
    }

    /// A message with a disappearing timer: yours (and what was read before) go from when
    /// they were sent, someone else's from when you read it, as in Signal.
    fn track_expiry(&self, chat: &str, c: &Content, out: bool, from_store: bool) {
        let Some(secs) = expire_of(c) else { return };
        let ts = c.timestamp();
        let key = format!("{chat} {ts}");
        {
            let mut st = self.st.borrow_mut();
            if st.expire_at.contains_key(&key) || st.expiring.contains_key(&key) {
                return;
            }
            let unread = st.unread.get(chat).is_some_and(|l| l.iter().any(|(_, t)| *t == ts));
            if out || (from_store && !unread) {
                st.expire_at.insert(key, ts + secs as u64 * 1000);
            } else {
                st.expiring.insert(key, secs);
            }
        }
        self.save_expiry();
    }

    /// Every few seconds: messages whose time is up leave the store and MultiZilla.
    async fn sweep(self: Rc<Self>, m: Mgr, generation: u64) {
        while self.current(generation) {
            let now = now_ms();
            let due: Vec<String> = self.st.borrow().expire_at.iter().filter(|(_, &at)| at <= now).map(|(k, _)| k.clone()).collect();
            for key in &due {
                self.st.borrow_mut().expire_at.remove(key);
                let Some((chat, ts)) = key.rsplit_once(' ').and_then(|(c, t)| Some((c.to_string(), t.parse::<u64>().ok()?))) else { continue };
                if let Ok(thread) = self.thread_of(&chat) {
                    let mut store = m.store().clone();
                    let _ = store.delete_message(&thread, ts).await;
                }
                self.emit(Seen::Delete { chat, ids: vec![ts.to_string()] });
            }
            if !due.is_empty() {
                self.save_expiry();
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }

    /// Disappearing messages for a person: the new timer goes to them and your other devices
    /// (a group's timer is part of the group, which only Signal on the phone changes for now).
    async fn set_timer(&self, chat: &str, secs: u32) -> R<Value> {
        let thread = self.thread_of(chat)?;
        let Thread::Contact(to) = thread else {
            return Err(tr!("Signal: a group's disappearing messages can only be set on your phone for now.").to_string());
        };
        let mut m = self.ready().await?;
        let ts = now_ms();
        let dm = DataMessage { timestamp: Some(ts), flags: Some(TIMER_UPDATE), expire_timer: Some(secs), ..Default::default() };
        m.send_message(to, ContentBody::DataMessage(dm), ts).await.map_err(|e| format!("Signal: {e}"))?;
        let text = if secs == 0 { tr!("turned disappearing messages off").to_string() } else { tr!("set disappearing messages to {time}").replace("{time}", &span(secs)) };
        let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
        self.event("message", json!({"message": {"chat": chat, "id": ts.to_string(), "date": ts / 1000, "kind": "service", "sender": tr!("you"), "sender_id": me, "out": true, "text": text}}));
        Ok(Value::Null)
    }

    // ------------------------------------------------------------ files

    fn media_path(&self, id: &str, ext: &str) -> PathBuf {
        let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        self.st.borrow().data.join("media").join(format!("{safe}.{ext}"))
    }

    /// Downloads a picture by itself (once), and says where it went when done.
    fn fetch_soon(&self, id: &str) {
        let Some(me) = self.this.upgrade() else { return };
        if !self.st.borrow_mut().fetching.insert(id.to_string()) {
            return;
        }
        let id = id.to_string();
        tokio::task::spawn_local(async move {
            if let Err(e) = me.fetch(&id).await {
                me.log(&format!("download {id}: {e}"));
            }
            me.st.borrow_mut().fetching.remove(&id);
        });
    }

    /// A file of a message on disk (downloaded and decrypted if needed); MultiZilla hears where.
    async fn fetch(&self, id: &str) -> R<PathBuf> {
        let a = self.st.borrow().files.get(id).cloned().ok_or_else(|| format!("Signal: unknown file {id}"))?;
        let path = self.media_path(id, &ext_for(&a));
        if !path.is_file() {
            let m = self.manager()?;
            let bytes = if a.digest.is_some() {
                m.get_attachment(&a).await.map_err(|e| format!("Signal: {e}"))?
            } else if a.attachment_identifier.is_some() {
                // from the handed-over history: checked by its own HMAC
                history::attachment(&a).await.map_err(|e| format!("Signal: {e}"))?
            } else {
                return Err(tr!("Signal no longer has this file: it is older than the 45 days Signal keeps files for new devices.").to_string());
            };
            let part = path.with_extension("part");
            tokio::fs::write(&part, &bytes).await.map_err(|e| format!("{}: {e}", part.display()))?;
            tokio::fs::rename(&part, &path).await.map_err(|e| format!("{}: {e}", path.display()))?;
        }
        self.event("file", json!({"file": id, "path": path.to_string_lossy()}));
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(start: u32, length: u32, s: body_range::Style) -> BodyRange {
        BodyRange { start: Some(start), length: Some(length), associated_value: Some(body_range::AssociatedValue::Style(s as i32)) }
    }

    #[test]
    fn styles_and_mentions() {
        // "hi ￼, look" with the mention of Ann and "look" in bold
        let mention = BodyRange { start: Some(3), length: Some(1), associated_value: Some(body_range::AssociatedValue::MentionAci("a-1".into())) };
        let (text, ents) = text_of("hi \u{FFFC}, look", &[mention, style(6, 4, body_range::Style::Bold)], |_| "Ann".into());
        assert_eq!(text, "hi @Ann, look");
        let kinds: Vec<_> = ents.iter().map(|e| (e.kind.as_str(), e.offset, e.length)).collect();
        assert_eq!(kinds, vec![("mention", 3, 4), ("bold", 9, 4)]);
    }

    #[test]
    fn formatting_goes_out_as_ranges() {
        let ents = vec![
            Entity { offset: 0, length: 4, kind: "bold".into(), url: None },
            Entity { offset: 5, length: 3, kind: "text_url".into(), url: Some("https://x".into()) },
        ];
        let r = ranges_of(&ents);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].start(), r[0].length()), (0, 4));
    }

    #[test]
    fn one_reaction_per_person() {
        let mut st = State::default();
        assert_eq!(st.reacted("c", "1", "ann", Some("👍".into())), None);
        assert_eq!(st.reacted("c", "1", "bob", Some("👍".into())), None);
        // Ann changes hers: the old one is replaced
        assert_eq!(st.reacted("c", "1", "ann", Some("❤️".into())), Some("👍".into()));
        st.reacted("c", "1", "me", Some("❤️".into()));
        let list = st.reactions_of("c", "1", "me");
        assert_eq!(list[0], json!({"emoji": "❤️", "count": 2, "mine": true}));
        assert_eq!(list[1], json!({"emoji": "👍", "count": 1, "mine": false}));
        // Bob takes his back
        assert_eq!(st.reacted("c", "1", "bob", None), Some("👍".into()));
        assert_eq!(st.reactions_of("c", "1", "me").len(), 1);
    }

    #[test]
    fn timers_read_as_in_signal() {
        assert_eq!(span(30), "30s");
        assert_eq!(span(300), "5m");
        assert_eq!(span(8 * 3600), "8h");
        assert_eq!(span(86400), "1d");
        assert_eq!(span(4 * 604800), "4w");
    }

    #[test]
    fn a_read_message_starts_its_timer() {
        let mut st = State::default();
        st.expiring.insert("c 5".into(), 60);
        assert!(!st.expired("c", 5, u64::MAX));
        assert!(st.start_expiry("c", 5));
        assert!(!st.start_expiry("c", 5));
        assert!(!st.expired("c", 5, now_ms()));
        assert!(st.expired("c", 5, now_ms() + 61_000));
    }

    #[test]
    fn group_ids_hide_the_master_key() {
        let key = [7u8; 32];
        let id = group_chat(&key);
        assert!(id.starts_with('g') && id.len() == 65);
        assert!(!id.contains(&hex(&key)));
    }
}
