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
use crate::groups::{self, Change};
use crate::history;
use crate::polls::Poll;
use crate::storage::{self, Change as Flag, Flags, Who};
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
use presage::store::{ContentExt, ContentsStore, StateStore, StoriesStore, Thread};
use presage::Manager;
use presage_store_sqlite::{OnNewIdentity, SqliteConnectOptions, SqliteStore};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;
use tokio::sync::mpsc;

// calls through RingRTC (src/calls.rs), not on Android
#[cfg(not(target_os = "android"))]
#[path = "calls.rs"]
mod calls;

type R<T> = Result<T, String>;
pub(crate) type Mgr = Manager<SqliteStore, Registered>;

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
    /// (chat, poll message) -> its question, options and votes
    polls: HashMap<(String, String), Poll>,
    /// chat -> pinned message -> the latest pin or unpin of it (kept in pins.json)
    pins: HashMap<String, HashMap<u64, Pin>>,
    /// sticker packs (id, key) of stickers seen in chats, newest first, for the picker
    /// (kept in stickers/seen.json)
    seen_packs: Vec<(Vec<u8>, Vec<u8>)>,
    /// who and which groups you blocked, as the phone last said (kept in blocked.json;
    /// None: not known yet)
    blocked: Option<Blocked>,
    /// the storage service as last read (src/storage.rs), and what it says per chat:
    /// archived, pinned, muted (the flags kept in flags.json, for the next start)
    storage: Option<storage::Snapshot>,
    flags: HashMap<String, Flags>,
    /// chat -> the chat as MultiZilla last got it (without its counters and preview), to send
    /// again when only its flags change
    shown: HashMap<String, Value>,
    /// chats sent as muted, to unmute when their time is up
    muted: HashSet<String>,
    /// the network id this runs as ("signal", "signal-2"): the chat keys of act answers
    net: String,
}

/// Signal's block list: people by ACI, by phone number (older entries) and groups.
#[derive(Clone, Debug, Default)]
struct Blocked {
    acis: Vec<String>,
    numbers: Vec<String>,
    groups: Vec<String>,
}

/// The latest pin or unpin of a message.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pin {
    /// when it was (un)pinned: a later one wins, whichever order they are read in
    at: u64,
    on: bool,
    /// a pin for a while: until then (ms)
    until: Option<u64>,
}

impl State {
    /// Records a pin or unpin; false when a later one is known already.
    fn pin(&mut self, chat: &str, target: u64, pin: Pin) -> bool {
        let by = self.pins.entry(chat.to_string()).or_default();
        if by.get(&target).is_some_and(|p| p.at >= pin.at) {
            return false;
        }
        by.insert(target, pin);
        true
    }

    fn is_pinned(&self, chat: &str, target: u64, now: u64) -> bool {
        self.pins.get(chat).and_then(|by| by.get(&target)).is_some_and(|p| p.on && p.until.is_none_or(|u| u > now))
    }

    /// The pinned messages of a chat, the newest pin first.
    fn pinned(&self, chat: &str, now: u64) -> Vec<u64> {
        let Some(by) = self.pins.get(chat) else { return vec![] };
        let mut list: Vec<(u64, u64)> = by.iter().filter(|(_, p)| p.on && p.until.is_none_or(|u| u > now)).map(|(t, p)| (p.at, *t)).collect();
        list.sort_by(|a, b| b.cmp(a));
        list.into_iter().map(|(_, t)| t).collect()
    }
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
pub(crate) fn span(secs: u32) -> String {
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

/// "@Name" of a group's members in what you typed as Signal's mentions: a U+FFFC with a
/// range that names them, the longest name first. Formatting moves along. `members` are
/// (service id, name); offsets are UTF-16 units.
fn mentions_out(text: &str, ents: &[Entity], members: &[(String, String)]) -> (String, Vec<Entity>, Vec<BodyRange>) {
    let mut names: Vec<&(String, String)> = members.iter().filter(|(_, n)| !n.trim().is_empty()).collect();
    names.sort_by_key(|(_, n)| std::cmp::Reverse(n.len()));
    let mut out = String::new();
    let mut ranges = vec![];
    // (start, end) of each mention in the typed text, and how far later positions moved
    let mut spans: Vec<(usize, usize, isize)> = vec![];
    let (mut i, mut pos, mut delta) = (0usize, 0usize, 0isize);
    while let Some(c) = text[i..].chars().next() {
        let starts_word = text[..i].chars().next_back().is_none_or(|p| !p.is_alphanumeric());
        if c == '@' && starts_word {
            let rest = &text[i + 1..];
            let hit = names.iter().find(|(_, n)| {
                rest.get(..n.len()).is_some_and(|s| s.to_lowercase() == n.to_lowercase()) && rest[n.len()..].chars().next().is_none_or(|x| !x.is_alphanumeric())
            });
            if let Some((id, n)) = hit {
                let len = 1 + format::u16_len(n);
                ranges.push(BodyRange { start: Some((pos as isize + delta) as u32), length: Some(1), associated_value: Some(body_range::AssociatedValue::MentionAci(id.clone())) });
                out.push('\u{FFFC}');
                delta += 1 - len as isize;
                spans.push((pos, pos + len, delta));
                pos += len;
                i += 1 + n.len();
                continue;
            }
        }
        out.push(c);
        pos += c.len_utf16();
        i += c.len_utf8();
    }
    // a position of the typed text in the sent one (inside a mention: just after it)
    let at = |p: usize| -> usize {
        if let Some((s, e, d)) = spans.iter().find(|(s, e, _)| *s < p && p < *e) {
            return (*s as isize + d - (1 - (*e - *s) as isize) + 1) as usize;
        }
        (p as isize + spans.iter().rev().find(|(_, e, _)| *e <= p).map(|(_, _, d)| *d).unwrap_or(0)) as usize
    };
    let moved = ents
        .iter()
        .filter_map(|e| {
            let (start, end) = (at(e.offset), at(e.offset + e.length));
            (end > start).then(|| Entity { offset: start, length: end - start, kind: e.kind.clone(), url: e.url.clone() })
        })
        .collect();
    (out, moved, ranges)
}

/// What MultiZilla typed: the plain text and its formatting.
fn typed(p: &Value) -> (String, Vec<Entity>) {
    match p["plain"].as_str() {
        Some(plain) => (plain.to_string(), format::entities_from_json(&p["entities"])),
        None => (p["text"].as_str().unwrap_or("").to_string(), vec![]),
    }
}

/// A message id from a request: text or a number.
fn id_arg(v: &Value) -> Option<u64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64())
}

/// A shared contact card as text: the name, then numbers and addresses.
fn contact_text(c: &data_message::Contact) -> String {
    let name = c.name.as_ref().map(|n| {
        let parts = [n.given_name.as_deref(), n.middle_name.as_deref(), n.family_name.as_deref()];
        let full = parts.iter().flatten().copied().collect::<Vec<_>>().join(" ");
        if full.trim().is_empty() { n.nickname.clone().unwrap_or_default() } else { full }
    });
    let mut lines = vec![format!("👤 {}", name.filter(|n| !n.trim().is_empty()).or_else(|| c.organization.clone()).unwrap_or_else(|| tr!("Contact").to_string()))];
    lines.extend(c.number.iter().filter_map(|p| p.value.clone()));
    lines.extend(c.email.iter().filter_map(|e| e.value.clone()));
    lines.join("\n")
}

/// 16 bytes of a service id's UUID, as polls and pins name an author.
fn uuid_bytes(id: &str) -> Option<Vec<u8>> {
    ServiceId::parse_from_service_id_string(id).map(|s| s.raw_uuid().as_bytes().to_vec()).or_else(|| uuid::Uuid::parse_str(id).ok().map(|u| u.as_bytes().to_vec()))
}

/// What a received content means for MultiZilla.
enum Seen {
    Message(Value),
    Edit(Value),
    Delete { chat: String, ids: Vec<String> },
    Reaction { chat: String, id: String, emoji: String, delta: i32, mine: bool },
    Typing { chat: String, name: String, typing: bool },
    /// a vote, or the end of a poll: its message shows again
    Poll { chat: String, id: String },
    /// a message (un)pinned: the line that says so, and the message itself again
    Pin { target: u64, notice: Value },
    Nothing,
}

