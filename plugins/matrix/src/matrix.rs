//! Matrix, a plugin program of MultiZilla's own (plugins/matrix): the JSON protocol of
//! docs/plugins/README.md over stdin and stdout. It speaks Matrix's client-server API directly
//! with reqwest, not with matrix-sdk and its database.
//!
//! Logging in: your Matrix ID and password in Preferences › Networks & accounts › Matrix. MultiZilla
//! logs in once and keeps the session (an access token, not the password) in
//! plugin-data/matrix/session.json; the homeserver comes from your Matrix ID
//! (.well-known) unless you fill one in.
//!
//! Rooms are chats ("matrix:!room:server"); direct chats (m.direct) are private chats.
//! Messages, edits, deletions, reactions (shown, sent and taken back), typing, files and voice
//! messages both ways, roles (power levels), pinned messages, and kick, ban, op, topic and
//! name of a room. Not (yet): end-to-end encryption, so an encrypted room shows that a
//! message came, not what it says.

use crate::format::{self, Entity};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

type R<T> = Result<T, String>;

#[derive(Default, Clone)]
struct Room {
    name: Option<String>,
    alias: Option<String>,
    topic: Option<String>,
    heroes: Vec<String>,
    /// user id -> display name
    members: HashMap<String, String>,
    joined: Option<i64>,
    encrypted: bool,
    /// where "load older" goes on
    older: Option<String>,
    /// the newest event seen: to mark the room read without opening it
    last_event: Option<String>,
    /// m.room.power_levels: user id -> level, and the level of everyone else
    power: HashMap<String, i64>,
    users_default: i64,
    /// m.room.pinned_events, oldest first
    pinned: Vec<String>,
    /// who is typing now (m.typing), ourselves left out
    typing: Vec<String>,
    /// tagged m.favourite (Element's favourites): pinned in MultiZilla's list
    favourite: bool,
    /// a space (m.room.create type m.space): not a chat, but a folder of the rooms in it
    space: bool,
    /// a space's rooms (m.space.child)
    children: Vec<String>,
}

#[derive(Default)]
struct State {
    hs: String,
    token: String,
    me: String,
    my_name: String,
    rooms: HashMap<String, Room>,
    direct: HashSet<String>,
    /// direct room -> the person it is with (m.direct)
    direct_user: HashMap<String, String>,
    /// user id -> online (m.presence)
    online: HashMap<String, bool>,
    invites: HashSet<String>,
    generation: u64,
    txn: u64,
    data: PathBuf,
    /// mxc address -> (file name, mime type), for the extension of the downloaded file
    media: HashMap<String, (String, String)>,
    /// pictures being downloaded by themselves
    fetching: HashSet<String>,
    /// rooms that don't notify (push rules), and until when a mute set here lasts (unix
    /// seconds; Matrix itself has no end to a mute, so the plugin unmutes then)
    muted: HashSet<String>,
    mute_until: HashMap<String, i64>,
    /// the login window (single sign-on) was closed before the login came back
    login_closed: bool,
    /// reaction event id -> (room, the message it is on, emoji, sender): to take ours back,
    /// and to count one down when it is redacted
    reactions: HashMap<String, (String, String, String, String)>,
    /// the homeserver's largest upload (bytes), once asked
    upload_max: Option<i64>,
    /// poll start event id -> (room, the start event): shown again when votes come in
    polls: HashMap<String, (String, Value)>,
    /// poll start event id -> the votes it has, and whether it ended
    tallies: HashMap<String, crate::polls::Tally>,
    /// event id -> the thread it is in (its root; a root names itself): a reply to one of
    /// these stays in that thread
    threads: HashMap<String, String>,
}

/// The thread an event is in (m.thread), by its root.
fn thread_of(ev: &Value) -> Option<String> {
    let rel = &ev["content"]["m.relates_to"];
    (rel["rel_type"] == "m.thread").then(|| rel["event_id"].as_str().map(String::from)).flatten()
}

pub struct Matrix {
    out: mpsc::UnboundedSender<String>,
    http: reqwest::Client,
    st: Mutex<State>,
    /// itself, for downloads that message() starts
    this: std::sync::Weak<Matrix>,
}

/// pictures up to this size are downloaded by themselves, to show in the chat
const AUTO_DOWNLOAD: i64 = 10 * 1024 * 1024;

/// a mute this long or longer has no end ("Mute forever" asks for 366 days)
const MUTE_FOREVER: i64 = 366 * 86400;

/// Whether a push rule's actions leave a room quiet: no "notify" in them (`[]`, or the old
/// `["dont_notify"]`).
fn quiet(rule: &Value) -> bool {
    rule["enabled"].as_bool() != Some(false)
        && rule["actions"].as_array().is_some_and(|a| !a.iter().any(|x| x == "notify" || x.get("set_tweak").is_some()))
}

/// The rooms the push rules keep quiet: a room rule (Element's "Mentions & keywords", which
/// MultiZilla sets) or an override rule for just that room (Element's "Mute").
fn muted_rooms(rules: &Value) -> HashSet<String> {
    let g = &rules["global"];
    let rooms = g["room"].as_array().into_iter().flatten().filter(|r| quiet(r)).filter_map(|r| r["rule_id"].as_str());
    let overrides = g["override"].as_array().into_iter().flatten().filter(|r| quiet(r)).filter_map(|r| match r["conditions"].as_array()?.as_slice() {
        [c] if c["kind"] == "event_match" && c["key"] == "room_id" => c["pattern"].as_str(),
        _ => None,
    });
    rooms.chain(overrides).filter(|id| id.starts_with('!')).map(String::from).collect()
}

pub fn spawn(out: mpsc::UnboundedSender<String>) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(90))
        .user_agent(concat!("MultiZilla/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_default();
    let mx = Arc::new_cyclic(|this| Matrix { out, http, st: Mutex::new(State::default()), this: this.clone() });
    tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            let Ok(q) = serde_json::from_str::<Value>(&line) else { continue };
            let method = q.get("method").and_then(Value::as_str).unwrap_or("").to_string();
            if method == "stop" {
                break;
            }
            let params = q.get("params").cloned().unwrap_or(Value::Null);
            // answers may take a moment (the network): one task each, so sync events keep flowing
            let mx = mx.clone();
            tokio::spawn(async move {
                let r = mx.handle(&method, &params).await;
                if let Some(n) = q.get("id") {
                    let answer = match r {
                        Ok(v) => json!({"id": n, "result": v}),
                        Err(e) => json!({"id": n, "error": e}),
                    };
                    let _ = mx.out.send(answer.to_string());
                }
            });
        }
        mx.st.lock().unwrap().generation += 1;
    });
    tx
}

/// "mxc://matrix.org/AbC" -> ("matrix.org", "AbC")
fn mxc_parts(mxc: &str) -> Option<(&str, &str)> {
    let (server, id) = mxc.strip_prefix("mxc://")?.split_once('/')?;
    (!server.is_empty() && !id.is_empty() && !id.contains('/')).then_some((server, id))
}

/// The extension a downloaded file gets: from its name, else from its type.
fn ext_for(name: &str, mime: &str) -> String {
    if let Some((_, e)) = name.rsplit_once('.') {
        if (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()) {
            return e.to_ascii_lowercase();
        }
    }
    let e = match mime.split(';').next().unwrap_or("").trim() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "audio/ogg" => "ogg",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "application/pdf" => "pdf",
        _ => "bin",
    };
    e.to_string()
}

/// A message's file in MultiZilla's shape: kind, name, size, sizes, type, and `file` (the mxc
/// address) to download it with. None: no (unencrypted) file in it.
fn media_json(msgtype: &str, c: &Value) -> Option<Value> {
    let url = c["url"].as_str().filter(|u| mxc_parts(u).is_some())?;
    let info = &c["info"];
    let mime = info["mimetype"].as_str().unwrap_or("");
    let kind = match msgtype {
        "m.image" => "photo",
        "m.sticker" => "sticker",
        "m.video" => "video",
        "m.audio" if c.get("org.matrix.msc3245.voice").is_some() => "voice",
        "m.audio" => "audio",
        _ => "file",
    };
    let name = c["filename"].as_str().or(c["body"].as_str()).unwrap_or("");
    let mut md = json!({
        "kind": kind, "name": name, "file": url, "mime": mime,
        "size": info["size"].as_i64().unwrap_or(0),
        "width": info["w"].as_i64().unwrap_or(0),
        "height": info["h"].as_i64().unwrap_or(0),
        "duration": info["duration"].as_i64().unwrap_or(0) / 1000,
    });
    if let Some(t) = info["thumbnail_url"].as_str().filter(|u| mxc_parts(u).is_some()) {
        md["thumb"] = json!(t);
    }
    Some(md)
}

/// A pack's images meant as stickers (MSC2545: an image's own "usage", else the pack's; none
/// at all means both stickers and emoji), with their shortcodes.
fn pack_stickers(p: &Value) -> Vec<(String, Value)> {
    let usage = |u: &Value| u.as_array().map(|l| l.iter().any(|x| x == "sticker"));
    let pack_usage = usage(&p["pack"]["usage"]);
    p["images"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, img)| img["url"].as_str().is_some_and(|u| mxc_parts(u).is_some()))
        .filter(|(_, img)| usage(&img["usage"]).or(pack_usage).unwrap_or(true))
        .map(|(code, img)| (code.clone(), img.clone()))
        .collect()
}

/// Reactions as MultiZilla counts them: [{"emoji", "count", "mine"}], in the order first seen.
fn count_reactions<'a>(list: impl Iterator<Item = (&'a str, bool)>) -> Vec<Value> {
    let mut out: Vec<(String, i64, bool)> = Vec::new();
    for (emoji, mine) in list {
        match out.iter_mut().find(|x| x.0 == emoji) {
            Some(x) => {
                x.1 += 1;
                x.2 |= mine;
            }
            None => out.push((emoji.to_string(), 1, mine)),
        }
    }
    out.into_iter().map(|(emoji, count, mine)| json!({"emoji": emoji, "count": count, "mine": mine})).collect()
}

/// Whether a file message has a caption: then `body` is the caption and `filename` the name.
fn has_caption(c: &Value) -> bool {
    c["filename"].as_str().is_some_and(|f| Some(f) != c["body"].as_str())
}

/// How many pages of history one open_chat or load_older fetches at most, and how many
/// messages are enough to stop.
const HISTORY_PAGES: usize = 5;
const HISTORY_ENOUGH: usize = 20;

/// The room events filter for history: only what `message()` shows (and edits, which it
/// skips) and the reactions on it, with the members who sent them.
fn history_filter() -> Value {
    let mut types = vec!["m.room.message", "m.sticker", "m.room.encrypted", "m.reaction"];
    types.extend(crate::polls::TYPES);
    json!({"types": types, "lazy_load_members": true})
}

/// A reaction event: (the message it is on, emoji).
fn reaction_of(ev: &Value) -> Option<(String, String)> {
    let rel = &ev["content"]["m.relates_to"];
    (ev["type"] == "m.reaction" && rel["rel_type"] == "m.annotation").then_some(())?;
    Some((rel["event_id"].as_str()?.to_string(), rel["key"].as_str()?.to_string()))
}

/// "geo:51.05,3.72;u=35" -> (51.05, 3.72)
fn geo(uri: &str) -> Option<(f64, f64)> {
    let (lat, rest) = uri.strip_prefix("geo:")?.split_once(',')?;
    let lon = rest.split([';', ',', '?']).next()?;
    Some((lat.trim().parse().ok()?, lon.trim().parse().ok()?))
}

