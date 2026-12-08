//! IRC, the network ChatZilla was made for: a small client of our own on tokio and rustls
//! (both already in MultiZilla for the other networks), rather than a port of Mozilla's
//! Ambassador/ChatZilla JavaScript or a crate that brings its own TLS stack.
//!
//! IRC is a built-in plugin: it speaks the same JSON protocol as a plugin program
//! (docs/plugins.md), only over channels inside MultiZilla instead of stdin and stdout.
//! plugins.rs starts it, keeps the messages of the session, counts unread ones and passes
//! the interface's questions on; this file only knows IRC.
//!
//! The servers come from config.json (`irc_servers`, see Preferences › Networks & accounts › IRC):
//! `[{"name": "Libera", "host": "irc.libera.chat", "port": 6697, "tls": true, "nick": "me",
//! "password": "", "channels": ["#multizilla"]}]`. A password logs in with SASL PLAIN.
//!
//! Chats: "irc:<server>/<#channel>" (a group) and "irc:<server>/<nick>" (a private chat);
//! in the protocol without "irc:". IRC keeps no history.

use crate::config::Config;
use crate::model::{Chat, Identity};
use crate::plugins::Manifest;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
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
}

pub struct Irc {
    cfg: Arc<Mutex<Config>>,
    /// answers and events to plugins.rs, one JSON object per string
    out: mpsc::UnboundedSender<String>,
    st: Mutex<State>,
}

/// How plugins.rs knows IRC: a built-in plugin.
pub fn manifest() -> Manifest {
    Manifest::builtin(ID, "IRC", tr!("Internet Relay Chat: Libera.Chat, OFTC and every other IRC server."), spawn)
}

/// Servers in the settings: then IRC starts with the other networks.
pub fn has_servers(cfg: &Config) -> bool {
    servers_in(cfg).iter().any(|s| !s.host.is_empty())
}