impl Signal {
    fn event(&self, kind: &str, mut fields: Value) {
        if kind == "chat" {
            self.with_flags(&mut fields["chat"]);
        }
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
                    st.net = p["net"].as_str().unwrap_or("signal").to_string();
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
                    if !m.settings().typing_indicators {
                        return Ok(Value::Null);
                    }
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
            "pin_message" => {
                let id = ts("id").ok_or("Signal: which message?")?;
                self.pin(&chat, id, p["pin"].as_bool().unwrap_or(true)).await.map(|_| Value::Null)
            }
            "act" => self.act(p["op"].as_str().unwrap_or(""), p["chat"].as_str(), &p["args"]).await,
            "set_pinned" => self.set_flag(&chat, Flag::Pin(p["pinned"].as_bool().unwrap_or(false))).await,
            "set_muted" => {
                let secs = p["seconds"].as_i64().unwrap_or(0);
                // a year or more: for good, as Signal's "Always"
                let until = match secs {
                    ..=0 => 0,
                    31_536_000.. => storage::FOREVER,
                    s => now_ms() + s as u64 * 1000,
                };
                self.set_flag(&chat, Flag::Mute(until)).await
            }
            _ => Err(crate::actions::not_possible("Signal", method)),
        }
    }

    async fn act(self: &Rc<Self>, op: &str, chat: Option<&str>, args: &Value) -> R<Value> {
        match op {
            #[cfg(not(target_os = "android"))]
            "call" | "call_accept" | "call_hangup" | "call_mute" => self.call_act(op, chat, args).await,
            // a group's photo, or (without a chat: /photo, Preferences) your profile's; your
            // other devices fetch your profile again
            "set_photo" => {
                let jpeg = groups::photo(&PathBuf::from(args["path"].as_str().unwrap_or("")))?;
                if let Some(chat) = chat {
                    return self.change_group(chat, Change::Photo(jpeg)).await.map(|_| Value::Null);
                }
                let m = self.ready().await?;
                crate::profile::set_photo(&m, &jpeg).await?;
                let me = self.st.borrow().me;
                if let Some(me) = me {
                    let fetch = SyncMessage { content: Some(sync_message::Content::FetchLatest(sync_message::FetchLatest { r#type: Some(sync_message::fetch_latest::Type::LocalProfile as i32) })), ..Default::default() };
                    if let Err(e) = m.clone().send_message(me, ContentBody::SynchronizeMessage(fetch), now_ms()).await {
                        self.log(&format!("telling the phone about the new photo: {e}"));
                    }
                }
                Ok(Value::Null)
            }
            "stories" => self.stories().await,
            // who sees what, as Signal's Settings › Privacy has it, for the plugin's page in
            // Preferences ("can": "privacy"): in the storage service, the same on the phone
            "privacy" => self.privacy().await,
            // your linked devices ("can": "sessions"); only the phone can unlink another one
            "sessions" => {
                let m = self.ready().await?;
                let here = m.registration_data().device_id.unwrap_or(1);
                let list = m.devices().await.map_err(|e| format!("Signal: {e}"))?;
                let out: Vec<Value> = list
                    .iter()
                    .map(|d| {
                        let id = u32::from(d.id);
                        let app = d.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| if id == 1 { tr!("Your phone").to_string() } else { format!("Signal {id}") });
                        json!({"id": id.to_string(), "current": id == here, "app": app, "device": if id == 1 { tr!("primary device") } else { tr!("linked device") },
                            "location": "", "ip": "", "active": d.last_seen.timestamp(), "can_end": false})
                    })
                    .collect();
                Ok(json!(out))
            }
            "terminate" => Err(tr!("Only your phone can unlink another device: Signal › Settings › Linked devices.").into()),
            "privacy_set" => self.privacy_set(args["setting"].as_str().unwrap_or(""), args["level"].as_str().unwrap_or("")).await,
            "story" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("story"))?;
                let id = args["id"].as_str().and_then(|s| s.parse().ok()).or_else(|| args["id"].as_u64()).ok_or("Signal: which story?")?;
                self.story(chat, id).await
            }
            "archive" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("archive"))?;
                self.set_flag(chat, Flag::Archive(args["on"].as_bool().unwrap_or(true))).await
            }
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
                let thread = self.thread_of(chat)?;
                let m = self.manager()?;
                let mut info = match thread {
                    Thread::Group(key) => {
                        let g = m.store().group(key).await.map_err(err)?.ok_or("Signal: group not found")?;
                        let me = self.st.borrow().me;
                        let admin = g.members.iter().any(|mb| Some(mb.aci) == me && format!("{:?}", mb.role).eq_ignore_ascii_case("administrator"));
                        json!({"description": g.description, "members": g.members.len(), "can_members": true, "role": if admin { "admin" } else { "member" }, "link": groups::link_of(&key, &g)})
                    }
                    Thread::Contact(id) => {
                        let c = m.store().contact_by_id(&id).await.map_err(err)?;
                        let phone = c.and_then(|c| c.phone_number).map(|p| p.to_string());
                        json!({"description": phone})
                    }
                };
                // the newest pinned message, for the header
                let pinned = self.st.borrow().pinned(chat, now_ms());
                for id in pinned {
                    if let Some(Seen::Message(mut msg)) = m.store().message(&thread, id).await.ok().flatten().map(|c| self.seen(chat, &c)) {
                        msg["pinned"] = json!(true);
                        info["pinned"] = msg;
                        break;
                    }
                }
                Ok(info)
            }
            "poll" => self.send_poll(chat.ok_or_else(|| crate::actions::needs_chat("poll"))?, args).await,
            "blocked" => {
                let b = self.blocked();
                let mut list: Vec<Value> = b.acis.iter().chain(&b.groups).map(|id| json!({"user": id, "name": self.name_of(id)})).collect();
                list.extend(b.numbers.iter().map(|n| json!({"user": n, "name": n})));
                Ok(json!(list))
            }
            // blocking a person or a group (a group by its chat), on your phone too
            "block" => {
                let who = match args["user"].as_str().map(str::trim).filter(|u| !u.is_empty()) {
                    Some(u) if u.starts_with('g') || u.starts_with('+') => u.to_string(),
                    Some(u) => self.person(&[], u)?.service_id_string(),
                    None => chat.map(String::from).ok_or_else(|| crate::actions::needs_chat("block"))?,
                };
                let on = args["on"].as_bool().unwrap_or(true);
                let mut b = self.blocked();
                let list = if who.starts_with('g') { &mut b.groups } else if who.starts_with('+') { &mut b.numbers } else { &mut b.acis };
                list.retain(|x| *x != who);
                if on {
                    list.push(who);
                }
                let mut m = self.ready().await?;
                let me = self.st.borrow().me.ok_or("Signal: not linked")?;
                let sync = SyncMessage {
                    content: Some(sync_message::Content::Blocked(sync_message::Blocked {
                        numbers: b.numbers.clone(),
                        acis: b.acis.clone(),
                        group_ids: b.groups.iter().filter_map(|g| unhex(g.trim_start_matches('g'))).collect(),
                        acis_binary: b.acis.iter().filter_map(|a| uuid_bytes(a)).collect(),
                    })),
                    ..Default::default()
                };
                m.send_message(me, ContentBody::SynchronizeMessage(sync), now_ms()).await.map_err(|e| format!("Signal: {e}"))?;
                self.set_blocked(b);
                Ok(Value::Null)
            }
            // the picker's stickers: installed packs and packs of stickers seen in chats
            "sticker_sets" => self.sticker_sets().await,
            "sticker_set" => self.sticker_set(args["id"].as_str().unwrap_or("")).await,
            "sticker" => self.send_sticker(chat.ok_or_else(|| crate::actions::needs_chat("sticker"))?, args["file"].as_str().unwrap_or("")).await,
            "vote" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("vote"))?;
                let id = id_arg(&args["id"]).ok_or("Signal: which poll?")?;
                let options: Vec<u32> = args["options"].as_array().into_iter().flatten().filter_map(|v| id_arg(v).map(|n| n as u32)).collect();
                self.poll_act(chat, id, Some(options)).await.map(|_| Value::Null)
            }
            "stop_poll" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("stop_poll"))?;
                let id = id_arg(&args["id"]).ok_or("Signal: which poll?")?;
                self.poll_act(chat, id, None).await.map(|_| Value::Null)
            }
            // search in what this computer keeps (Signal has no search on its servers)
            "search" => {
                let q = args["query"].as_str().unwrap_or("").trim().to_lowercase();
                if q.is_empty() {
                    return Ok(json!({"messages": []}));
                }
                let from = args["next"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
                self.find_messages(chat, from, |m| m["text"].as_str().unwrap_or("").to_lowercase().contains(&q) || m["poll"]["question"].as_str().is_some_and(|t| t.to_lowercase().contains(&q))).await
            }
            // a chat's shared media: pictures and videos, files, links, music or voice messages
            "shared" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("shared"))?;
                let kinds: &[&str] = match args["kind"].as_str().unwrap_or("media") {
                    "files" => &["file"],
                    "music" => &["audio"],
                    "voice" => &["voice"],
                    "links" => &[],
                    _ => &["photo", "video", "gif"],
                };
                let links = kinds.is_empty();
                let from = args["next"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0);
                self.find_messages(Some(chat), from, |m| {
                    if links {
                        let t = m["text"].as_str().unwrap_or("");
                        t.contains("https://") || t.contains("http://")
                    } else {
                        m["media"].as_array().is_some_and(|l| l.iter().any(|x| kinds.contains(&x["kind"].as_str().unwrap_or(""))))
                    }
                })
                .await
            }
            // managing a group (Signal checks that you are allowed to)
            "title" | "topic" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat(op))?;
                let text = args["text"].as_str().unwrap_or("").trim().to_string();
                if op == "title" && text.is_empty() {
                    return Err(tr!("Which name?").to_string());
                }
                self.change_group(chat, if op == "title" { Change::Title(text) } else { Change::Description(text) }).await.map(|_| Value::Null)
            }
            // /kick name, /ban, /unban, /op, /deop, and the same from the member list (args.user)
            "kick" | "ban" | "unban" | "op" | "deop" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat(op))?;
                let (_, g) = self.group_of(chat).await?;
                let members: Vec<Aci> = g.members.iter().map(|mb| mb.aci).collect();
                let q = args["user"].as_str().or_else(|| args["query"].as_str()).unwrap_or("").trim();
                // "/kick Ann Smith" names a member; a reason after the name has no place in Signal
                let who = self.person(&members, q).or_else(|e| q.rsplit_once(' ').map(|(name, _)| self.person(&members, name)).unwrap_or(Err(e)))?;
                let member = members.contains(&who);
                if !member && matches!(op, "kick" | "op" | "deop") {
                    return Err(tr!("{name} is not in this group.").replace("{name}", &self.name_of(&who.service_id_string())));
                }
                let what = match op {
                    "kick" => Change::Remove(who),
                    "ban" => Change::Ban(who, member),
                    "unban" => Change::Unban(who),
                    _ => Change::Role(who, op == "op"),
                };
                self.change_group(chat, what).await.map(|_| Value::Null)
            }
            // /invite Ann, Bob: invited, they join once they accept
            "invite" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("invite"))?;
                let (_, g) = self.group_of(chat).await?;
                let members: Vec<Aci> = g.members.iter().map(|mb| mb.aci).collect();
                let mut list = vec![];
                for name in args["names"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) {
                    let who = self.person(&[], name)?;
                    if !members.contains(&who) {
                        list.push(who);
                    }
                }
                if list.is_empty() {
                    return Ok(json!(0));
                }
                let n = list.len();
                self.change_group(chat, Change::Invite(list)).await?;
                Ok(json!(n))
            }
            // Chat › New group: you as admin, the people of `users` (private chats) in it or
            // invited (those whose profile key you don't have yet)
            "new_group" => {
                let title = args["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() {
                    return Err(tr!("Which name?").to_string());
                }
                let mut people = vec![];
                for id in args["users"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    match ServiceId::parse_from_service_id_string(id) {
                        Some(ServiceId::Aci(a)) => people.push(a),
                        _ => return Err(crate::actions::nobody_found(id)),
                    }
                }
                let description = args["description"].as_str().map(str::trim).filter(|d| !d.is_empty());
                let m = self.ready().await?;
                let (key, invited) = groups::create(&m, &title, description, &people).await?;
                let chat = group_chat(&key);
                self.st.borrow_mut().groups.insert(chat.clone(), key);
                self.event("chat", json!({"chat": {"id": chat, "title": title, "kind": "group", "can_send": true, "rank": now_ms() / 1000}}));
                if invited > 0 {
                    self.event("info", json!({"text": tr!("“{title}”: {n} people are invited and join once they accept (Signal doesn't have their profile yet)."), "vars": {"title": title, "n": invited}}));
                }
                Ok(json!(chat))
            }
            // /join https://signal.group/#…: in at once, or a request an admin approves
            "join" => {
                let url = args["target"].as_str().or_else(|| args["channel"].as_str()).unwrap_or("").trim().to_string();
                let m = self.ready().await?;
                let (key, joined) = groups::join(&m, &url).await?;
                let chat = group_chat(&key);
                if !joined {
                    let (_, info) = groups::link_info(&m, &url).await?;
                    self.event("info", json!({"text": tr!("You asked to join “{title}”: an admin of the group lets you in."), "vars": {"title": info.title}}));
                    return Ok(Value::Null);
                }
                self.st.borrow_mut().groups.insert(chat.clone(), key);
                self.group_changed(&m, key).await;
                Ok(json!(chat))
            }
            // what an invite link shows before you join
            "join_check" => {
                let url = args["target"].as_str().unwrap_or("").trim().to_string();
                let m = self.ready().await?;
                let (link, info) = groups::link_info(&m, &url).await?;
                let chat = group_chat(&link.master_key);
                let me = self.st.borrow().me;
                let member = m.store().group(link.master_key).await.ok().flatten().is_some_and(|g| me.is_some_and(|me| g.is_member(&me)));
                Ok(json!({"title": info.title, "members": info.member_count, "description": info.description_text, "member": member, "key": chat, "approval": info.add_from_invite_link == presage::libsignal_service::groups_v2::AccessRequired::Administrator}))
            }
            // a new invite link (the old one stops working): anyone with it can join
            "invite_link" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("invite_link"))?;
                Ok(json!(self.change_group(chat, Change::NewLink).await?))
            }
            // leave a group; a person's conversation goes from this computer
            "leave" | "delete_chat" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat(op))?;
                match self.thread_of(chat)? {
                    Thread::Group(key) => {
                        let m = self.ready().await?;
                        groups::change(&m, key, Change::Leave).await?;
                        self.st.borrow_mut().groups.remove(chat);
                    }
                    thread @ Thread::Contact(_) => {
                        let mut store = self.manager()?.store().clone();
                        store.clear_thread(&thread).await.map_err(err)?;
                    }
                }
                self.event("chat_gone", json!({"chat": chat}));
                Ok(Value::Null)
            }
            // /nick: your profile name (first word: given name, the rest: family name)
            "nick" | "set_name" => {
                let name = args["name"].as_str().or_else(|| args["nick"].as_str()).unwrap_or("").trim().to_string();
                if name.is_empty() {
                    return Err(tr!("Which name?").to_string());
                }
                let mut m = self.ready().await?;
                let now = m.retrieve_profile().await.ok();
                let (given, family) = name.split_once(' ').map(|(g, f)| (g.to_string(), Some(f.trim().to_string()))).unwrap_or((name.clone(), None));
                let pn = presage::libsignal_service::profile_name::ProfileName { given_name: given, family_name: family };
                m.update_profile(pn, now.as_ref().and_then(|p| p.about.clone()), now.and_then(|p| p.about_emoji)).await.map_err(|e| format!("Signal: {e}"))?;
                let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
                let phone = m.registration_data().phone_number.to_string();
                self.event("identity", json!({"name": name, "username": phone, "id": me}));
                Ok(Value::Null)
            }
            // your profile, for its page in Preferences ("can": "profile"): name and about
            "me_full" => {
                let mut m = self.ready().await?;
                let p = m.retrieve_profile().await.map_err(|e| format!("Signal: {e}"))?;
                let name = p.name.map(|n| [n.given_name, n.family_name.unwrap_or_default()].join(" ").trim().to_string()).unwrap_or_default();
                Ok(json!({"name": name, "username": m.registration_data().phone_number.to_string(), "bio": p.about.unwrap_or_default()}))
            }
            // /bio: your profile's about (its emoji stays); empty takes it away
            "set_bio" => {
                let bio = args["bio"].as_str().unwrap_or("").trim().to_string();
                let mut m = self.ready().await?;
                let now = m.retrieve_profile().await.map_err(|e| format!("Signal: {e}"))?;
                // Signal's profile always has a name: it stays as it is
                let pn = now.name.ok_or_else(|| tr!("Give yourself a name first (/nick).").to_string())?;
                m.update_profile(pn, Some(bio).filter(|b| !b.is_empty()), now.about_emoji).await.map_err(|e| format!("Signal: {e}"))?;
                Ok(Value::Null)
            }
            // who someone is: name, number, the profile's about, groups in common
            "whois" => {
                let q = args["user"].as_str().or_else(|| args["query"].as_str()).map(str::trim).filter(|q| !q.is_empty()).map(String::from).or_else(|| chat.filter(|c| !c.starts_with('g')).map(String::from)).ok_or_else(|| crate::actions::nobody_found(""))?;
                let who = self.person(&[], &q)?;
                let id = who.service_id_string();
                let mut m = self.manager()?;
                let contact = m.store().contact_by_id(&ServiceId::from(who)).await.ok().flatten();
                let mut r = json!({"user": id, "name": self.name_of(&id), "contact": contact.is_some()});
                if let Some(p) = contact.as_ref().and_then(|c| c.phone_number.as_ref()) {
                    r["phone"] = json!(p.to_string());
                }
                if let Ok(Some(key)) = m.store().profile_key(&ServiceId::from(who)).await {
                    if let Ok(Ok(p)) = tokio::time::timeout(Duration::from_secs(8), m.retrieve_profile_by_uuid(who, key)).await {
                        let about = [p.about_emoji.unwrap_or_default(), p.about.unwrap_or_default()].join(" ").trim().to_string();
                        if !about.is_empty() {
                            r["bio"] = json!(about);
                        }
                    }
                }
                let common = match m.store().groups().await {
                    Ok(list) => list.flatten().filter(|(_, g)| g.is_member(&who) && self.st.borrow().me.is_some_and(|me| g.is_member(&me))).count(),
                    Err(_) => 0,
                };
                if common > 0 {
                    r["common"] = json!(common);
                }
                Ok(r)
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
                self.event("chat", json!({"chat": {"id": id, "title": self.name_of(&id), "kind": "private", "contact": true, "user_id": id}}));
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
        self.load_pins();
        self.load_flags();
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
                                    // the block list: the phone answers with a sync message
                                    let me = self.st.borrow().me;
                                    if let Some(me) = me {
                                        let ask = SyncMessage { content: Some(sync_message::Content::Request(sync_message::Request { r#type: Some(sync_message::request::Type::Blocked as i32) })), ..Default::default() };
                                        if let Err(e) = m.clone().send_message(me, ContentBody::SynchronizeMessage(ask), now_ms()).await {
                                            self.log(&format!("asking for the block list: {e}"));
                                        }
                                    }
                                    // contacts and groups from the phone's storage, then the list again
                                    if let Err(e) = m.sync_from_storage_service().await {
                                        self.log(&format!("storage service: {e}"));
                                    }
                                    self.read_storage(&m).await;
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
                chats.push((Thread::Contact(sid), json!({"id": id, "title": name, "kind": "private", "contact": true, "user_id": id})));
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
        if dm.reaction.is_some() || dm.delete.is_some() || dm.admin_delete.is_some() || dm.poll_vote.is_some() || dm.poll_terminate.is_some() || dm.pin_message.is_some() || dm.unpin_message.is_some() {
            return None;
        }
        if let Some(p) = &dm.poll_create {
            return Some(format!("📊 {}", p.question.as_deref().unwrap_or("")));
        }
        match (&dm.body, dm.attachments.first(), dm.contact.first()) {
            (Some(b), ..) if !b.is_empty() => Some(b.clone()),
            (_, Some(a), _) => Some(a.file_name.clone().unwrap_or_else(|| format!("[{}]", media_kind(a)))),
            (.., Some(c)) => contact_text(c).lines().next().map(String::from),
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
            // typing indicators off in Signal: neither shown nor sent, as on the phone
            if !m.settings().typing_indicators {
                return;
            }
            let sender = c.metadata.sender.service_id_string();
            let chat = t.group_id.as_deref().map(|g| format!("g{}", hex(g))).unwrap_or_else(|| sender.clone());
            self.emit(Seen::Typing { chat, name: self.name_of(&sender), typing: t.action() == typing_message::Action::Started });
            return;
        }
        // a call: to RingRTC (the offer also shows in the chat, below)
        #[cfg(not(target_os = "android"))]
        if let ContentBody::CallMessage(_) = &c.body {
            if let Some(me) = self.this.upgrade() {
                me.call_message(m, c).await;
            }
        }
        // the phone changed the storage service (archived, pinned, muted): read it again
        if let ContentBody::SynchronizeMessage(SyncMessage { content: Some(sync_message::Content::FetchLatest(f)), .. }) = &c.body {
            if f.r#type() == sync_message::fetch_latest::Type::StorageManifest {
                if let Some(me) = self.this.upgrade() {
                    let m = m.clone();
                    tokio::task::spawn_local(async move { me.read_storage(&m).await });
                }
            }
            return;
        }
        // the block list, from the phone (when it changes, and when asked)
        if let ContentBody::SynchronizeMessage(SyncMessage { content: Some(sync_message::Content::Blocked(b)), .. }) = &c.body {
            let mut acis = b.acis.clone();
            acis.extend(b.acis_binary.iter().filter_map(|u| uuid::Uuid::from_slice(u).ok()).map(|u| u.to_string()));
            acis.sort();
            acis.dedup();
            self.set_blocked(Blocked { acis, numbers: b.numbers.clone(), groups: b.group_ids.iter().map(|g| format!("g{}", hex(g))).collect() });
            return;
        }
        // nothing from people or groups you blocked, as on the phone
        if self.is_blocked(&c.metadata.sender.service_id_string()) {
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
                self.event("chat", json!({"chat": {"id": id, "title": self.name_of(&id), "kind": "private", "contact": true, "user_id": id}}));
            }
            let out = msg["out"].as_bool().unwrap_or(true);
            self.track_expiry(&chat, c, out, false);
            if !out && matches!(c.body, ContentBody::DataMessage(_)) && msg["kind"] != "service" {
                let sender = c.metadata.sender.service_id_string();
                self.st.borrow_mut().unread.entry(chat.clone()).or_default().push((sender, c.timestamp()));
                self.save_unread();
            }
        }
        // a message (un)pinned: shown again with its pin
        let pinned = match &seen {
            Seen::Pin { target, .. } => Some(*target),
            _ => None,
        };
        // the group changed: its name, or that you are no longer in it
        let changed = match (&thread, &c.body) {
            (Thread::Group(key), ContentBody::DataMessage(DataMessage { group_v2: Some(g), .. })) if g.group_change.as_ref().is_some_and(|x| !x.is_empty()) => Some(*key),
            _ => None,
        };
        self.emit(seen);
        if let Some(target) = pinned {
            self.save_pins();
            if let Some(Seen::Message(mut msg)) = m.store().message(&thread, target).await.ok().flatten().map(|t| self.seen(&chat, &t)) {
                msg["pinned"] = json!(self.st.borrow().is_pinned(&chat, target, now_ms()));
                self.event("message_edit", json!({"message": msg}));
            }
        }
        if let Some(key) = changed {
            self.group_changed(m, key).await;
        }
    }

    /// After a group change: its name in the list again, or gone when you are out of it.
    async fn group_changed(&self, m: &Mgr, key: [u8; 32]) {
        let chat = group_chat(&key);
        let Ok(Some(g)) = m.store().group(key).await else { return };
        let me = self.st.borrow().me;
        if me.is_some_and(|me| !g.is_member(&me)) {
            self.event("chat", json!({"chat": {"id": chat, "title": g.title, "kind": "group", "can_send": false}}));
        } else {
            self.event("chat", json!({"chat": {"id": chat, "title": g.title, "kind": "group", "can_send": true}}));
        }
    }

    fn emit(&self, seen: Seen) {
        match seen {
            Seen::Message(m) => self.event("message", json!({"message": m})),
            Seen::Edit(m) => self.event("message_edit", json!({"message": m})),
            Seen::Delete { chat, ids } => self.event("message_delete", json!({"chat": chat, "ids": ids})),
            Seen::Reaction { chat, id, emoji, delta, mine } => self.event("reaction", json!({"chat": chat, "id": id, "emoji": emoji, "delta": delta, "mine": mine})),
            Seen::Typing { chat, name, typing } => self.event("typing", json!({"chat": chat, "name": name, "typing": typing})),
            Seen::Poll { chat, id } => {
                if let Some(msg) = self.poll_message(&chat, &id) {
                    self.event("message_edit", json!({"message": msg}));
                }
            }
            Seen::Pin { notice, .. } => self.event("message", json!({"message": notice})),
            Seen::Nothing => {}
        }
    }

    /// A poll's message with its votes so far, if it was seen.
    fn poll_message(&self, chat: &str, id: &str) -> Option<Value> {
        let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
        let st = self.st.borrow();
        let p = st.polls.get(&(chat.to_string(), id.to_string()))?;
        let mut msg = p.msg.clone()?;
        msg["poll"] = p.to_json(&me);
        Some(msg)
    }

    /// A service line ("Ann pinned a message").
    fn notice(&self, chat: &str, ts: u64, sender: &str, out: bool, text: &str) -> Value {
        json!({"chat": chat, "id": ts.to_string(), "date": ts / 1000, "kind": "service", "sender": if out { tr!("you").to_string() } else { self.name_of(sender) }, "sender_id": sender, "out": out, "text": text})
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
                    "text": tr!("calls you on Signal"),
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
        // an admin deleted someone's message in a group
        if let Some(d) = &dm.admin_delete {
            return match d.target_sent_timestamp {
                Some(t) => Seen::Delete { chat: chat.into(), ids: vec![t.to_string()] },
                None => Seen::Nothing,
            };
        }
        // polls: a vote replaces that person's earlier one; the author ends it
        if let Some(v) = &dm.poll_vote {
            let Some(target) = v.target_sent_timestamp else { return Seen::Nothing };
            let changed = self.st.borrow_mut().polls.entry((chat.to_string(), target.to_string())).or_default().vote(&sender, v.vote_count.unwrap_or(0), v.option_indexes.clone());
            return if changed { Seen::Poll { chat: chat.into(), id: target.to_string() } } else { Seen::Nothing };
        }
        if let Some(t) = &dm.poll_terminate {
            let Some(target) = t.target_sent_timestamp else { return Seen::Nothing };
            self.st.borrow_mut().polls.entry((chat.to_string(), target.to_string())).or_default().closed = true;
            return Seen::Poll { chat: chat.into(), id: target.to_string() };
        }
        // pinned messages: the latest pin or unpin of a message counts
        let pin = match (&dm.pin_message, &dm.unpin_message) {
            (Some(p), _) => p.target_sent_timestamp.map(|t| {
                let until = match p.pin_duration {
                    Some(data_message::pin_message::PinDuration::PinDurationSeconds(s)) if s > 0 => Some(ts + s as u64 * 1000),
                    _ => None,
                };
                (t, Pin { at: ts, on: true, until })
            }),
            (None, Some(u)) => u.target_sent_timestamp.map(|t| (t, Pin { at: ts, on: false, until: None })),
            _ => None,
        };
        if let Some((target, p)) = pin {
            self.st.borrow_mut().pin(chat, target, p);
            let mut notice = self.notice(chat, ts, &sender, out, if p.on { tr!("pinned a message") } else { tr!("unpinned a message") });
            notice["reply_to"] = json!(target.to_string());
            return Seen::Pin { target, notice };
        }
        if dm.flags.unwrap_or(0) & TIMER_UPDATE != 0 {
            let secs = dm.expire_timer.unwrap_or(0);
            let text = if secs == 0 { tr!("turned disappearing messages off").to_string() } else { tr!("set disappearing messages to {time}").replace("{time}", &span(secs)) };
            return Seen::Message(self.notice(chat, ts, &sender, out, &text));
        }
        // someone joined (or started) a group's call: Signal shows it in the chat
        if dm.group_call_update.is_some() {
            return Seen::Message(self.notice(chat, ts, &sender, out, tr!("is in the group call: 📞 or /call joins it")));
        }
        let empty = dm.body.as_deref().unwrap_or("").is_empty() && dm.attachments.is_empty() && dm.sticker.is_none() && dm.contact.is_empty() && dm.poll_create.is_none();
        // a group change someone made: what it was, as Signal says it
        if empty {
            if let Some(g) = &dm.group_v2 {
                let key = g.master_key.as_deref().and_then(|k| <[u8; 32]>::try_from(k).ok());
                if let (Some(key), Some(change)) = (key, g.group_change.as_deref().filter(|c| !c.is_empty())) {
                    if let Some((editor, text)) = groups::change_text(&key, change, &|s| self.name_of(&s.service_id_string())) {
                        let mine = me.as_deref() == Some(editor.as_str());
                        return Seen::Message(self.notice(chat, ts, &editor, mine, &text));
                    }
                }
            }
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
        if let Some(st) = &dm.sticker {
            if let (Some(id), Some(key)) = (&st.pack_id, &st.pack_key) {
                self.saw_pack(id, key);
            }
        }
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
        // shared contacts: their cards as text after it
        let mut text = text;
        for c in &dm.contact {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&contact_text(c));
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
        if self.st.borrow().is_pinned(chat, ts, now_ms()) {
            msg["pinned"] = json!(true);
        }
        // a poll: its question and options; votes that came before it stay
        if let Some(pc) = &dm.poll_create {
            let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
            let mut st = self.st.borrow_mut();
            let p = st.polls.entry((chat.to_string(), ts.to_string())).or_default();
            p.question = pc.question.clone().unwrap_or_default();
            p.options = pc.options.clone();
            p.multiple = pc.allow_multiple.unwrap_or(false);
            msg["text"] = json!("");
            msg["entities"] = json!([]);
            p.msg = Some(msg.clone());
            msg["poll"] = p.to_json(&me);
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
        let mut pins = false;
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
                Seen::Pin { notice, .. } => {
                    pins = true;
                    out.push(notice)
                }
                _ => {}
            }
        }
        if pins {
            self.save_pins();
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
            // pins and votes read after the message itself
            if let Ok(ts) = id.parse::<u64>() {
                msg["pinned"] = json!(self.st.borrow().is_pinned(chat, ts, now));
            }
            if msg.get("poll").is_some() {
                if let Some(p) = self.st.borrow().polls.get(&(chat.to_string(), id.clone())) {
                    msg["poll"] = p.to_json(&me);
                }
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

    /// The body and ranges of what you typed: in a group, "@Name" of a member mentions them.
    async fn body_of(&self, m: &Mgr, thread: &Thread, text: &str, ents: &[Entity]) -> (String, Vec<BodyRange>) {
        let members: Vec<(String, String)> = match thread {
            Thread::Group(key) if text.contains('@') => m
                .store()
                .group(*key)
                .await
                .ok()
                .flatten()
                .map(|g| g.members.iter().map(|mb| ServiceId::from(mb.aci).service_id_string()).filter(|id| self.st.borrow().me.is_none_or(|me| me.service_id_string() != *id)).map(|id| (id.clone(), self.name_of(&id))).collect())
                .unwrap_or_default(),
            _ => vec![],
        };
        if members.is_empty() {
            return (text.to_string(), ranges_of(ents));
        }
        let (body, ents, mut ranges) = mentions_out(text, ents, &members);
        ranges.extend(ranges_of(&ents));
        (body, ranges)
    }

    async fn send(&self, chat: &str, (text, ents): &(String, Vec<Entity>), reply_to: Option<u64>) -> R<Value> {
        let thread = self.thread_of(chat)?;
        let mut m = self.ready().await?;
        let ts = now_ms();
        let mut dm = self.data_message(&m, &thread, ts).await;
        let (body, ranges) = self.body_of(&m, &thread, text, ents).await;
        dm.body = Some(body);
        dm.body_ranges = ranges;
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
        let (text, ranges) = self.body_of(&m, &thread, text, ents).await;
        dm.body = Some(text);
        dm.body_ranges = ranges;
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
        // as an event: MultiZilla files it as a message of its own (an answer to `files` it
        // would show as it is)
        self.event("message", json!({"message": msg}));
        Ok(json!([]))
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

    // ------------------------------------------------------------ pinned messages

    fn load_pins(&self) {
        let path = self.st.borrow().data.join("pins.json");
        let Some(v) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
        let mut st = self.st.borrow_mut();
        for (chat, by) in v.as_object().into_iter().flatten() {
            for (target, p) in by.as_object().into_iter().flatten() {
                let (Ok(target), Some(at)) = (target.parse::<u64>(), p["at"].as_u64()) else { continue };
                st.pin(chat, target, Pin { at, on: p["on"].as_bool().unwrap_or(false), until: p["until"].as_u64() });
            }
        }
    }

    fn save_pins(&self) {
        let st = self.st.borrow();
        let v: serde_json::Map<String, Value> = st
            .pins
            .iter()
            .map(|(chat, by)| (chat.clone(), Value::Object(by.iter().map(|(t, p)| (t.to_string(), json!({"at": p.at, "on": p.on, "until": p.until}))).collect())))
            .collect();
        let path = st.data.join("pins.json");
        if let Err(e) = std::fs::write(&path, Value::Object(v).to_string()) {
            self.log(&format!("{}: {e}", path.display()));
        }
    }

    /// Pins a message for everyone in the chat (for good, as MultiZilla pins), or unpins it.
    async fn pin(&self, chat: &str, id: u64, on: bool) -> R<()> {
        let thread = self.thread_of(chat)?;
        let mut m = self.ready().await?;
        let (author, _) = self.author_of(&m, &thread, id).await.ok_or_else(|| tr!("Signal no longer has that message on this computer.").to_string())?;
        let author = uuid_bytes(&author);
        let ts = now_ms();
        let mut dm = self.data_message(&m, &thread, ts).await;
        if on {
            dm.pin_message = Some(data_message::PinMessage { target_author_aci_binary: author, target_sent_timestamp: Some(id), pin_duration: Some(data_message::pin_message::PinDuration::PinDurationForever(true)) });
        } else {
            dm.unpin_message = Some(data_message::UnpinMessage { target_author_aci_binary: author, target_sent_timestamp: Some(id) });
        }
        self.deliver(&mut m, &thread, ContentBody::DataMessage(dm), ts).await?;
        self.st.borrow_mut().pin(chat, id, Pin { at: ts, on, until: None });
        self.save_pins();
        let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
        let mut notice = self.notice(chat, ts, &me, true, if on { tr!("pinned a message") } else { tr!("unpinned a message") });
        notice["reply_to"] = json!(id.to_string());
        self.event("message", json!({"message": notice}));
        Ok(())
    }

    // ------------------------------------------------------------ polls

    /// /poll: a question with options for everyone in the chat (not anonymous, as in Signal).
    async fn send_poll(&self, chat: &str, a: &Value) -> R<Value> {
        if a["correct"].is_number() {
            return Err(tr!("Signal has no quizzes: leave out the * before an option.").to_string());
        }
        let thread = self.thread_of(chat)?;
        let options: Vec<String> = a["options"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
        let mut m = self.ready().await?;
        let ts = now_ms();
        let mut dm = self.data_message(&m, &thread, ts).await;
        dm.poll_create = Some(data_message::PollCreate { question: a["question"].as_str().map(String::from), allow_multiple: Some(a["multiple"].as_bool().unwrap_or(false)), options });
        self.deliver(&mut m, &thread, ContentBody::DataMessage(dm.clone()), ts).await?;
        let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
        let msg = self.message_json(chat, &dm, ts, &me, true);
        self.event("message", json!({"message": msg}));
        Ok(Value::Null)
    }

    /// A vote (no options: taken back), or the end of your poll.
    async fn poll_act(&self, chat: &str, id: u64, vote: Option<Vec<u32>>) -> R<()> {
        let thread = self.thread_of(chat)?;
        let mut m = self.ready().await?;
        let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
        let ts = now_ms();
        let mut dm = self.data_message(&m, &thread, ts).await;
        let key = (chat.to_string(), id.to_string());
        match &vote {
            Some(options) => {
                let (author, _) = self.author_of(&m, &thread, id).await.ok_or_else(|| tr!("Signal no longer has that message on this computer.").to_string())?;
                let count = self.st.borrow().polls.get(&key).map(|p| p.next_count(&me)).unwrap_or(1);
                dm.poll_vote = Some(data_message::PollVote { target_author_aci_binary: uuid_bytes(&author), target_sent_timestamp: Some(id), option_indexes: options.clone(), vote_count: Some(count) });
            }
            None => dm.poll_terminate = Some(data_message::PollTerminate { target_sent_timestamp: Some(id) }),
        }
        let count = dm.poll_vote.as_ref().and_then(|v| v.vote_count).unwrap_or(0);
        self.deliver(&mut m, &thread, ContentBody::DataMessage(dm), ts).await?;
        {
            let mut st = self.st.borrow_mut();
            let p = st.polls.entry(key).or_default();
            match vote {
                Some(options) => {
                    p.vote(&me, count, options);
                }
                None => p.closed = true,
            }
        }
        self.emit(Seen::Poll { chat: chat.into(), id: id.to_string() });
        Ok(())
    }

    // ------------------------------------------------------------ search and shared media

    /// The messages of a chat (or of every chat) newest first, as MultiZilla shows them, that
    /// `keep` wants: page `from` of 50.
    async fn find_messages(&self, chat: Option<&str>, from: usize, keep: impl Fn(&Value) -> bool) -> R<Value> {
        let m = self.manager()?;
        let chats: Vec<String> = match chat {
            Some(c) => vec![c.to_string()],
            None => {
                let st = self.st.borrow();
                st.groups.keys().cloned().chain(st.names.keys().cloned()).collect()
            }
        };
        let now = now_ms();
        let mut found: Vec<Value> = vec![];
        for chat in &chats {
            let Ok(thread) = self.thread_of(chat) else { continue };
            let Ok(list) = m.store().messages(&thread, ..).await else { continue };
            for c in list.flatten() {
                if let Seen::Message(msg) = self.seen(chat, &c) {
                    if msg["kind"] != "service" && !self.st.borrow().expired(chat, c.timestamp(), now) && keep(&msg) {
                        found.push(msg);
                    }
                }
            }
        }
        found.sort_by_key(|m| std::cmp::Reverse(m["id"].as_str().and_then(|i| i.parse::<u64>().ok()).unwrap_or(0)));
        let total = found.len();
        let page: Vec<Value> = found.into_iter().skip(from).take(PAGE as usize).collect();
        let next = (from + page.len() < total).then(|| (from + page.len()).to_string());
        Ok(json!({"messages": page, "next": next, "total": total}))
    }

    // ------------------------------------------------------------ groups

    /// The group of a chat, and its key.
    async fn group_of(&self, chat: &str) -> R<([u8; 32], presage::model::groups::Group)> {
        let Thread::Group(key) = self.thread_of(chat)? else {
            return Err(tr!("That only works in a group.").to_string());
        };
        let m = self.manager()?;
        let g = m.store().group(key).await.map_err(err)?.ok_or("Signal: group not found")?;
        Ok((key, g))
    }

    /// Someone by service id, by name among the group's members, or by name among everyone
    /// you know ("@Ann" as well).
    fn person(&self, members: &[Aci], q: &str) -> R<Aci> {
        let q = q.trim().trim_start_matches('@');
        if let Some(ServiceId::Aci(a)) = ServiceId::parse_from_service_id_string(q) {
            return Ok(a);
        }
        let low = q.to_lowercase();
        let named = |id: &str| self.name_of(id).to_lowercase();
        let in_group: Vec<(Aci, String)> = members.iter().map(|a| (*a, named(&a.service_id_string()))).collect();
        if let Some((a, _)) = in_group.iter().find(|(_, n)| *n == low).or_else(|| in_group.iter().find(|(_, n)| n.contains(&low))) {
            return Ok(*a);
        }
        let known: Vec<(String, String)> = self.st.borrow().names.iter().map(|(k, v)| (k.clone(), v.to_lowercase())).collect();
        known
            .iter()
            .find(|(_, n)| *n == low)
            .or_else(|| known.iter().find(|(_, n)| n.contains(&low)))
            .and_then(|(id, _)| match ServiceId::parse_from_service_id_string(id) {
                Some(ServiceId::Aci(a)) => Some(a),
                _ => None,
            })
            .ok_or_else(|| crate::actions::nobody_found(q))
    }

    /// A change to a group, then its name in the list again.
    async fn change_group(&self, chat: &str, what: Change) -> R<Option<String>> {
        let (key, _) = self.group_of(chat).await?;
        let m = self.ready().await?;
        let link = groups::change(&m, key, what).await?;
        self.group_changed(&m, key).await;
        Ok(link)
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
            // muted until a time that has come
            let ended: Vec<Value> = {
                let st = self.st.borrow();
                st.muted.iter().filter(|id| st.flags.get(*id).is_none_or(|f| f.muted_until <= now)).filter_map(|id| st.shown.get(id).cloned()).collect()
            };
            for chat in ended {
                self.event("chat", json!({"chat": chat}));
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }

    /// Disappearing messages: for a person the new timer goes to them and your other devices;
    /// a group's timer is part of the group (a group change).
    async fn set_timer(&self, chat: &str, secs: u32) -> R<Value> {
        let thread = self.thread_of(chat)?;
        let to = match thread {
            Thread::Contact(to) => to,
            Thread::Group(key) => {
                let m = self.ready().await?;
                groups::change(&m, key, Change::Timer(secs)).await?;
                let text = if secs == 0 { tr!("turned disappearing messages off").to_string() } else { tr!("set disappearing messages to {time}").replace("{time}", &span(secs)) };
                let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
                let ts = now_ms();
                self.event("message", json!({"message": self.notice(chat, ts, &me, true, &text)}));
                return Ok(Value::Null);
            }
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

    // ------------------------------------------------------------ blocking

    /// The block list: as the phone last said, or as kept from before.
    fn blocked(&self) -> Blocked {
        if self.st.borrow().blocked.is_none() {
            let path = self.st.borrow().data.join("blocked.json");
            let kept = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(|v| {
                let list = |k: &str| v[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
                Blocked { acis: list("acis"), numbers: list("numbers"), groups: list("groups") }
            });
            self.st.borrow_mut().blocked = Some(kept.unwrap_or_default());
        }
        self.st.borrow().blocked.clone().unwrap_or_default()
    }

    fn set_blocked(&self, b: Blocked) {
        let path = self.st.borrow().data.join("blocked.json");
        let _ = std::fs::write(&path, json!({"acis": b.acis, "numbers": b.numbers, "groups": b.groups}).to_string());
        self.st.borrow_mut().blocked = Some(b);
    }

    fn is_blocked(&self, id: &str) -> bool {
        let b = self.blocked();
        b.acis.iter().any(|a| a == id)
    }

    // ------------------------------------------------------------ stories

    /// The stories presage kept (those of the last 24 hours, with a picture or a video), per
    /// person or group, for Chat › Stories.
    async fn stories(&self) -> R<Value> {
        let m = self.manager()?;
        let since = now_ms().saturating_sub(24 * 3600 * 1000);
        let all = m.store().stories().await.map_err(err)?;
        let net = self.st.borrow().net.clone();
        let mut by: Vec<(String, Vec<&presage::model::stories::Story>)> = vec![];
        for s in all.iter().filter(|s| s.timestamp >= since && matches!(s.message.attachment, Some(presage::proto::story_message::Attachment::FileAttachment(_)))) {
            let chat = match s.group_master_key() {
                Some(k) => group_chat(&k),
                None => ServiceId::from(s.sender).service_id_string(),
            };
            match by.iter_mut().find(|(c, _)| *c == chat) {
                Some((_, list)) => list.push(s),
                None => by.push((chat, vec![s])),
            }
        }
        let mut out = vec![];
        for (chat, list) in by {
            let title = match list[0].group_master_key() {
                Some(k) => m.store().group(k).await.ok().flatten().map(|g| g.title).unwrap_or_else(|| chat.clone()),
                None => self.name_of(&chat),
            };
            let stories: Vec<Value> = list.iter().map(|s| json!({"id": s.timestamp, "date": s.timestamp / 1000})).collect();
            out.push(json!({"chat": format!("{net}:{chat}"), "title": title, "photo": null, "unseen": list.iter().any(|s| !s.viewed), "stories": stories}));
        }
        Ok(json!(out))
    }

    /// One story: its picture or video (downloaded), then marked as seen.
    async fn story(&self, chat: &str, ts: u64) -> R<Value> {
        let m = self.manager()?;
        let mut store = m.store().clone();
        let thread = self.thread_of(chat)?;
        let story = store.stories().await.map_err(err)?.into_iter().find(|s| {
            s.timestamp == ts
                && match &thread {
                    Thread::Group(k) => s.group_master_key() == Some(*k),
                    Thread::Contact(id) => s.group_master_key().is_none() && ServiceId::from(s.sender) == *id,
                }
        });
        let story = story.ok_or_else(|| tr!("That story is gone: stories last a day.").to_string())?;
        let Some(presage::proto::story_message::Attachment::FileAttachment(a)) = &story.message.attachment else {
            return Ok(json!({"id": ts, "date": ts / 1000, "caption": "", "media": {"kind": "unsupported"}}));
        };
        let id = file_id(a, ts, 0);
        self.st.borrow_mut().files.insert(id.clone(), a.clone());
        let path = self.fetch(&id).await?;
        let _ = store.mark_story_viewed(&story.sender, ts).await;
        let kind = if media_kind(a) == "video" { "video" } else { "photo" };
        Ok(json!({"id": ts, "date": ts / 1000, "caption": a.caption.clone().unwrap_or_default(),
            "media": {"kind": kind, "path": path.to_string_lossy(), "width": a.width, "height": a.height}}))
    }

    // ------------------------------------------------------------ archived, pinned, muted

    /// A chat event with what the storage service says of the chat; the chat is kept to send
    /// again when that changes.
    fn with_flags(&self, chat: &mut Value) {
        let Some(id) = chat["id"].as_str().map(String::from) else { return };
        let mut st = self.st.borrow_mut();
        let f = st.flags.get(&id).copied().unwrap_or_default();
        let muted = f.muted_until > now_ms();
        chat["archived"] = json!(f.archived);
        chat["pinned"] = json!(f.pinned);
        chat["muted"] = json!(muted);
        if muted {
            st.muted.insert(id.clone());
        } else {
            st.muted.remove(&id);
        }
        let mut keep = chat.clone();
        if let Some(o) = keep.as_object_mut() {
            for k in ["rank", "last_text", "unread", "mentions"] {
                o.remove(k);
            }
        }
        st.shown.insert(id, keep);
    }

    fn me_uuid(&self) -> Option<uuid::Uuid> {
        self.st.borrow().me.map(|a| ServiceId::from(a).raw_uuid())
    }

    fn chat_of_who(who: Who) -> String {
        match who {
            Who::Person(u) => ServiceId::from(Aci::from(u)).service_id_string(),
            Who::Group(k) => group_chat(&k),
        }
    }

    fn who_of(&self, chat: &str) -> R<Who> {
        match self.thread_of(chat)? {
            Thread::Group(k) => Ok(Who::Group(k)),
            Thread::Contact(sid @ ServiceId::Aci(_)) => Ok(Who::Person(sid.raw_uuid())),
            Thread::Contact(_) => Err(format!("Signal: {} is known only by a phone number id, which Signal's storage doesn't use", self.name_of(chat))),
        }
    }

    /// The storage service read again: its flags, and the chats whose flags changed.
    async fn read_storage(&self, m: &Mgr) {
        match storage::load(m).await {
            Ok(snap) => self.apply_storage(snap),
            Err(e) => self.log(&format!("storage service: {e}")),
        }
    }

    fn apply_storage(&self, snap: storage::Snapshot) {
        let flags: HashMap<String, Flags> = snap.flags(self.me_uuid()).into_iter().map(|(w, f)| (Self::chat_of_who(w), f)).collect();
        let again: Vec<Value> = {
            let mut st = self.st.borrow_mut();
            let mut ids: HashSet<&String> = flags.keys().collect();
            ids.extend(st.flags.keys());
            let changed: Vec<String> = ids.into_iter().filter(|id| flags.get(*id).copied().unwrap_or_default() != st.flags.get(*id).copied().unwrap_or_default()).cloned().collect();
            st.flags = flags;
            st.storage = Some(snap);
            changed.iter().filter_map(|id| st.shown.get(id).cloned()).collect()
        };
        self.save_flags();
        for chat in again {
            self.event("chat", json!({"chat": chat}));
        }
    }

    /// Archive, pin or mute, the same on the phone: in the storage service, then a sync
    /// message that has your other devices fetch it.
    async fn set_flag(&self, chat: &str, what: Flag) -> R<Value> {
        let who = self.who_of(chat)?;
        self.store_change(who, what).await
    }

    async fn store_change(&self, who: Who, what: Flag) -> R<Value> {
        let m = self.ready().await?;
        let me = self.me_uuid();
        let snap = self.st.borrow_mut().storage.take();
        let snap = storage::change(&m, snap, who, what, me).await?;
        self.apply_storage(snap);
        let me = self.st.borrow().me;
        if let Some(me) = me {
            let fetch = SyncMessage { content: Some(sync_message::Content::FetchLatest(sync_message::FetchLatest { r#type: Some(sync_message::fetch_latest::Type::StorageManifest as i32) })), ..Default::default() };
            if let Err(e) = m.clone().send_message(me, ContentBody::SynchronizeMessage(fetch), now_ms()).await {
                self.log(&format!("telling the phone about the storage change: {e}"));
            }
        }
        Ok(Value::Null)
    }

    /// The storage service as read last, or read now.
    async fn storage_now(&self, m: &Mgr) -> R<storage::Snapshot> {
        let have = self.st.borrow().storage.clone();
        match have {
            Some(s) => Ok(s),
            None => {
                let snap = storage::load(m).await?;
                self.apply_storage(snap.clone());
                Ok(snap)
            }
        }
    }

    async fn privacy(&self) -> R<Value> {
        use storage::setting::*;
        let m = self.ready().await?;
        let snap = self.storage_now(&m).await?;
        let get = |n: u32| snap.setting(n).ok_or_else(|| tr!("The phone keeps no Signal storage for this account yet: open Signal on the phone once.").to_string());
        let on_off = |key: &str, label: &str, n: u32| -> R<Value> {
            Ok(json!({"key": key, "label": label, "value": if get(n)? != 0 { "on" } else { "off" },
                "options": [{"value": "on", "label": tr!("On")}, {"value": "off", "label": tr!("Off")}]}))
        };
        let who = |key: &str, label: &str, everybody: bool| json!({"key": key, "label": label, "value": if everybody { "everybody" } else { "nobody" },
            "options": [{"value": "everybody", "label": tr!("Everybody")}, {"value": "nobody", "label": tr!("Nobody")}]});
        Ok(json!([
            on_off("read_receipts", tr!("Read receipts"), READ_RECEIPTS)?,
            on_off("typing", tr!("Typing indicators"), TYPING_INDICATORS)?,
            on_off("link_previews", tr!("Link previews"), LINK_PREVIEWS)?,
            on_off("sealed_sender", tr!("Show sealed sender indicators"), SEALED_SENDER_INDICATORS)?,
            who("phone", tr!("Who sees my phone number"), get(PHONE_NUMBER_SHARING)? == 1),
            who("find_by_phone", tr!("Find me by my number"), get(UNLISTED_PHONE_NUMBER)? == 0),
        ]))
    }

    async fn privacy_set(&self, key: &str, level: &str) -> R<Value> {
        use storage::setting::*;
        let on = matches!(level, "on" | "everybody");
        let (num, value) = match key {
            "read_receipts" => (READ_RECEIPTS, on as u64),
            "typing" => (TYPING_INDICATORS, on as u64),
            "link_previews" => (LINK_PREVIEWS, on as u64),
            "sealed_sender" => (SEALED_SENDER_INDICATORS, on as u64),
            "phone" => (PHONE_NUMBER_SHARING, if on { 1 } else { 2 }),
            "find_by_phone" => (UNLISTED_PHONE_NUMBER, (!on) as u64),
            _ => return Err(format!("Signal: no privacy setting {key}")),
        };
        let mut m = self.ready().await?;
        let snap = self.storage_now(&m).await?;
        // as Signal's own apps: whoever sees your number can find you by it
        if key == "find_by_phone" && !on && snap.setting(PHONE_NUMBER_SHARING) == Some(1) {
            return Err(tr!("Set who sees your phone number to Nobody first.").to_string());
        }
        let me = self.me_uuid().ok_or("Signal: not linked yet")?;
        self.store_change(Who::Person(me), Flag::Setting(num, value)).await?;
        if key == "phone" && on && snap.setting(UNLISTED_PHONE_NUMBER) == Some(1) {
            self.store_change(Who::Person(me), Flag::Setting(UNLISTED_PHONE_NUMBER, 0)).await?;
        }
        // what this program does by itself follows at once
        let done = match key {
            "read_receipts" => m.set_read_receipts(on).await,
            "typing" => m.set_typing_indicators(on).await,
            "link_previews" => m.set_link_previews(on).await,
            "sealed_sender" => m.set_unidentified_delivery_indicators(on).await,
            _ => Ok(()),
        };
        if let Err(e) = done {
            self.log(&format!("privacy setting {key} here: {e}"));
        }
        Ok(Value::Null)
    }

    fn load_flags(&self) {
        let path = self.st.borrow().data.join("flags.json");
        let Some(v) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return };
        let flags = v.as_object().into_iter().flatten().map(|(id, f)| (id.clone(), Flags { archived: f["archived"].as_bool().unwrap_or(false), muted_until: f["muted_until"].as_u64().unwrap_or(0), pinned: f["pinned"].as_bool().unwrap_or(false) })).collect();
        self.st.borrow_mut().flags = flags;
    }

    fn save_flags(&self) {
        let (path, v) = {
            let st = self.st.borrow();
            let v: serde_json::Map<String, Value> = st.flags.iter().filter(|(_, f)| **f != Flags::default()).map(|(id, f)| (id.clone(), json!({"archived": f.archived, "muted_until": f.muted_until, "pinned": f.pinned}))).collect();
            (st.data.join("flags.json"), v)
        };
        if let Err(e) = std::fs::write(&path, Value::Object(v).to_string()) {
            self.log(&format!("{}: {e}", path.display()));
        }
    }

    // ------------------------------------------------------------ stickers

    fn stickers_dir(&self) -> PathBuf {
        self.st.borrow().data.join("stickers")
    }

    /// The packs seen in chats, read from stickers/seen.json the first time.
    fn seen_packs(&self) -> Vec<(Vec<u8>, Vec<u8>)> {
        if self.st.borrow().seen_packs.is_empty() {
            let path = self.stickers_dir().join("seen.json");
            let list: Vec<(Vec<u8>, Vec<u8>)> = std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Vec<(String, String)>>(&b).ok())
                .into_iter()
                .flatten()
                .filter_map(|(i, k)| Some((unhex(&i)?, unhex(&k)?)))
                .collect();
            self.st.borrow_mut().seen_packs = list;
        }
        self.st.borrow().seen_packs.clone()
    }

    /// A sticker's pack, to the front of the seen ones (at most 30 kept).
    fn saw_pack(&self, id: &[u8], key: &[u8]) {
        let mut list = self.seen_packs();
        if list.first().is_some_and(|(i, _)| i == id) {
            return;
        }
        list.retain(|(i, _)| i != id);
        list.insert(0, (id.to_vec(), key.to_vec()));
        list.truncate(30);
        let saved: Vec<(String, String)> = list.iter().map(|(i, k)| (hex(i), hex(k))).collect();
        self.st.borrow_mut().seen_packs = list;
        let dir = self.stickers_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("seen.json"), json!(saved).to_string());
    }

    /// A pack's title and stickers (id, emoji, mime type): installed, kept from before, or
    /// fetched from Signal (and kept in stickers/<pack>/manifest.json).
    async fn pack_manifest(&self, m: &Mgr, id: &[u8], key: &[u8]) -> R<Value> {
        let dir = self.stickers_dir().join(hex(id));
        let path = dir.join("manifest.json");
        if let Some(v) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
            return Ok(v);
        }
        let manifest = match m.store().sticker_pack(id).await.ok().flatten() {
            Some(p) => p.manifest,
            None => m.sticker_pack_manifest(id, key).await.map_err(|e| format!("Signal: {e}"))?,
        };
        let stickers: Vec<Value> = manifest.stickers.iter().map(|x| json!({"id": x.id, "emoji": x.emoji, "mime": x.content_type})).collect();
        let v = json!({"title": manifest.title, "cover": manifest.cover.as_ref().map(|c| c.id), "stickers": stickers});
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&path, v.to_string());
        Ok(v)
    }

    /// One sticker's picture on disk (stickers/<pack>/<id>.<ext>), fetched once.
    async fn sticker_file(&self, m: &Mgr, id: &[u8], key: &[u8], sticker: u32, mime: &str) -> R<PathBuf> {
        let ext = if mime == "image/png" || mime == "image/apng" { "png" } else { "webp" };
        let path = self.stickers_dir().join(hex(id)).join(format!("{sticker}.{ext}"));
        if path.is_file() {
            return Ok(path);
        }
        let installed = m.store().sticker_pack(id).await.ok().flatten().and_then(|p| p.manifest.stickers.into_iter().find(|x| x.id == sticker).and_then(|x| x.bytes));
        let bytes = match installed {
            Some(b) => b,
            None => m.download_sticker(id, key, sticker).await.map_err(|e| format!("Signal: {e}"))?,
        };
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
        std::fs::write(&path, bytes).map_err(err)?;
        Ok(path)
    }

    /// Installed packs first, then the ones seen in chats.
    async fn sticker_sets(&self) -> R<Value> {
        let m = self.ready().await?;
        let mut packs: Vec<(Vec<u8>, Vec<u8>)> = vec![];
        if let Ok(list) = m.store().sticker_packs().await {
            packs.extend(list.flatten().map(|p| (p.id, p.key)));
        }
        for p in self.seen_packs() {
            if !packs.iter().any(|(i, _)| *i == p.0) {
                packs.push(p);
            }
        }
        let mut out = vec![];
        for (id, key) in packs {
            let Ok(v) = self.pack_manifest(&m, &id, &key).await else { continue };
            let cover = v["cover"].as_u64().or_else(|| v["stickers"][0]["id"].as_u64()).map(|c| c as u32);
            let mime = v["stickers"].as_array().into_iter().flatten().find(|x| x["id"].as_u64().map(|i| i as u32) == cover).and_then(|x| x["mime"].as_str()).unwrap_or("");
            let thumb = match cover {
                Some(c) => self.sticker_file(&m, &id, &key, c, mime).await.ok().map(|p| p.to_string_lossy().to_string()),
                None => None,
            };
            out.push(json!({"id": format!("{}:{}", hex(&id), hex(&key)), "title": v["title"], "thumb": thumb}));
        }
        Ok(json!(out))
    }

    /// A pack's stickers, their pictures fetched a few at a time.
    async fn sticker_set(&self, set: &str) -> R<Value> {
        let (id, key) = set.split_once(':').and_then(|(i, k)| Some((unhex(i)?, unhex(k)?))).ok_or("Signal: which stickers?")?;
        let m = self.ready().await?;
        let v = self.pack_manifest(&m, &id, &key).await?;
        let list: Vec<(u32, String, String)> = v["stickers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| Some((x["id"].as_u64()? as u32, x["emoji"].as_str().unwrap_or("").to_string(), x["mime"].as_str().unwrap_or("").to_string())))
            .collect();
        let (m, id_ref, key_ref) = (&m, &id, &key);
        let paths: Vec<Option<PathBuf>> = futures::stream::iter(list.iter().map(|(sid, _, mime)| async move { self.sticker_file(m, id_ref, key_ref, *sid, mime).await.ok() }))
            .buffered(6)
            .collect()
            .await;
        let out: Vec<Value> = list
            .iter()
            .zip(paths)
            .map(|((sid, emoji, _), path)| json!({"file": format!("{set}:{sid}"), "emoji": emoji, "width": 0, "height": 0, "path": path.map(|p| p.to_string_lossy().to_string())}))
            .collect();
        Ok(json!(out))
    }

    /// A sticker, sent: its picture goes along as the sticker's attachment, as Signal's apps send it.
    async fn send_sticker(&self, chat: &str, file: &str) -> R<Value> {
        let mut parts = file.split(':');
        let (Some(id), Some(key), Some(sid)) = (parts.next().and_then(unhex), parts.next().and_then(unhex), parts.next().and_then(|s| s.parse::<u32>().ok())) else {
            return Err("Signal: which sticker?".into());
        };
        let thread = self.thread_of(chat)?;
        let mut m = self.ready().await?;
        let v = self.pack_manifest(&m, &id, &key).await?;
        let entry = v["stickers"].as_array().into_iter().flatten().find(|x| x["id"].as_u64() == Some(sid as u64)).cloned().unwrap_or(Value::Null);
        let mime = entry["mime"].as_str().filter(|t| !t.is_empty()).unwrap_or("image/webp").to_string();
        let path = self.sticker_file(&m, &id, &key, sid, &mime).await?;
        let bytes = tokio::fs::read(&path).await.map_err(err)?;
        let spec = AttachmentSpec { content_type: mime, length: bytes.len(), width: Some(512), height: Some(512), ..Default::default() };
        let uploaded = m.upload_attachments(vec![(spec, bytes)]).await.map_err(|e| format!("Signal: {e}"))?;
        let pointer = uploaded.into_iter().next().ok_or("Signal: the sticker didn't upload")?.map_err(|e| format!("Signal: {e}"))?;
        let ts = now_ms();
        // a copy where downloads go, so that the message shows it without fetching it back
        let _ = tokio::fs::copy(&path, self.media_path(&file_id(&pointer, ts, 0), &ext_for(&pointer))).await;
        let mut dm = self.data_message(&m, &thread, ts).await;
        dm.sticker = Some(data_message::Sticker { pack_id: Some(id), pack_key: Some(key), sticker_id: Some(sid), data: Some(pointer), emoji: entry["emoji"].as_str().map(String::from) });
        self.deliver(&mut m, &thread, ContentBody::DataMessage(dm.clone()), ts).await?;
        let me = self.st.borrow().me.map(|a| a.service_id_string()).unwrap_or_default();
        let msg = self.message_json(chat, &dm, ts, &me, true);
        self.event("message", json!({"message": msg}));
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
    fn mentions_go_out_as_ranges() {
        let members = vec![("a-1".to_string(), "Ann Smith".to_string()), ("b-2".to_string(), "Ann".to_string())];
        // "**hi** @Ann Smith and @ann!" with "hi" in bold and "and" in italics
        let ents = vec![
            Entity { offset: 0, length: 2, kind: "bold".into(), url: None },
            Entity { offset: 14, length: 3, kind: "italic".into(), url: None },
        ];
        let (body, ents, ranges) = mentions_out("hi @Ann Smith and @ann!", &ents, &members);
        assert_eq!(body, "hi \u{FFFC} and \u{FFFC}!");
        let who: Vec<_> = ranges.iter().map(|r| (r.start(), match &r.associated_value { Some(body_range::AssociatedValue::MentionAci(a)) => a.clone(), _ => String::new() })).collect();
        assert_eq!(who, vec![(3, "a-1".to_string()), (9, "b-2".to_string())]);
        let moved: Vec<_> = ents.iter().map(|e| (e.offset, e.length)).collect();
        assert_eq!(moved, vec![(0, 2), (5, 3)]);
        // an e-mail address is no mention
        let (body, _, ranges) = mentions_out("mail ann@ann.org", &[], &members);
        assert_eq!((body.as_str(), ranges.len()), ("mail ann@ann.org", 0));
    }

    #[test]
    fn the_latest_pin_counts() {
        let mut st = State::default();
        assert!(st.pin("c", 1, Pin { at: 10, on: true, until: None }));
        assert!(st.pin("c", 1, Pin { at: 20, on: false, until: None }));
        // an older pin read later (an older page of history) changes nothing
        assert!(!st.pin("c", 1, Pin { at: 10, on: true, until: None }));
        assert!(!st.is_pinned("c", 1, 30));
        st.pin("c", 2, Pin { at: 30, on: true, until: Some(100) });
        st.pin("c", 3, Pin { at: 40, on: true, until: None });
        assert_eq!(st.pinned("c", 50), vec![3, 2]);
        assert_eq!(st.pinned("c", 200), vec![3]);
    }

    #[test]
    fn group_ids_hide_the_master_key() {
        let key = [7u8; 32];
        let id = group_chat(&key);
        assert!(id.starts_with('g') && id.len() == 65);
        assert!(!id.contains(&hex(&key)));
    }
}