/// The type of a file to send, from its name.
fn mime_of(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("mp4" | "m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("mkv") => "video/x-matroska",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("wav") => "audio/wav",
        Some("flac") => "audio/flac",
        Some("pdf") => "application/pdf",
        Some("txt" | "log") => "text/plain",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Width and height of a PNG, GIF or JPEG, from its first bytes (for m.image's info).
fn image_size(b: &[u8]) -> Option<(u32, u32)> {
    let be16 = |i: usize| Some(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as u32);
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        let be32 = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
        return Some((be32(16)?, be32(20)?));
    }
    if b.starts_with(b"GIF8") {
        let le16 = |i: usize| Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as u32);
        return Some((le16(6)?, le16(8)?));
    }
    if b.starts_with(&[0xff, 0xd8]) {
        // the segments up to a start of frame (SOF0–SOF15 but DHT, JPG and DAC)
        let mut i = 2;
        while i + 9 < b.len() {
            if b[i] != 0xff {
                return None;
            }
            let marker = b[i + 1];
            if (0xc0..=0xcf).contains(&marker) && ![0xc4, 0xc8, 0xcc].contains(&marker) {
                return Some((be16(i + 7)?, be16(i + 5)?));
            }
            i += 2 + be16(i + 2)? as usize;
        }
    }
    None
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// What the user typed, as plain text with formatting (plugins.rs adds `plain` and
/// `entities`; without them, the text as it is).
fn typed(p: &Value) -> (String, Vec<Entity>) {
    match p["plain"].as_str() {
        Some(plain) => (plain.to_string(), format::entities_from_json(&p["entities"])),
        None => (p["text"].as_str().unwrap_or("").to_string(), vec![]),
    }
}

/// Adds Matrix's formatted body to a message's content, when the text has formatting.
fn with_html(content: &mut Value, text: &str, ents: &[Entity]) {
    if let Some(html) = format::matrix_html(text, ents) {
        content["format"] = json!("org.matrix.custom.html");
        content["formatted_body"] = json!(html);
    }
}

/// "@ann:matrix.org" -> "ann"
fn localpart(user: &str) -> String {
    user.trim_start_matches('@').split(':').next().unwrap_or(user).to_string()
}

/// The text of a reply without the quoted message Matrix puts in front ("> <@a:b> …").
fn strip_reply_fallback(body: &str) -> String {
    if !body.starts_with("> ") {
        return body.to_string();
    }
    let mut lines = body.lines().skip_while(|l| l.starts_with('>'));
    match lines.next() {
        Some("") | None => lines.collect::<Vec<_>>().join("\n"),
        Some(first) => std::iter::once(first).chain(lines).collect::<Vec<_>>().join("\n"),
    }
}

/// A room as a chat for MultiZilla: what the room's state and the push rules say.
fn room_chat(st: &State, id: &str, rm: &Room, direct: bool) -> Value {
    let online = st.direct_user.get(id).and_then(|u| st.online.get(u)).copied().unwrap_or(false);
    let mut chat = json!({"id": id, "title": rm.title(id), "kind": if direct { "private" } else { "group" }, "muted": st.muted.contains(id), "pinned": rm.favourite, "online": online});
    if let Some(a) = &rm.alias {
        chat["username"] = json!(a);
    }
    // the person of a direct chat: for a new room's people (Chat › New group)
    if let Some(u) = st.direct_user.get(id).filter(|_| direct) {
        chat["user_id"] = json!(u);
    }
    // a room in a space: in that space's folder (the first space, by name, when in several)
    if let Some(space) = space_of(st, id) {
        chat["server"] = json!(space);
    }
    chat
}

/// The name of the space a room is in, if any.
fn space_of(st: &State, id: &str) -> Option<String> {
    let mut names: Vec<String> = st.rooms.iter().filter(|(_, r)| r.space && r.children.iter().any(|c| c == id)).map(|(sid, r)| r.title(sid)).collect();
    names.sort();
    names.into_iter().next()
}

/// Whether a room of a sync is a space, by its creation event.
fn is_space(room: &Value) -> bool {
    room["state"]["events"].as_array().into_iter().flatten().chain(room["timeline"]["events"].as_array().into_iter().flatten()).any(|e| e["type"] == "m.room.create" && e["content"]["type"] == "m.space")
}

impl Room {
    fn title(&self, id: &str) -> String {
        if let Some(n) = self.name.as_ref().filter(|n| !n.is_empty()) {
            return n.clone();
        }
        if let Some(a) = self.alias.as_ref().filter(|a| !a.is_empty()) {
            return a.clone();
        }
        if !self.heroes.is_empty() {
            return self.heroes.iter().map(|h| self.name_of(h)).collect::<Vec<_>>().join(", ");
        }
        id.to_string()
    }

    /// A member's role in MultiZilla's words: power level 100 owner, 50 admin.
    fn role_of(&self, user: &str) -> &'static str {
        match self.power.get(user).copied().unwrap_or(self.users_default) {
            l if l >= 100 => "owner",
            l if l >= 50 => "admin",
            _ => "member",
        }
    }

    fn name_of(&self, user: &str) -> String {
        self.members.get(user).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| localpart(user))
    }

    /// A state event (from the state block or the timeline).
    fn apply(&mut self, ev: &Value) {
        let c = &ev["content"];
        match ev["type"].as_str().unwrap_or("") {
            "m.room.name" => self.name = c["name"].as_str().map(String::from),
            "m.room.canonical_alias" => self.alias = c["alias"].as_str().map(String::from),
            "m.room.topic" => self.topic = c["topic"].as_str().map(String::from),
            "m.room.encryption" => self.encrypted = true,
            "m.room.create" => self.space = c["type"] == "m.space",
            "m.space.child" => {
                if let Some(child) = ev["state_key"].as_str() {
                    self.children.retain(|x| x != child);
                    // a child without "via" has been taken out of the space
                    if c["via"].as_array().is_some_and(|v| !v.is_empty()) {
                        self.children.push(child.to_string());
                    }
                }
            }
            "m.room.power_levels" => {
                self.power = c["users"].as_object().map(|u| u.iter().filter_map(|(k, v)| Some((k.clone(), v.as_i64()?))).collect()).unwrap_or_default();
                self.users_default = c["users_default"].as_i64().unwrap_or(0);
            }
            "m.room.pinned_events" => {
                self.pinned = c["pinned"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
            }
            "m.room.member" => {
                if let Some(user) = ev["state_key"].as_str() {
                    match c["membership"].as_str() {
                        Some("join") | Some("invite") => {
                            self.members.insert(user.to_string(), c["displayname"].as_str().unwrap_or("").to_string());
                        }
                        _ => {
                            self.members.remove(user);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl Matrix {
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

    fn current(&self, generation: u64) -> bool {
        self.st.lock().unwrap().generation == generation
    }

    /// The homeserver's address with these path segments (each one escaped).
    fn url(&self, segments: &[&str]) -> R<reqwest::Url> {
        let hs = self.st.lock().unwrap().hs.clone();
        let mut u = reqwest::Url::parse(&hs).map_err(|e| format!("{hs}: {e}"))?;
        u.path_segments_mut().map_err(|_| format!("{hs}: not a web address"))?.pop_if_empty().extend(segments);
        Ok(u)
    }

    fn token(&self) -> String {
        self.st.lock().unwrap().token.clone()
    }

    /// A call to the API: its JSON, or the server's error text.
    async fn api(&self, method: reqwest::Method, segments: &[&str], query: &[(&str, String)], body: Option<Value>) -> R<Value> {
        let mut req = self.http.request(method, self.url(segments)?).query(query);
        let token = self.token();
        if !token.is_empty() {
            req = req.bearer_auth(token);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.map_err(|e| e.to_string())?;
        let code = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        if code.is_success() {
            Ok(v)
        } else {
            let err = v["errcode"].as_str().unwrap_or("");
            let text = v["error"].as_str().map(String::from).unwrap_or_else(|| code.to_string());
            Err(if err.is_empty() { text } else { format!("{text} ({err})") })
        }
    }

    /// A call to the API that wants to see the answer of a refusal too (user-interactive
    /// authentication answers 401 with what it needs).
    async fn api_full(&self, method: reqwest::Method, segments: &[&str], body: Value) -> R<(u16, Value)> {
        let resp = self.http.request(method, self.url(segments)?).bearer_auth(self.token()).json(&body).send().await.map_err(|e| e.to_string())?;
        let code = resp.status().as_u16();
        Ok((code, resp.json().await.unwrap_or(Value::Null)))
    }

    /// Logs out another device. When the homeserver wants you to confirm it's you
    /// (user-interactive authentication), its own page for that opens in a window
    /// (the spec's fallback: password or single sign-on); the device is logged out once
    /// that is done. A homeserver with its own account page (MAS, OIDC) does it there.
    async fn end_session(&self, device: &str) -> R<Value> {
        let path = ["_matrix", "client", "v3", "delete_devices"];
        let ask = json!({"devices": [device]});
        let (code, r) = self.api_full(reqwest::Method::POST, &path, ask.clone()).await?;
        if code == 200 {
            return Ok(Value::Null);
        }
        let session = r["session"].as_str().unwrap_or("").to_string();
        let flows: Vec<Vec<String>> = r["flows"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| f["stages"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect())
            .collect();
        let stage = ["m.login.password", "m.login.sso"].into_iter().find(|s| flows.iter().any(|f| f.first().map(String::as_str) == Some(*s))).map(String::from).or_else(|| flows.first().and_then(|f| f.first().cloned()));
        let (true, false, Some(stage)) = (code == 401, session.is_empty(), stage) else {
            // no way to confirm it here: the homeserver's account page, if it has one
            let meta = self.api(reqwest::Method::GET, &["_matrix", "client", "v1", "auth_metadata"], &[], None).await.unwrap_or(Value::Null);
            if let Some(page) = meta["account_management_uri"].as_str().and_then(|u| reqwest::Url::parse(u).ok()) {
                let mut page = page;
                page.query_pairs_mut().append_pair("action", "org.matrix.session_end").append_pair("device_id", device);
                self.event("open_url", json!({"url": page.as_str()}));
                return Err(tr!("Your homeserver ends sessions on its own account page: it opened in your browser.").into());
            }
            return Err(r["error"].as_str().map(String::from).unwrap_or_else(|| format!("Matrix: {code}")));
        };
        let mut page = self.url(&["_matrix", "client", "v3", "auth", &stage, "fallback", "web"])?;
        page.query_pairs_mut().append_pair("session", &session);
        self.st.lock().unwrap().login_closed = false;
        self.event("login_open", json!({"url": page.as_str(), "title": tr!("Confirm it's you")}));
        let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
        let mut with_auth = ask;
        with_auth["auth"] = json!({"session": session});
        let r = loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let closed = self.st.lock().unwrap().login_closed;
            match self.api_full(reqwest::Method::POST, &path, with_auth.clone()).await {
                Ok((200, _)) => break Ok(Value::Null),
                // not confirmed yet
                Ok((401, _)) => {
                    if closed {
                        break Err(tr!("The window was closed before you confirmed it: the session stays.").into());
                    }
                    if tokio::time::Instant::now() >= deadline {
                        break Err(tr!("Not confirmed within 5 minutes: the session stays.").into());
                    }
                }
                Ok((_, r)) => break Err(r["error"].as_str().map(String::from).unwrap_or_else(|| tr!("The homeserver refused to log out that device.").into())),
                Err(e) => break Err(e),
            }
        };
        self.event("login_close", json!({}));
        r
    }

    fn next_txn(&self) -> String {
        let mut st = self.st.lock().unwrap();
        st.txn += 1;
        format!("mz{}-{}", now_ms(), st.txn)
    }

    // ------------------------------------------------------------ what MultiZilla asks

    async fn handle(self: &Arc<Self>, method: &str, p: &Value) -> R<Value> {
        let chat = p["chat"].as_str().unwrap_or("").to_string();
        let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
        match method {
            "start" => {
                let generation = {
                    let mut st = self.st.lock().unwrap();
                    st.generation += 1;
                    st.data = p["data_dir"].as_str().map(PathBuf::from).unwrap_or_default();
                    st.generation
                };
                let settings = p["settings"].clone();
                let me = self.clone();
                tokio::spawn(async move { me.run(settings, generation).await });
                Ok(Value::Null)
            }
            "send" => self.send(&chat, &typed(p), p["reply_to"].as_str()).await,
            "open_chat" => self.history(&chat, None).await,
            "load_older" => self.history(&chat, Some(s("before"))).await,
            "mark_read" => {
                // no ids: read up to the newest event (marking many rooms read at once)
                let given = p["ids"].as_array().and_then(|a| a.last()).and_then(Value::as_str).map(String::from);
                let last = given.or_else(|| self.st.lock().unwrap().rooms.get(&chat).and_then(|r| r.last_event.clone()));
                if let Some(last) = last {
                    let _ = self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "rooms", &chat, "receipt", "m.read", &last], &[], Some(json!({}))).await;
                }
                Ok(Value::Null)
            }
            "typing" => {
                let me = self.st.lock().unwrap().me.clone();
                let _ = self.api(reqwest::Method::PUT, &["_matrix", "client", "v3", "rooms", &chat, "typing", &me], &[], Some(json!({"typing": true, "timeout": 5000}))).await;
                Ok(Value::Null)
            }
            "close_chat" => Ok(Value::Null),
            "edit" => {
                let (text, ents) = typed(p);
                let mut new = json!({"msgtype": "m.text", "body": text});
                with_html(&mut new, &text, &ents);
                let mut content = json!({
                    "msgtype": "m.text", "body": format!("* {text}"),
                    "m.new_content": new,
                    "m.relates_to": {"rel_type": "m.replace", "event_id": s("id")},
                });
                with_html(&mut content, &format!("* {text}"), &format::shift(ents, 2));
                self.put_event(&chat, "m.room.message", content).await.map(|_| Value::Null)
            }
            "delete" => {
                for id in p["ids"].as_array().cloned().unwrap_or_default().iter().filter_map(Value::as_str) {
                    let txn = self.next_txn();
                    self.api(reqwest::Method::PUT, &["_matrix", "client", "v3", "rooms", &chat, "redact", id, &txn], &[], Some(json!({}))).await?;
                }
                Ok(Value::Null)
            }
            "react" if p["add"].as_bool() != Some(false) => {
                let content = json!({"m.relates_to": {"rel_type": "m.annotation", "event_id": s("id"), "key": s("emoji")}});
                self.put_event(&chat, "m.reaction", content).await.map(|_| Value::Null)
            }
            // taking a reaction back: redacting our reaction event
            "react" => {
                let ev = self.my_reaction(&chat, &s("id"), &s("emoji")).await?;
                let txn = self.next_txn();
                self.api(reqwest::Method::PUT, &["_matrix", "client", "v3", "rooms", &chat, "redact", &ev, &txn], &[], Some(json!({}))).await?;
                Ok(Value::Null)
            }
            "pin_message" => self.pin(&chat, &s("id"), p["pin"].as_bool().unwrap_or(true)).await.map(|_| Value::Null),
            "act" => self.act(p["op"].as_str().unwrap_or(""), p["chat"].as_str(), &p["args"]).await,
            "set_muted" => self.set_muted(&chat, p["seconds"].as_i64().unwrap_or(0)).await.map(|_| Value::Null),
            // pinning a chat: Element's favourites (the room tag m.favourite)
            "set_pinned" => {
                let me = self.st.lock().unwrap().me.clone();
                let path = ["_matrix", "client", "v3", "user", me.as_str(), "rooms", chat.as_str(), "tags", "m.favourite"];
                if p["pinned"].as_bool().unwrap_or(true) {
                    self.api(reqwest::Method::PUT, &path, &[], Some(json!({"order": 0.5}))).await?;
                } else {
                    self.api(reqwest::Method::DELETE, &path, &[], None).await?;
                }
                Ok(Value::Null)
            }
            "download" => self.fetch(&s("file")).await.map(|p| json!(p.to_string_lossy())),
            "login_closed" => {
                self.st.lock().unwrap().login_closed = true;
                Ok(Value::Null)
            }
            _ => Err(crate::actions::not_possible("Matrix", method)),
        }
    }

    /// Where a file of the homeserver is kept once downloaded.
    fn media_path(&self, mxc: &str, ext: &str) -> Option<PathBuf> {
        let (server, id) = mxc_parts(mxc)?;
        let safe = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).collect::<String>();
        Some(self.st.lock().unwrap().data.join("media").join(format!("{}_{}.{ext}", safe(server), safe(id))))
    }

    /// A file of a message that is downloaded already: its path. Remembers its name and type
    /// for the download.
    fn cached(&self, mxc: &str, name: &str, mime: &str) -> Option<PathBuf> {
        self.st.lock().unwrap().media.insert(mxc.to_string(), (name.to_string(), mime.to_string()));
        self.media_path(mxc, &ext_for(name, mime)).filter(|p| p.is_file())
    }

    /// Downloads a picture by itself (once), and says where it went when done.
    fn fetch_soon(&self, mxc: &str) {
        let Some(me) = self.this.upgrade() else { return };
        if !self.st.lock().unwrap().fetching.insert(mxc.to_string()) {
            return;
        }
        let mxc = mxc.to_string();
        tokio::spawn(async move {
            if let Err(e) = me.fetch(&mxc).await {
                me.event("log", json!({"text": format!("download {mxc}: {e}")}));
            }
            me.st.lock().unwrap().fetching.remove(&mxc);
        });
    }

    /// A file of the homeserver on disk (downloaded if needed); MultiZilla hears where.
    /// Media need the login since Matrix 1.11; older servers only have the old address.
    async fn fetch(&self, mxc: &str) -> R<PathBuf> {
        let (server, id) = mxc_parts(mxc).ok_or_else(|| format!("not a Matrix file: {mxc}"))?;
        let (name, mime) = self.st.lock().unwrap().media.get(mxc).cloned().unwrap_or_default();
        if let Some(p) = self.media_path(mxc, &ext_for(&name, &mime)).filter(|p| p.is_file()) {
            return Ok(p);
        }
        let get = |segments: &[&str]| -> R<reqwest::RequestBuilder> {
            let mut u = self.url(segments)?;
            u.query_pairs_mut().append_pair("allow_redirect", "true");
            Ok(self.http.get(u).bearer_auth(self.token()).timeout(Duration::from_secs(3600)))
        };
        let mut resp = get(&["_matrix", "client", "v1", "media", "download", server, id])?.send().await.map_err(|e| e.to_string())?;
        if matches!(resp.status().as_u16(), 400 | 404 | 405) {
            resp = get(&["_matrix", "media", "v3", "download", server, id])?.send().await.map_err(|e| e.to_string())?;
        }
        if !resp.status().is_success() {
            let code = resp.status();
            let v: Value = resp.json().await.unwrap_or(Value::Null);
            return Err(v["error"].as_str().map(String::from).unwrap_or_else(|| code.to_string()));
        }
        let mime = if mime.is_empty() {
            resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
        } else {
            mime
        };
        let path = self.media_path(mxc, &ext_for(&name, &mime)).ok_or("no data folder")?;
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        let dir = path.parent().ok_or("no data folder")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        // whole or not at all: a half file never counts as downloaded
        let part = path.with_extension(format!("part{}", self.next_txn()));
        std::fs::write(&part, &bytes).map_err(|e| format!("{}: {e}", part.display()))?;
        std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.event("file", json!({"file": mxc, "path": path.to_string_lossy()}));
        Ok(path)
    }

    /// A message's file as MultiZilla gets it: with its path when downloaded already; a
    /// picture (and a video's thumbnail) is downloaded by itself.
    fn media(&self, msgtype: &str, c: &Value) -> Option<Value> {
        let mut md = media_json(msgtype, c)?;
        let s = |k: &str| md[k].as_str().unwrap_or("").to_string();
        let (file, name, mime, kind) = (s("file"), s("name"), s("mime"), s("kind"));
        match self.cached(&file, &name, &mime) {
            Some(p) => md["path"] = json!(p.to_string_lossy()),
            None if (kind == "photo" || kind == "sticker") && md["size"].as_i64().unwrap_or(0) <= AUTO_DOWNLOAD => self.fetch_soon(&file),
            None => {}
        }
        if let Some(t) = md["thumb"].as_str().map(String::from) {
            let tmime = c["info"]["thumbnail_info"]["mimetype"].as_str().unwrap_or("image/jpeg");
            match self.cached(&t, "", tmime) {
                Some(p) => md["preview"] = json!(p.to_string_lossy()),
                None => self.fetch_soon(&t),
            }
        }
        Some(md)
    }

    async fn put_event(&self, room: &str, kind: &str, content: Value) -> R<String> {
        let txn = self.next_txn();
        let r = self.api(reqwest::Method::PUT, &["_matrix", "client", "v3", "rooms", room, "send", kind, &txn], &[], Some(content)).await?;
        Ok(r["event_id"].as_str().unwrap_or(&txn).to_string())
    }

    /// Our reaction with this emoji on this message: its event id (from what sync and history
    /// showed, else from the server's relations of the message).
    async fn my_reaction(&self, room: &str, target: &str, emoji: &str) -> R<String> {
        let me = self.st.lock().unwrap().me.clone();
        let known = self.st.lock().unwrap().reactions.iter().find(|(_, (r, t, k, who))| r == room && t == target && k == emoji && *who == me).map(|(id, _)| id.clone());
        if let Some(id) = known {
            return Ok(id);
        }
        let r = self
            .api(reqwest::Method::GET, &["_matrix", "client", "v1", "rooms", room, "relations", target, "m.annotation", "m.reaction"], &[("limit", "100".into())], None)
            .await?;
        let id = r["chunk"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|ev| ev["sender"] == me.as_str() && ev["content"]["m.relates_to"]["key"] == emoji)
            .and_then(|ev| ev["event_id"].as_str())
            .map(String::from)
            .ok_or_else(|| tr!("That reaction isn't yours to take back.").to_string())?;
        // so its redaction, coming back with sync, counts it down
        self.st.lock().unwrap().reactions.insert(id.clone(), (room.into(), target.into(), emoji.into(), me));
        Ok(id)
    }

    /// A room's files of one kind ("media", "files", "music", "voice", "links"), a few pages
    /// at a time, newest first; `next` goes on where the last answer stopped.
    async fn shared(&self, room: &str, kind: &str, next: &str) -> R<Value> {
        let filter = json!({"types": ["m.room.message"], "contains_url": kind != "links", "lazy_load_members": true}).to_string();
        let mut from = (!next.is_empty()).then(|| next.to_string());
        let mut found: Vec<Value> = Vec::new();
        let mut end = None;
        for _ in 0..HISTORY_PAGES {
            let mut q = vec![("dir", "b".to_string()), ("limit", "100".to_string()), ("filter", filter.clone())];
            if let Some(f) = &from {
                q.push(("from", f.clone()));
            }
            let r = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "rooms", room, "messages"], &q, None).await?;
            {
                let mut st = self.st.lock().unwrap();
                let rm = st.rooms.entry(room.to_string()).or_default();
                for ev in r["state"].as_array().into_iter().flatten() {
                    rm.apply(ev);
                }
            }
            let chunk = r["chunk"].as_array().cloned().unwrap_or_default();
            for ev in &chunk {
                let c = &ev["content"];
                let voice = c.get("org.matrix.msc3245.voice").is_some();
                let fits = match (kind, c["msgtype"].as_str().unwrap_or("")) {
                    ("media", "m.image" | "m.video") => true,
                    ("files", "m.file") => true,
                    ("music", "m.audio") => !voice,
                    ("voice", "m.audio") => voice,
                    ("links", "m.text" | "m.notice" | "m.emote") => c["body"].as_str().is_some_and(|b| b.contains("https://") || b.contains("http://")),
                    _ => false,
                };
                if fits {
                    found.extend(self.message(room, ev));
                }
            }
            end = r["end"].as_str().filter(|_| !chunk.is_empty()).map(String::from);
            from = end.clone();
            if end.is_none() || found.len() >= HISTORY_ENOUGH {
                break;
            }
        }
        Ok(json!({"messages": found, "next": end, "total": found.len()}))
    }

    /// The direct room with someone ("@ann:matrix.org", "@ann" or "ann" on your own server, or
    /// a member's name in `here`): the one in m.direct, or a new one (with m.direct updated, as
    /// Element does; only when `start`). Its chat id, after a chat event for it.
    async fn direct_room(&self, who: &str, here: Option<&str>, start: bool) -> R<Value> {
        let who = who.trim();
        if who.is_empty() {
            return Err(crate::actions::nobody_found(who));
        }
        let me = self.st.lock().unwrap().me.clone();
        let user = if who.starts_with('@') && who.contains(':') {
            who.to_string()
        } else if let Some(r) = here.filter(|_| !who.contains(':')) {
            match self.member(r, who, false).await {
                Ok(u) => u,
                Err(_) => format!("@{}:{}", who.trim_start_matches('@'), me.split_once(':').map(|x| x.1).unwrap_or("")),
            }
        } else {
            format!("@{}:{}", who.trim_start_matches('@').split(':').next().unwrap_or(who), who.split_once(':').map(|x| x.1).or(me.split_once(':').map(|x| x.1)).unwrap_or(""))
        };
        let known = self.st.lock().unwrap().direct_user.iter().find(|(_, u)| **u == user).map(|(r, _)| r.clone());
        if let Some(r) = known {
            return Ok(json!(r));
        }
        if !start {
            return Err(crate::actions::nobody_found(who));
        }
        // does the person exist at all? (a typo makes a room with nobody in it)
        self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "profile", &user], &[], None).await.map_err(|_| crate::actions::nobody_found(who))?;
        let r = self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "createRoom"], &[], Some(json!({"is_direct": true, "invite": [user], "preset": "trusted_private_chat"}))).await?;
        let room = r["room_id"].as_str().ok_or("createRoom: no room id")?.to_string();
        let path = ["_matrix", "client", "v3", "user", me.as_str(), "account_data", "m.direct"];
        let mut direct = self.api(reqwest::Method::GET, &path, &[], None).await.unwrap_or_else(|_| json!({}));
        if !direct.is_object() {
            direct = json!({});
        }
        let list = direct[&user].as_array().cloned().unwrap_or_default();
        direct[&user] = json!(list.into_iter().chain([json!(room)]).collect::<Vec<_>>());
        let _ = self.api(reqwest::Method::PUT, &path, &[], Some(direct)).await;
        let chat = {
            let mut st = self.st.lock().unwrap();
            st.direct.insert(room.clone());
            st.direct_user.insert(room.clone(), user.clone());
            let rm = st.rooms.entry(room.clone()).or_default();
            rm.heroes = vec![user.clone()];
            let rm = rm.clone();
            room_chat(&st, &room, &rm, true)
        };
        self.event("chat", json!({"chat": chat}));
        Ok(json!(room))
    }

    /// Pins or unpins a message (m.room.pinned_events, as Element does).
    async fn pin(&self, room: &str, id: &str, pin: bool) -> R<()> {
        let state = ["_matrix", "client", "v3", "rooms", room, "state", "m.room.pinned_events", ""];
        let mut list: Vec<String> = match self.api(reqwest::Method::GET, &state, &[], None).await {
            Ok(v) => v["pinned"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default(),
            Err(e) if e.contains("M_NOT_FOUND") => vec![],
            Err(e) => return Err(e),
        };
        list.retain(|x| x != id);
        if pin {
            list.push(id.to_string());
        }
        self.api(reqwest::Method::PUT, &state, &[], Some(json!({"pinned": list}))).await?;
        Ok(())
    }

    /// A member of a room by Matrix ID, @name, name or display name (for /kick and the
    /// like); `banned`: among the banned members instead (/unban).
    async fn member(&self, room: &str, who: &str, banned: bool) -> R<String> {
        let who = who.trim();
        if who.starts_with('@') && who.contains(':') {
            return Ok(who.to_string());
        }
        if who.is_empty() {
            return Err(crate::actions::nobody_found(who));
        }
        let q = who.trim_start_matches('@').to_lowercase();
        let found: Vec<(String, String)> = if banned {
            let r = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "rooms", room, "members"], &[("membership", "ban".into())], None).await?;
            r["chunk"].as_array().into_iter().flatten().filter_map(|ev| Some((ev["state_key"].as_str()?.to_string(), ev["content"]["displayname"].as_str().unwrap_or("").to_string()))).collect()
        } else {
            let r = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "rooms", room, "joined_members"], &[], None).await?;
            r["joined"].as_object().into_iter().flatten().map(|(u, v)| (u.clone(), v["display_name"].as_str().unwrap_or("").to_string())).collect()
        };
        let hits: Vec<&(String, String)> = found.iter().filter(|(u, name)| localpart(u).to_lowercase() == q || name.to_lowercase() == q).collect();
        match hits.as_slice() {
            [one] => Ok(one.0.clone()),
            [] => Err(crate::actions::nobody_found(who)),
            many => Err(json!({"text": tr!("More than one member is called that: {list}"), "vars": {"list": many.iter().map(|(u, _)| u.as_str()).collect::<Vec<_>>().join(", ")}}).to_string()),
        }
    }

    /// The homeserver's largest upload, asked once (0: it doesn't say).
    async fn upload_max(&self) -> i64 {
        if let Some(n) = self.st.lock().unwrap().upload_max {
            return n;
        }
        let mut r = self.api(reqwest::Method::GET, &["_matrix", "client", "v1", "media", "config"], &[], None).await;
        if r.is_err() {
            r = self.api(reqwest::Method::GET, &["_matrix", "media", "v3", "config"], &[], None).await;
        }
        let n = r.ok().and_then(|v| v["m.upload.size"].as_i64()).unwrap_or(0);
        self.st.lock().unwrap().upload_max = Some(n);
        n
    }

    /// A file to the homeserver: its mxc address. A copy goes where downloads go, so the
    /// message shows it without fetching it back.
    async fn upload(&self, path: &std::path::Path, name: &str, mime: &str) -> R<(String, Vec<u8>)> {
        let owned = path.to_path_buf();
        let bytes = tokio::task::spawn_blocking(move || std::fs::read(owned)).await.map_err(|e| e.to_string())?.map_err(|e| format!("{}: {e}", path.display()))?;
        let max = self.upload_max().await;
        if max > 0 && bytes.len() as i64 > max {
            return Err(json!({"text": tr!("{name} is larger than the homeserver allows ({max} MB)."), "vars": {"name": name, "max": max / 1024 / 1024}}).to_string());
        }
        let mut u = self.url(&["_matrix", "media", "v3", "upload"])?;
        u.query_pairs_mut().append_pair("filename", name);
        let resp = self
            .http
            .post(u)
            .bearer_auth(self.token())
            .header(reqwest::header::CONTENT_TYPE, mime)
            .timeout(Duration::from_secs(3600))
            .body(bytes.clone())
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let code = resp.status();
        let v: Value = resp.json().await.unwrap_or(Value::Null);
        let mxc = v["content_uri"].as_str().filter(|_| code.is_success()).map(String::from).ok_or_else(|| {
            let text = v["error"].as_str().map(String::from).unwrap_or_else(|| code.to_string());
            format!("{name}: {text}")
        })?;
        if let Some(copy) = self.media_path(&mxc, &ext_for(name, mime)) {
            if let Some(dir) = copy.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&copy, &bytes);
        }
        Ok((mxc, bytes))
    }

    /// Files as messages, the caption with the first (Matrix 1.10: `body` the caption,
    /// `filename` the name). The messages arrive with sync, as everything sent does.
    async fn send_files(&self, room: &str, paths: &[PathBuf], caption: &str, reply_to: Option<&str>, as_file: bool) -> R<Value> {
        for (i, path) in paths.iter().enumerate() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
            let mime = mime_of(&name);
            let (mxc, bytes) = self.upload(path, &name, mime).await?;
            let msgtype = match mime.split('/').next() {
                _ if as_file => "m.file",
                Some("image") => "m.image",
                Some("video") => "m.video",
                Some("audio") => "m.audio",
                _ => "m.file",
            };
            let mut info = json!({"mimetype": mime, "size": bytes.len()});
            if let Some((w, h)) = image_size(&bytes).filter(|_| msgtype == "m.image") {
                info["w"] = json!(w);
                info["h"] = json!(h);
            }
            let mut content = json!({"msgtype": msgtype, "body": name, "filename": name, "url": mxc, "info": info});
            if i == 0 {
                if !caption.trim().is_empty() {
                    content["body"] = json!(caption);
                }
                if let Some(r) = reply_to {
                    content["m.relates_to"] = self.reply_relation(r);
                }
            }
            self.put_event(room, "m.room.message", content).await?;
        }
        Ok(json!([]))
    }

    /// What a reply relates to: the message, and the thread when that message is in one (so
    /// the answer stays in the thread, as in Element).
    fn reply_relation(&self, to: &str) -> Value {
        match self.st.lock().unwrap().threads.get(to) {
            Some(root) => json!({"rel_type": "m.thread", "event_id": root, "is_falling_back": false, "m.in_reply_to": {"event_id": to}}),
            None => json!({"m.in_reply_to": {"event_id": to}}),
        }
    }

    /// A voice message (Ogg/Opus from MultiZilla's recorder), as Element sends one: m.audio
    /// with its length and waveform (MSC1767) and the voice flag (MSC3245).
    async fn send_voice(&self, room: &str, path: &std::path::Path, waveform: &Value, duration: f64, reply_to: Option<&str>) -> R<Value> {
        let name = format!("voice-{}.ogg", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"));
        let (mxc, bytes) = self.upload(path, &name, "audio/ogg").await?;
        let ms = (duration * 1000.0).round() as i64;
        let wave: Vec<f64> = waveform.as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
        let top = wave.iter().cloned().fold(1.0_f64, f64::max);
        let wave: Vec<i64> = wave.iter().map(|v| (v / top * 1024.0).round() as i64).collect();
        let mut content = json!({
            "msgtype": "m.audio", "body": tr!("Voice message"), "filename": name, "url": mxc,
            "info": {"mimetype": "audio/ogg", "size": bytes.len(), "duration": ms},
            "org.matrix.msc1767.audio": {"duration": ms, "waveform": wave},
            "org.matrix.msc3245.voice": {},
        });
        if let Some(r) = reply_to {
            content["m.relates_to"] = self.reply_relation(r);
        }
        self.put_event(room, "m.room.message", content).await?;
        Ok(json!([]))
    }

    async fn send(&self, room: &str, typed: &(String, Vec<Entity>), reply_to: Option<&str>) -> R<Value> {
        let (text, ents) = typed;
        let (msgtype, body, ents) = match text.strip_prefix("/me ") {
            Some(a) => ("m.emote", a.to_string(), format::shift(ents.clone(), -4)),
            None => ("m.text", text.to_string(), ents.clone()),
        };
        let mut content = json!({"msgtype": msgtype, "body": body});
        with_html(&mut content, &body, &ents);
        if let Some(r) = reply_to {
            content["m.relates_to"] = self.reply_relation(r);
        }
        let id = self.put_event(room, "m.room.message", content).await?;
        let (me, name) = {
            let st = self.st.lock().unwrap();
            (st.me.clone(), st.my_name.clone())
        };
        let (shown, ents) = if msgtype == "m.emote" {
            let prefix = format!("* {name} ");
            let by = format::u16_len(&prefix) as isize;
            (format!("{prefix}{body}"), format::shift(ents, by))
        } else {
            (body, ents)
        };
        Ok(json!({"id": id, "sender": name, "sender_id": me, "text": shown, "entities": format::entities_to_json(&ents), "out": true, "reply_to": reply_to}))
    }

    /// The last 50 messages of a room (or the 50 before the last ones fetched). Only message
    /// events are asked for: in a group the last 50 events can all be joins, leaves and
    /// reactions, which left the room empty when opened. A page that still holds too few
    /// messages (edits, deleted ones) is followed by the one before it, a few times at most.
    async fn history(&self, room: &str, before: Option<String>) -> R<Value> {
        let mut from = if before.is_some() { self.st.lock().unwrap().rooms.get(room).and_then(|r| r.older.clone()) } else { None };
        if before.is_some() && from.is_none() {
            return Ok(json!({"messages": [], "more": false}));
        }
        let filter = history_filter().to_string();
        // newest first while fetching; turned around at the end
        let mut msgs: Vec<Value> = Vec::new();
        let mut more = true;
        for _ in 0..HISTORY_PAGES {
            let mut q = vec![("dir", "b".to_string()), ("limit", "50".to_string()), ("filter", filter.clone())];
            if let Some(f) = &from {
                q.push(("from", f.clone()));
            }
            let r = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "rooms", room, "messages"], &q, None).await?;
            let chunk = r["chunk"].as_array().cloned().unwrap_or_default();
            // the senders of these messages (lazy loading sends them along)
            {
                let mut st = self.st.lock().unwrap();
                let rm = st.rooms.entry(room.to_string()).or_default();
                for ev in r["state"].as_array().into_iter().flatten() {
                    rm.apply(ev);
                }
                rm.older = r["end"].as_str().map(String::from);
            }
            // the votes of this page first: they are newer than the polls they are for
            for ev in &chunk {
                self.poll_event(ev);
            }
            msgs.extend(chunk.iter().filter_map(|ev| self.message(room, ev)));
            // the reactions of this page, remembered (to take ours back) and counted below
            {
                let mut st = self.st.lock().unwrap();
                for ev in &chunk {
                    if let (Some((target, key)), Some(id)) = (reaction_of(ev), ev["event_id"].as_str()) {
                        st.reactions.insert(id.to_string(), (room.to_string(), target, key, ev["sender"].as_str().unwrap_or("").to_string()));
                    }
                }
            }
            from = r["end"].as_str().map(String::from);
            more = from.is_some() && !chunk.is_empty();
            if !more || msgs.len() >= HISTORY_ENOUGH {
                break;
            }
        }
        msgs.reverse();
        let (me, reactions) = {
            let st = self.st.lock().unwrap();
            (st.me.clone(), st.reactions.values().filter(|r| r.0 == room).cloned().collect::<Vec<_>>())
        };
        for m in &mut msgs {
            m.as_object_mut().map(|o| o.remove("chat"));
            let id = m["id"].as_str().unwrap_or("").to_string();
            m["reactions"] = json!(count_reactions(reactions.iter().filter(|r| r.1 == id).map(|r| (r.2.as_str(), r.3 == me))));
        }
        Ok(json!({"messages": msgs, "more": more}))
    }

    async fn act(&self, op: &str, room: Option<&str>, a: &Value) -> R<Value> {
        let s = |k: &str| a[k].as_str().unwrap_or("").trim().to_string();
        let need = || room.map(String::from).ok_or_else(|| crate::actions::needs_chat(op));
        match op {
            "poll" => {
                let room = need()?;
                if a["correct"].is_number() {
                    return Err(tr!("Matrix has no quizzes: leave out the * before an option.").to_string());
                }
                let options: Vec<String> = a["options"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
                let content = crate::polls::new(&s("question"), &options, a["multiple"].as_bool().unwrap_or(false));
                // the poll comes back with the next sync, as every message sent here does
                self.put_event(&room, crate::polls::START, content).await.map(|_| Value::Null)
            }
            "vote" | "stop_poll" => {
                let room = need()?;
                let poll = s("id");
                if poll.is_empty() {
                    return Err(tr!("Matrix: which poll?").to_string());
                }
                if op == "stop_poll" {
                    return self.put_event(&room, crate::polls::END, crate::polls::end(&poll)).await.map(|_| Value::Null);
                }
                let answers: Vec<String> = a["options"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
                self.put_event(&room, crate::polls::RESPONSE, crate::polls::response(&poll, &answers)).await.map(|_| Value::Null)
            }
            "members" => {
                let room = need()?;
                let r = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "rooms", &room, "joined_members"], &[], None).await?;
                let q = s("query").to_lowercase();
                let (rm, online) = {
                    let st = self.st.lock().unwrap();
                    (st.rooms.get(&room).cloned().unwrap_or_default(), st.online.clone())
                };
                let list: Vec<Value> = r["joined"]
                    .as_object()
                    .map(|m| {
                        m.iter()
                            .map(|(user, v)| {
                                let name = v["display_name"].as_str().filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| localpart(user));
                                json!({"user": user, "name": name, "role": rm.role_of(user), "online": online.get(user).copied().unwrap_or(false), "username": user})
                            })
                            .filter(|m| q.is_empty() || m["name"].as_str().unwrap_or("").to_lowercase().contains(&q) || m["user"].as_str().unwrap_or("").contains(&q))
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(json!(list))
            }
            "info" => {
                let room = need()?;
                let r = self.st.lock().unwrap().rooms.get(&room).cloned().unwrap_or_default();
                let link = r.alias.as_ref().map(|a| format!("https://matrix.to/#/{a}"));
                // a room (not a direct chat): people can be invited from the member list's +
                let direct = self.st.lock().unwrap().direct.contains(&room);
                let mut info = json!({"description": r.topic, "members": r.joined, "link": link, "can_members": true, "can_add": !direct});
                // the newest pinned message, for the header
                if let Some(id) = r.pinned.last() {
                    let ev = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "rooms", &room, "event", id], &[], None).await;
                    if let Some(mut m) = ev.ok().and_then(|ev| self.message(&room, &ev)) {
                        m.as_object_mut().map(|o| o.remove("chat"));
                        info["pinned"] = m;
                    }
                }
                Ok(info)
            }
            "files" => {
                let room = need()?;
                let paths: Vec<PathBuf> = a["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect();
                self.send_files(&room, &paths, &s("caption"), a["reply"].as_str(), a["as_file"].as_bool().unwrap_or(false)).await
            }
            "voice" => {
                let room = need()?;
                self.send_voice(&room, &PathBuf::from(s("path")), &a["waveform"], a["duration"].as_f64().unwrap_or(0.0), a["reply"].as_str()).await
            }
            // /kick name [reason], /ban, /unban, /op, /deop: a member by name, @name or Matrix ID
            "kick" | "ban" | "unban" | "op" | "deop" => {
                let room = need()?;
                let q = s("query");
                let (who, why) = q.split_once(' ').map(|(a, b)| (a.to_string(), b.trim().to_string())).unwrap_or((q.clone(), String::new()));
                let user = self.member(&room, &who, op == "unban").await?;
                let path = |what: &'static str| ["_matrix", "client", "v3", "rooms", room.as_str(), what];
                match op {
                    "op" | "deop" => {
                        let state = ["_matrix", "client", "v3", "rooms", room.as_str(), "state", "m.room.power_levels", ""];
                        let mut pl = self.api(reqwest::Method::GET, &state, &[], None).await?;
                        if !pl["users"].is_object() {
                            pl["users"] = json!({});
                        }
                        if op == "op" {
                            pl["users"][&user] = json!(50);
                        } else {
                            pl["users"].as_object_mut().map(|u| u.remove(&user));
                        }
                        self.api(reqwest::Method::PUT, &state, &[], Some(pl)).await?;
                    }
                    _ => {
                        let mut body = json!({"user_id": user});
                        if !why.is_empty() && op != "unban" {
                            body["reason"] = json!(why);
                        }
                        self.api(reqwest::Method::POST, &path(if op == "kick" { "kick" } else if op == "ban" { "ban" } else { "unban" }), &[], Some(body)).await?;
                    }
                }
                Ok(Value::Null)
            }
            "topic" | "title" => {
                let room = need()?;
                let (kind, body) = if op == "topic" { ("m.room.topic", json!({"topic": s("text")})) } else { ("m.room.name", json!({"name": s("text")})) };
                self.api(reqwest::Method::PUT, &["_matrix", "client", "v3", "rooms", &room, "state", kind, ""], &[], Some(body)).await?;
                Ok(Value::Null)
            }
            // your devices (sessions), this one marked
            "sessions" => {
                let me = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "account", "whoami"], &[], None).await?;
                let here = me["device_id"].as_str().unwrap_or("").to_string();
                let r = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "devices"], &[], None).await?;
                let list: Vec<Value> = r["devices"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|d| {
                        let id = d["device_id"].as_str().unwrap_or("").to_string();
                        json!({"current": id == here, "app": d["display_name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&id), "device": id,
                            "location": "", "ip": d["last_seen_ip"].as_str().unwrap_or(""), "active": d["last_seen_ts"].as_i64().unwrap_or(0) / 1000, "id": id})
                    })
                    .collect();
                Ok(json!(list))
            }
            // logging out another device: the homeserver usually wants your password (or a
            // single sign-on) for it first
            "terminate" => self.end_session(&s("id")).await,
            // a new room (Chat › New group): its name and topic, private, the people invited;
            // it arrives with the next sync as every room does, and now already as a chat
            "new_group" => {
                let title = s("title").trim().to_string();
                let mut body = json!({"preset": "private_chat", "name": title});
                if !s("description").trim().is_empty() {
                    body["topic"] = json!(s("description").trim());
                }
                let users: Vec<String> = a["users"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
                if !users.is_empty() {
                    body["invite"] = json!(users);
                }
                let r = self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "createRoom"], &[], Some(body)).await?;
                let room = r["room_id"].as_str().ok_or("createRoom: no room id")?.to_string();
                let chat = {
                    let mut st = self.st.lock().unwrap();
                    let rm = st.rooms.entry(room.clone()).or_default();
                    rm.name = Some(title).filter(|t| !t.is_empty());
                    let rm = rm.clone();
                    room_chat(&st, &room, &rm, false)
                };
                self.event("chat", json!({"chat": chat}));
                Ok(json!(room))
            }
            // invite people by Matrix ID; "ann" or "@ann" is someone on your own server
            "invite" => {
                let room = need()?;
                let me = self.st.lock().unwrap().me.clone();
                let server = me.split_once(':').map(|x| x.1.to_string()).unwrap_or_default();
                for name in a["names"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) {
                    let user = if name.contains(':') { format!("@{}", name.trim_start_matches('@')) } else { format!("@{}:{server}", name.trim_start_matches('@')) };
                    self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "rooms", &room, "invite"], &[], Some(json!({"user_id": user}))).await.map_err(|e| format!("{user}: {e}"))?;
                }
                Ok(json!(0))
            }
            // your display name (/nick)
            "nick" | "set_name" => {
                let name = if s("name").is_empty() { s("nick") } else { s("name") };
                if name.is_empty() {
                    return Err(tr!("Which name?").into());
                }
                let me = self.st.lock().unwrap().me.clone();
                self.api(reqwest::Method::PUT, &["_matrix", "client", "v3", "profile", &me, "displayname"], &[], Some(json!({"displayname": name}))).await?;
                self.st.lock().unwrap().my_name = name.clone();
                self.event("identity", json!({"name": name, "username": me, "id": me}));
                Ok(Value::Null)
            }
            // "#addons" without a server: on which servers such a room exists (the room you are
            // in, your own server, the servers MultiZilla suggests), one entry per room
            "resolve" => {
                let name = s("name").trim().trim_start_matches('#').to_string();
                if name.is_empty() || name.contains(':') {
                    return Ok(json!([]));
                }
                let me = self.st.lock().unwrap().me.clone();
                let mut servers: Vec<String> = Vec::new();
                let extra: Vec<String> = a["servers"].as_array().map(|v| v.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
                for srv in [room.unwrap_or(""), me.as_str()].iter().filter_map(|id| id.split_once(':').map(|(_, srv)| srv.to_string())).chain(extra) {
                    if !srv.is_empty() && !servers.contains(&srv) {
                        servers.push(srv);
                    }
                }
                let mut found: Vec<Value> = Vec::new();
                for srv in servers {
                    let alias = format!("#{name}:{srv}");
                    let path = ["_matrix", "client", "v3", "directory", "room", alias.as_str()];
                    let ask = self.api(reqwest::Method::GET, &path, &[], None);
                    if let Ok(Ok(r)) = tokio::time::timeout(Duration::from_secs(6), ask).await {
                        let id = r["room_id"].as_str().unwrap_or("").to_string();
                        if !id.is_empty() && !found.iter().any(|f| f["room_id"] == id) {
                            found.push(json!({"alias": alias, "room_id": id, "server": srv}));
                        }
                    }
                }
                Ok(json!(found))
            }
            // "/join #room:server" or a room id
            "join" => {
                let target = if s("channel").is_empty() { s("target") } else { s("channel") };
                if target.is_empty() {
                    return Err(tr!("Which room? For example #matrix:matrix.org").into());
                }
                // "#addons" without a server: on the server of the room you typed it in, then
                // on your own (Matrix names are always #name:server)
                let target = target.trim().to_string();
                let tries: Vec<String> = if target.starts_with('#') && !target.contains(':') {
                    let me = self.st.lock().unwrap().me.clone();
                    let mut servers: Vec<String> = Vec::new();
                    for id in [room.unwrap_or(""), me.as_str()] {
                        if let Some((_, srv)) = id.split_once(':').filter(|(_, srv)| !srv.is_empty()) {
                            if !servers.iter().any(|x| x == srv) {
                                servers.push(srv.to_string());
                            }
                        }
                    }
                    servers.iter().map(|srv| format!("{target}:{srv}")).collect()
                } else {
                    vec![target.clone()]
                };
                let mut last = String::new();
                for room in &tries {
                    match self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "join", room], &[], Some(json!({}))).await {
                        Ok(r) => return Ok(json!(r["room_id"].as_str().unwrap_or(room))),
                        Err(e) => last = e,
                    }
                }
                if tries.len() != 1 || tries[0] != target {
                    return Err(tr!("No room by that name. Give the whole name, for example #addons:mozilla.org").into());
                }
                Err(last)
            }
            // the public rooms of the homeserver (or of `server`), in pages of 50
            "directory" => {
                let mut body = json!({"limit": 50});
                let q = s("query");
                if !q.is_empty() {
                    body["filter"] = json!({"generic_search_term": q});
                }
                if !s("since").is_empty() {
                    body["since"] = json!(s("since"));
                }
                let server = s("server");
                let query: Vec<(&str, String)> = if server.is_empty() { vec![] } else { vec![("server", server.clone())] };
                // another server's list goes through your own homeserver; when that refuses
                // (not every server hands its list to others), ask that server itself
                let r = match self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "publicRooms"], &query, Some(body.clone())).await {
                    Ok(r) => r,
                    Err(e) if !server.is_empty() => self.directory_direct(&server, &body).await.map_err(|_| e)?,
                    Err(e) => return Err(e),
                };
                let joined: HashSet<String> = self.st.lock().unwrap().rooms.keys().cloned().collect();
                let rooms: Vec<Value> = r["chunk"]
                    .as_array()
                    .map(|c| {
                        c.iter()
                            .map(|room| {
                                let id = room["room_id"].as_str().unwrap_or("");
                                let alias = room["canonical_alias"].as_str();
                                json!({
                                    "id": alias.unwrap_or(id),
                                    "name": room["name"].as_str().or(alias).unwrap_or(id),
                                    "alias": alias,
                                    "topic": room["topic"].as_str().unwrap_or(""),
                                    "members": room["num_joined_members"],
                                    "joined": joined.contains(id),
                                    "chat": id,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(json!({"rooms": rooms, "next": r["next_batch"], "total": r["total_room_count_estimate"]}))
            }
            // the account away: the session ends on the server too
            "logout" => {
                let _ = self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "logout"], &[], Some(json!({}))).await;
                let _ = std::fs::remove_file(self.session_file());
                self.st.lock().unwrap().token.clear();
                Ok(Value::Null)
            }
            "leave" | "delete_chat" => {
                let room = need()?;
                self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "rooms", &room, "leave"], &[], Some(json!({}))).await?;
                Ok(Value::Null)
            }
            // /away [text] and /back: presence
            "away" => {
                let me = self.st.lock().unwrap().me.clone();
                let away = a["away"].as_bool().unwrap_or(true);
                let mut body = json!({"presence": if away { "unavailable" } else { "online" }});
                if away && !s("text").is_empty() {
                    body["status_msg"] = json!(s("text"));
                }
                self.api(reqwest::Method::PUT, &["_matrix", "client", "v3", "presence", &me, "status"], &[], Some(body)).await?;
                Ok(Value::Null)
            }
            // the homeserver's search (unencrypted rooms): in this room, or in all of them
            "search" => {
                let mut events = json!({"search_term": s("query"), "order_by": "recent", "filter": {"limit": 20}});
                if let Some(r) = room {
                    events["filter"]["rooms"] = json!([r]);
                }
                let q: Vec<(&str, String)> = if s("next").is_empty() { vec![] } else { vec![("next_batch", s("next"))] };
                let r = self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "search"], &q, Some(json!({"search_categories": {"room_events": events}}))).await?;
                let found = &r["search_categories"]["room_events"];
                let msgs: Vec<Value> = found["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| {
                        let ev = &x["result"];
                        self.message(ev["room_id"].as_str()?, ev)
                    })
                    .collect();
                Ok(json!({"messages": msgs, "next": found["next_batch"], "total": found["count"].as_i64().unwrap_or(msgs.len() as i64)}))
            }
            // shared media of a room: its files of one kind, newest first
            "shared" => self.shared(&need()?, &s("kind"), &s("next")).await,
            // a chat with a person: the direct room you have; /query ("start": true) and the
            // member list start one when there is none (a plain "find", for /block and /notify,
            // never invites anyone)
            "find" | "query" | "open_user" => {
                let who = [s("user"), s("query"), s("nick")].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
                let start = op != "find" || a["start"].as_bool() == Some(true);
                self.direct_room(&who, room, start).await
            }
            // blocking: Matrix's ignore list (m.ignored_user_list)
            // the ignore list, for the blocked people in Preferences
            "blocked" => {
                let me = self.st.lock().unwrap().me.clone();
                let path = ["_matrix", "client", "v3", "user", me.as_str(), "account_data", "m.ignored_user_list"];
                let list = match self.api(reqwest::Method::GET, &path, &[], None).await {
                    Ok(v) => v,
                    Err(e) if e.contains("M_NOT_FOUND") => json!({}),
                    Err(e) => return Err(e),
                };
                let out: Vec<Value> = list["ignored_users"].as_object().into_iter().flatten().map(|(u, _)| json!({"user": u, "name": u})).collect();
                Ok(json!(out))
            }
            "block" => {
                // someone from a member list or message menu ("user"), or the person of a direct room
                let user = match a["user"].as_str().filter(|u| !u.is_empty()) {
                    Some(u) => u.to_string(),
                    None => {
                        let room = need()?;
                        self.st.lock().unwrap().direct_user.get(&room).cloned().ok_or_else(|| crate::actions::not_possible("Matrix", "block"))?
                    }
                };
                let me = self.st.lock().unwrap().me.clone();
                let path = ["_matrix", "client", "v3", "user", me.as_str(), "account_data", "m.ignored_user_list"];
                let mut list = match self.api(reqwest::Method::GET, &path, &[], None).await {
                    Ok(v) => v,
                    Err(e) if e.contains("M_NOT_FOUND") => json!({}),
                    Err(e) => return Err(e),
                };
                if !list["ignored_users"].is_object() {
                    list["ignored_users"] = json!({});
                }
                if a["on"].as_bool().unwrap_or(true) {
                    list["ignored_users"][&user] = json!({});
                } else {
                    list["ignored_users"].as_object_mut().map(|u| u.remove(&user));
                }
                self.api(reqwest::Method::PUT, &path, &[], Some(list)).await?;
                Ok(Value::Null)
            }
            // /location: m.location (it arrives with sync, as everything sent does)
            "location" => {
                let room = need()?;
                let (lat, lon) = (a["lat"].as_f64().unwrap_or(0.0), a["lon"].as_f64().unwrap_or(0.0));
                let uri = format!("geo:{lat},{lon}");
                let content = json!({"msgtype": "m.location", "body": format!("{} {uri}", tr!("Location")), "geo_uri": uri, "org.matrix.msc3488.location": {"uri": uri}});
                self.put_event(&room, "m.room.message", content).await?;
                Ok(Value::Null)
            }
            // stickers from image packs (MSC2545, as Cinny, FluffyChat and Nheko keep them): your
            // own, the rooms' you chose, and this room's
            "sticker_sets" => self.sticker_sets(room).await,
            "sticker_set" => self.sticker_set(&s("id")).await,
            "sticker" => {
                let room = need()?;
                let url = s("file");
                if mxc_parts(&url).is_none() {
                    return Err(format!("Matrix: not a sticker: {url}"));
                }
                let mut info = json!({"w": a["width"], "h": a["height"]});
                if let Some(m) = a["mime"].as_str().filter(|m| !m.is_empty()) {
                    info["mimetype"] = json!(m);
                }
                let body = a["emoji"].as_str().filter(|b| !b.is_empty()).unwrap_or("sticker");
                self.put_event(&room, "m.sticker", json!({"body": body, "url": url, "info": info})).await?;
                Ok(Value::Null)
            }
            // /photo: your avatar
            "set_photo" => {
                let path = PathBuf::from(s("path"));
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("avatar.jpg").to_string();
                let (mxc, _) = self.upload(&path, &name, mime_of(&name)).await?;
                let me = self.st.lock().unwrap().me.clone();
                self.api(reqwest::Method::PUT, &["_matrix", "client", "v3", "profile", &me, "avatar_url"], &[], Some(json!({"avatar_url": mxc}))).await?;
                Ok(Value::Null)
            }
            "whois" => {
                let user = s("user");
                let r = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "profile", &user], &[], None).await.unwrap_or(Value::Null);
                Ok(json!({"name": r["displayname"].as_str().unwrap_or(&localpart(&user)), "username": user, "user": user}))
            }
            _ => Err(crate::actions::not_possible("Matrix", op)),
        }
    }

    // ------------------------------------------------------------ muting

    /// An image pack (MSC2545): "u" yours (account data), "r|<room>|<state key>" a room's.
    async fn pack(&self, id: &str) -> R<Value> {
        let get = reqwest::Method::GET;
        if id == "u" {
            let me = self.st.lock().unwrap().me.clone();
            return self.api(get, &["_matrix", "client", "v3", "user", &me, "account_data", "im.ponies.user_emotes"], &[], None).await;
        }
        let mut parts = id.splitn(3, '|');
        let (Some("r"), Some(room), Some(key)) = (parts.next(), parts.next(), parts.next()) else { return Err(format!("Matrix: no sticker pack {id}")) };
        self.api(get, &["_matrix", "client", "v3", "rooms", room, "state", "im.ponies.room_emotes", key], &[], None).await
    }

    async fn sticker_sets(&self, here: Option<&str>) -> R<Value> {
        let mut ids: Vec<String> = vec!["u".into()];
        let me = self.st.lock().unwrap().me.clone();
        let chosen = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "user", &me, "account_data", "im.ponies.emote_rooms"], &[], None).await.unwrap_or(Value::Null);
        for (room, keys) in chosen["rooms"].as_object().into_iter().flatten() {
            ids.extend(keys.as_object().into_iter().flatten().map(|(k, _)| format!("r|{room}|{k}")));
        }
        if let Some(room) = here {
            let state = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "rooms", room, "state"], &[], None).await.unwrap_or(Value::Null);
            for ev in state.as_array().into_iter().flatten().filter(|e| e["type"] == "im.ponies.room_emotes") {
                let id = format!("r|{room}|{}", ev["state_key"].as_str().unwrap_or(""));
                if !ids.contains(&id) {
                    // this room's packs first after your own
                    ids.insert(1, id);
                }
            }
        }
        let mut out = Vec::new();
        for id in ids {
            let Ok(p) = self.pack(&id).await else { continue };
            if pack_stickers(&p).is_empty() {
                continue;
            }
            let title = p["pack"]["display_name"].as_str().map(String::from).unwrap_or_else(|| match id.split('|').nth(1) {
                Some(room) => self.st.lock().unwrap().rooms.get(room).map(|r| r.title(room)).unwrap_or_else(|| room.to_string()),
                None => tr!("Your stickers").to_string(),
            });
            let thumb = p["pack"]["avatar_url"].as_str().and_then(|u| self.cached(u, "", "image/png")).map(|p| p.to_string_lossy().to_string());
            out.push(json!({"id": id, "title": title, "thumb": thumb}));
        }
        Ok(json!(out))
    }

    /// A pack's stickers, downloaded (a few at a time) so that the picker can show them.
    async fn sticker_set(&self, id: &str) -> R<Value> {
        let p = self.pack(id).await?;
        let list = pack_stickers(&p);
        let me = self.this.upgrade().ok_or("Matrix: stopping")?;
        let mut tasks = tokio::task::JoinSet::new();
        for (i, (code, img)) in list.iter().enumerate().take(200) {
            let (url, mime) = (img["url"].as_str().unwrap_or("").to_string(), img["info"]["mimetype"].as_str().unwrap_or("image/png").to_string());
            if self.cached(&url, code, &mime).is_none() {
                let me = me.clone();
                tasks.spawn(async move { (i, me.fetch(&url).await.ok()) });
            }
        }
        let mut fetched: HashMap<usize, PathBuf> = HashMap::new();
        while let Some(r) = tasks.join_next().await {
            if let Ok((i, Some(path))) = r {
                fetched.insert(i, path);
            }
        }
        let out: Vec<Value> = list
            .iter()
            .enumerate()
            .take(200)
            .map(|(i, (code, img))| {
                let url = img["url"].as_str().unwrap_or("");
                let mime = img["info"]["mimetype"].as_str().unwrap_or("image/png");
                let path = fetched.get(&i).cloned().or_else(|| self.cached(url, code, mime));
                let body = img["body"].as_str().unwrap_or(code);
                json!({"file": url, "emoji": body, "width": img["info"]["w"].as_i64().unwrap_or(256), "height": img["info"]["h"].as_i64().unwrap_or(256),
                    "mime": mime, "path": path.map(|p| p.to_string_lossy().to_string())})
            })
            .collect();
        Ok(json!(out))
    }

    fn mutes_file(&self) -> PathBuf {
        self.st.lock().unwrap().data.join("mutes.json")
    }

    fn save_mutes(&self) {
        let (path, until) = (self.mutes_file(), self.st.lock().unwrap().mute_until.clone());
        if let Err(e) = std::fs::write(&path, json!(until).to_string()) {
            log::warn!("matrix: {}: {e}", path.display());
        }
    }

    /// Mutes a room for so many seconds (0: unmutes it). Matrix's own mute is a push rule
    /// without an end: a shorter mute is undone here when its time is up.
    async fn set_muted(&self, room: &str, seconds: i64) -> R<()> {
        if seconds > 0 {
            self.api(reqwest::Method::PUT, &["_matrix", "client", "v3", "pushrules", "global", "room", room], &[], Some(json!({"actions": []}))).await?;
        } else {
            // a mute from another app can be an override rule for the room as well
            for kind in ["room", "override"] {
                match self.api(reqwest::Method::DELETE, &["_matrix", "client", "v3", "pushrules", "global", kind, room], &[], None).await {
                    Err(e) if !e.contains("M_NOT_FOUND") => return Err(e),
                    _ => {}
                }
            }
        }
        let until = (seconds > 0 && seconds < MUTE_FOREVER).then(|| chrono::Utc::now().timestamp() + seconds);
        let chat = {
            let mut st = self.st.lock().unwrap();
            match until {
                Some(u) => st.mute_until.insert(room.to_string(), u),
                None => st.mute_until.remove(room),
            };
            if seconds > 0 { st.muted.insert(room.to_string()) } else { st.muted.remove(room) };
            st.rooms.get(room).map(|rm| room_chat(&st, room, rm, st.direct.contains(room)))
        };
        self.save_mutes();
        if let Some(chat) = chat {
            self.event("chat", json!({"chat": chat}));
        }
        if let Some(u) = until {
            self.unmute_at(room, u);
        }
        Ok(())
    }

    /// Unmutes a room at `until`, if that is still when its mute ends then.
    fn unmute_at(&self, room: &str, until: i64) {
        let Some(me) = self.this.upgrade() else { return };
        let (room, generation) = (room.to_string(), self.st.lock().unwrap().generation);
        tokio::spawn(async move {
            let wait = (until - chrono::Utc::now().timestamp()).max(0) as u64;
            tokio::time::sleep(Duration::from_secs(wait)).await;
            if me.current(generation) && me.st.lock().unwrap().mute_until.get(&room) == Some(&until) {
                if let Err(e) = me.set_muted(&room, 0).await {
                    log::warn!("matrix: unmuting {room}: {e}");
                }
            }
        });
    }

    /// The push rules, from a sync: which rooms are muted now. A room unmuted (or muted
    /// forever) in another app loses the end set here.
    fn on_push_rules(&self, rules: &Value, first: bool) {
        let now = muted_rooms(rules);
        let (changed, forgot) = {
            let mut st = self.st.lock().unwrap();
            let changed: Vec<String> = now.symmetric_difference(&st.muted).cloned().collect();
            st.muted = now;
            let before = st.mute_until.len();
            let muted = st.muted.clone();
            st.mute_until.retain(|r, _| muted.contains(r));
            let chats: Vec<Value> = if first {
                vec![] // the rooms come after this, with their mute
            } else {
                changed.iter().filter_map(|id| st.rooms.get(id).map(|rm| room_chat(&st, id, rm, st.direct.contains(id)))).collect()
            };
            (chats, st.mute_until.len() != before)
        };
        for chat in changed {
            self.event("chat", json!({"chat": chat}));
        }
        if forgot {
            self.save_mutes();
        }
    }

    /// After logging in: the ends of mutes set before, from mutes.json.
    fn load_mutes(&self) {
        let until: HashMap<String, i64> = std::fs::read_to_string(self.mutes_file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        self.st.lock().unwrap().mute_until = until.clone();
        for (room, u) in until {
            self.unmute_at(&room, u);
        }
    }

    // ------------------------------------------------------------ logging in and syncing

    fn session_file(&self) -> PathBuf {
        self.st.lock().unwrap().data.join("session.json")
    }

    /// A server's public rooms asked of that server itself, without logging in: a search
    /// where it allows that, otherwise its list (pages of 50) filtered here.
    async fn directory_direct(&self, server: &str, body: &Value) -> R<Value> {
        let base = self.discover(server.trim_end_matches('/')).await;
        let url = format!("{base}/_matrix/client/v3/publicRooms");
        let ok = |r: reqwest::Response| async move { if r.status().is_success() { r.json::<Value>().await.ok() } else { None } };
        if let Ok(r) = self.http.post(&url).json(body).timeout(Duration::from_secs(20)).send().await {
            if let Some(v) = ok(r).await {
                return Ok(v);
            }
        }
        let term = body["filter"]["generic_search_term"].as_str().unwrap_or("").to_lowercase();
        let hit = |room: &Value| ["name", "canonical_alias", "topic"].iter().any(|k| room[*k].as_str().is_some_and(|x| x.to_lowercase().contains(&term)));
        // a search looks through up to 10 pages (500 rooms, the busiest first); a list is one page
        let mut since = body["since"].as_str().map(String::from);
        let mut found: Vec<Value> = Vec::new();
        let mut total = Value::Null;
        for page in 0..if term.is_empty() { 1 } else { 10 } {
            let mut q = vec![("limit", "50".to_string())];
            if let Some(s) = &since {
                q.push(("since", s.clone()));
            }
            let r = self.http.get(&url).query(&q).timeout(Duration::from_secs(20)).send().await.map_err(|e| e.to_string())?;
            let Some(v) = ok(r).await else {
                if page == 0 {
                    return Err(tr!("This server doesn't share its list of rooms.").to_string());
                }
                break;
            };
            total = v["total_room_count_estimate"].clone();
            found.extend(v["chunk"].as_array().into_iter().flatten().filter(|r| term.is_empty() || hit(r)).cloned());
            since = v["next_batch"].as_str().map(String::from);
            if since.is_none() {
                break;
            }
        }
        if !term.is_empty() {
            total = json!(found.len());
        }
        Ok(json!({"chunk": found, "next_batch": since, "total_room_count_estimate": total}))
    }

    /// The homeserver of a Matrix ID: its .well-known, or https://<server>.
    /// The homeserver's address for a server name (matrix.org), through .well-known.
    async fn discover(&self, server: &str) -> String {
        let wk = format!("https://{server}/.well-known/matrix/client");
        if let Ok(r) = self.http.get(&wk).timeout(Duration::from_secs(10)).send().await {
            if let Ok(v) = r.json::<Value>().await {
                if let Some(base) = v["m.homeserver"]["base_url"].as_str() {
                    return base.trim_end_matches('/').to_string();
                }
            }
        }
        format!("https://{server}")
    }

    /// The homeserver from the setting (an address, or a server name to look up), else
    /// from the Matrix ID, else matrix.org.
    async fn homeserver(&self, settings: &Value, user: &str) -> String {
        match settings["homeserver"].as_str().map(str::trim).filter(|h| !h.is_empty()) {
            Some(h) if h.starts_with("http") => h.trim_end_matches('/').to_string(),
            Some(h) => self.discover(h.trim_end_matches('/')).await,
            None => self.discover(user.split_once(':').map(|(_, s)| s).unwrap_or("matrix.org")).await,
        }
    }

    /// A kept session (for this Matrix ID, or any when logging in via the browser), or a
    /// new login: via the browser, or with the password.
    async fn login(&self, settings: &Value, generation: u64) -> R<()> {
        let user = settings["user"].as_str().unwrap_or("").trim().to_string();
        let password = settings["password"].as_str().unwrap_or("");
        let sso = settings["sso"].as_bool().unwrap_or(false) && password.is_empty();
        if !sso {
            if user.is_empty() {
                return Err(tr!("Fill in your Matrix ID and password in Preferences › Networks & accounts › Matrix.").into());
            }
            if !user.starts_with('@') || !user.contains(':') {
                return Err(tr!("Fill in your whole Matrix ID, for example @name:matrix.org").into());
            }
        }
        if let Ok(text) = std::fs::read_to_string(self.session_file()) {
            if let Ok(s) = serde_json::from_str::<Value>(&text) {
                let id = s["user_id"].as_str().unwrap_or("");
                if !id.is_empty() && (id == user || (sso && user.is_empty())) {
                    let mut st = self.st.lock().unwrap();
                    st.hs = s["homeserver"].as_str().unwrap_or("").to_string();
                    st.token = s["access_token"].as_str().unwrap_or("").to_string();
                    st.me = id.to_string();
                    if !st.hs.is_empty() && !st.token.is_empty() {
                        return Ok(());
                    }
                }
            }
        }
        if !sso && password.is_empty() {
            return Err(tr!("Fill in your Matrix password in Preferences › Networks & accounts › Matrix to log in.").into());
        }
        let hs = self.homeserver(settings, &user).await;
        {
            let mut st = self.st.lock().unwrap();
            st.hs = hs.clone();
            st.token.clear();
        }
        let body = if sso {
            let token = self.sso_token(generation).await?;
            json!({"type": "m.login.token", "token": token, "initial_device_display_name": "MultiZilla"})
        } else {
            json!({
                "type": "m.login.password",
                "identifier": {"type": "m.id.user", "user": user},
                "password": password,
                "initial_device_display_name": "MultiZilla",
            })
        };
        let r = self.api(reqwest::Method::POST, &["_matrix", "client", "v3", "login"], &[], Some(body)).await?;
        let token = r["access_token"].as_str().ok_or("no access token")?.to_string();
        let me = r["user_id"].as_str().unwrap_or(&user).to_string();
        let session = json!({"homeserver": hs, "user_id": me, "access_token": token, "device_id": r["device_id"]});
        let _ = std::fs::write(self.session_file(), serde_json::to_string_pretty(&session).unwrap_or_default());
        let mut st = self.st.lock().unwrap();
        st.token = token;
        st.me = me;
        Ok(())
    }

    /// Single sign-on: the browser opens the homeserver's login page (where GitHub, Google
    /// and so on are offered); afterwards it is sent back to a one-off address on this PC,
    /// with a login token in the query.
    async fn sso_token(&self, generation: u64) -> R<String> {
        let flows = self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "login"], &[], None).await?;
        let offered = flows["flows"].as_array().is_some_and(|f| f.iter().any(|f| f["type"] == "m.login.sso"));
        if !offered {
            return Err(tr!("This homeserver has no login via the browser: fill in your Matrix ID and password.").into());
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let back = format!("http://127.0.0.1:{port}/sso");
        let mut url = self.url(&["_matrix", "client", "v3", "login", "sso", "redirect"])?;
        url.query_pairs_mut().append_pair("redirectUrl", &back);
        // in a window of MultiZilla's own (the browser when that window can't open); the
        // homeserver sends it back to `back` with the token
        self.st.lock().unwrap().login_closed = false;
        self.event("login_open", json!({"url": url.as_str(), "title": tr!("Log in to Matrix")}));
        self.status(tr!("waiting for the login…"), false);
        let token = self.wait_sso(&listener, generation).await;
        self.event("login_close", json!({}));
        token
    }

    /// The login token the homeserver sends to the loopback address, for 5 minutes, or until
    /// the login window is closed.
    async fn wait_sso(&self, listener: &tokio::net::TcpListener, generation: u64) -> R<String> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
        loop {
            if !self.current(generation) {
                return Err(tr!("Login via the browser stopped.").into());
            }
            if self.st.lock().unwrap().login_closed {
                return Err(tr!("The login window was closed before the login was done.").into());
            }
            let accepted = tokio::time::timeout_at(
                deadline.min(tokio::time::Instant::now() + Duration::from_secs(1)),
                listener.accept(),
            )
            .await;
            let (mut sock, _) = match accepted {
                Ok(Ok(c)) => c,
                Ok(Err(e)) => return Err(e.to_string()),
                Err(_) if tokio::time::Instant::now() >= deadline => {
                    return Err(tr!("No login came back from the browser within 5 minutes.").into())
                }
                Err(_) => continue,
            };
            if let Some(token) = answer_sso(&mut sock).await {
                return Ok(token);
            }
        }
    }

    async fn run(self: Arc<Self>, settings: Value, generation: u64) {
        self.status(tr!("connecting…"), false);
        if let Err(e) = self.login(&settings, generation).await {
            self.info(&e);
            self.status(tr!("not connected"), false);
            return;
        }
        let me = self.st.lock().unwrap().me.clone();
        let name = self
            .api(reqwest::Method::GET, &["_matrix", "client", "v3", "profile", &me, "displayname"], &[], None)
            .await
            .ok()
            .and_then(|v| v["displayname"].as_str().map(String::from))
            .unwrap_or_else(|| localpart(&me));
        self.st.lock().unwrap().my_name = name.clone();
        self.event("identity", json!({"name": name, "username": me, "id": me}));
        self.load_mutes();
        // Matrix says once that someone types, MultiZilla forgets it after 6 seconds: say it again
        {
            let me = self.clone();
            tokio::spawn(async move {
                while me.current(generation) {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    let typing: Vec<(String, String)> = {
                        let st = me.st.lock().unwrap();
                        st.rooms.iter().filter_map(|(id, r)| r.typing.first().map(|u| (id.clone(), r.name_of(u)))).collect()
                    };
                    for (chat, name) in typing {
                        me.event("typing", json!({"chat": chat, "name": name, "typing": true}));
                    }
                }
            });
        }

        let mut since: Option<String> = None;
        let mut delay = 2u64;
        while self.current(generation) {
            // the first sync: every room with its last message; after that, waiting for news
            let filter = json!({
                "room": {
                    "state": {"lazy_load_members": true},
                    "timeline": {"limit": if since.is_some() { 50 } else { 1 }, "lazy_load_members": true},
                    "ephemeral": {"types": ["m.typing"]},
                },
                "presence": {"types": ["m.presence"]},
                "account_data": {"types": ["m.direct", "m.push_rules"]},
            });
            let mut q = vec![("filter", filter.to_string()), ("timeout", if since.is_some() { "30000" } else { "0" }.to_string())];
            if let Some(s) = &since {
                q.push(("since", s.clone()));
            }
            match self.api(reqwest::Method::GET, &["_matrix", "client", "v3", "sync"], &q, None).await {
                Ok(r) => {
                    if !self.current(generation) {
                        break;
                    }
                    let first = since.is_none();
                    self.on_sync(&r, first);
                    if first {
                        self.status(tr!("connected"), true);
                    }
                    if delay > 2 && !first {
                        self.status(tr!("connected"), true); // back after an error
                    }
                    since = r["next_batch"].as_str().map(String::from);
                    delay = 2;
                }
                Err(e) if e.contains("M_UNKNOWN_TOKEN") => {
                    // logged out elsewhere: the kept session is no good any more
                    let _ = std::fs::remove_file(self.session_file());
                    self.info(tr!("The Matrix session ended. Log in again in Preferences › Networks & accounts › Matrix."));
                    self.status(tr!("not connected"), false);
                    return;
                }
                Err(e) => {
                    log::warn!("matrix sync: {e}");
                    self.status(tr!("connecting…"), false);
                    tokio::time::sleep(Duration::from_secs(delay)).await;
                    delay = (delay * 2).min(120);
                }
            }
        }
    }

    fn on_sync(&self, r: &Value, first: bool) {
        // which rooms are direct chats
        for ev in r["account_data"]["events"].as_array().into_iter().flatten() {
            if ev["type"] == "m.direct" {
                let mut by_room: HashMap<String, String> = HashMap::new();
                for (user, rooms) in ev["content"].as_object().into_iter().flatten() {
                    for room in rooms.as_array().into_iter().flatten().filter_map(Value::as_str) {
                        by_room.insert(room.to_string(), user.clone());
                    }
                }
                let mut st = self.st.lock().unwrap();
                st.direct = by_room.keys().cloned().collect();
                st.direct_user = by_room;
            }
            if ev["type"] == "m.push_rules" {
                self.on_push_rules(&ev["content"], first);
            }
        }
        if let Some(joined) = r["rooms"]["join"].as_object() {
            // spaces first: the rooms in them then know their folder
            let known_space = |id: &str| self.st.lock().unwrap().rooms.get(id).is_some_and(|r| r.space);
            let (spaces, rooms): (Vec<_>, Vec<_>) = joined.iter().partition(|(id, room)| is_space(room) || known_space(id));
            for (id, room) in spaces.into_iter().chain(rooms) {
                self.on_room(id, room, first);
            }
        }
        // online or not: the direct chats with them say so (and /notify notifies)
        for ev in r["presence"]["events"].as_array().into_iter().flatten() {
            let (Some(user), Some(p)) = (ev["sender"].as_str(), ev["content"]["presence"].as_str()) else { continue };
            let on = p == "online";
            let chats: Vec<Value> = {
                let mut st = self.st.lock().unwrap();
                if st.online.insert(user.to_string(), on) == Some(on) {
                    continue;
                }
                let rooms: Vec<String> = st.direct_user.iter().filter(|(_, u)| *u == user).map(|(r, _)| r.clone()).collect();
                rooms.iter().filter_map(|r| st.rooms.get(r).map(|rm| room_chat(&st, r, rm, true))).collect()
            };
            for chat in chats {
                self.event("chat", json!({"chat": chat}));
            }
        }
        for id in r["rooms"]["leave"].as_object().into_iter().flat_map(|m| m.keys()) {
            self.st.lock().unwrap().rooms.remove(id);
            self.event("chat_gone", json!({"chat": id}));
        }
        for (id, inv) in r["rooms"]["invite"].as_object().into_iter().flatten() {
            if self.st.lock().unwrap().invites.insert(id.clone()) {
                let name = inv["invite_state"]["events"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|e| e["type"] == "m.room.name")
                    .and_then(|e| e["content"]["name"].as_str())
                    .unwrap_or(id);
                self.info(&format!("invited to {name}: /join {id}"));
            }
        }
    }

    fn on_room(&self, id: &str, room: &Value, first: bool) {
        let timeline: Vec<Value> = room["timeline"]["events"].as_array().cloned().unwrap_or_default();
        let chat = {
            let mut st = self.st.lock().unwrap();
            let direct = st.direct.contains(id);
            let rm = st.rooms.entry(id.to_string()).or_default();
            for ev in room["state"]["events"].as_array().into_iter().flatten() {
                rm.apply(ev);
            }
            for ev in timeline.iter().filter(|e| e.get("state_key").is_some()) {
                rm.apply(ev);
            }
            if let Some(h) = room["summary"]["m.heroes"].as_array() {
                rm.heroes = h.iter().filter_map(Value::as_str).map(String::from).collect();
            }
            if let Some(n) = room["summary"]["m.joined_member_count"].as_i64() {
                rm.joined = Some(n);
            }
            if let Some(tags) = room["account_data"]["events"].as_array().into_iter().flatten().find(|e| e["type"] == "m.tag") {
                rm.favourite = tags["content"]["tags"].get("m.favourite").is_some();
            }
            if first {
                rm.older = room["timeline"]["prev_batch"].as_str().map(String::from);
            }
            if let Some(last) = timeline.iter().rev().find_map(|e| e["event_id"].as_str()) {
                rm.last_event = Some(last.to_string());
            }
            let rm = rm.clone();
            if rm.space {
                None
            } else {
                Some(room_chat(&st, id, &rm, direct))
            }
        };
        // a space is a folder, not a chat
        let Some(mut chat) = chat else {
            if first {
                self.event("chat_gone", json!({"chat": id}));
            }
            return;
        };
        if first {
            // the counts as the server knows them; later messages are counted by plugins.rs
            chat["unread"] = json!(room["unread_notifications"]["notification_count"].as_i64().unwrap_or(0));
            chat["mentions"] = json!(room["unread_notifications"]["highlight_count"].as_i64().unwrap_or(0));
            if let Some(m) = timeline.iter().rev().find_map(|e| self.message(id, e)) {
                chat["last_text"] = m["text"].clone();
                chat["rank"] = m["date"].clone();
            } else if let Some(ts) = timeline.iter().rev().find_map(|e| e["origin_server_ts"].as_i64()) {
                // the first sync has only the last event: a reaction, an edit or a join still
                // says when the room was last active, so it doesn't sink to the bottom
                chat["rank"] = json!(ts / 1000);
            }
            self.event("chat", json!({"chat": chat}));
            return;
        }
        self.event("chat", json!({"chat": chat.clone()}));
        self.on_typing(id, room);
        let me = self.st.lock().unwrap().me.clone();
        for ev in &timeline {
            let rel = &ev["content"]["m.relates_to"];
            match ev["type"].as_str().unwrap_or("") {
                "m.room.redaction" => {
                    let target = ev["redacts"].as_str().or(ev["content"]["redacts"].as_str()).unwrap_or("");
                    // a reaction taken back counts down; anything else is a deleted message
                    let reaction = self.st.lock().unwrap().reactions.remove(target);
                    match reaction {
                        Some((_, msg, emoji, sender)) => {
                            self.event("reaction", json!({"chat": id, "id": msg, "emoji": emoji, "delta": -1, "mine": sender == me}));
                        }
                        None => self.event("message_delete", json!({"chat": id, "ids": [target]})),
                    }
                }
                "m.reaction" => {
                    let (Some((msg, emoji)), Some(rid)) = (reaction_of(ev), ev["event_id"].as_str()) else { continue };
                    let sender = ev["sender"].as_str().unwrap_or("").to_string();
                    // known already (history fetched it, or we looked it up to take it back)
                    let new = self.st.lock().unwrap().reactions.insert(rid.to_string(), (id.to_string(), msg.clone(), emoji.clone(), sender.clone())).is_none();
                    if new {
                        self.event("reaction", json!({"chat": id, "id": msg, "emoji": emoji, "delta": 1, "mine": sender == me}));
                    }
                }
                t if crate::polls::TYPES.contains(&t) && !t.ends_with("start") => {
                    if let Some(m) = self.poll_event(ev).and_then(|start| self.message(id, &start)) {
                        self.event("message_edit", json!({"message": m}));
                    }
                }
                "m.room.message" if rel["rel_type"] == "m.replace" => {
                    let mut edit = ev.clone();
                    edit["content"] = ev["content"]["m.new_content"].clone();
                    edit["event_id"] = rel["event_id"].clone();
                    if let Some(mut m) = self.message(id, &edit) {
                        m["edited"] = json!(true);
                        self.event("message_edit", json!({"message": m}));
                    }
                }
                _ => {
                    if let Some(m) = self.message(id, ev) {
                        self.event("message", json!({"message": m}));
                    }
                }
            }
        }
        // the server's counts win over what plugins.rs counted for the messages above: so a
        // room read here (our receipt comes back in the next sync) or on another device
        // loses its unread count
        let counts = &room["unread_notifications"];
        if let Some(n) = counts["notification_count"].as_i64() {
            let mut chat = chat;
            chat["unread"] = json!(n);
            chat["mentions"] = json!(counts["highlight_count"].as_i64().unwrap_or(0));
            self.event("chat", json!({"chat": chat}));
        }
    }

    /// m.typing of a room: who started (shown) and who stopped.
    fn on_typing(&self, id: &str, room: &Value) {
        let Some(ev) = room["ephemeral"]["events"].as_array().into_iter().flatten().find(|e| e["type"] == "m.typing") else { return };
        let (stopped, started, rm) = {
            let mut st = self.st.lock().unwrap();
            let me = st.me.clone();
            let now: Vec<String> = ev["content"]["user_ids"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|u| *u != me).map(String::from).collect();
            let rm = st.rooms.entry(id.to_string()).or_default();
            let before = std::mem::replace(&mut rm.typing, now.clone());
            (before.iter().any(|u| !now.contains(u)) && now.is_empty(), now.into_iter().find(|u| !before.contains(u)), rm.clone())
        };
        if let Some(u) = started {
            self.event("typing", json!({"chat": id, "name": rm.name_of(&u), "typing": true}));
        } else if stopped {
            self.event("typing", json!({"chat": id, "name": "", "typing": false}));
        }
    }

    /// A poll response or end, counted. Gives the poll's start event when it is known, to
    /// show the poll again.
    fn poll_event(&self, ev: &Value) -> Option<Value> {
        let sender = ev["sender"].as_str().unwrap_or("");
        let mut st = self.st.lock().unwrap();
        let poll = if let Some((poll, answers)) = crate::polls::response_of(ev) {
            let ts = ev["origin_server_ts"].as_i64().unwrap_or(0);
            st.tallies.entry(poll.clone()).or_default().vote(sender, ts, answers);
            poll
        } else {
            let poll = crate::polls::end_of(ev)?;
            // only who started the poll can end it (when we know who that was)
            if st.polls.get(&poll).is_some_and(|(_, start)| start["sender"] != sender) {
                return None;
            }
            st.tallies.entry(poll.clone()).or_default().closed = true;
            poll
        };
        st.polls.get(&poll).map(|(_, start)| start.clone())
    }

    /// A timeline event as a message in the protocol's shape (None: not something to show).
    fn message(&self, room: &str, ev: &Value) -> Option<Value> {
        let (me, my_name, rm) = {
            let st = self.st.lock().unwrap();
            (st.me.clone(), st.my_name.clone(), st.rooms.get(room).cloned().unwrap_or_default())
        };
        let sender = ev["sender"].as_str().unwrap_or("").to_string();
        let name = rm.name_of(&sender);
        let c = &ev["content"];
        let mut ents: Vec<Entity> = Vec::new();
        let mut media: Vec<Value> = Vec::new();
        let mut poll: Option<Value> = None;
        let (text, kind) = match ev["type"].as_str()? {
            "m.room.message" => {
                // an edit is not a message of its own (on_room passes on its new text)
                if c["m.relates_to"]["rel_type"] == "m.replace" {
                    return None;
                }
                let mut body = strip_reply_fallback(c["body"].as_str()?);
                // the formatted text, when there is one: bold, links, lists, quotes…
                if let Some(html) = c["formatted_body"].as_str().filter(|_| c["format"] == "org.matrix.custom.html") {
                    let (plain, e) = format::html_entities(html);
                    if !plain.trim().is_empty() {
                        body = plain;
                        ents = e;
                    }
                }
                let msgtype = c["msgtype"].as_str().unwrap_or("m.text");
                // a picture or file: shown as such, with its caption when it has one
                if let Some(md) = ["m.image", "m.video", "m.audio", "m.file"].contains(&msgtype).then(|| self.media(msgtype, c)).flatten() {
                    media.push(md);
                    if !has_caption(c) {
                        body.clear();
                        ents.clear();
                    }
                }
                let text = match msgtype {
                    _ if !media.is_empty() => body,
                    "m.emote" => {
                        let prefix = format!("* {name} ");
                        ents = format::shift(std::mem::take(&mut ents), format::u16_len(&prefix) as isize);
                        format!("{prefix}{body}")
                    }
                    "m.image" => format!("[{}] {body}", tr!("image")),
                    "m.video" => format!("[{}] {body}", tr!("video")),
                    "m.audio" => format!("[{}] {body}", tr!("audio")),
                    "m.file" => format!("[{}] {body}", tr!("file")),
                    "m.location" => match c["geo_uri"].as_str().and_then(geo) {
                        Some((lat, lon)) => format!("📍 https://www.openstreetmap.org/?mlat={lat}&mlon={lon}#map=16/{lat}/{lon}"),
                        None => body,
                    },
                    _ => body,
                };
                (text, "msg")
            }
            "m.sticker" => match self.media("m.sticker", c) {
                Some(md) => {
                    media.push(md);
                    (String::new(), "msg")
                }
                None => (format!("[sticker] {}", c["body"].as_str().unwrap_or("")), "msg"),
            },
            t if crate::polls::TYPES.contains(&t) => {
                let p = crate::polls::start_of(ev)?;
                let id = ev["event_id"].as_str().unwrap_or("").to_string();
                let mut st = self.st.lock().unwrap();
                st.polls.insert(id.clone(), (room.to_string(), ev.clone()));
                poll = Some(crate::polls::shown(&p, &st.tallies.get(&id).cloned().unwrap_or_default(), &me));
                (p.question, "msg")
            }
            "m.room.encrypted" => (tr!("🔒 An encrypted message: MultiZilla can't read end-to-end encrypted Matrix rooms yet.").to_string(), "service"),
            _ => return None,
        };
        // a message in a thread: remembered (with its root), and shown as an answer to the
        // root unless it answers another message of the thread itself
        let rel = &c["m.relates_to"];
        let mut reply_to = rel["m.in_reply_to"]["event_id"].clone();
        if let (Some(root), Some(id)) = (thread_of(ev), ev["event_id"].as_str()) {
            let mut st = self.st.lock().unwrap();
            st.threads.insert(id.to_string(), root.clone());
            st.threads.insert(root.clone(), root.clone());
            if rel["is_falling_back"].as_bool().unwrap_or(true) || reply_to.is_null() {
                reply_to = json!(root);
            }
        }
        let lower = text.to_lowercase();
        let mentioned = sender != me
            && ((!my_name.is_empty() && lower.contains(&my_name.to_lowercase())) || lower.contains(&localpart(&me).to_lowercase()));
        Some(json!({
            "chat": room,
            "id": ev["event_id"],
            "date": ev["origin_server_ts"].as_i64().unwrap_or_else(now_ms) / 1000,
            "sender": name,
            "sender_id": sender,
            "out": sender == me,
            "text": text,
            "entities": format::entities_to_json(&ents),
            "kind": kind,
            "mentioned": mentioned,
            "reply_to": reply_to,
            "media": media,
            "poll": poll,
            "pinned": ev["event_id"].as_str().is_some_and(|e| rm.pinned.iter().any(|p| p == e)),
        }))
    }
}


