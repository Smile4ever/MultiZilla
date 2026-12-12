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
//! "password": "", "channels": ["#multizilla"]}]`. A password logs in with SASL PLAIN.
//!
//! Chats: "irc:<server>/<#channel>" (a group) and "irc:<server>/<nick>" (a private chat);
//! in the protocol without "irc:". IRC keeps no history.

use crate::format;
use crate::model::{Chat, Identity};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

type R<T> = Result<T, String>;

/// The network id, and the start of every chat key.
pub const ID: &str = "irc";

#[derive(Clone, Debug, Default)]
struct ServerCfg {
    id: String,
    name: String,
    host: String,
    port: u16,
    tls: bool,
    nick: String,
    password: String,
    channels: Vec<String>,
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
}

/// How many messages keep their server id and sender (for reactions).
const KEEP_IDS: usize = 20_000;

/// What a reaction to a message needs: where it was, the server's id for it, who wrote it.
struct Sent {
    srv: String,
    msgid: Option<String>,
    sender: String,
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

#[derive(Default)]
struct State {
    servers: HashMap<String, Conn>,
    /// server id -> its channel list
    lists: HashMap<String, ChanList>,
    /// the chats so far (for titles, and to join again after reconnecting); unread counts
    /// and history are kept by plugins.rs
    chats: HashMap<String, Chat>,
    /// channel -> nick -> mode prefix ("@", "+", "")
    names: HashMap<String, BTreeMap<String, String>>,
    topics: HashMap<String, String>,
    seq: u64,
    generation: u64,
    /// our message id -> where it came from; (server, msgid) -> our message id
    sent: HashMap<String, Sent>,
    by_msgid: HashMap<(String, String), String>,
    sent_order: VecDeque<String>,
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
            // the channel list waits for the server: its own task, so other requests go on
            // (everything else stays in order)
            if method == "act" && params["op"] == "directory" {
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
            let host = s.get("host").and_then(Value::as_str)?.trim().to_string();
            if host.is_empty() {
                return None;
            }
            let name = s.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or(&host).to_string();
            let tls = s.get("tls").and_then(Value::as_bool).unwrap_or(true);
            Some(ServerCfg {
                id: slug(&name),
                name,
                port: s.get("port").and_then(Value::as_u64).map(|p| p as u16).unwrap_or(if tls { 6697 } else { 6667 }),
                tls,
                host,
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

use mz_core::slug;

fn is_channel(t: &str) -> bool {
    t.starts_with(['#', '&', '!', '+'])
}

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

/// One line from the server: (IRCv3 tags, prefix nick, command, params)
fn parse(line: &str) -> (HashMap<String, String>, String, String, Vec<String>) {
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
    (tags, nick, cmd, params)
}

/// The capabilities to ask for out of what CAP LS offers ("sasl=PLAIN,EXTERNAL message-tags …").
fn wanted_caps(offered: &str, sasl: bool) -> Vec<&'static str> {
    let has = |cap: &str| offered.split_whitespace().any(|c| c.split('=').next() == Some(cap));
    let mut want = Vec::new();
    if has("message-tags") {
        want.push("message-tags");
    }
    if sasl && has("sasl") {
        want.push("sasl");
    }
    want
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
            "send" => {
                // **bold** and the like as IRC's own codes
                let text = match (p.get("plain").and_then(Value::as_str), p.get("entities")) {
                    (Some(plain), Some(e)) => format::irc_codes(plain, &format::entities_from_json(e)),
                    _ => p.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
                };
                self.send_text(chat.ok_or("no chat")?, &text)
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
        while self.current(generation) {
            self.st.lock().unwrap().servers.entry(srv.id.clone()).or_default().generation = generation;
            self.state();
            let started = now();
            if let Err(e) = self.clone().session(&srv, generation).await {
                log::warn!("irc {}: {e}", srv.host);
                self.info(&format!("{}: {e}", srv.name));
            }
            if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                c.connected = false;
                c.tx = None;
            }
            self.state();
            if !self.current(generation) {
                break;
            }
            if now() - started > 120 {
                delay = 5;
            }
            tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
            delay = (delay * 2).min(300);
        }
    }

    async fn session(self: Arc<Self>, srv: &ServerCfg, generation: u64) -> R<()> {
        let tcp = tokio::net::TcpStream::connect((srv.host.as_str(), srv.port)).await.map_err(|e| e.to_string())?;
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
            let name = rustls::pki_types::ServerName::try_from(srv.host.clone()).map_err(|e| e.to_string())?;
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
        }
        // what the server can do: SASL and message tags (reactions), asked for in on_line
        let _ = tx.send("CAP LS 302".into());
        let _ = tx.send(format!("NICK {}", srv.nick));
        let _ = tx.send(format!("USER {} 0 * :MultiZilla", srv.nick.to_lowercase()));
        let writer = tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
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
        let mut lines = BufReader::new(rd).lines();
        let mut tries = 0;
        loop {
            if !self.current(generation) {
                break;
            }
            // a quiet connection gets a PING; no answer in time and it is gone
            let next = tokio::time::timeout(std::time::Duration::from_secs(240), lines.next_line()).await;
            let line = match next {
                Ok(Ok(Some(l))) => l,
                Ok(Ok(None)) => break,
                Ok(Err(e)) => return Err(e.to_string()),
                Err(_) => {
                    tries += 1;
                    if tries > 1 {
                        break;
                    }
                    let _ = tx.send("PING :multizilla".into());
                    continue;
                }
            };
            tries = 0;
            self.on_line(srv, &tx, &line);
        }
        writer.abort();
        Err(tr!("the connection was closed").into())
    }

    /// A line for MultiZilla's own tab (plugins.rs puts "IRC: " in front).
    fn info(&self, text: &str) {
        self.event("info", json!({"text": text}));
    }

    fn key(srv: &str, target: &str) -> String {
        format!("{ID}:{srv}/{}", target.to_lowercase())
    }

    /// The chat of a channel or a person, made when first needed.
    fn chat(&self, st: &mut State, srv: &ServerCfg, target: &str) -> Chat {
        let key = Self::key(&srv.id, target);
        st.chats
            .entry(key.clone())
            .or_insert_with(|| Chat {
                key: key.clone(),
                net: ID.into(),
                id: format!("{}/{}", srv.id, target.to_lowercase()),
                title: target.to_string(),
                kind: if is_channel(target) { "group" } else { "private" }.into(),
                username: (!is_channel(target)).then(|| target.to_string()),
                server: Some(srv.name.clone()),
                can_send: true,
                ..Default::default()
            })
            .clone()
    }

    /// A chat as an event: only what IRC knows (no counts: plugins.rs keeps those).
    fn chat_event(&self, c: &Chat) {
        self.event("chat", json!({"chat": {"id": c.id, "title": c.title, "kind": c.kind, "username": c.username, "server": c.server}}));
    }

    fn gone(&self, key: &str) {
        self.event("chat_gone", json!({"chat": local(key)}));
    }

    fn me(&self) {
        if let Some(i) = self.identity() {
            self.event("identity", json!({"name": i.name, "username": i.username, "id": i.id}));
        }
    }

    /// A message in the protocol's shape.
    fn message(&self, srv: &ServerCfg, target: &str, sender: &str, text: &str, kind: &str, out: bool) -> Value {
        let my_nick = self.st.lock().unwrap().servers.get(&srv.id).map(|c| c.nick.clone()).unwrap_or_default();
        let (text, entities) = format::irc_entities(text);
        let mut st = self.st.lock().unwrap();
        // ids from the clock on: they stay unique after a restart, next to the kept history
        st.seq = st.seq.max(now() as u64 * 1000) + 1;
        let chat = self.chat(&mut st, srv, target);
        let mentioned = !out && kind == "msg" && !my_nick.is_empty() && text.to_lowercase().contains(&my_nick.to_lowercase());
        json!({
            "chat": chat.id, "id": st.seq.to_string(), "date": now(), "sender": sender, "sender_id": sender.to_lowercase(),
            "out": out, "kind": kind, "text": text, "entities": format::entities_to_json(&entities), "mentioned": mentioned,
        })
    }

    fn push(&self, srv: &ServerCfg, target: &str, sender: &str, text: &str, kind: &str, out: bool) {
        let m = self.message(srv, target, sender, text, kind, out);
        self.event("message", json!({"message": m}));
    }

    fn on_line(&self, srv: &ServerCfg, tx: &mpsc::UnboundedSender<String>, line: &str) {
        let (tags, nick, cmd, p) = parse(line);
        let arg = |i: usize| p.get(i).cloned().unwrap_or_default();
        let me = self.st.lock().unwrap().servers.get(&srv.id).map(|c| c.nick.clone()).unwrap_or_default();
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
                    c.offered.push_str(&arg(p.len() - 1));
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
                    self.info(&format!("{}: {}", srv.name, arg(p.len().saturating_sub(1))));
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
                // channels you joined later in this session too
                let extra: Vec<String> = {
                    let st = self.st.lock().unwrap();
                    st.chats.values().filter(|c| c.kind == "group" && c.id.starts_with(&format!("{}/", srv.id))).map(|c| c.title.clone()).collect()
                };
                for ch in extra.iter().filter(|c| !srv.channels.iter().any(|x| x.eq_ignore_ascii_case(c))) {
                    let _ = tx.send(format!("JOIN {ch}"));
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
                } else if text.starts_with('\x01') {
                    // other CTCP: VERSION gets an answer, the rest is ignored
                    if text.starts_with("\x01VERSION") && cmd == "PRIVMSG" {
                        let _ = tx.send(format!("NOTICE {nick} :\x01VERSION MultiZilla {}\x01", env!("CARGO_PKG_VERSION")));
                    }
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
                let chat = if is_channel(&target) { target } else { nick.clone() };
                let m = self.message(srv, &chat, &nick, &text, "msg", false);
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
                let chat = if is_channel(&target) { target } else { nick.clone() };
                let id = self.st.lock().unwrap().by_msgid.get(&(srv.id.clone(), reply.clone())).cloned();
                if let (Some(id), false) = (id, emoji.is_empty()) {
                    let chat = format!("{}/{}", srv.id, chat.to_lowercase());
                    self.event("reaction", json!({"chat": chat, "id": id, "emoji": emoji, "delta": delta, "mine": nick.eq_ignore_ascii_case(&me)}));
                }
            }
            "JOIN" => {
                let ch = arg(0);
                if nick.eq_ignore_ascii_case(&me) {
                    let chat = {
                        let mut st = self.st.lock().unwrap();
                        st.names.insert(Self::key(&srv.id, &ch), BTreeMap::new());
                        self.chat(&mut st, srv, &ch)
                    };
                    self.chat_event(&chat);
                } else {
                    self.st.lock().unwrap().names.entry(Self::key(&srv.id, &ch)).or_default().insert(nick.clone(), String::new());
                    if self.show_joins() {
                        self.push(srv, &ch, &nick, &nick, "join", false);
                    }
                }
            }
            "PART" | "KICK" => {
                let ch = arg(0);
                let who = if cmd == "KICK" { arg(1) } else { nick.clone() };
                let key = Self::key(&srv.id, &ch);
                if who.eq_ignore_ascii_case(&me) {
                    let mut st = self.st.lock().unwrap();
                    st.names.remove(&key);
                    if st.chats.remove(&key).is_some() {
                        drop(st);
                        self.gone(&key);
                    }
                } else {
                    if let Some(n) = self.st.lock().unwrap().names.get_mut(&key) {
                        n.remove(&who);
                    }
                    if self.show_joins() {
                        self.push(srv, &ch, &who, &who, "part", false);
                    }
                }
            }
            "QUIT" => {
                let chans: Vec<String> = {
                    let mut st = self.st.lock().unwrap();
                    let mut out = Vec::new();
                    for (k, n) in st.names.iter_mut() {
                        if n.remove(&nick).is_some() && k.starts_with(&Self::key(&srv.id, "")) {
                            out.push(k.clone());
                        }
                    }
                    out.into_iter().filter_map(|k| st.chats.get(&k).map(|c| c.title.clone())).collect()
                };
                if self.show_joins() {
                    for ch in chans {
                        self.push(srv, &ch, &nick, &nick, "part", false);
                    }
                }
            }
            "NICK" => {
                let new = arg(0);
                if nick.eq_ignore_ascii_case(&me) {
                    if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                        c.nick = new.clone();
                    }
                    self.me();
                }
                let mut st = self.st.lock().unwrap();
                for n in st.names.values_mut() {
                    if let Some(mode) = n.remove(&nick) {
                        n.insert(new.clone(), mode);
                    }
                }
            }
            // names list: "353 me = #chan :@op +voice nick"
            "353" => {
                let key = Self::key(&srv.id, &arg(2));
                let mut st = self.st.lock().unwrap();
                let n = st.names.entry(key).or_default();
                for w in arg(3).split_whitespace() {
                    let mode: String = w.chars().take_while(|c| "~&@%+".contains(*c)).collect();
                    n.insert(w[mode.len()..].to_string(), mode);
                }
            }
            "332" => {
                self.st.lock().unwrap().topics.insert(Self::key(&srv.id, &arg(1)), strip_codes(&arg(2)));
            }
            "TOPIC" => {
                let ch = arg(0);
                self.st.lock().unwrap().topics.insert(Self::key(&srv.id, &ch), strip_codes(&arg(1)));
                self.push(srv, &ch, &nick, &format!("{nick} set the topic: {}", arg(1)), "service", false);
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
            // the message of the day and other numerics: one line to MultiZilla's own tab
            "372" | "375" | "376" | "002" | "003" | "004" | "005" | "251" | "252" | "253" | "254" | "255" | "265" | "266" | "250" | "366" | "333" => {}
            // a server without CAP: registration goes on without it
            "421" if arg(1).eq_ignore_ascii_case("CAP") => {}
            c if c.len() == 3 && c.chars().all(|d| d.is_ascii_digit()) && c.starts_with(['4', '5']) => {
                self.info(&format!("{}: {}", srv.name, p.iter().skip(1).cloned().collect::<Vec<_>>().join(" ")));
            }
            _ => {}
        }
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

    /// A message (several lines: several messages; "/me …" as an action). The last one is the
    /// answer; the ones before it go out as events.
    fn send_text(&self, id: &str, text: &str) -> R<Value> {
        let (srv, target) = self.split(id)?;
        let nick = self.st.lock().unwrap().servers.get(&srv.id).map(|c| c.nick.clone()).unwrap_or_default();
        let mut last: Option<Value> = None;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (wire, shown) = match line.strip_prefix("/me ") {
                Some(a) => (format!("\x01ACTION {a}\x01"), format!("* {nick} {a}")),
                None => (line.to_string(), line.to_string()),
            };
            // lines stay well under IRC's 512 bytes
            for chunk in chunks(&wire, 400) {
                self.send_raw(&srv.id, format!("PRIVMSG {target} :{chunk}"))?;
            }
            if let Some(prev) = last.take() {
                self.event("message", json!({"message": prev}));
            }
            let m = self.message(&srv, &target, &nick, &shown, "msg", true);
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
            let chat = format!("{}/{}", srv.id, target.to_lowercase());
            self.event("reaction", json!({"chat": chat, "id": msg, "emoji": emoji, "delta": if add { 1 } else { -1 }, "mine": true}));
            return Ok(Value::Null);
        }
        if !add {
            return Err(crate::actions::not_possible("IRC", "unreact"));
        }
        let text = if sender.is_empty() || sender.eq_ignore_ascii_case(&me) { emoji.to_string() } else { format!("{sender}: {emoji}") };
        let m = self.send_text(id, &text)?;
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

    /// Everything beyond text: members, info, join, leave, nick, raw lines, a private chat.
    /// `id` is the chat without "irc:"; a chat it answers with is a whole key.
    async fn act(&self, op: &str, id: Option<&str>, a: &Value) -> R<Value> {
        let s = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        match op {
            "members" => {
                let id = id.ok_or_else(|| crate::actions::needs_chat(op))?;
                let st = self.st.lock().unwrap();
                let q = s("query").to_lowercase();
                let list: Vec<Value> = st
                    .names
                    .get(&format!("{ID}:{id}"))
                    .map(|n| {
                        n.iter()
                            .filter(|(nick, _)| q.is_empty() || nick.to_lowercase().contains(&q))
                            .map(|(nick, mode)| {
                                let role = if mode.contains(['~', '&']) { "owner" } else if mode.contains(['@', '%']) { "admin" } else { "member" };
                                json!({"user": nick, "name": format!("{mode}{nick}"), "role": role, "online": true, "username": nick})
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
            // "/join #channel" (or a list), on this chat's server or the first one
            "join" => {
                let named = s("server");
                let srv = match self.servers().into_iter().find(|x| !named.is_empty() && x.name.eq_ignore_ascii_case(&named)) {
                    Some(x) => x,
                    None => self.server_of(id, tr!("Add an IRC server first: Preferences › Networks & accounts › IRC."))?,
                };
                let ch = s("channel");
                let ch = if is_channel(&ch) { ch } else { format!("#{ch}") };
                self.send_raw(&srv.id, format!("JOIN {ch}"))?;
                Ok(json!(Self::key(&srv.id, &ch)))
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
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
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
                if is_channel(&target) {
                    self.send_raw(&srv.id, format!("PART {target} :MultiZilla"))?;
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
                if !is_channel(&target) {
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
            "open_user" | "query" => {
                let srv = self.server_of(id, tr!("not connected"))?;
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
                let user = s("user");
                Ok(json!({"name": user, "username": user, "user": user}))
            }
            _ => Err(crate::actions::not_possible("IRC", op)),
        }
    }
}

/// `text` in pieces of at most `max` bytes, on character boundaries.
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

fn chunks(text: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        if cur.len() + c.len_utf8() > max {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lines() {
        let (_, n, c, p) = parse(":nick!u@h PRIVMSG #chan :hello there");
        assert_eq!((n.as_str(), c.as_str()), ("nick", "PRIVMSG"));
        assert_eq!(p, vec!["#chan", "hello there"]);
        let (t, n, c, p) = parse("@time=x :srv 353 me = #c :@op +v plain");
        assert_eq!((n.as_str(), c.as_str(), t["time"].as_str()), ("srv", "353", "x"));
        assert_eq!(p[3], "@op +v plain");
        let (_, _, c, p) = parse("PING :abc");
        assert_eq!((c.as_str(), p[0].as_str()), ("PING", "abc"));
    }

    #[test]
    fn reads_reaction_tags() {
        let (t, n, c, p) = parse("@msgid=a\\:b;+draft/reply=x1;+draft/react=👍 :bob!u@h TAGMSG #chan");
        assert_eq!((n.as_str(), c.as_str(), p[0].as_str()), ("bob", "TAGMSG", "#chan"));
        assert_eq!((t["msgid"].as_str(), t["+draft/reply"].as_str(), t["+draft/react"].as_str()), ("a;b", "x1", "👍"));
        for v in ["a;b c\\d", "plain", "x\\"] {
            assert_eq!(unescape_tag(&escape_tag(v)), v);
        }
        assert_eq!(wanted_caps("sasl=PLAIN,EXTERNAL message-tags server-time", true), ["message-tags", "sasl"]);
        assert_eq!(wanted_caps("sasl message-tags", false), ["message-tags"]);
        assert!(wanted_caps("multi-prefix", true).is_empty());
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
    fn splits_long_lines() {
        let s = "é".repeat(300);
        let parts = chunks(&s, 400);
        assert!(parts.iter().all(|p| p.len() <= 400));
        assert_eq!(parts.concat(), s);
        assert_eq!(slug("Libera Chat"), "libera-chat");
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
