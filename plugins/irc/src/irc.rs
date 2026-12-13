//! IRC, the network ChatZilla was made for: a small client of our own on tokio and rustls
//! (both already in MultiZilla for the other networks), rather than a port of Mozilla's
//! Ambassador/ChatZilla JavaScript or a crate that brings its own TLS stack.
//!
//! IRC is a plugin program of MultiZilla's own (plugins/irc): it speaks the JSON protocol of
//! docs/plugins/README.md over stdin and stdout. MultiZilla's plugins.rs starts it, keeps the
//! messages of the session, counts unread ones and passes the interface's questions on;
//! this program only knows IRC.
//!
//! The servers come with "start" (`config.irc_servers`), out of MultiZilla's settings (plugin-data/irc/config.json)
//! (see Preferences › Networks & accounts › IRC):
//! `[{"name": "Libera", "host": "irc.libera.chat", "port": 6697, "tls": true, "nick": "me",
//! "password": "", "channels": ["#multizilla"]}]`. A password logs in with SASL PLAIN. Several
//! hosts, separated by commas, are tried in turn when one can't be reached.
//!
//! Chats: "irc:<server>/<#channel>" (a group) and "irc:<server>/<nick>" (a private chat);
//! in the protocol without "irc:". The target is folded with the server's CASEMAPPING.
//! IRC keeps no history.
//!
//! What the server tells about itself (005 ISUPPORT: PREFIX, CHANTYPES, CASEMAPPING,
//! CHANMODES) is used for the member list, modes and chat keys. IRCv3: message-tags (reactions,
//! replies), server-time, multi-prefix, away-notify and SASL, as far as the server offers them.
//! Lines go out through a queue that keeps under the servers' flood limits.

use crate::format;
use crate::model::{Chat, Identity};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

type R<T> = Result<T, String>;

/// The network id, and the start of every chat key.
pub const ID: &str = "irc";

/// How many messages keep their server id and sender (for reactions and replies).
const KEEP_IDS: usize = 20_000;

/// The send queue: this many lines at once, then one per `SEND_EVERY` seconds (servers
/// disconnect a client that floods them: "Excess Flood").
const SEND_BURST: f64 = 5.0;
const SEND_EVERY: f64 = 2.0;

/// The longest line IRC allows, without its CRLF.
const LINE_MAX: usize = 510;

#[derive(Clone, Debug, Default)]
struct ServerCfg {
    id: String,
    name: String,
    /// the first host (for messages); `hosts` has them all
    host: String,
    hosts: Vec<String>,
    port: u16,
    tls: bool,
    nick: String,
    password: String,
    channels: Vec<String>,
}

/// How the server compares nicks and channel names (005 CASEMAPPING).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Casemap {
    Ascii,
    /// A-Z and []\~ are a-z and {}|^
    Rfc1459,
    /// as rfc1459 without ~ and ^
    Strict,
}

/// What the server says about itself in 005 (ISUPPORT); until then the usual values.
#[derive(Clone, Debug)]
struct Isupport {
    /// (mode, symbol), highest first: (o, @), (v, +)
    prefix: Vec<(char, char)>,
    chantypes: String,
    casemap: Casemap,
    /// CHANMODES: A (list, always a parameter), B (always), C (only when set), D (never)
    chanmodes: [String; 4],
}

impl Default for Isupport {
    fn default() -> Self {
        Isupport {
            prefix: vec![('q', '~'), ('a', '&'), ('o', '@'), ('h', '%'), ('v', '+')],
            chantypes: "#&!+".into(),
            casemap: Casemap::Rfc1459,
            chanmodes: ["beIq".into(), "k".into(), "flj".into(), "imnpst".into()],
        }
    }
}

impl Isupport {
    /// A nick or channel as the server compares it.
    fn fold(&self, s: &str) -> String {
        s.chars()
            .map(|c| match (c, self.casemap) {
                ('[', Casemap::Rfc1459 | Casemap::Strict) => '{',
                (']', Casemap::Rfc1459 | Casemap::Strict) => '}',
                ('\\', Casemap::Rfc1459 | Casemap::Strict) => '|',
                ('~', Casemap::Rfc1459) => '^',
                _ => c.to_ascii_lowercase(),
            })
            .collect()
    }

    fn same(&self, a: &str, b: &str) -> bool {
        self.fold(a) == self.fold(b)
    }

    fn is_chan(&self, t: &str) -> bool {
        t.chars().next().is_some_and(|c| self.chantypes.contains(c))
    }

    fn symbol(&self, mode: char) -> Option<char> {
        self.prefix.iter().find(|p| p.0 == mode).map(|p| p.1)
    }

    fn is_symbol(&self, c: char) -> bool {
        self.prefix.iter().any(|p| p.1 == c)
    }

    /// The symbols of `modes` in the server's order, highest first ("+@" -> "@+").
    fn sorted(&self, modes: &str) -> String {
        self.prefix.iter().map(|p| p.1).filter(|s| modes.contains(*s)).collect()
    }

    /// owner, admin or member, after the highest symbol
    fn role(&self, modes: &str) -> &'static str {
        let top = modes.chars().next().and_then(|s| self.prefix.iter().find(|p| p.1 == s)).map(|p| p.0);
        match top {
            Some('q' | 'a') => "owner",
            Some('o' | 'h') => "admin",
            _ => "member",
        }
    }

    /// The tokens of one 005 line ("PREFIX=(ov)@+", "CHANTYPES=#", …).
    fn apply(&mut self, tokens: &[String]) {
        for t in tokens {
            let (k, v) = t.split_once('=').unwrap_or((t, ""));
            match k {
                "PREFIX" => {
                    if let Some((modes, syms)) = v.strip_prefix('(').and_then(|r| r.split_once(')')) {
                        let list: Vec<(char, char)> = modes.chars().zip(syms.chars()).collect();
                        if !list.is_empty() {
                            self.prefix = list;
                        }
                    }
                }
                "CHANTYPES" => self.chantypes = v.to_string(),
                "CASEMAPPING" => {
                    self.casemap = match v {
                        "ascii" => Casemap::Ascii,
                        "rfc1459-strict" => Casemap::Strict,
                        _ => Casemap::Rfc1459,
                    }
                }
                "CHANMODES" => {
                    let parts: Vec<&str> = v.split(',').collect();
                    for (i, p) in parts.iter().take(4).enumerate() {
                        self.chanmodes[i] = p.to_string();
                    }
                }
                _ => {}
            }
        }
    }

    /// "+ov-k", ["a", "b", "key"] -> (true, 'o', Some("a")), (true, 'v', Some("b")), (false, 'k', Some("key"))
    fn modes(&self, spec: &str, args: &[String]) -> Vec<(bool, char, Option<String>)> {
        let mut out = Vec::new();
        let mut args = args.iter();
        let mut plus = true;
        for c in spec.chars() {
            match c {
                '+' => plus = true,
                '-' => plus = false,
                _ => {
                    let takes = self.symbol(c).is_some()
                        || self.chanmodes[0].contains(c)
                        || self.chanmodes[1].contains(c)
                        || (plus && self.chanmodes[2].contains(c));
                    out.push((plus, c, if takes { args.next().cloned() } else { None }));
                }
            }
        }
        out
    }
}

/// A WHOIS on its way: what the server answered so far.
#[derive(Default)]
struct Whois {
    nick: String,
    user: String,
    host: String,
    real: String,
    server: String,
    channels: String,
    account: String,
    idle: Option<i64>,
    signon: Option<i64>,
    away: Option<String>,
    oper: bool,
    secure: bool,
    error: Option<String>,
    done: bool,
}

#[derive(Default)]
struct Conn {
    tx: Option<mpsc::UnboundedSender<String>>,
    nick: String,
    connected: bool,
    /// one per start: a connection of an older start stops by itself
    generation: u64,
    /// the server passes IRCv3 message tags on (CAP message-tags): reactions as TAGMSG
    tags: bool,
    /// the capabilities of CAP LS so far (it may take several lines)
    offered: String,
    isup: Isupport,
    /// the length of our own "nick!user@host", once a JOIN of ours showed it
    me_prefix: usize,
    /// folded nicks that are away (away-notify, 301)
    away: HashSet<String>,
    /// folded nick -> a WHOIS that waits for its answer
    whois: HashMap<String, Whois>,
    /// the topic of a channel until 333 says who set it
    topic_wait: HashMap<String, String>,
    /// the last CTCP answer (ms): one per 2 seconds, so a CTCP flood can't flood us off
    last_ctcp: i64,
    /// 005 MONITOR: the server tells when watched nicks come and go (with its limit);
    /// None: ISON every minute instead
    monitor: Option<usize>,
    /// folded nicks on the server's MONITOR list
    watched: HashSet<String>,
    /// folded nick -> online, as far as known (MONITOR, ISON, what they did)
    online: HashMap<String, bool>,
}

/// A server's channel list (LIST), kept for a while: searching filters it here.
#[derive(Default)]
struct ChanList {
    /// channel, users, topic
    rooms: Vec<(String, u64, String)>,
    done: bool,
    /// unix seconds of the LIST
    at: i64,
    /// the server refused (RPL_TRYAGAIN and the like)
    error: Option<String>,
}

/// What a reaction to a message needs: where it was, the server's id for it, who wrote it.
struct Sent {
    srv: String,
    msgid: Option<String>,
    sender: String,
}

/// A member of a channel: the nick as written, and its mode symbols ("@+").
type Members = BTreeMap<String, (String, String)>;

#[derive(Default)]
struct State {
    servers: HashMap<String, Conn>,
    /// server id -> its channel list
    lists: HashMap<String, ChanList>,
    /// the chats so far (for titles, and to join again after reconnecting); unread counts
    /// and history are kept by plugins.rs
    chats: HashMap<String, Chat>,
    /// channel key -> folded nick -> member
    names: HashMap<String, Members>,
    topics: HashMap<String, String>,
    /// channel key -> its key (+k), to join again after reconnecting
    chan_keys: HashMap<String, String>,
    seq: u64,
    generation: u64,
    /// our message id -> where it came from; (server, msgid) -> our message id
    sent: HashMap<String, Sent>,
    by_msgid: HashMap<(String, String), String>,
    sent_order: VecDeque<String>,
}

impl State {
    fn isup(&self, srv: &str) -> Isupport {
        self.servers.get(srv).map(|c| c.isup.clone()).unwrap_or_default()
    }

    /// "libera/#rust": the chat id of a target, folded
    fn chat_id(&self, srv: &str, target: &str) -> String {
        format!("{srv}/{}", self.isup(srv).fold(target))
    }

    fn key(&self, srv: &str, target: &str) -> String {
        format!("{ID}:{}", self.chat_id(srv, target))
    }
}