/// Reads the browser's request to the one-off address and answers it with a short page.
/// Gives the login token when the request carries one.
async fn answer_sso(sock: &mut tokio::net::TcpStream) -> Option<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buf = vec![0u8; 8192];
    let mut len = 0;
    while len < buf.len() {
        let n = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf[len..])).await.ok()?.ok()?;
        if n == 0 {
            break;
        }
        len += n;
        if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let token = sso_token_of(&String::from_utf8_lossy(&buf[..len]));
    let (title, text) = if token.is_some() {
        (tr!("Logged in"), tr!("You are logged in to Matrix. You can close this tab and go back to MultiZilla."))
    } else {
        (tr!("Not logged in"), tr!("No login token came back. Try again in MultiZilla."))
    };
    let page = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>MultiZilla</title></head>\
         <body style=\"font-family:sans-serif;margin:3em\"><h1>{title}</h1><p>{text}</p></body></html>"
    );
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = sock.write_all(reply.as_bytes()).await;
    let _ = sock.shutdown().await;
    token
}

/// The loginToken in the first line of a request such as `GET /sso?loginToken=abc HTTP/1.1`.
fn sso_token_of(request: &str) -> Option<String> {
    let path = request.lines().next()?.split(' ').nth(1)?;
    let url = reqwest::Url::parse(&format!("http://127.0.0.1{path}")).ok()?;
    if url.path() != "/sso" {
        return None;
    }
    url.query_pairs().find(|(k, _)| k == "loginToken").map(|(_, v)| v.into_owned()).filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticker_packs() {
        let p = json!({"pack": {"usage": ["emoticon"]}, "images": {
            "wave": {"url": "mxc://a/1"}, "cat": {"url": "mxc://a/2", "usage": ["sticker"]}, "bad": {"url": "https://x"}}});
        let codes: Vec<String> = pack_stickers(&p).into_iter().map(|(c, _)| c).collect();
        assert_eq!(codes, ["cat"]);
        let both = json!({"images": {"wave": {"url": "mxc://a/1"}}});
        assert_eq!(pack_stickers(&both).len(), 1);
    }

    #[test]
    fn finds_the_sso_token() {
        assert_eq!(sso_token_of("GET /sso?loginToken=ab%2Bc HTTP/1.1\r\nHost: x").as_deref(), Some("ab+c"));
        assert_eq!(sso_token_of("GET /favicon.ico HTTP/1.1"), None);
        assert_eq!(sso_token_of("GET /sso HTTP/1.1"), None);
    }

    #[test]
    fn files_in_messages() {
        let c = json!({"msgtype": "m.image", "body": "cat.png", "url": "mxc://matrix.org/AbC",
            "info": {"mimetype": "image/png", "size": 1234, "w": 640, "h": 480, "thumbnail_url": "mxc://matrix.org/t"}});
        let md = media_json("m.image", &c).unwrap();
        assert_eq!((md["kind"].as_str(), md["file"].as_str(), md["width"].as_i64()), (Some("photo"), Some("mxc://matrix.org/AbC"), Some(640)));
        assert_eq!(md["thumb"], "mxc://matrix.org/t");
        assert!(!has_caption(&c));
        // a caption: body is the text, filename the name
        let c = json!({"msgtype": "m.file", "body": "the report", "filename": "r.pdf", "url": "mxc://a.b/c"});
        assert!(has_caption(&c));
        assert_eq!(media_json("m.file", &c).unwrap()["name"], "r.pdf");
        let voice = json!({"url": "mxc://a.b/c", "org.matrix.msc3245.voice": {}, "info": {"duration": 4500}});
        assert_eq!((media_json("m.audio", &voice).unwrap()["kind"].as_str(), media_json("m.audio", &voice).unwrap()["duration"].as_i64()), (Some("voice"), Some(4)));
        // encrypted files (no url) and odd addresses: none
        assert!(media_json("m.image", &json!({"file": {"url": "mxc://a.b/c"}})).is_none());
        assert!(mxc_parts("mxc://a.b/../x").is_none() && mxc_parts("https://a.b/c").is_none());
        assert_eq!((ext_for("cat.PNG", ""), ext_for("", "image/jpeg"), ext_for("x", "odd/type")), ("png".into(), "jpg".into(), "bin".into()));
    }

    #[test]
    fn muted_by_push_rules() {
        let rules = json!({"global": {
            "room": [
                {"rule_id": "!a:x", "enabled": true, "actions": []},
                {"rule_id": "!b:x", "enabled": true, "actions": ["notify"]},
                {"rule_id": "!c:x", "enabled": false, "actions": []},
            ],
            "override": [
                {"rule_id": "!d:x", "enabled": true, "actions": ["dont_notify"], "conditions": [{"kind": "event_match", "key": "room_id", "pattern": "!d:x"}]},
                {"rule_id": ".m.rule.master", "enabled": false, "actions": [], "conditions": []},
                {"rule_id": ".m.rule.suppress_notices", "enabled": true, "actions": [], "conditions": [{"kind": "event_match", "key": "content.msgtype", "pattern": "m.notice"}]},
            ],
        }});
        let mut m: Vec<String> = muted_rooms(&rules).into_iter().collect();
        m.sort();
        assert_eq!(m, ["!a:x", "!d:x"]);
        assert!(muted_rooms(&Value::Null).is_empty());
    }

    #[test]
    fn places() {
        assert_eq!(geo("geo:51.05,3.72;u=35"), Some((51.05, 3.72)));
        assert_eq!(geo("geo:-1.5,2"), Some((-1.5, 2.0)));
        assert_eq!(geo("https://x"), None);
    }

    #[test]
    fn threads_by_root() {
        let ev = json!({"content": {"m.relates_to": {"rel_type": "m.thread", "event_id": "$root", "is_falling_back": true, "m.in_reply_to": {"event_id": "$last"}}}});
        assert_eq!(thread_of(&ev).as_deref(), Some("$root"));
        assert_eq!(thread_of(&json!({"content": {"m.relates_to": {"m.in_reply_to": {"event_id": "$x"}}}})), None);
    }

    #[test]
    fn spaces_are_folders() {
        let mut space = Room::default();
        space.apply(&json!({"type": "m.room.create", "state_key": "", "content": {"type": "m.space"}}));
        space.apply(&json!({"type": "m.room.name", "state_key": "", "content": {"name": "Rust"}}));
        space.apply(&json!({"type": "m.space.child", "state_key": "!a:x", "content": {"via": ["x"]}}));
        space.apply(&json!({"type": "m.space.child", "state_key": "!b:x", "content": {"via": ["x"]}}));
        space.apply(&json!({"type": "m.space.child", "state_key": "!b:x", "content": {}}));
        assert!(space.space);
        assert_eq!(space.children, vec!["!a:x".to_string()]);
        let mut st = State::default();
        st.rooms.insert("!s:x".into(), space);
        assert_eq!(space_of(&st, "!a:x").as_deref(), Some("Rust"));
        assert_eq!(space_of(&st, "!b:x"), None);
        assert!(is_space(&json!({"state": {"events": [{"type": "m.room.create", "content": {"type": "m.space"}}]}})));
    }

    #[test]
    fn reactions_roles_and_pictures() {
        let ev = json!({"type": "m.reaction", "content": {"m.relates_to": {"rel_type": "m.annotation", "event_id": "$m", "key": "👍"}}});
        assert_eq!(reaction_of(&ev), Some(("$m".into(), "👍".into())));
        assert_eq!(reaction_of(&json!({"type": "m.room.message"})), None);
        let counted = count_reactions([("👍", false), ("🎉", false), ("👍", true)].into_iter());
        assert_eq!(json!(counted), json!([{"emoji": "👍", "count": 2, "mine": true}, {"emoji": "🎉", "count": 1, "mine": false}]));

        let mut rm = Room::default();
        rm.apply(&json!({"type": "m.room.power_levels", "state_key": "", "content": {"users": {"@a:x": 100, "@b:x": 50}, "users_default": 0}}));
        rm.apply(&json!({"type": "m.room.pinned_events", "state_key": "", "content": {"pinned": ["$1", "$2"]}}));
        assert_eq!((rm.role_of("@a:x"), rm.role_of("@b:x"), rm.role_of("@c:x")), ("owner", "admin", "member"));
        assert_eq!(rm.pinned, ["$1", "$2"]);

        // 3×2 PNG and GIF headers, and a JPEG with a start of frame of 640×480
        let png = [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &[0, 0, 0, 3, 0, 0, 0, 2]].concat();
        assert_eq!(image_size(&png), Some((3, 2)));
        assert_eq!(image_size(b"GIF89a\x03\0\x02\0"), Some((3, 2)));
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 4, 0, 0, 0xff, 0xc0, 0, 11, 8, 0x01, 0xe0, 0x02, 0x80, 3, 0, 0, 0];
        assert_eq!(image_size(&jpeg), Some((640, 480)));
        assert_eq!(image_size(b"nothing"), None);
        assert_eq!((mime_of("a.JPG"), mime_of("x.ogg"), mime_of("noext")), ("image/jpeg", "audio/ogg", "application/octet-stream"));
    }

    #[test]
    fn names_and_replies() {
        assert_eq!(localpart("@ann:matrix.org"), "ann");
        assert_eq!(strip_reply_fallback("> <@a:b> hello\n> there\n\nmy answer"), "my answer");
        assert_eq!(strip_reply_fallback("plain"), "plain");

        let mut r = Room::default();
        r.apply(&json!({"type": "m.room.member", "state_key": "@ann:x", "content": {"membership": "join", "displayname": "Ann"}}));
        r.heroes = vec!["@ann:x".into(), "@bob:x".into()];
        assert_eq!(r.title("!id:x"), "Ann, bob");
        r.apply(&json!({"type": "m.room.canonical_alias", "content": {"alias": "#room:x"}}));
        assert_eq!(r.title("!id:x"), "#room:x");
        r.apply(&json!({"type": "m.room.name", "content": {"name": "Room"}}));
        assert_eq!(r.title("!id:x"), "Room");
    }
}