/// Starts the plugin: questions come in on the returned channel, answers and events go out on `out`.
pub fn spawn(cfg: Arc<Mutex<Config>>, out: mpsc::UnboundedSender<String>) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let irc = Arc::new(Irc { cfg, out, st: Mutex::new(State::default()) });
    tauri::async_runtime::spawn(async move {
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
                tauri::async_runtime::spawn(async move {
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

fn servers_in(cfg: &Config) -> Vec<ServerCfg> {
    let list = cfg.values.get("irc_servers").and_then(Value::as_array).cloned().unwrap_or_default();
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

/// A server out of the settings, by its id (the server part of its chat keys, "libera"):
/// whether it was there.
pub fn remove_server(cfg: &mut Config, id: &str) -> bool {
    let list = cfg.values.get("irc_servers").and_then(Value::as_array).cloned().unwrap_or_default();
    let id_of = |s: &Value| {
        let host = s.get("host").and_then(Value::as_str).unwrap_or("").trim();
        slug(s.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or(host))
    };
    let keep: Vec<Value> = list.iter().filter(|s| id_of(s) != id).cloned().collect();
    if keep.len() == list.len() {
        return false;
    }
    cfg.values.insert("irc_servers".into(), Value::Array(keep));
    true
}

/// "irc:libera/#chan" -> "libera/#chan"
fn local(key: &str) -> &str {
    key.strip_prefix("irc:").unwrap_or(key)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// "Libera Chat" -> "libera-chat": the server part of a chat key
fn slug(s: &str) -> String {
    let s: String = s.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    s.trim_matches('-').to_string()
}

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

/// One line from the server: (prefix nick, command, params)
fn parse(line: &str) -> (String, String, Vec<String>) {
    let mut rest = line;
    // IRCv3 message tags: not used
    if rest.starts_with('@') {
        rest = rest.split_once(' ').map(|x| x.1).unwrap_or("");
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
    (nick, cmd, params)
}

impl Irc {
    /// One event to plugins.rs.
    fn event(&self, kind: &str, mut fields: Value) {
        fields["event"] = json!(kind);
        let _ = self.out.send(fields.to_string());
    }

    /// What MultiZilla asks (docs/plugins.md): the answer, or an error text for the user.
    async fn handle(self: &Arc<Self>, method: &str, p: &Value) -> R<Value> {
        let chat = p.get("chat").and_then(Value::as_str);
        match method {
            "start" => {
                self.start();
                Ok(Value::Null)
            }
            "send" => self.send_text(chat.ok_or("no chat")?, p.get("text").and_then(Value::as_str).unwrap_or("")),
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
            tauri::async_runtime::spawn(async move { me.run(srv, generation).await });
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
        }
        if !srv.password.is_empty() {
            let _ = tx.send("CAP REQ :sasl".into());
        }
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
        let text = strip_codes(text);
        let mut st = self.st.lock().unwrap();
        // ids from the clock on: they stay unique after a restart, next to the kept history
        st.seq = st.seq.max(now() as u64 * 1000) + 1;
        let chat = self.chat(&mut st, srv, target);
        let mentioned = !out && kind == "msg" && !my_nick.is_empty() && text.to_lowercase().contains(&my_nick.to_lowercase());
        json!({
            "chat": chat.id, "id": st.seq.to_string(), "date": now(), "sender": sender, "sender_id": sender.to_lowercase(),
            "out": out, "kind": kind, "text": text, "mentioned": mentioned,
        })
    }

    fn push(&self, srv: &ServerCfg, target: &str, sender: &str, text: &str, kind: &str, out: bool) {
        let m = self.message(srv, target, sender, text, kind, out);
        self.event("message", json!({"message": m}));
    }

    fn on_line(&self, srv: &ServerCfg, tx: &mpsc::UnboundedSender<String>, line: &str) {
        let (nick, cmd, p) = parse(line);
        let arg = |i: usize| p.get(i).cloned().unwrap_or_default();
        let me = self.st.lock().unwrap().servers.get(&srv.id).map(|c| c.nick.clone()).unwrap_or_default();
        match cmd.as_str() {
            "PING" => {
                let _ = tx.send(format!("PONG :{}", arg(0)));
            }
            "CAP" if arg(1) == "ACK" && arg(2).contains("sasl") => {
                let _ = tx.send("AUTHENTICATE PLAIN".into());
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
                self.push(srv, &chat, &nick, &text, "msg", false);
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
            c if c.len() == 3 && c.chars().all(|d| d.is_ascii_digit()) && c.starts_with(['4', '5']) => {
                self.info(&format!("{}: {}", srv.name, p.iter().skip(1).cloned().collect::<Vec<_>>().join(" ")));
            }
            _ => {}
        }
    }

    fn show_joins(&self) -> bool {
        self.cfg.lock().unwrap().values.get("irc_joins").and_then(Value::as_bool).unwrap_or(false)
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
            last = Some(self.message(&srv, &target, &nick, &shown, "msg", true));
        }
        last.ok_or_else(|| "empty".into())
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
                    let stale = st.lists.get(&srv.id).map_or(true, |l| {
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
                    if self.st.lock().unwrap().lists.get(&srv.id).map_or(true, |l| l.done) {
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
        let (n, c, p) = parse(":nick!u@h PRIVMSG #chan :hello there");
        assert_eq!((n.as_str(), c.as_str()), ("nick", "PRIVMSG"));
        assert_eq!(p, vec!["#chan", "hello there"]);
        let (n, c, p) = parse("@time=x :srv 353 me = #c :@op +v plain");
        assert_eq!((n.as_str(), c.as_str()), ("srv", "353"));
        assert_eq!(p[3], "@op +v plain");
        let (_, c, p) = parse("PING :abc");
        assert_eq!((c.as_str(), p[0].as_str()), ("PING", "abc"));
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
    fn removes_a_server_by_its_id() {
        let mut cfg = Config { values: serde_json::Map::new(), is_new: false };
        cfg.values.insert(
            "irc_servers".into(),
            json!([{"name": "Libera Chat", "host": "irc.libera.chat"}, {"name": "", "host": "irc.oftc.net"}]),
        );
        assert!(!remove_server(&mut cfg, "libera"));
        assert!(remove_server(&mut cfg, "irc-oftc-net"));
        assert!(remove_server(&mut cfg, "libera-chat"));
        assert_eq!(cfg.values["irc_servers"], json!([]));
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

    /// IRC as a plugin: questions in, answers and events out, as in docs/plugins.md.
    #[test]
    fn speaks_the_plugin_protocol() {
        tauri::async_runtime::block_on(async {
            let cfg = Arc::new(Mutex::new(Config { values: serde_json::Map::new(), is_new: false }));
            let (out, mut rx) = mpsc::unbounded_channel();
            let tx = spawn(cfg, out);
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
            assert!(!has_servers(&Config { values: serde_json::Map::new(), is_new: false }));
        });
    }
}