pub struct Irc {
    /// what MultiZilla's settings say about IRC ("config" of "start"): irc_servers, irc_joins
    cfg: Mutex<Value>,
    /// answers and events to plugins.rs, one JSON object per string
    out: mpsc::UnboundedSender<String>,
    st: Mutex<State>,
}

/// Starts the plugin: questions come in on the returned channel, answers and events go out on `out`.
pub fn spawn(out: mpsc::UnboundedSender<String>) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let irc = Arc::new(Irc { cfg: Mutex::new(Value::Null), out, st: Mutex::new(State::default()) });
    tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            let Ok(q) = serde_json::from_str::<Value>(&line) else { continue };
            let method = q.get("method").and_then(Value::as_str).unwrap_or("").to_string();
            if method == "stop" {
                break;
            }
            let params = q.get("params").cloned().unwrap_or(Value::Null);
            let id = q.get("id").cloned();
            fn answer(irc: &Irc, id: Option<Value>, r: R<Value>) {
                if let Some(n) = id {
                    let answer = match r {
                        Ok(v) => json!({"id": n, "result": v}),
                        Err(e) => json!({"id": n, "error": e}),
                    };
                    let _ = irc.out.send(answer.to_string());
                }
            }
            // the channel list and WHOIS wait for the server: their own task, so other
            // requests go on (everything else stays in order)
            if method == "act" && (params["op"] == "directory" || params["op"] == "whois") {
                let irc = irc.clone();
                tokio::spawn(async move {
                    let r = irc.handle(&method, &params).await;
                    answer(&irc, id, r);
                });
                continue;
            }
            let r = irc.handle(&method, &params).await;
            answer(&irc, id, r);
        }
        // "stop", or plugins.rs let go of us
        irc.stop();
    });
    tx
}

/// The servers in `config` ({"irc_servers": [...]}).
fn servers_in(cfg: &Value) -> Vec<ServerCfg> {
    let list = cfg.get("irc_servers").and_then(Value::as_array).cloned().unwrap_or_default();
    list.iter()
        .filter_map(|s| {
            let field = s.get("host").and_then(Value::as_str)?.trim();
            let hosts: Vec<String> = field
                .split([',', ' '])
                .map(|h| h.trim().to_string())
                .filter(|h| !h.is_empty())
                .collect();
            let host = hosts.first()?.clone();
            // without a name: the whole field, as Preferences and config.rs make the id
            let name = s.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or(field).to_string();
            let tls = s.get("tls").and_then(Value::as_bool).unwrap_or(true);
            Some(ServerCfg {
                id: slug(&name),
                name,
                port: s.get("port").and_then(Value::as_u64).map(|p| p as u16).unwrap_or(if tls { 6697 } else { 6667 }),
                tls,
                host,
                hosts,
                nick: s.get("nick").and_then(Value::as_str).filter(|n| !n.is_empty()).unwrap_or("MultiZilla").to_string(),
                password: s.get("password").and_then(Value::as_str).unwrap_or("").to_string(),
                channels: s
                    .get("channels")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect())
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// "irc:libera/#chan" -> "libera/#chan"
fn local(key: &str) -> &str {
    key.strip_prefix("irc:").unwrap_or(key)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

use mz_core::slug;

/// mIRC colours, bold, italics and underline: gone (the text stays)
fn strip_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x02' | '\x0f' | '\x16' | '\x1d' | '\x1f' | '\x1e' | '\x11' => {}
            '\x03' => {
                for _ in 0..2 {
                    if it.peek().is_some_and(|d| d.is_ascii_digit()) {
                        it.next();
                    }
                }
                if it.peek() == Some(&',') {
                    let mut look = it.clone();
                    look.next();
                    if look.peek().is_some_and(|d| d.is_ascii_digit()) {
                        it.next();
                        for _ in 0..2 {
                            if it.peek().is_some_and(|d| d.is_ascii_digit()) {
                                it.next();
                            }
                        }
                    }
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// Windows-1252 at 0x80–0x9F; the rest of the byte range is Latin-1.
const CP1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š',
    '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// A line off the wire: UTF-8, and otherwise Windows-1252 (what older clients send), so a
/// line in another encoding shows instead of breaking the connection.
fn decode(bytes: &[u8]) -> String {
    let mut end = bytes.len();
    while end > 0 && matches!(bytes[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    let bytes = &bytes[..end];
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| if (0x80..0xa0).contains(&b) { CP1252[(b - 0x80) as usize] } else { b as char }).collect(),
    }
}

/// A tag value as IRCv3 writes it (";" "\:", space "\s", "\" "\\").
fn escape_tag(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars() {
        match c {
            ';' => out.push_str("\\:"),
            ' ' => out.push_str("\\s"),
            '\\' => out.push_str("\\\\"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out
}

fn unescape_tag(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some(':') => out.push(';'),
            Some('s') => out.push(' '),
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some(x) => out.push(x),
            None => {}
        }
    }
    out
}

/// One line from the server.
struct Line {
    tags: HashMap<String, String>,
    /// "nick!user@host" or a server name
    prefix: String,
    nick: String,
    cmd: String,
    params: Vec<String>,
}

fn parse(line: &str) -> Line {
    let mut rest = line;
    let mut tags = HashMap::new();
    if let Some(r) = rest.strip_prefix('@') {
        let (t, r) = r.split_once(' ').unwrap_or((r, ""));
        for tag in t.split(';').filter(|x| !x.is_empty()) {
            let (k, v) = tag.split_once('=').unwrap_or((tag, ""));
            tags.insert(k.to_string(), unescape_tag(v));
        }
        rest = r.trim_start();
    }
    let mut prefix = "";
    if let Some(r) = rest.strip_prefix(':') {
        let (p, r) = r.split_once(' ').unwrap_or((r, ""));
        prefix = p;
        rest = r;
    }
    let nick = prefix.split('!').next().unwrap_or("").to_string();
    let (head, trailing) = match rest.split_once(" :") {
        Some((h, t)) => (h, Some(t)),
        None => (rest, None),
    };
    let mut parts = head.split_whitespace().map(String::from);
    let cmd = parts.next().unwrap_or_default().to_uppercase();
    let mut params: Vec<String> = parts.collect();
    if let Some(t) = trailing {
        params.push(t.to_string());
    }
    Line { tags, prefix: prefix.to_string(), nick, cmd, params }
}

/// The capabilities to ask for out of what CAP LS offers ("sasl=PLAIN,EXTERNAL message-tags …").
fn wanted_caps(offered: &str, sasl: bool) -> Vec<&'static str> {
    let has = |cap: &str| offered.split_whitespace().any(|c| c.split('=').next() == Some(cap));
    let mut want: Vec<&'static str> = ["message-tags", "server-time", "multi-prefix", "away-notify"].into_iter().filter(|c| has(c)).collect();
    if sasl && has("sasl") {
        want.push("sasl");
    }
    want
}

/// The time of a message: the server's (server-time, for a bouncer's playback), else now.
fn time_of(tags: &HashMap<String, String>) -> i64 {
    tags.get("time")
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .map(|t| t.timestamp())
        .filter(|t| *t > 0)
        .unwrap_or_else(now)
}

/// The send queue's pace: SEND_BURST lines at once, then one per SEND_EVERY seconds.
struct Throttle {
    tokens: f64,
    at: Instant,
}

impl Throttle {
    fn new(at: Instant) -> Self {
        Throttle { tokens: SEND_BURST, at }
    }

    /// How long to wait before the next line may go out at `now`.
    fn wait(&mut self, now: Instant) -> Duration {
        self.tokens = (self.tokens + now.saturating_duration_since(self.at).as_secs_f64() / SEND_EVERY).min(SEND_BURST);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            return Duration::ZERO;
        }
        let wait = Duration::from_secs_f64((1.0 - self.tokens) * SEND_EVERY);
        self.tokens = 0.0;
        self.at = now + wait;
        wait
    }
}

/// Lines the server needs at once (registration, keep-alive): not held back by the queue.
fn urgent(line: &str) -> bool {
    ["PONG", "PING", "CAP ", "AUTHENTICATE", "NICK ", "USER ", "PASS ", "QUIT"].iter().any(|p| line.starts_with(p))
}

/// `text` in pieces of at most `max` bytes: at a space where there is one in the second
/// half, otherwise on a character boundary.
fn split_text(text: &str, max: usize) -> Vec<String> {
    let max = max.max(16);
    let mut out = Vec::new();
    let mut rest = text;
    while rest.len() > max {
        let mut cut = max;
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        match rest[..cut].rfind(' ').filter(|&i| i >= max / 2) {
            Some(i) => {
                out.push(rest[..i].to_string());
                rest = &rest[i + 1..];
            }
            None => {
                out.push(rest[..cut].to_string());
                rest = &rest[cut..];
            }
        }
    }
    if !rest.is_empty() || out.is_empty() {
        out.push(rest.to_string());
    }
    out
}

/// The CTCP request inside a message ("\x01VERSION\x01" -> ("VERSION", "")).
fn ctcp(text: &str) -> Option<(String, String)> {
    let inner = text.strip_prefix('\x01')?;
    let inner = inner.strip_suffix('\x01').unwrap_or(inner);
    let (cmd, arg) = inner.split_once(' ').unwrap_or((inner, ""));
    Some((cmd.to_uppercase(), arg.to_string()))
}

/// "5 min" / "2 h 10 min" / "3 days": how long, for WHOIS.
fn span(secs: i64) -> String {
    let (d, h, m) = (secs / 86400, secs % 86400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else if m > 0 {
        format!("{m} min")
    } else {
        format!("{secs} s")
    }
}

fn local_time(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

impl Irc {
    /// One event to plugins.rs.
    fn event(&self, kind: &str, mut fields: Value) {
        fields["event"] = json!(kind);
        let _ = self.out.send(fields.to_string());
    }

    /// What MultiZilla asks (docs/plugins/README.md): the answer, or an error text for the user.
    async fn handle(self: &Arc<Self>, method: &str, p: &Value) -> R<Value> {
        let chat = p.get("chat").and_then(Value::as_str);
        match method {
            "start" => {
                *self.cfg.lock().unwrap() = p.get("config").cloned().unwrap_or(Value::Null);
                self.start();
                Ok(Value::Null)
            }
            // MultiZilla's settings changed (the /notify list): watch accordingly
            "config" => {
                if let Some(values) = p.get("values").and_then(Value::as_object) {
                    let mut cfg = self.cfg.lock().unwrap();
                    if !cfg.is_object() {
                        *cfg = json!({});
                    }
                    for (k, v) in values {
                        cfg[k] = v.clone();
                    }
                }
                for srv in self.servers() {
                    self.watch(&srv.id);
                }
                Ok(Value::Null)
            }
            "send" => {
                // **bold** and the like as IRC's own codes
                let text = match (p.get("plain").and_then(Value::as_str), p.get("entities")) {
                    (Some(plain), Some(e)) => format::irc_codes(plain, &format::entities_from_json(e)),
                    _ => p.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
                };
                let reply = p.get("reply_to").and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())));
                self.send_text(chat.ok_or("no chat")?, &text, reply.as_deref())
            }
            "react" => {
                let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                self.react(chat.ok_or("no chat")?, &s("id"), &s("emoji"), p.get("add").and_then(Value::as_bool).unwrap_or(true))
            }
            "act" => {
                let op = p.get("op").and_then(Value::as_str).unwrap_or("");
                self.act(op, chat, p.get("args").unwrap_or(&Value::Null)).await
            }
            // MultiZilla keeps this session's messages and the unread counts itself
            "open_chat" | "load_older" | "mark_read" | "typing" | "close_chat" => Ok(Value::Null),
            _ => Err(crate::actions::not_possible("IRC", method)),
        }
    }

    fn servers(&self) -> Vec<ServerCfg> {
        servers_in(&self.cfg.lock().unwrap())
    }

    /// (Re)connects every server in the settings.
    fn start(self: &Arc<Self>) {
        self.stop();
        let generation = {
            let mut st = self.st.lock().unwrap();
            st.generation += 1;
            st.generation
        };
        let servers = self.servers();
        if servers.is_empty() {
            self.state();
        }
        for srv in servers {
            let me = self.clone();
            tokio::spawn(async move { me.run(srv, generation).await });
        }
    }

    fn stop(&self) {
        let mut st = self.st.lock().unwrap();
        st.generation += 1;
        for c in st.servers.values_mut() {
            if let Some(tx) = c.tx.take() {
                let _ = tx.send("QUIT :MultiZilla".into());
            }
            c.connected = false;
        }
    }

    fn current(&self, generation: u64) -> bool {
        self.st.lock().unwrap().generation == generation
    }

    fn state(&self) {
        let st = self.st.lock().unwrap();
        let on = st.servers.values().filter(|c| c.connected).count();
        let all = st.servers.len();
        drop(st);
        let (text, connected) = if all == 0 { (tr!("not connected"), false) } else if on == all { (tr!("connected"), true) } else { (tr!("connecting…"), on > 0) };
        self.event("status", json!({"text": text, "connected": connected}));
    }

    async fn run(self: Arc<Self>, srv: ServerCfg, generation: u64) {
        let mut delay = 5u64;
        let mut attempt = 0usize;
        while self.current(generation) {
            self.st.lock().unwrap().servers.entry(srv.id.clone()).or_default().generation = generation;
            self.state();
            let started = now();
            // several hosts: the next one after a failure
            let host = srv.hosts.get(attempt % srv.hosts.len().max(1)).cloned().unwrap_or_else(|| srv.host.clone());
            if let Err(e) = self.clone().session(&srv, &host, generation).await {
                log::warn!("irc {host}: {e}");
                self.info(&format!("{} ({host}): {e}", srv.name));
            }
            if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                c.connected = false;
                c.tx = None;
                c.whois.clear();
            }
            self.state();
            if !self.current(generation) {
                break;
            }
            attempt += 1;
            if now() - started > 120 {
                delay = 5;
            }
            // another host is tried at once; after a round of all of them, wait longer each time
            if srv.hosts.len() > 1 && !attempt.is_multiple_of(srv.hosts.len()) {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            tokio::time::sleep(Duration::from_secs(delay)).await;
            delay = (delay * 2).min(300);
        }
    }

    async fn session(self: Arc<Self>, srv: &ServerCfg, host: &str, generation: u64) -> R<()> {
        let tcp = tokio::net::TcpStream::connect((host, srv.port)).await.map_err(|e| e.to_string())?;
        if srv.tls {
            let mut roots = rustls::RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            // ring explicitly, as reqwest uses it (the process may also have aws-lc-rs, and then
            // rustls can't pick a default by itself); its post-quantum key exchange doesn't matter here
            #[allow(deprecated)]
            let provider = rustls::crypto::ring::default_provider();
            let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| e.to_string())?;
            let tls = tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp).await.map_err(|e| e.to_string())?;
            self.talk(tls, srv, generation).await
        } else {
            self.talk(tcp, srv, generation).await
        }
    }

    async fn talk<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(self: Arc<Self>, stream: S, srv: &ServerCfg, generation: u64) -> R<()> {
        let (rd, mut wr) = tokio::io::split(stream);
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        {
            let mut st = self.st.lock().unwrap();
            let c = st.servers.entry(srv.id.clone()).or_default();
            c.tx = Some(tx.clone());
            c.nick = srv.nick.clone();
            c.tags = false;
            c.offered.clear();
            c.isup = Isupport::default();
            c.me_prefix = 0;
            c.away.clear();
            c.monitor = None;
            c.watched.clear();
            c.online.clear();
        }
        // what the server can do: SASL, message tags (reactions) and the like, asked for in on_line
        let _ = tx.send("CAP LS 302".into());
        let _ = tx.send(format!("NICK {}", srv.nick));
        let _ = tx.send(format!("USER {} 0 * :MultiZilla", srv.nick.to_lowercase()));
        let writer = tokio::spawn(async move {
            let mut pace = Throttle::new(Instant::now());
            while let Some(line) = rx.recv().await {
                if !urgent(&line) {
                    let wait = pace.wait(Instant::now());
                    if !wait.is_zero() {
                        tokio::time::sleep(wait).await;
                    }
                }
                let quit = line.starts_with("QUIT");
                if wr.write_all(format!("{line}\r\n").as_bytes()).await.is_err() {
                    break;
                }
                let _ = wr.flush().await;
                if quit {
                    break;
                }
            }
        });
        // every minute: the watched nicks (MONITOR in step with the list, or ISON)
        let ticker = {
            let me = self.clone();
            let srv = srv.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    if !me.current(generation) {
                        break;
                    }
                    me.watch(&srv.id);
                }
            })
        };
        let mut rd = BufReader::new(rd);
        let mut buf = Vec::new();
        let mut tries = 0;
        loop {
            if !self.current(generation) {
                break;
            }
            // a quiet connection gets a PING; no answer in time and it is gone. (A line read
            // half when the time is up stays in `buf`: read_until goes on with it.)
            let next = tokio::time::timeout(Duration::from_secs(240), rd.read_until(b'\n', &mut buf)).await;
            match next {
                Ok(Ok(0)) => break,
                Ok(Ok(_)) => {}
                Ok(Err(e)) => return Err(e.to_string()),
                Err(_) => {
                    tries += 1;
                    if tries > 1 {
                        break;
                    }
                    let _ = tx.send("PING :multizilla".into());
                    continue;
                }
            }
            tries = 0;
            let line = decode(&buf);
            buf.clear();
            if !line.is_empty() {
                self.on_line(srv, &tx, &line);
            }
        }
        writer.abort();
        ticker.abort();
        Err(tr!("the connection was closed").into())
    }

    /// A line for MultiZilla's own tab (plugins.rs puts "IRC: " in front).
    fn info(&self, text: &str) {
        self.event("info", json!({"text": text}));
    }

    fn key(&self, srv: &str, target: &str) -> String {
        self.st.lock().unwrap().key(srv, target)
    }

    fn isup(&self, srv: &str) -> Isupport {
        self.st.lock().unwrap().isup(srv)
    }

    /// The chat of a channel or a person, made when first needed.
    fn chat(&self, st: &mut State, srv: &ServerCfg, target: &str) -> Chat {
        let id = st.chat_id(&srv.id, target);
        let key = format!("{ID}:{id}");
        let chan = st.isup(&srv.id).is_chan(target);
        st.chats
            .entry(key.clone())
            .or_insert_with(|| Chat {
                key: key.clone(),
                net: ID.into(),
                id,
                title: target.to_string(),
                kind: if chan { "group" } else { "private" }.into(),
                username: (!chan).then(|| target.to_string()),
                server: Some(srv.name.clone()),
                can_send: true,
                ..Default::default()
            })
            .clone()
    }

    /// A chat as an event: only what IRC knows (no counts: plugins.rs keeps those).
    fn chat_event(&self, c: &Chat) {
        let online = {
            let st = self.st.lock().unwrap();
            let srv = c.id.split('/').next().unwrap_or("");
            let nick = c.id.split_once('/').map(|x| x.1).unwrap_or("");
            st.servers.get(srv).and_then(|x| x.online.get(nick)).copied().unwrap_or(false)
        };
        self.event("chat", json!({"chat": {"id": c.id, "title": c.title, "kind": c.kind, "username": c.username, "server": c.server, "online": online}}));
    }

    /// The nicks to watch on a server: the ones in /notify (MultiZilla's `notify_online`,
    /// "irc_notify" of the config) first, then the people you have a private chat with.
    fn watch_list(&self, srv: &str) -> Vec<String> {
        let prefix = format!("{ID}:{srv}/");
        let notify: Vec<String> = {
            let cfg = self.cfg.lock().unwrap();
            cfg.get("irc_notify").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter_map(|k| k.strip_prefix(&prefix)).map(String::from).collect()
        };
        let st = self.st.lock().unwrap();
        let isup = st.isup(srv);
        let mut out: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        let private = st.chats.values().filter(|c| c.kind == "private" && c.key.starts_with(&prefix)).map(|c| c.title.clone());
        for nick in notify.into_iter().chain(private) {
            if !nick.is_empty() && !isup.is_chan(&nick) && seen.insert(isup.fold(&nick)) {
                out.push(nick);
            }
        }
        out
    }

    /// Keeps the server's MONITOR list in step with `watch_list`, or asks ISON where the
    /// server has no MONITOR.
    fn watch(&self, srv: &str) {
        let want = self.watch_list(srv);
        let (monitor, isup, watched) = {
            let st = self.st.lock().unwrap();
            let Some(c) = st.servers.get(srv).filter(|c| c.connected) else { return };
            (c.monitor, c.isup.clone(), c.watched.clone())
        };
        let Some(limit) = monitor else {
            for nicks in batches(&want, "ISON ") {
                let _ = self.send_raw(srv, format!("ISON {nicks}"));
            }
            return;
        };
        let want: Vec<String> = want.into_iter().take(limit).collect();
        let folded: HashSet<String> = want.iter().map(|n| isup.fold(n)).collect();
        let gone: Vec<String> = watched.iter().filter(|n| !folded.contains(*n)).cloned().collect();
        let new: Vec<String> = want.iter().filter(|n| !watched.contains(&isup.fold(n))).cloned().collect();
        for nicks in batches(&gone, "MONITOR - ") {
            let _ = self.send_raw(srv, format!("MONITOR - {}", nicks.replace(' ', ",")));
        }
        for nicks in batches(&new, "MONITOR + ") {
            let _ = self.send_raw(srv, format!("MONITOR + {}", nicks.replace(' ', ",")));
        }
        if let Some(c) = self.st.lock().unwrap().servers.get_mut(srv) {
            c.watched = folded;
        }
    }

    /// Someone watched came online or went offline: their private chat says so (MultiZilla
    /// notifies when they are on the /notify list).
    fn set_online(&self, srv: &ServerCfg, nick: &str, on: bool) {
        let changed = {
            let mut st = self.st.lock().unwrap();
            let folded = st.isup(&srv.id).fold(nick);
            let Some(c) = st.servers.get_mut(&srv.id) else { return };
            c.online.insert(folded, on) != Some(on)
        };
        if changed {
            let chat = {
                let mut st = self.st.lock().unwrap();
                self.chat(&mut st, srv, nick)
            };
            self.chat_event(&chat);
        }
    }

    /// What someone did says whether they are online (a message, a join: yes; a quit: no),
    /// for the nicks watched; with ISON that comes sooner than the next minute.
    fn hint(&self, srv: &ServerCfg, nick: &str, on: bool) {
        if nick.is_empty() || nick.contains('.') {
            return;
        }
        let isup = self.isup(&srv.id);
        if self.watch_list(&srv.id).iter().any(|n| isup.same(n, nick)) {
            self.set_online(srv, nick, on);
        }
    }

    fn gone(&self, key: &str) {
        self.event("chat_gone", json!({"chat": local(key)}));
    }

    fn me(&self) {
        if let Some(i) = self.identity() {
            self.event("identity", json!({"name": i.name, "username": i.username, "id": i.id}));
        }
    }

    /// A message in the protocol's shape. `date`: the server's time (server-time), else now;
    /// `reply`: our id of the message it answers.
    #[allow(clippy::too_many_arguments)]
    fn message(&self, srv: &ServerCfg, target: &str, sender: &str, text: &str, kind: &str, out: bool, date: Option<i64>, reply: Option<String>) -> Value {
        let my_nick = self.st.lock().unwrap().servers.get(&srv.id).map(|c| c.nick.clone()).unwrap_or_default();
        let (text, entities) = format::irc_entities(text);
        let mut st = self.st.lock().unwrap();
        // ids from the clock on: they stay unique after a restart, next to the kept history
        st.seq = st.seq.max(now() as u64 * 1000) + 1;
        let chat = self.chat(&mut st, srv, target);
        let mentioned = !out && kind == "msg" && !my_nick.is_empty() && text.to_lowercase().contains(&my_nick.to_lowercase());
        let mut m = json!({
            "chat": chat.id, "id": st.seq.to_string(), "date": date.unwrap_or_else(now), "sender": sender, "sender_id": sender.to_lowercase(),
            "out": out, "kind": kind, "text": text, "entities": format::entities_to_json(&entities), "mentioned": mentioned,
        });
        if let Some(r) = reply {
            m["reply_to"] = json!(r);
        }
        m
    }

    fn push(&self, srv: &ServerCfg, target: &str, sender: &str, text: &str, kind: &str, out: bool) {
        let m = self.message(srv, target, sender, text, kind, out, None, None);
        self.event("message", json!({"message": m}));
    }

    /// A line in a channel or private chat from the server or about it ("Topic: …").
    fn service(&self, srv: &ServerCfg, target: &str, text: &str) {
        self.push(srv, target, "", text, "service", false);
    }

    fn on_line(&self, srv: &ServerCfg, tx: &mpsc::UnboundedSender<String>, line: &str) {
        let Line { tags, prefix, nick, cmd, params: p } = parse(line);
        let arg = |i: usize| p.get(i).cloned().unwrap_or_default();
        let last = || p.last().cloned().unwrap_or_default();
        let (me, isup) = {
            let st = self.st.lock().unwrap();
            let c = st.servers.get(&srv.id);
            (c.map(|c| c.nick.clone()).unwrap_or_default(), c.map(|c| c.isup.clone()).unwrap_or_default())
        };
        let is_me = |n: &str| isup.same(n, &me);
        let chan_key = |ch: &str| self.key(&srv.id, ch);
        match cmd.as_str() {
            "PING" => {
                let _ = tx.send(format!("PONG :{}", arg(0)));
            }
            // "CAP * LS * :a b" (more to come) … "CAP * LS :c d": ask for what we use
            "CAP" if arg(1) == "LS" => {
                let more = p.len() > 3 && arg(2) == "*";
                let offered = {
                    let mut st = self.st.lock().unwrap();
                    let c = st.servers.entry(srv.id.clone()).or_default();
                    c.offered.push(' ');
                    c.offered.push_str(&last());
                    if more {
                        return;
                    }
                    std::mem::take(&mut c.offered)
                };
                let want = wanted_caps(&offered, !srv.password.is_empty());
                let _ = tx.send(if want.is_empty() { "CAP END".into() } else { format!("CAP REQ :{}", want.join(" ")) });
            }
            "CAP" if arg(1) == "ACK" => {
                let caps: Vec<String> = arg(2).split_whitespace().map(String::from).collect();
                if caps.iter().any(|c| c == "message-tags") {
                    if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                        c.tags = true;
                    }
                }
                let _ = tx.send(if caps.iter().any(|c| c == "sasl") { "AUTHENTICATE PLAIN".into() } else { "CAP END".to_string() });
            }
            "CAP" if arg(1) == "NAK" => {
                let _ = tx.send("CAP END".into());
            }
            "AUTHENTICATE" if arg(0) == "+" => {
                use base64::Engine;
                let raw = format!("{0}\0{0}\0{1}", srv.nick, srv.password);
                let _ = tx.send(format!("AUTHENTICATE {}", base64::engine::general_purpose::STANDARD.encode(raw)));
            }
            "903" | "904" | "905" | "906" | "907" => {
                if cmd != "903" {
                    self.info(&format!("{}: {}", srv.name, last()));
                }
                let _ = tx.send("CAP END".into());
            }
            // welcome: logged in; join the channels
            "001" => {
                if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                    c.connected = true;
                    c.nick = arg(0);
                }
                self.state();
                self.me();
                for ch in &srv.channels {
                    let _ = tx.send(format!("JOIN {ch}"));
                }
                // channels you joined later in this session too (with their key)
                let extra: Vec<(String, Option<String>)> = {
                    let st = self.st.lock().unwrap();
                    st.chats
                        .values()
                        .filter(|c| c.kind == "group" && c.id.starts_with(&format!("{}/", srv.id)))
                        .map(|c| (c.title.clone(), st.chan_keys.get(&c.key).cloned()))
                        .collect()
                };
                let first = |c: &str| c.split_whitespace().next().unwrap_or("").to_string();
                for (ch, key) in extra.iter().filter(|(c, _)| !srv.channels.iter().any(|x| isup.same(&first(x), c))) {
                    let _ = tx.send(match key {
                        Some(k) => format!("JOIN {ch} {k}"),
                        None => format!("JOIN {ch}"),
                    });
                }
            }
            // what the server can do
            "005" => {
                let tokens: Vec<String> = p.iter().skip(1).take(p.len().saturating_sub(2)).cloned().collect();
                if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                    c.isup.apply(&tokens);
                    for t in &tokens {
                        if let Some(v) = t.strip_prefix("MONITOR") {
                            c.monitor = Some(v.strip_prefix('=').and_then(|n| n.parse().ok()).filter(|n| *n > 0).unwrap_or(usize::MAX));
                        }
                    }
                }
            }
            // nickname in use: try another
            "433" => {
                let next = format!("{}_", if arg(1).is_empty() { srv.nick.clone() } else { arg(1) });
                if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                    c.nick = next.clone();
                }
                let _ = tx.send(format!("NICK {next}"));
            }
            "PRIVMSG" | "NOTICE" => {
                let target = arg(0);
                let mut text = arg(1);
                if let Some(a) = text.strip_prefix("\x01ACTION ").map(|s| s.trim_end_matches('\x01').to_string()) {
                    text = format!("* {nick} {a}");
                } else if let Some((what, rest)) = ctcp(&text) {
                    self.on_ctcp(srv, tx, &nick, &what, &rest, cmd == "NOTICE");
                    return;
                }
                if nick.is_empty() || (cmd == "NOTICE" && (nick.contains('.') || target == "*" || target.eq_ignore_ascii_case("AUTH"))) {
                    // the server itself
                    self.info(&format!("{}: {}", srv.name, strip_codes(&text)));
                    return;
                }
                if cmd == "NOTICE" {
                    text = format!("[notice] {text}");
                }
                self.hint(srv, &nick, true);
                let chat = if isup.is_chan(&target) { target } else { nick.clone() };
                let reply = tags.get("+draft/reply").and_then(|r| self.st.lock().unwrap().by_msgid.get(&(srv.id.clone(), r.clone())).cloned());
                let m = self.message(srv, &chat, &nick, &text, "msg", false, Some(time_of(&tags)), reply);
                self.remember(srv, &m, tags.get("msgid").cloned(), &nick);
                self.event("message", json!({"message": m}));
            }
            // IRCv3 reactions: "@+draft/reply=<msgid>;+draft/react=👍 TAGMSG #chan"
            // (+draft/unreact takes one back)
            "TAGMSG" => {
                let (emoji, delta) = match (tags.get("+draft/react"), tags.get("+draft/unreact")) {
                    (Some(e), _) => (e.clone(), 1),
                    (None, Some(e)) => (e.clone(), -1),
                    _ => return,
                };
                let Some(reply) = tags.get("+draft/reply") else { return };
                let target = arg(0);
                let chat = if isup.is_chan(&target) { target } else { nick.clone() };
                let (id, chat) = {
                    let st = self.st.lock().unwrap();
                    (st.by_msgid.get(&(srv.id.clone(), reply.clone())).cloned(), st.chat_id(&srv.id, &chat))
                };
                if let (Some(id), false) = (id, emoji.is_empty()) {
                    self.event("reaction", json!({"chat": chat, "id": id, "emoji": emoji, "delta": delta, "mine": is_me(&nick)}));
                }
            }
            "JOIN" => {
                let ch = arg(0);
                let key = chan_key(&ch);
                if is_me(&nick) {
                    let chat = {
                        let mut st = self.st.lock().unwrap();
                        st.names.insert(key, BTreeMap::new());
                        if let Some(c) = st.servers.get_mut(&srv.id) {
                            // how long our "nick!user@host" is: long lines are cut to fit
                            c.me_prefix = prefix.len();
                        }
                        self.chat(&mut st, srv, &ch)
                    };
                    self.chat_event(&chat);
                } else {
                    self.hint(srv, &nick, true);
                    self.st.lock().unwrap().names.entry(key).or_default().insert(isup.fold(&nick), (nick.clone(), String::new()));
                    if self.show_joins() {
                        self.push(srv, &ch, &nick, &nick, "join", false);
                    }
                }
            }
            "PART" | "KICK" => {
                let ch = arg(0);
                let who = if cmd == "KICK" { arg(1) } else { nick.clone() };
                let reason = if cmd == "KICK" { arg(2) } else { arg(1) };
                let key = chan_key(&ch);
                if is_me(&who) {
                    let mut st = self.st.lock().unwrap();
                    st.names.remove(&key);
                    if st.chats.remove(&key).is_some() {
                        drop(st);
                        self.gone(&key);
                    }
                    if cmd == "KICK" {
                        self.info(&format!("{}: {nick} kicked you out of {ch}{}", srv.name, if reason.is_empty() { String::new() } else { format!(" ({reason})") }));
                    }
                } else {
                    if let Some(n) = self.st.lock().unwrap().names.get_mut(&key) {
                        n.remove(&isup.fold(&who));
                    }
                    // a kick always shows (it is about the channel); a part only when wanted
                    if cmd == "KICK" {
                        let why = if reason.is_empty() { String::new() } else { format!(": {reason}") };
                        self.push(srv, &ch, &who, &format!("{who} (kicked by {nick}{why})"), "part", false);
                    } else if self.show_joins() {
                        let text = if reason.is_empty() { who.clone() } else { format!("{who} ({reason})") };
                        self.push(srv, &ch, &who, &text, "part", false);
                    }
                }
            }
            "QUIT" => {
                let reason = arg(0);
                let chans: Vec<String> = {
                    let mut st = self.st.lock().unwrap();
                    let mine = format!("{ID}:{}/", srv.id);
                    let folded = isup.fold(&nick);
                    let mut out = Vec::new();
                    for (k, n) in st.names.iter_mut() {
                        if k.starts_with(&mine) && n.remove(&folded).is_some() {
                            out.push(k.clone());
                        }
                    }
                    if let Some(c) = st.servers.get_mut(&srv.id) {
                        c.away.remove(&folded);
                    }
                    out.into_iter().filter_map(|k| st.chats.get(&k).map(|c| c.title.clone())).collect()
                };
                self.hint(srv, &nick, false);
                if self.show_joins() {
                    let text = if reason.is_empty() { nick.clone() } else { format!("{nick} ({reason})") };
                    for ch in chans {
                        self.push(srv, &ch, &nick, &text, "part", false);
                    }
                }
            }
            "NICK" => {
                let new = arg(0);
                self.hint(srv, &nick, false);
                self.hint(srv, &new, true);
                if is_me(&nick) {
                    if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                        c.nick = new.clone();
                        if c.me_prefix > 0 {
                            c.me_prefix = (c.me_prefix + new.len()).saturating_sub(nick.len());
                        }
                    }
                    self.me();
                }
                let mut st = self.st.lock().unwrap();
                let (old, folded) = (isup.fold(&nick), isup.fold(&new));
                for n in st.names.values_mut() {
                    if let Some((_, mode)) = n.remove(&old) {
                        n.insert(folded.clone(), (new.clone(), mode));
                    }
                }
                if let Some(c) = st.servers.get_mut(&srv.id) {
                    if c.away.remove(&old) {
                        c.away.insert(folded);
                    }
                }
            }
            // a channel's modes: ops and voices in the member list, and a line in the channel
            "MODE" => {
                let target = arg(0);
                if !isup.is_chan(&target) {
                    return;
                }
                let key = chan_key(&target);
                let changes = isup.modes(&arg(1), p.get(2..).unwrap_or(&[]));
                {
                    let mut st = self.st.lock().unwrap();
                    if let Some(n) = st.names.get_mut(&key) {
                        for (plus, mode, param) in &changes {
                            let (Some(sym), Some(who)) = (isup.symbol(*mode), param) else { continue };
                            if let Some((_, modes)) = n.get_mut(&isup.fold(who)) {
                                let mut set: String = modes.chars().filter(|c| *c != sym).collect();
                                if *plus {
                                    set.push(sym);
                                }
                                *modes = isup.sorted(&set);
                            }
                        }
                    }
                }
                let by = if nick.is_empty() { prefix.clone() } else { nick.clone() };
                self.service(srv, &target, &format!("{by} sets mode {}", p[1..].join(" ")));
            }
            // away-notify: someone went away or came back
            "AWAY" => {
                let folded = isup.fold(&nick);
                if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                    if p.is_empty() || arg(0).is_empty() {
                        c.away.remove(&folded);
                    } else {
                        c.away.insert(folded);
                    }
                }
            }
            // names list: "353 me = #chan :@op +voice nick" (multi-prefix: "@+nick")
            "353" => {
                let key = chan_key(&arg(2));
                let mut st = self.st.lock().unwrap();
                let n = st.names.entry(key).or_default();
                for w in arg(3).split_whitespace() {
                    let mode: String = w.chars().take_while(|c| isup.is_symbol(*c)).collect();
                    let nick = &w[mode.len()..];
                    // userhost-in-names: "nick!user@host"
                    let nick = nick.split('!').next().unwrap_or(nick);
                    n.insert(isup.fold(nick), (nick.to_string(), isup.sorted(&mode)));
                }
            }
            // the topic, when joining; 333 then says who set it, and both show as one line
            "332" => {
                let (ch, topic) = (arg(1), strip_codes(&arg(2)));
                let mut st = self.st.lock().unwrap();
                let key = st.key(&srv.id, &ch);
                st.topics.insert(key, topic);
                if let Some(c) = st.servers.get_mut(&srv.id) {
                    c.topic_wait.insert(isup.fold(&ch), arg(2));
                }
            }
            "333" => {
                let ch = arg(1);
                let topic = self.st.lock().unwrap().servers.get_mut(&srv.id).and_then(|c| c.topic_wait.remove(&isup.fold(&ch)));
                if let Some(topic) = topic {
                    let who = arg(2).split('!').next().unwrap_or("").to_string();
                    let when = arg(3).parse::<i64>().map(local_time).unwrap_or_default();
                    self.service(srv, &ch, &format!("Topic: {topic} (set by {who}{}{when})", if when.is_empty() { "" } else { ", " }));
                }
            }
            "TOPIC" => {
                let ch = arg(0);
                self.st.lock().unwrap().topics.insert(chan_key(&ch), strip_codes(&arg(1)));
                self.push(srv, &ch, &nick, &format!("{nick} set the topic: {}", arg(1)), "service", false);
            }
            // the ban list (/bans) in the channel
            "367" => {
                let by = arg(3).split('!').next().unwrap_or("").to_string();
                let when = arg(4).parse::<i64>().map(local_time).unwrap_or_default();
                let extra = [by, when].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
                self.service(srv, &arg(1), &format!("Ban: {}{}", arg(2), if extra.is_empty() { String::new() } else { format!(" ({extra})") }));
            }
            "368" => self.service(srv, &arg(1), &last()),
            // WHOIS answers: to the WHOIS that waits for them, otherwise to MultiZilla's tab
            "311" | "312" | "313" | "317" | "319" | "330" | "671" | "318" | "301" | "401" | "402" if self.whois_line(srv, &cmd, &p) => {}
            // someone you write to is away: said in that private chat
            "301" => {
                let who = arg(1);
                let folded = isup.fold(&who);
                if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                    c.away.insert(folded);
                }
                self.service(srv, &who, &format!("{who} is away: {}", arg(2)));
            }
            // the channel list (asked for by "directory")
            "321" => {
                if let Some(l) = self.st.lock().unwrap().lists.get_mut(&srv.id) {
                    l.rooms.clear();
                }
            }
            "322" => {
                if let Some(l) = self.st.lock().unwrap().lists.get_mut(&srv.id) {
                    l.rooms.push((arg(1), arg(2).parse().unwrap_or(0), strip_codes(&arg(3))));
                }
            }
            "323" => {
                if let Some(l) = self.st.lock().unwrap().lists.get_mut(&srv.id) {
                    l.done = true;
                }
            }
            "263" if arg(1).eq_ignore_ascii_case("LIST") => {
                if let Some(l) = self.st.lock().unwrap().lists.get_mut(&srv.id) {
                    l.done = true;
                    l.error = Some(strip_codes(&arg(2)));
                }
            }
            // the server closes the connection ("Closing Link: … (Excess Flood)")
            "ERROR" => self.info(&format!("{}: {}", srv.name, last())),
            // a server without CAP: registration goes on without it
            "421" if arg(1).eq_ignore_ascii_case("CAP") => {}
            // the message of the day and the counts at logging in: not shown
            // logged in and the server's 005 known: start watching
            "376" | "422" => self.watch(&srv.id),
            // MONITOR: who is online ("nick!user@host,…") and who went offline ("nick,…")
            "730" | "731" => {
                for who in last().split(',').map(|w| w.split('!').next().unwrap_or("")).filter(|w| !w.is_empty()) {
                    self.set_online(srv, who, cmd == "730");
                }
            }
            "734" => self.info(&format!("{}: MONITOR: {}", srv.name, last())),
            "732" | "733" => {}
            // ISON: of the nicks asked about, these are online
            "303" => {
                let on: HashSet<String> = last().split_whitespace().map(|n| isup.fold(n)).collect();
                for who in self.watch_list(&srv.id) {
                    let here = on.contains(&isup.fold(&who));
                    self.set_online(srv, &who, here);
                }
            }
            "002" | "003" | "004" | "250" | "251" | "252" | "253" | "254" | "255" | "265" | "266" | "366" | "372" | "375" | "042" => {}
            // any other numeric (answers to /mode, /who, /away, errors): MultiZilla's tab
            c if c.len() == 3 && c.chars().all(|d| d.is_ascii_digit()) => {
                self.info(&format!("{}: {}", srv.name, strip_codes(&p.iter().skip(1).cloned().collect::<Vec<_>>().join(" "))));
            }
            _ => {}
        }
    }

    /// A CTCP request (PRIVMSG) or answer (NOTICE).
    fn on_ctcp(&self, srv: &ServerCfg, tx: &mpsc::UnboundedSender<String>, nick: &str, what: &str, arg: &str, answer: bool) {
        if answer {
            let text = match what {
                "PING" => match arg.trim().parse::<i64>() {
                    Ok(t) => format!("{:.2} s", (now_ms() - t).max(0) as f64 / 1000.0),
                    Err(_) => arg.to_string(),
                },
                _ => strip_codes(arg),
            };
            self.info(&format!("{}: CTCP {what} {nick}: {text}", srv.name));
            return;
        }
        if what == "DCC" {
            self.info(&format!("{}: {nick} offers DCC ({}); MultiZilla does not do DCC.", srv.name, arg.split_whitespace().next().unwrap_or("")));
            return;
        }
        let reply = match what {
            "VERSION" => format!("MultiZilla {}", env!("CARGO_PKG_VERSION")),
            "PING" => arg.to_string(),
            "TIME" => chrono::Local::now().to_rfc2822(),
            "CLIENTINFO" => "ACTION CLIENTINFO PING TIME VERSION".into(),
            _ => return,
        };
        {
            let mut st = self.st.lock().unwrap();
            let Some(c) = st.servers.get_mut(&srv.id) else { return };
            if now_ms() - c.last_ctcp < 2000 {
                return;
            }
            c.last_ctcp = now_ms();
        }
        let _ = tx.send(format!("NOTICE {nick} :\x01{what} {reply}\x01"));
    }

    /// A WHOIS answer for a WHOIS that waits: kept there. False: nobody waits for it.
    fn whois_line(&self, srv: &ServerCfg, cmd: &str, p: &[String]) -> bool {
        let arg = |i: usize| p.get(i).cloned().unwrap_or_default();
        let mut st = self.st.lock().unwrap();
        let Some(c) = st.servers.get_mut(&srv.id) else { return false };
        let Some(w) = c.whois.get_mut(&c.isup.fold(&arg(1))) else { return false };
        match cmd {
            "311" => {
                w.nick = arg(1);
                w.user = arg(2);
                w.host = arg(3);
                w.real = arg(5);
            }
            "312" => w.server = format!("{} ({})", arg(2), arg(3)),
            "313" => w.oper = true,
            "317" => {
                w.idle = arg(2).parse().ok();
                w.signon = arg(3).parse().ok().filter(|t: &i64| *t > 1_000_000);
            }
            "319" => w.channels = arg(2),
            "330" => w.account = arg(2),
            "671" => w.secure = true,
            "301" => w.away = Some(arg(2)),
            "401" | "402" => {
                w.error = Some(arg(2));
                w.done = true;
            }
            _ => w.done = true,
        }
        true
    }

    fn show_joins(&self) -> bool {
        self.cfg.lock().unwrap().get("irc_joins").and_then(Value::as_bool).unwrap_or(false)
    }

    fn identity(&self) -> Option<Identity> {
        let st = self.st.lock().unwrap();
        let c = st.servers.values().find(|c| c.connected)?;
        Some(Identity { name: c.nick.clone(), username: Some(c.nick.clone()), id: c.nick.to_lowercase(), ..Default::default() })
    }

    /// "libera/#chan" -> (server config, target)
    fn split(&self, id: &str) -> R<(ServerCfg, String)> {
        let (srv, target) = id.split_once('/').ok_or("bad IRC chat")?;
        let s = self.servers().into_iter().find(|s| s.id == srv).ok_or(tr!("That IRC server is no longer in your settings."))?;
        let title = self.st.lock().unwrap().chats.get(&format!("{ID}:{id}")).map(|c| c.title.clone()).unwrap_or_else(|| target.to_string());
        Ok((s, title))
    }

    fn send_raw(&self, srv: &str, line: String) -> R<()> {
        let st = self.st.lock().unwrap();
        let c = st.servers.get(srv).filter(|c| c.connected).ok_or(tr!("not connected"))?;
        c.tx.as_ref().ok_or(tr!("not connected"))?.send(line).map_err(|e| e.to_string())
    }

    /// How many bytes of text fit in "PRIVMSG <target> :…": 510 minus what the server puts
    /// in front (":nick!user@host ") and the command. Our user@host is known once we joined
    /// a channel; until then the longest it can be.
    fn room(&self, srv: &str, cmd: &str, target: &str) -> usize {
        let st = self.st.lock().unwrap();
        let c = st.servers.get(srv);
        let nick = c.map(|c| c.nick.len()).unwrap_or(30);
        let me = c.map(|c| c.me_prefix).filter(|n| *n > 0).unwrap_or(nick + 1 + 10 + 1 + 63);
        LINE_MAX.saturating_sub(1 + me + 1 + cmd.len() + 1 + target.len() + 2)
    }

    /// A message (several lines: several messages; "/me …" as an action). The last one is the
    /// answer; the ones before it go out as events. `reply`: our id of the message it answers
    /// (sent as +draft/reply where the server passes tags on).
    fn send_text(&self, id: &str, text: &str, reply: Option<&str>) -> R<Value> {
        let (srv, target) = self.split(id)?;
        let (nick, tags) = self.st.lock().unwrap().servers.get(&srv.id).map(|c| (c.nick.clone(), c.tags)).unwrap_or_default();
        let reply_tag = reply.filter(|_| tags).and_then(|r| {
            let st = self.st.lock().unwrap();
            st.sent.get(r).filter(|x| x.srv == srv.id).and_then(|x| x.msgid.clone())
        });
        let room = self.room(&srv.id, "PRIVMSG", &target);
        let mut last: Option<Value> = None;
        let mut first = true;
        let mut answered = false;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (pieces, shown) = match line.strip_prefix("/me ") {
                // every piece of a long action is an action of its own
                Some(a) => (split_text(a, room.saturating_sub(9)).into_iter().map(|c| format!("\x01ACTION {c}\x01")).collect::<Vec<_>>(), format!("* {nick} {a}")),
                None => (split_text(line, room), line.to_string()),
            };
            for piece in pieces {
                let tag = match (&reply_tag, first) {
                    (Some(mid), true) => format!("@+draft/reply={} ", escape_tag(mid)),
                    _ => String::new(),
                };
                first = false;
                self.send_raw(&srv.id, format!("{tag}PRIVMSG {target} :{piece}"))?;
            }
            if let Some(prev) = last.take() {
                self.event("message", json!({"message": prev}));
            }
            // the first message is the answer to `reply`
            let m = self.message(&srv, &target, &nick, &shown, "msg", true, None, reply.filter(|_| !answered).map(String::from));
            answered = true;
            self.remember(&srv, &m, None, &nick);
            last = Some(m);
        }
        last.ok_or_else(|| "empty".into())
    }

    /// Keeps a message's server id (IRCv3 msgid) and sender, for reactions to it.
    fn remember(&self, srv: &ServerCfg, m: &Value, msgid: Option<String>, sender: &str) {
        let Some(id) = m.get("id").and_then(Value::as_str) else { return };
        let mut st = self.st.lock().unwrap();
        if let Some(mid) = &msgid {
            st.by_msgid.insert((srv.id.clone(), mid.clone()), id.to_string());
        }
        st.sent.insert(id.to_string(), Sent { srv: srv.id.clone(), msgid, sender: sender.to_string() });
        st.sent_order.push_back(id.to_string());
        while st.sent_order.len() > KEEP_IDS {
            let Some(old) = st.sent_order.pop_front() else { break };
            if let Some(Sent { srv, msgid: Some(mid), .. }) = st.sent.remove(&old) {
                st.by_msgid.remove(&(srv, mid));
            }
        }
    }

    /// A reaction: as IRCv3 TAGMSG where the server passes tags on and the message has a
    /// server id; elsewhere (Libera, OFTC: no message-tags) as a short message, "nick: 👍",
    /// the way people react on IRC.
    fn react(&self, id: &str, msg: &str, emoji: &str, add: bool) -> R<Value> {
        let (srv, target) = self.split(id)?;
        let (tags, me) = {
            let st = self.st.lock().unwrap();
            st.servers.get(&srv.id).map(|c| (c.tags, c.nick.clone())).unwrap_or_default()
        };
        let (msgid, sender) = {
            let st = self.st.lock().unwrap();
            st.sent.get(msg).filter(|x| x.srv == srv.id).map(|x| (x.msgid.clone(), x.sender.clone())).unwrap_or_default()
        };
        if let (true, Some(mid)) = (tags, msgid) {
            let kind = if add { "react" } else { "unreact" };
            self.send_raw(&srv.id, format!("@+draft/reply={};+draft/{kind}={} TAGMSG {target}", escape_tag(&mid), escape_tag(emoji)))?;
            // the server doesn't echo it back (no echo-message): shown here
            let chat = self.st.lock().unwrap().chat_id(&srv.id, &target);
            self.event("reaction", json!({"chat": chat, "id": msg, "emoji": emoji, "delta": if add { 1 } else { -1 }, "mine": true}));
            return Ok(Value::Null);
        }
        if !add {
            return Err(crate::actions::not_possible("IRC", "unreact"));
        }
        let isup = self.isup(&srv.id);
        let text = if sender.is_empty() || isup.same(&sender, &me) { emoji.to_string() } else { format!("{sender}: {emoji}") };
        let m = self.send_text(id, &text, None)?;
        self.event("message", json!({"message": m}));
        Ok(Value::Null)
    }

    /// The first server, or the one of this chat.
    fn server_of(&self, id: Option<&str>, none: &str) -> R<ServerCfg> {
        match id {
            Some(id) => Ok(self.split(id)?.0),
            None => self.servers().into_iter().next().ok_or_else(|| none.to_string()),
        }
    }

    /// The channel of this chat, for /kick, /mode and the like.
    fn channel_of(&self, op: &str, id: Option<&str>) -> R<(ServerCfg, String)> {
        let id = id.ok_or_else(|| crate::actions::needs_chat(op))?;
        let (srv, target) = self.split(id)?;
        if !self.isup(&srv.id).is_chan(&target) {
            return Err(crate::actions::not_possible("IRC", op));
        }
        Ok((srv, target))
    }

    /// WHOIS: asks the server and waits (at most 10 s) for its answer.
    async fn whois(&self, id: Option<&str>, who: &str) -> R<Value> {
        let srv = self.server_of(id, tr!("not connected"))?;
        let who = match who.trim().trim_start_matches('@') {
            // a private chat's own person (the chat list's "Who is it?")
            "" => match id.map(|i| self.split(i)).transpose()? {
                Some((_, t)) if !self.isup(&srv.id).is_chan(&t) => t,
                _ => return Err(crate::actions::needs_chat("whois")),
            },
            w => w.split_whitespace().next().unwrap_or(w).to_string(),
        };
        let folded = self.isup(&srv.id).fold(&who);
        {
            let mut st = self.st.lock().unwrap();
            let c = st.servers.get_mut(&srv.id).filter(|c| c.connected).ok_or(tr!("not connected"))?;
            c.whois.insert(folded.clone(), Whois { nick: who.clone(), ..Default::default() });
        }
        self.send_raw(&srv.id, format!("WHOIS {who}"))?;
        for _ in 0..40 {
            if self.st.lock().unwrap().servers.get(&srv.id).and_then(|c| c.whois.get(&folded)).is_none_or(|w| w.done) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let w = self.st.lock().unwrap().servers.get_mut(&srv.id).and_then(|c| c.whois.remove(&folded)).ok_or(tr!("not connected"))?;
        if let Some(e) = w.error {
            return Err(format!("{who}: {e}"));
        }
        let mut facts = Vec::new();
        if !w.real.is_empty() {
            facts.push(w.real.clone());
        }
        if !w.user.is_empty() {
            facts.push(format!("{}@{}", w.user, w.host));
        }
        if !w.account.is_empty() {
            facts.push(format!("account: {}", w.account));
        }
        if !w.server.is_empty() {
            facts.push(format!("server: {}", w.server));
        }
        if !w.channels.is_empty() {
            facts.push(format!("channels: {}", w.channels));
        }
        if let Some(i) = w.idle {
            facts.push(format!("idle: {}", span(i)));
        }
        if let Some(t) = w.signon {
            facts.push(format!("online since {}", local_time(t)));
        }
        if w.oper {
            facts.push("IRC operator".into());
        }
        if w.secure {
            facts.push("secure connection (TLS)".into());
        }
        Ok(json!({
            "user": w.nick, "name": w.nick, "username": w.nick, "bio": facts.join("\n"),
            "online": w.away.is_none(), "seen": w.away.map(|a| format!("away: {a}")),
        }))
    }

    /// A /command that MultiZilla itself doesn't know, typed in an IRC chat: /away, /ctcp,
    /// /notice, /mode, /bans; anything else goes to the server as it is ("/who #x" -> "WHO #x").
    fn command(&self, id: Option<&str>, name: &str, rest: &str) -> R<Value> {
        let srv = self.server_of(id, tr!("not connected"))?;
        let here = id.map(|i| self.split(i)).transpose()?.map(|x| x.1);
        let isup = self.isup(&srv.id);
        let chan = here.clone().filter(|t| isup.is_chan(t));
        let (first, after) = rest.split_once(' ').map(|(a, b)| (a.to_string(), b.trim().to_string())).unwrap_or((rest.to_string(), String::new()));
        match name.to_lowercase().as_str() {
            "away" => self.send_raw(&srv.id, if rest.is_empty() { "AWAY".into() } else { format!("AWAY :{rest}") })?,
            "back" => self.send_raw(&srv.id, "AWAY".into())?,
            "ctcp" => {
                if first.is_empty() || after.is_empty() {
                    return Err("/ctcp <nick> <VERSION|PING|TIME|CLIENTINFO>".into());
                }
                let what = after.split_whitespace().next().unwrap_or("").to_uppercase();
                let arg = if what == "PING" { now_ms().to_string() } else { after.split_once(' ').map(|x| x.1.to_string()).unwrap_or_default() };
                let body = if arg.is_empty() { what } else { format!("{what} {arg}") };
                self.send_raw(&srv.id, format!("PRIVMSG {first} :\x01{body}\x01"))?;
            }
            "notice" => {
                if first.is_empty() || after.is_empty() {
                    return Err("/notice <nick|#channel> <text>".into());
                }
                let room = self.room(&srv.id, "NOTICE", &first);
                for piece in split_text(&after, room) {
                    self.send_raw(&srv.id, format!("NOTICE {first} :{piece}"))?;
                }
                let me = self.st.lock().unwrap().servers.get(&srv.id).map(|c| c.nick.clone()).unwrap_or_default();
                self.push(&srv, &first, &me, &format!("[notice] {after}"), "msg", true);
            }
            // "/mode +m" in a channel is about that channel
            "mode" => {
                let line = match (&chan, rest.starts_with(['+', '-']) || rest.is_empty()) {
                    (Some(c), true) => format!("MODE {c} {rest}"),
                    _ => format!("MODE {rest}"),
                };
                self.send_raw(&srv.id, line.trim_end().to_string())?;
            }
            "bans" | "banlist" => {
                let c = if first.is_empty() { chan.ok_or_else(|| crate::actions::needs_chat("ban"))? } else { first };
                self.send_raw(&srv.id, format!("MODE {c} +b"))?;
            }
            other => self.send_raw(&srv.id, format!("{} {rest}", other.to_uppercase()).trim_end().to_string())?,
        }
        Ok(Value::Null)
    }

    /// Everything beyond text: members, info, join, leave, nick, raw lines, a private chat.
    /// `id` is the chat without "irc:"; a chat it answers with is a whole key.
    async fn act(&self, op: &str, id: Option<&str>, a: &Value) -> R<Value> {
        let s = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        match op {
            "members" => {
                let id = id.ok_or_else(|| crate::actions::needs_chat(op))?;
                let srv = id.split('/').next().unwrap_or("");
                let st = self.st.lock().unwrap();
                let isup = st.isup(srv);
                let away = st.servers.get(srv).map(|c| c.away.clone()).unwrap_or_default();
                let q = s("query").to_lowercase();
                let list: Vec<Value> = st
                    .names
                    .get(&format!("{ID}:{id}"))
                    .map(|n| {
                        n.iter()
                            .filter(|(_, (nick, _))| q.is_empty() || nick.to_lowercase().contains(&q))
                            .map(|(folded, (nick, mode))| {
                                let top: String = mode.chars().take(1).collect();
                                json!({"user": nick, "name": format!("{top}{nick}"), "role": isup.role(mode), "online": !away.contains(folded), "username": nick})
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(json!(list))
            }
            "info" => {
                let id = id.ok_or_else(|| crate::actions::needs_chat(op))?;
                let key = format!("{ID}:{id}");
                let st = self.st.lock().unwrap();
                let members = st.names.get(&key).map(|n| n.len());
                Ok(json!({"description": st.topics.get(&key), "members": members, "can_members": true}))
            }
            // "/join #channel [key]", on this chat's server or the first one
            "join" => {
                let named = s("server");
                let srv = match self.servers().into_iter().find(|x| !named.is_empty() && x.name.eq_ignore_ascii_case(&named)) {
                    Some(x) => x,
                    None => self.server_of(id, tr!("Add an IRC server first: Preferences › Networks & accounts › IRC."))?,
                };
                let what = s("channel");
                let mut words = what.split_whitespace();
                let ch = words.next().unwrap_or("").to_string();
                let pass = words.next().map(String::from);
                let ch = if self.isup(&srv.id).is_chan(&ch) { ch } else { format!("#{ch}") };
                let key = self.key(&srv.id, &ch);
                match &pass {
                    Some(k) => {
                        self.st.lock().unwrap().chan_keys.insert(key.clone(), k.clone());
                        self.send_raw(&srv.id, format!("JOIN {ch} {k}"))?;
                    }
                    None => self.send_raw(&srv.id, format!("JOIN {ch}"))?,
                }
                Ok(json!(key))
            }
            // the server's channels, the busiest first; `query` filters on name and topic
            "directory" => {
                let named = s("server");
                let srv = match self.servers().into_iter().find(|x| !named.is_empty() && x.name.eq_ignore_ascii_case(&named)) {
                    Some(x) => x,
                    None => self.server_of(id, tr!("Add an IRC server first: Preferences › Networks & accounts › IRC."))?,
                };
                let ask = {
                    let mut st = self.st.lock().unwrap();
                    let stale = st.lists.get(&srv.id).is_none_or(|l| {
                        let age = now() - l.at;
                        (l.done && (age > 600 || l.error.is_some())) || (!l.done && age > 120)
                    });
                    if stale {
                        st.lists.insert(srv.id.clone(), ChanList { at: now(), ..Default::default() });
                    }
                    stale
                };
                if ask {
                    if let Err(e) = self.send_raw(&srv.id, "LIST".into()) {
                        self.st.lock().unwrap().lists.remove(&srv.id);
                        return Err(e);
                    }
                }
                // big networks send tens of thousands of channels: what came within 10 s
                for _ in 0..40 {
                    if self.st.lock().unwrap().lists.get(&srv.id).is_none_or(|l| l.done) {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                let st = self.st.lock().unwrap();
                let l = st.lists.get(&srv.id).ok_or(tr!("not connected"))?;
                if let Some(e) = &l.error {
                    return Err(e.clone());
                }
                Ok(directory(&l.rooms, &s("query"), l.done, &srv.name))
            }
            "leave" | "delete_chat" => {
                let id = id.ok_or_else(|| crate::actions::needs_chat(op))?;
                let (srv, target) = self.split(id)?;
                if self.isup(&srv.id).is_chan(&target) {
                    self.send_raw(&srv.id, format!("PART {target} :MultiZilla"))?;
                    self.st.lock().unwrap().chan_keys.remove(&format!("{ID}:{id}"));
                } else {
                    let key = format!("{ID}:{id}");
                    self.st.lock().unwrap().chats.remove(&key);
                    self.gone(&key);
                }
                Ok(Value::Null)
            }
            // "/invite nick" and the member list's Add: INVITE each nick to the channel
            "invite" => {
                let id = id.ok_or_else(|| crate::actions::needs_chat(op))?;
                let (srv, target) = self.split(id)?;
                if !self.isup(&srv.id).is_chan(&target) {
                    return Err(tr!("Inviting is only possible in a channel.").into());
                }
                let names: Vec<String> = a
                    .get("names")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|n| n.trim().trim_start_matches('@').to_string())
                    .filter(|n| !n.is_empty())
                    .collect();
                for nick in &names {
                    self.send_raw(&srv.id, format!("INVITE {nick} {target}"))?;
                }
                Ok(json!(0))
            }
            // /kick nick [reason], /ban and /unban nick (or a mask), /op and /deop nick
            "kick" | "ban" | "unban" | "op" | "deop" => {
                let (srv, chan) = self.channel_of(op, id)?;
                let q = s("query");
                let (who, why) = q.split_once(' ').map(|(a, b)| (a.trim_start_matches('@').to_string(), b.trim().to_string())).unwrap_or((q.trim_start_matches('@').to_string(), String::new()));
                if who.is_empty() {
                    return Err(crate::actions::nobody_found(&q));
                }
                let mask = if who.contains(['!', '@', '*']) { who.clone() } else { format!("{who}!*@*") };
                let line = match op {
                    "kick" if why.is_empty() => format!("KICK {chan} {who}"),
                    "kick" => format!("KICK {chan} {who} :{why}"),
                    "ban" => format!("MODE {chan} +b {mask}"),
                    "unban" => format!("MODE {chan} -b {mask}"),
                    "op" => format!("MODE {chan} +o {who}"),
                    _ => format!("MODE {chan} -o {who}"),
                };
                self.send_raw(&srv.id, line)?;
                Ok(Value::Null)
            }
            "topic" => {
                let (srv, chan) = self.channel_of(op, id)?;
                self.send_raw(&srv.id, format!("TOPIC {chan} :{}", s("text")))?;
                Ok(Value::Null)
            }
            "command" => self.command(id, &s("name"), &s("arg")),
            "nick" => {
                let srv = self.server_of(id, tr!("not connected"))?;
                self.send_raw(&srv.id, format!("NICK {}", s("nick")))?;
                Ok(Value::Null)
            }
            "raw" => {
                let srv = self.server_of(id, tr!("not connected"))?;
                self.send_raw(&srv.id, s("line"))?;
                Ok(Value::Null)
            }
            // a private chat with someone (from the member list or /query)
            // "/notify nick": the private chat of a nick (made when needed), on this chat's
            // server or the first one
            "find" if !s("query").is_empty() => {
                let srv = self.server_of(id, tr!("not connected"))?;
                let nick = s("query").trim_start_matches('@').split_whitespace().next().unwrap_or("").to_string();
                if self.isup(&srv.id).is_chan(&nick) {
                    return Err(crate::actions::nobody_found(&nick));
                }
                let chat = {
                    let mut st = self.st.lock().unwrap();
                    self.chat(&mut st, &srv, &nick)
                };
                self.chat_event(&chat);
                Ok(json!(chat.key))
            }
            "open_user" | "query" => {
                // an irc:// link names its server
                let named = s("server");
                let srv = match self.servers().into_iter().find(|x| !named.is_empty() && x.name.eq_ignore_ascii_case(&named)) {
                    Some(x) => x,
                    None => self.server_of(id, tr!("not connected"))?,
                };
                let nick = s("user");
                let nick = if nick.is_empty() { s("nick") } else { nick };
                let chat = {
                    let mut st = self.st.lock().unwrap();
                    self.chat(&mut st, &srv, &nick)
                };
                self.chat_event(&chat);
                Ok(json!(chat.key))
            }
            "whois" => {
                let who = if s("user").is_empty() { s("query") } else { s("user") };
                self.whois(id, &who).await
            }
            _ => Err(crate::actions::not_possible("IRC", op)),
        }
    }
}

/// Nicks joined by spaces, in groups that fit one line after `cmd`.
fn batches(nicks: &[String], cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for n in nicks {
        if !cur.is_empty() && cmd.len() + cur.len() + 1 + n.len() > LINE_MAX - 10 {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(n);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The answer to "directory": at most 300 channels matching `query`, the busiest first.
fn directory(rooms: &[(String, u64, String)], query: &str, done: bool, server: &str) -> Value {
    let q = query.trim().to_lowercase();
    let mut hits: Vec<&(String, u64, String)> = rooms
        .iter()
        .filter(|(ch, _, topic)| q.is_empty() || ch.to_lowercase().contains(&q) || topic.to_lowercase().contains(&q))
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let total = hits.len();
    let list: Vec<Value> = hits
        .into_iter()
        .take(300)
        .map(|(ch, users, topic)| json!({"id": ch, "name": ch, "topic": topic, "members": users, "server": server}))
        .collect();
    json!({"rooms": list, "total": total, "partial": !done})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lines() {
        let l = parse(":nick!u@h PRIVMSG #chan :hello there");
        assert_eq!((l.nick.as_str(), l.cmd.as_str(), l.prefix.as_str()), ("nick", "PRIVMSG", "nick!u@h"));
        assert_eq!(l.params, vec!["#chan", "hello there"]);
        let l = parse("@time=x :srv 353 me = #c :@op +v plain");
        assert_eq!((l.nick.as_str(), l.cmd.as_str(), l.tags["time"].as_str()), ("srv", "353", "x"));
        assert_eq!(l.params[3], "@op +v plain");
        let l = parse("PING :abc");
        assert_eq!((l.cmd.as_str(), l.params[0].as_str()), ("PING", "abc"));
    }

    #[test]
    fn reads_reaction_tags() {
        let l = parse("@msgid=a\\:b;+draft/reply=x1;+draft/react=👍 :bob!u@h TAGMSG #chan");
        assert_eq!((l.nick.as_str(), l.cmd.as_str(), l.params[0].as_str()), ("bob", "TAGMSG", "#chan"));
        assert_eq!((l.tags["msgid"].as_str(), l.tags["+draft/reply"].as_str(), l.tags["+draft/react"].as_str()), ("a;b", "x1", "👍"));
        for v in ["a;b c\\d", "plain", "x\\"] {
            assert_eq!(unescape_tag(&escape_tag(v)), v);
        }
        assert_eq!(wanted_caps("sasl=PLAIN,EXTERNAL message-tags server-time", true), ["message-tags", "server-time", "sasl"]);
        assert_eq!(wanted_caps("sasl message-tags away-notify multi-prefix", false), ["message-tags", "multi-prefix", "away-notify"]);
        assert!(wanted_caps("chghost", true).is_empty());
        let t: HashMap<String, String> = [("time".to_string(), "2026-12-12T10:00:00.000Z".to_string())].into();
        assert_eq!(time_of(&t), 1_797_069_600);
    }

    #[test]
    fn decodes_other_encodings() {
        assert_eq!(decode("héllo\r\n".as_bytes()), "héllo");
        // Latin-1 / Windows-1252 from an older client: no error, the right letters
        assert_eq!(decode(b"caf\xe9 \x80 \x93x\x94\n"), "café € “x”");
    }

    #[test]
    fn reads_isupport() {
        let mut i = Isupport::default();
        assert!(i.same("Foo[a]", "foo{A}"));
        let tokens: Vec<String> = ["PREFIX=(ov)@+", "CHANTYPES=#", "CASEMAPPING=ascii", "CHANMODES=beI,k,l,imnst"].iter().map(|s| s.to_string()).collect();
        i.apply(&tokens);
        assert!(!i.same("Foo[a]", "foo{a}"));
        assert!(i.is_chan("#x") && !i.is_chan("&x"));
        assert_eq!(i.sorted("+@"), "@+");
        assert_eq!((i.role("@+"), i.role("+"), i.role("")), ("admin", "member", "member"));
        let args: Vec<String> = ["bob", "*!*@x", "10", "key"].iter().map(|s| s.to_string()).collect();
        let m = i.modes("+obl-k", &args);
        assert_eq!(m.len(), 4);
        assert_eq!(m[0], (true, 'o', Some("bob".into())));
        assert_eq!(m[2], (true, 'l', Some("10".into())));
        assert_eq!(m[3], (false, 'k', Some("key".into())));
        // -l takes no parameter
        assert_eq!(i.modes("-l+m", &[]), vec![(false, 'l', None), (true, 'm', None)]);
    }

    #[test]
    fn paces_sending() {
        let t0 = Instant::now();
        let mut p = Throttle::new(t0);
        for _ in 0..5 {
            assert!(p.wait(t0).is_zero());
        }
        assert_eq!(p.wait(t0), Duration::from_secs(2));
        assert_eq!(p.wait(t0 + Duration::from_secs(2)), Duration::from_secs(2));
        // after a quiet minute the burst is back
        let later = t0 + Duration::from_secs(60);
        for _ in 0..5 {
            assert!(p.wait(later).is_zero());
        }
        assert!(urgent("PONG :x") && !urgent("PRIVMSG #x :hi"));
    }

    #[test]
    fn splits_long_lines() {
        let s = "é".repeat(300);
        let parts = split_text(&s, 400);
        assert!(parts.iter().all(|p| p.len() <= 400));
        assert_eq!(parts.concat(), s);
        // at a space, not in the middle of a word
        let words = "word ".repeat(100);
        let parts = split_text(words.trim(), 50);
        assert!(parts.iter().all(|p| p.len() <= 50 && !p.starts_with(' ') && p.ends_with("word")));
        assert_eq!(parts.join(" "), words.trim());
        assert_eq!(split_text("short", 400), ["short"]);
        assert_eq!(slug("Libera Chat"), "libera-chat");
    }

    #[test]
    fn reads_ctcp() {
        assert_eq!(ctcp("\x01VERSION\x01"), Some(("VERSION".into(), String::new())));
        assert_eq!(ctcp("\x01ping 123\x01"), Some(("PING".into(), "123".into())));
        assert_eq!(ctcp("hello"), None);
        assert_eq!(span(330), "5 min");
    }

    #[test]
    fn filters_the_channel_list() {
        let rooms = vec![
            ("#rust".to_string(), 900, "Rust".to_string()),
            ("##rust-offtopic".to_string(), 40, String::new()),
            ("#python".to_string(), 1200, "snakes, not rust".to_string()),
        ];
        let v = directory(&rooms, "RUST", true, "Libera");
        let names: Vec<&str> = v["rooms"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(names, ["#python", "#rust", "##rust-offtopic"]);
        assert_eq!(v["partial"], false);
        assert_eq!(directory(&rooms, "", false, "Libera")["total"], 3);
    }

    #[test]
    fn strips_colours() {
        assert_eq!(strip_codes("\x02bold\x02 \x0304,12red\x03 x\x1funder"), "bold red xunder");
        assert_eq!(strip_codes("\x035,text"), ",text");
    }

    #[test]
    fn batches_nicks() {
        let nicks: Vec<String> = (0..200).map(|i| format!("nick{i:03}")).collect();
        let b = batches(&nicks, "ISON ");
        assert!(b.len() > 1 && b.iter().all(|l| l.len() + 5 <= LINE_MAX));
        assert_eq!(b.join(" ").split(' ').count(), 200);
        assert!(batches(&[], "ISON ").is_empty());
    }

    #[test]
    fn several_hosts() {
        let s = servers_in(&json!({"irc_servers": [{"name": "Net", "host": "a.example.org, b.example.org"}]}));
        assert_eq!(s[0].hosts, ["a.example.org", "b.example.org"]);
        assert_eq!(s[0].host, "a.example.org");
        let s = servers_in(&json!({"irc_servers": [{"host": "a.example.org,b.example.org"}]}));
        assert_eq!(s[0].id, "a-example-org-b-example-org");
    }

    /// IRC as a plugin: questions in, answers and events out, as in docs/plugins/README.md.
    #[tokio::test]
    async fn speaks_the_plugin_protocol() {
        {
            let (out, mut rx) = mpsc::unbounded_channel();
            let tx = spawn(out);
            let ask = |n: u64, method: &str, params: Value| {
                tx.send(json!({"id": n, "method": method, "params": params}).to_string()).unwrap();
            };
            ask(1, "start", Value::Null);
            ask(2, "open_chat", json!({"chat": "libera/#x"}));
            ask(3, "act", json!({"op": "fly", "chat": null, "args": null}));
            ask(4, "send", json!({"chat": "libera/#x", "text": "hi"}));
            let mut got = Vec::new();
            while got.iter().filter(|v: &&Value| v.get("id").is_some()).count() < 4 {
                got.push(serde_json::from_str::<Value>(&rx.recv().await.unwrap()).unwrap());
            }
            let answer = |n: u64| got.iter().find(|v| v["id"] == n).unwrap().clone();
            // no servers: not connected, and nothing to send to
            assert!(got.iter().any(|v| v["event"] == "status" && v["connected"] == false));
            assert_eq!(answer(1)["result"], Value::Null);
            assert_eq!(answer(2)["result"], Value::Null);
            assert!(answer(3)["error"].as_str().unwrap().contains("is not possible on {net}"));
            assert!(answer(4)["error"].is_string());
            assert!(servers_in(&json!({"irc_servers": [{"host": " "}]})).is_empty());
        }
    }
}
