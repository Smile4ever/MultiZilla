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
//! "realname": "", "password": "", "channels": ["#multizilla"]}]`. A password logs in with SASL PLAIN. Several
//! hosts, separated by commas, are tried in turn when one can't be reached.
//!
//! Chats: "irc:<server>/<#channel>" (a group) and "irc:<server>/<nick>" (a private chat);
//! in the protocol without "irc:". The target is folded with the server's CASEMAPPING.
//! Most servers keep no history; those with IRCv3 chathistory (Ergo, soju) give it on
//! open_chat and load_older.
//!
//! What the server tells about itself (005 ISUPPORT: PREFIX, CHANTYPES, CASEMAPPING,
//! CHANMODES, CHATHISTORY, CLIENTTAGDENY) is used for the member list, modes and chat keys.
//! IRCv3, as far as the server offers it: SASL, message-tags (reactions, replies, +typing),
//! server-time, multi-prefix, away-notify, batch with draft/chathistory, echo-message (our own
//! messages get the server's msgid as their id, so history doesn't repeat them),
//! draft/read-marker (MARKREAD), draft/message-redaction (REDACT) and setname (/setname);
//! FAIL/WARN/NOTE.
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

/// How long a sent message waits for its echo (echo-message), the queue's pace included;
/// MultiZilla gives up on an answer after 20 seconds.
const ECHO_WAIT: Duration = Duration::from_secs(15);

/// How long a CHATHISTORY request waits for its batch.
const HISTORY_WAIT: Duration = Duration::from_secs(15);

/// Messages per CHATHISTORY request, when the server allows that many.
const HISTORY_PAGE: usize = 50;

/// +typing=active at most this often per chat (the spec asks for no more than one per 3 s).
const TYPING_EVERY: Duration = Duration::from_secs(3);

/// Sent lines that wait for their echo, at most: the oldest go when the server never echoes.
const PENDING_MAX: usize = 200;

/// A line of ours that waits for its echo (echo-message).
struct Pending {
    /// the target, folded, and the text as sent
    target: String,
    raw: String,
    /// our id of the message it answers (for servers that echo without tags)
    reply: Option<String>,
    /// the answer to "send" waits for this echo
    waiter: Option<tokio::sync::oneshot::Sender<R<Value>>>,
    /// "send" gave up waiting and showed the message itself: the echo shows nothing
    swallow: bool,
    token: u64,
}

/// What "send" gives: the message at once, or once the server echoed it.
enum Sending {
    Done(Value),
    Echo { rx: tokio::sync::oneshot::Receiver<R<Value>>, fallback: Value, srv: String, token: u64 },
}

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
    /// the real name in USER ("realname"; MultiZilla when empty)
    realname: String,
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
    /// the capabilities the server acknowledged (CAP ACK)
    caps: HashSet<String>,
    /// 005 CHATHISTORY: the most messages per request (0: no limit)
    history_max: usize,
    /// 005 CLIENTTAGDENY: client tags the server doesn't pass on ("*", "-typing", …)
    tag_deny: Vec<String>,
    /// open chathistory batches: reference -> (target, messages)
    batches: HashMap<String, (String, Vec<Value>)>,
    /// folded target -> CHATHISTORY requests that wait for their batch, in order
    history_wait: HashMap<String, VecDeque<tokio::sync::oneshot::Sender<Vec<Value>>>>,
    /// our lines that wait for their echo, in the order they went out
    pending: VecDeque<Pending>,
    /// folded target -> when we last sent +typing=active
    typing_sent: HashMap<String, Instant>,
    /// the real name /setname gave in this session: used on reconnects instead of the settings'
    realname: Option<String>,
}

impl Conn {
    fn has(&self, cap: &str) -> bool {
        self.caps.contains(cap)
    }

    /// History from the server: chathistory needs batch, and echo-message so that our own
    /// messages have the server's id (otherwise history would show them twice).
    fn history(&self) -> bool {
        self.connected && self.has("batch") && self.has("echo-message") && (self.has("draft/chathistory") || self.has("chathistory"))
    }

    /// Whether the server passes a client tag (`typing`, `draft/react`) on.
    fn tag_ok(&self, tag: &str) -> bool {
        self.tags && !tag_denied(&self.tag_deny, tag)
    }
}

/// CLIENTTAGDENY: a tag in the list is denied; "*" denies all but those with "-" in front.
fn tag_denied(deny: &[String], tag: &str) -> bool {
    if deny.iter().any(|d| d == tag) {
        return true;
    }
    deny.iter().any(|d| d == "*") && !deny.iter().any(|d| d.strip_prefix('-') == Some(tag))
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
    /// its time in ms (server-time), for MARKREAD and CHATHISTORY BEFORE
    at: i64,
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
    /// channels (keys) you left: not joined again after reconnecting, though the settings
    /// may have them for the next start
    left: HashSet<String>,
    seq: u64,
    generation: u64,
    /// our message id -> where it came from; (server, msgid) -> our message id
    sent: HashMap<String, Sent>,
    by_msgid: HashMap<(String, String), String>,
    sent_order: VecDeque<String>,
    /// chat key -> the time (ms) of the newest message known in it, live or from history
    newest: HashMap<String, i64>,
    /// chat key -> the read marker (ms), ours or the server's (draft/read-marker)
    marks: HashMap<String, i64>,
    /// (chat key, folded nick) of people typing (+typing): their message ends it
    typers: HashSet<(String, String)>,
    /// tokens of "send"s that wait for their echo
    token: u64,
    /// the plugin's own folder ("data_dir" of "start"): received DCC files go in dcc/
    data: std::path::PathBuf,
    /// DCC file offers of this session: file id -> the offer
    dcc: HashMap<String, Dcc>,
    /// our own passive DCC offers that wait for the other side's address: token -> the file
    dcc_out: HashMap<String, DccOut>,
    /// server id -> our address: as the server saw it (our JOIN's host, when that is an
    /// address), else the local end of the connection; DCC offers name it
    dcc_ip: HashMap<String, (Option<std::net::IpAddr>, Option<std::net::IpAddr>)>,
}

/// A file we offer with passive DCC, until the other side says where to send it.
#[derive(Clone, Debug)]
struct DccOut {
    path: std::path::PathBuf,
    name: String,
    size: u64,
    srv: String,
    nick: String,
}

/// A file someone offers with DCC SEND: where to fetch it, its name and size.
#[derive(Clone, Debug, PartialEq)]
struct Dcc {
    name: String,
    addr: std::net::SocketAddr,
    size: u64,
    /// passive DCC (port 0): the token our answer repeats
    token: Option<String>,
    /// who offered it, on which server (filled in when it is offered)
    nick: String,
    srv: String,
}

/// "SEND name ip port [size [token]]" of a CTCP DCC (the name may be quoted; the address a
/// number for IPv4, or written out for IPv6). Port 0 is passive DCC, which needs us to listen.
fn parse_dcc_send(arg: &str) -> Option<Dcc> {
    let rest = arg.trim().strip_prefix("SEND ").or_else(|| arg.trim().strip_prefix("send "))?.trim_start();
    let (name, rest) = match rest.strip_prefix('"') {
        Some(q) => {
            let end = q.find('"')?;
            (q[..end].to_string(), &q[end + 1..])
        }
        None => {
            let (n, r) = rest.split_once(' ')?;
            (n.to_string(), r)
        }
    };
    let mut parts = rest.split_whitespace();
    let host = parts.next()?;
    let ip: std::net::IpAddr = match host.parse::<u32>() {
        Ok(n) => std::net::Ipv4Addr::from(n).into(),
        Err(_) => host.parse().ok()?,
    };
    let port: u16 = parts.next()?.parse().ok()?;
    let size = parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    let token = parts.next().map(String::from);
    Some(Dcc { name, addr: std::net::SocketAddr::new(ip, port), size, token, nick: String::new(), srv: String::new() })
}

/// An address others on the internet can reach (no private, shared, loopback or link-local one).
fn reachable(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(a) => {
            let o = a.octets();
            !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || (o[0] == 100 && (o[1] & 0xc0) == 64))
        }
        std::net::IpAddr::V6(a) => {
            let first = a.segments()[0];
            !(a.is_loopback() || a.is_unspecified() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80)
        }
    }
}

/// An address as DCC writes it: IPv4 as one number, IPv6 written out.
fn dcc_addr(ip: std::net::IpAddr) -> String {
    match ip {
        std::net::IpAddr::V4(a) => u32::from(a).to_string(),
        std::net::IpAddr::V6(a) => a.to_string(),
    }
}

/// A file name in a DCC SEND: quoted when it has spaces.
fn dcc_name(name: &str) -> String {
    let name = name.replace('"', "'");
    if name.contains(' ') {
        format!("\"{name}\"")
    } else {
        name
    }
}

/// A port to receive a file on (passive DCC), on every address of `ip`'s kind.
async fn dcc_listen(ip: std::net::IpAddr) -> R<tokio::net::TcpListener> {
    let any: std::net::IpAddr = if ip.is_ipv6() { std::net::Ipv6Addr::UNSPECIFIED.into() } else { std::net::Ipv4Addr::UNSPECIFIED.into() };
    tokio::net::TcpListener::bind((any, 0)).await.map_err(|e| format!("DCC: {e}"))
}

/// Sends a file over a DCC connection, and waits until the other side acknowledged all of it
/// (4 bytes each time: what came in so far, as 32 bits) or closed the connection.
async fn dcc_push(sock: tokio::net::TcpStream, path: &std::path::Path, size: u64) -> R<()> {
    use std::io::Read;
    use tokio::io::AsyncReadExt;
    let (mut rd, mut wr) = sock.into_split();
    // the acknowledgements are read all along, so that they never fill the connection up
    let acks = tokio::spawn(async move {
        let mut last = [0u8; 4];
        let mut got = 0usize;
        let mut buf = [0u8; 4096];
        loop {
            match rd.read(&mut buf).await {
                // closed: some receivers never acknowledge, and just close once they have it all
                Ok(0) | Err(_) => return (got >= 4).then(|| u32::from_be_bytes(last)),
                Ok(n) => {
                    for b in &buf[..n] {
                        last[got % 4] = *b;
                        got += 1;
                    }
                    if got.is_multiple_of(4) && u32::from_be_bytes(last) == size as u32 {
                        return Some(size as u32);
                    }
                }
            }
        }
    });
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        tokio::time::timeout(Duration::from_secs(60), wr.write_all(&buf[..n])).await.map_err(|_| "the other side stopped taking it".to_string())?.map_err(|e| e.to_string())?;
    }
    let _ = wr.flush().await;
    let acked = tokio::time::timeout(Duration::from_secs(60), acks).await.map_err(|_| "no answer after the last byte".to_string())?.unwrap_or(None);
    if let Some(n) = acked.filter(|n| size > 0 && *n != size as u32) {
        return Err(format!("it took only {n} of {size} bytes"));
    }
    Ok(())
}

/// A received file's name, safe on every system: no folders, no characters Windows refuses.
fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_matches('.').to_string();
    if clean.is_empty() { "file".into() } else { clean }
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
    /// itself, for tasks that outlive a request (DCC transfers)
    this: std::sync::Weak<Irc>,
    /// answers and events to plugins.rs, one JSON object per string
    out: mpsc::UnboundedSender<String>,
    st: Mutex<State>,
}

/// Starts the plugin: questions come in on the returned channel, answers and events go out on `out`.
pub fn spawn(out: mpsc::UnboundedSender<String>) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let irc = Arc::new_cyclic(|this| Irc { cfg: Mutex::new(Value::Null), this: this.clone(), out, st: Mutex::new(State::default()) });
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
            // a message goes out here, in order; with echo-message its answer waits for the
            // server's echo in a task of its own
            if method == "send" {
                match irc.send(&params) {
                    Ok(Sending::Done(v)) => answer(&irc, id, Ok(v)),
                    Ok(Sending::Echo { rx, fallback, srv, token }) => {
                        let irc = irc.clone();
                        tokio::spawn(async move {
                            let r = match tokio::time::timeout(ECHO_WAIT, rx).await {
                                Ok(Ok(r)) => r,
                                // no echo (yet): shown as sent, and the echo shows nothing
                                _ => {
                                    irc.give_up(&srv, token);
                                    Ok(fallback)
                                }
                            };
                            answer(&irc, id, r);
                        });
                    }
                    Err(e) => answer(&irc, id, Err(e)),
                }
                continue;
            }
            // the channel list, WHOIS and history wait for the server: their own task, so other
            // requests go on (everything else stays in order)
            if (method == "act" && (params["op"] == "directory" || params["op"] == "whois")) || method == "open_chat" || method == "load_older" || method == "download" {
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
                realname: s.get("realname").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).unwrap_or("MultiZilla").to_string(),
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
    let mut want: Vec<&'static str> = [
        "message-tags",
        "server-time",
        "multi-prefix",
        "away-notify",
        "batch",
        "echo-message",
        "draft/chathistory",
        "chathistory",
        "draft/read-marker",
        "draft/message-redaction",
        "setname",
    ]
    .into_iter()
    .filter(|c| has(c))
    .collect();
    if sasl && has("sasl") {
        want.push("sasl");
    }
    want
}

/// The time of a message in ms: the server's (server-time, for a bouncer's playback and
/// history), else now.
fn time_ms_of(tags: &HashMap<String, String>) -> i64 {
    tags.get("time").and_then(|t| parse_time(t)).unwrap_or_else(now_ms)
}

/// "2019-01-04T14:33:26.123Z" (server-time, CHATHISTORY, MARKREAD; "timestamp=" in front
/// allowed) -> ms
fn parse_time(t: &str) -> Option<i64> {
    let t = t.strip_prefix("timestamp=").unwrap_or(t);
    chrono::DateTime::parse_from_rfc3339(t).ok().map(|t| t.timestamp_millis()).filter(|t| *t > 0)
}

/// ms -> "timestamp=2019-01-04T14:33:26.123Z"
fn timestamp(ms: i64) -> String {
    let t = chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default();
    format!("timestamp={}", t.format("%Y-%m-%dT%H:%M:%S%.3fZ"))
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
                if let Some(d) = p.get("data_dir").and_then(Value::as_str) {
                    self.st.lock().unwrap().data = std::path::PathBuf::from(d);
                }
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
            "react" => {
                let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                self.react(chat.ok_or("no chat")?, &s("id"), &s("emoji"), p.get("add").and_then(Value::as_bool).unwrap_or(true))
            }
            "act" if p.get("op").and_then(Value::as_str) == Some("files") => self.dcc_send(chat, p.get("args").unwrap_or(&Value::Null)),
            "act" => {
                let op = p.get("op").and_then(Value::as_str).unwrap_or("");
                self.act(op, chat, p.get("args").unwrap_or(&Value::Null)).await
            }
            // a DCC file, fetched when it is clicked
            "download" => self.dcc_fetch(p.get("file").and_then(Value::as_str).unwrap_or("")).await,
            // the server's history (chathistory); without it MultiZilla shows what it kept
            "open_chat" => {
                let Ok((srv, target)) = self.split(chat.ok_or("no chat")?) else { return Ok(Value::Null) };
                self.history(&srv, &target, "LATEST", "*").await
            }
            "load_older" => {
                let Ok((srv, target)) = self.split(chat.ok_or("no chat")?) else { return Ok(Value::Null) };
                let before = p.get("before").and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string()))).unwrap_or_default();
                let known = self.st.lock().unwrap().sent.get(&before).map(|s| (s.msgid.clone(), s.at));
                let since = match known {
                    Some((Some(mid), _)) => format!("msgid={mid}"),
                    Some((None, at)) => timestamp(at),
                    // a message kept from an earlier session: our ids start with the time in
                    // seconds (×1000), the server's are its msgid
                    None => match before.parse::<i64>() {
                        Ok(n) => timestamp(n / 1000 * 1000),
                        Err(_) if !before.is_empty() => format!("msgid={before}"),
                        Err(_) => return Ok(Value::Null),
                    },
                };
                self.history(&srv, &target, "BEFORE", &since).await
            }
            "mark_read" => {
                let ids: Vec<String> = p.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
                self.mark_read(chat.ok_or("no chat")?, &ids)
            }
            "typing" => self.typing(chat.ok_or("no chat")?),
            "delete" => {
                let ids: Vec<String> = p.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
                self.delete(chat.ok_or("no chat")?, &ids, p.get("revoke").and_then(Value::as_bool).unwrap_or(true))
            }
            "close_chat" => Ok(Value::Null),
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
                c.history_wait.clear();
                c.pending.clear();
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
        let local = tcp.local_addr().ok().map(|a| a.ip());
        self.st.lock().unwrap().dcc_ip.insert(srv.id.clone(), (None, local));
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
        let realname = {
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
            c.caps.clear();
            c.history_max = 0;
            c.tag_deny.clear();
            c.batches.clear();
            // waiting requests get their fallback (history: none; send: shown as is)
            c.history_wait.clear();
            c.pending.clear();
            c.typing_sent.clear();
            c.realname.clone().unwrap_or_else(|| srv.realname.clone())
        };
        // what the server can do: SASL, message tags (reactions) and the like, asked for in on_line
        let _ = tx.send("CAP LS 302".into());
        let _ = tx.send(format!("NICK {}", srv.nick));
        let _ = tx.send(format!("USER {} 0 * :{realname}", srv.nick.to_lowercase()));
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
    /// `reply`: our id of the message it answers; `msgid`: the server's id (IRCv3), which
    /// becomes ours, so the same message from the server's history is the same message here.
    #[allow(clippy::too_many_arguments)]
    fn message(&self, srv: &ServerCfg, target: &str, sender: &str, text: &str, kind: &str, out: bool, date: Option<i64>, reply: Option<String>, msgid: Option<&str>) -> Value {
        let my_nick = self.st.lock().unwrap().servers.get(&srv.id).map(|c| c.nick.clone()).unwrap_or_default();
        let (text, entities) = format::irc_entities(text);
        let mut st = self.st.lock().unwrap();
        let id = match msgid.filter(|m| !m.is_empty()) {
            Some(m) => m.to_string(),
            None => {
                // ids from the clock on: they stay unique after a restart, next to the kept history
                st.seq = st.seq.max(now() as u64 * 1000) + 1;
                st.seq.to_string()
            }
        };
        let chat = self.chat(&mut st, srv, target);
        let mentioned = !out && kind == "msg" && !my_nick.is_empty() && text.to_lowercase().contains(&my_nick.to_lowercase());
        let mut m = json!({
            "chat": chat.id, "id": id, "date": date.unwrap_or_else(now), "sender": sender, "sender_id": sender.to_lowercase(),
            "out": out, "kind": kind, "text": text, "entities": format::entities_to_json(&entities), "mentioned": mentioned,
        });
        if let Some(r) = reply {
            m["reply_to"] = json!(r);
        }
        m
    }

    fn push(&self, srv: &ServerCfg, target: &str, sender: &str, text: &str, kind: &str, out: bool) {
        let m = self.message(srv, target, sender, text, kind, out, None, None, None);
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
                let caps: Vec<String> = last().split_whitespace().map(String::from).collect();
                if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                    for cap in &caps {
                        match cap.strip_prefix('-') {
                            Some(off) => c.caps.remove(off),
                            None => c.caps.insert(cap.clone()),
                        };
                    }
                    c.tags = c.has("message-tags");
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
                let first = |c: &str| c.split_whitespace().next().unwrap_or("").to_string();
                let left = self.st.lock().unwrap().left.clone();
                for ch in srv.channels.iter().filter(|c| !left.contains(&chan_key(&first(c)))) {
                    let _ = tx.send(format!("JOIN {ch}"));
                }
                // channels you joined later in this session too (with their key)
                let extra: Vec<(String, Option<String>)> = {
                    let st = self.st.lock().unwrap();
                    st.chats
                        .values()
                        .filter(|c| c.kind == "group" && c.id.starts_with(&format!("{}/", srv.id)) && !left.contains(&c.key))
                        .map(|c| (c.title.clone(), st.chan_keys.get(&c.key).cloned()))
                        .collect()
                };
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
                        let (k, v) = t.split_once('=').unwrap_or((t, ""));
                        match k {
                            "MONITOR" => c.monitor = Some(v.parse().ok().filter(|n| *n > 0).unwrap_or(usize::MAX)),
                            "CHATHISTORY" | "draft/CHATHISTORY" => c.history_max = v.parse().unwrap_or(0),
                            "CLIENTTAGDENY" => c.tag_deny = v.split(',').filter(|x| !x.is_empty()).map(String::from).collect(),
                            _ => {}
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
                let mine = !nick.is_empty() && is_me(&nick);
                let mut text = arg(1);
                if let Some(a) = text.strip_prefix("\x01ACTION ").map(|s| s.trim_end_matches('\x01').to_string()) {
                    text = format!("* {nick} {a}");
                } else if let Some((what, rest)) = ctcp(&text) {
                    // our own CTCP request, echoed: not answered
                    if !mine {
                        self.on_ctcp(srv, tx, &nick, &what, &rest, cmd == "NOTICE");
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
                // a message of the server's history (chathistory batch): to the request, not shown
                let batch = tags.get("batch").filter(|b| self.st.lock().unwrap().servers.get(&srv.id).is_some_and(|c| c.batches.contains_key(*b))).cloned();
                if batch.is_none() && !mine {
                    self.hint(srv, &nick, true);
                }
                // ours (echo-message, or another client of ours): in the chat with the target
                let chat = if isup.is_chan(&target) || mine { target } else { nick.clone() };
                let pending = if mine && batch.is_none() { self.echoed(srv, &chat, &arg(1)) } else { None };
                let msgid = tags.get("msgid").cloned();
                let at = time_ms_of(&tags);
                let reply = tags
                    .get("+draft/reply")
                    .and_then(|r| self.st.lock().unwrap().by_msgid.get(&(srv.id.clone(), r.clone())).cloned())
                    .or_else(|| pending.as_ref().and_then(|p| p.reply.clone()));
                let m = self.message(srv, &chat, &nick, &text, "msg", mine, Some(at / 1000), reply, msgid.as_deref());
                self.remember(srv, &m, msgid, &nick, at);
                let key = self.key(&srv.id, &chat);
                {
                    let mut st = self.st.lock().unwrap();
                    let newest = st.newest.entry(key.clone()).or_default();
                    *newest = (*newest).max(at);
                    if let Some(b) = &batch {
                        if let Some((_, msgs)) = st.servers.get_mut(&srv.id).and_then(|c| c.batches.get_mut(b)) {
                            msgs.push(m);
                        }
                        return;
                    }
                }
                // their message ends their typing
                if !mine && self.st.lock().unwrap().typers.remove(&(key, isup.fold(&nick))) {
                    self.event("typing", json!({"chat": m["chat"], "name": nick, "typing": false}));
                }
                match pending {
                    // "send" waits for this one: the message is its answer (if it still waits)
                    Some(Pending { waiter: Some(w), .. }) => {
                        let _ = w.send(Ok(m));
                    }
                    Some(Pending { swallow: true, .. }) => {}
                    _ => self.event("message", json!({"message": m})),
                }
            }
            // IRCv3 typing: "@+typing=active TAGMSG #chan" (paused, done: stopped)
            "TAGMSG" if tags.contains_key("+typing") => {
                let target = arg(0);
                if is_me(&nick) || tags.contains_key("batch") {
                    return;
                }
                let chat = if isup.is_chan(&target) { target } else { nick.clone() };
                let typing = tags.get("+typing").is_some_and(|t| t == "active");
                let key = self.key(&srv.id, &chat);
                {
                    let mut st = self.st.lock().unwrap();
                    let who = (key, isup.fold(&nick));
                    if typing {
                        st.typers.insert(who);
                    } else if !st.typers.remove(&who) {
                        return;
                    }
                }
                let id = self.st.lock().unwrap().chat_id(&srv.id, &chat);
                self.event("typing", json!({"chat": id, "name": nick, "typing": typing}));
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
                if tags.contains_key("batch") {
                    return;
                }
                let target = arg(0);
                let chat = if isup.is_chan(&target) || is_me(&nick) { target } else { nick.clone() };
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
                        st.left.remove(&key);
                        st.names.insert(key, BTreeMap::new());
                        if let Some(c) = st.servers.get_mut(&srv.id) {
                            // how long our "nick!user@host" is: long lines are cut to fit
                            c.me_prefix = prefix.len();
                        }
                        // our address as the server sees it, when the host is one (no cloak)
                        let seen = prefix.rsplit_once('@').and_then(|(_, h)| h.parse::<std::net::IpAddr>().ok());
                        if let Some(ip) = seen {
                            st.dcc_ip.entry(srv.id.clone()).or_default().0 = Some(ip);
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
            // IRCv3 setname: someone changed their real name (only ours shows; kept for reconnects)
            "SETNAME" => {
                if is_me(&nick) {
                    let name = last();
                    if let Some(c) = self.st.lock().unwrap().servers.get_mut(&srv.id) {
                        c.realname = Some(name.clone());
                    }
                    self.event("info", json!({"text": tr!("{server}: your real name is now “{name}”."), "vars": {"server": srv.name, "name": name}}));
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
            // "BATCH +ref chathistory #chan" … "BATCH -ref": the server's history, for the
            // CHATHISTORY request that waits for it
            "BATCH" => {
                let r = arg(0);
                let mut st = self.st.lock().unwrap();
                let Some(c) = st.servers.get_mut(&srv.id) else { return };
                if let Some(r) = r.strip_prefix('+') {
                    if matches!(arg(1).as_str(), "chathistory" | "draft/chathistory") {
                        c.batches.insert(r.to_string(), (arg(2), Vec::new()));
                    }
                } else if let Some((target, msgs)) = r.strip_prefix('-').and_then(|r| c.batches.remove(r)) {
                    if let Some(w) = c.history_wait.get_mut(&isup.fold(&target)).and_then(VecDeque::pop_front) {
                        let _ = w.send(msgs);
                    }
                }
            }
            // draft/read-marker: read up to here, by us or another client of ours. Read up to
            // the newest message known: nothing unread here either. (Without knowing every
            // message since the marker, nothing is counted: MultiZilla's own count stays.)
            "MARKREAD" => {
                let Some(at) = parse_time(&arg(1)) else { return };
                let chat = arg(0);
                let (id, read) = {
                    let mut st = self.st.lock().unwrap();
                    let key = st.key(&srv.id, &chat);
                    let mark = st.marks.entry(key.clone()).or_default();
                    *mark = (*mark).max(at);
                    (st.chat_id(&srv.id, &chat), st.newest.get(&key).is_some_and(|n| *n <= at))
                };
                if read {
                    self.event("read", json!({"chat": id, "unread": 0}));
                }
            }
            // draft/message-redaction: "REDACT #chan <msgid> :reason"
            "REDACT" => {
                let (target, mid) = (arg(0), arg(1));
                let chat = if isup.is_chan(&target) || is_me(&nick) { target } else { nick.clone() };
                let (id, ours) = {
                    let st = self.st.lock().unwrap();
                    (st.chat_id(&srv.id, &chat), st.by_msgid.get(&(srv.id.clone(), mid.clone())).cloned().unwrap_or(mid))
                };
                self.event("message_delete", json!({"chat": id, "ids": [ours]}));
            }
            // standard replies: "FAIL CHATHISTORY INVALID_TARGET #x :Messages could not be retrieved"
            "FAIL" | "WARN" | "NOTE" => {
                let what = arg(0);
                if what == "CHATHISTORY" {
                    // the request it is about gets nothing (an empty history, not an error)
                    let mut st = self.st.lock().unwrap();
                    if let Some(c) = st.servers.get_mut(&srv.id) {
                        let named = p.iter().skip(2).map(|x| isup.fold(x)).find(|x| c.history_wait.contains_key(x));
                        match named {
                            Some(t) => {
                                c.history_wait.get_mut(&t).and_then(VecDeque::pop_front);
                            }
                            None => c.history_wait.clear(),
                        }
                    }
                    log::info!("irc {}: {line}", srv.name);
                    return;
                }
                if cmd == "NOTE" {
                    log::info!("irc {}: {line}", srv.name);
                } else {
                    self.info(&format!("{}: {}", srv.name, last()));
                }
            }
            // "404 me #chan :Cannot send to channel": the message waiting for its echo was refused
            "404" => {
                let refused = {
                    let mut st = self.st.lock().unwrap();
                    st.servers.get_mut(&srv.id).and_then(|c| {
                        let t = isup.fold(&arg(1));
                        let i = c.pending.iter().position(|x| x.target == t)?;
                        c.pending.remove(i)
                    })
                };
                match refused {
                    Some(Pending { waiter: Some(w), .. }) => {
                        let _ = w.send(Err(format!("{}: {}", arg(1), last())));
                    }
                    _ => self.info(&format!("{}: {} {}", srv.name, arg(1), last())),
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

    /// A DCC file offer: a message in the chat with them, with the file to click.
    fn dcc_offer(&self, srv: &ServerCfg, nick: &str, d: Dcc) {
        let id = {
            let mut st = self.st.lock().unwrap();
            st.seq = st.seq.max(now() as u64 * 1000) + 1;
            let id = format!("dcc-{}", st.seq);
            st.dcc.insert(id.clone(), d.clone());
            id
        };
        let text = format!("{nick} offers a file with DCC: {} — click it to receive it.", d.name);
        let mut m = self.message(srv, nick, nick, &text, "msg", false, None, None, None);
        m["media"] = json!([{"kind": "file", "file": id, "name": safe_file_name(&d.name), "size": d.size}]);
        self.event("message", json!({"message": m}));
    }

    /// Receives an offered DCC file into dcc/ of the plugin's folder: connects to the sender,
    /// reads, and acknowledges what came in (4 bytes, as DCC wants), until all of it is there.
    async fn dcc_fetch(&self, id: &str) -> R<Value> {
        use tokio::io::AsyncReadExt;
        let (d, dir) = {
            let st = self.st.lock().unwrap();
            let d = st.dcc.get(id).cloned().ok_or("That DCC offer is from an earlier session: ask for the file again.")?;
            (d, st.data.join("dcc"))
        };
        let ip = d.addr.ip();
        if d.addr.port() != 0 && (ip.is_loopback() || ip.is_unspecified() || ip.is_multicast()) {
            return Err(format!("DCC: {} is not an address to fetch a file from.", d.addr));
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = safe_file_name(&d.name);
        let mut path = dir.join(&name);
        let mut n = 2;
        while path.exists() {
            let (stem, ext) = match name.rsplit_once('.') {
                Some((a, b)) if !a.is_empty() => (a.to_string(), format!(".{b}")),
                _ => (name.clone(), String::new()),
            };
            path = dir.join(format!("{stem} ({n}){ext}"));
            n += 1;
        }
        let mut sock = if d.addr.port() == 0 {
            // passive DCC: we listen, say where, and the sender connects
            let ip = self.my_ip(&d.srv);
            let listener = dcc_listen(ip).await?;
            let port = listener.local_addr().map_err(|e| e.to_string())?.port();
            self.send_raw(&d.srv, format!("PRIVMSG {} :\x01DCC SEND {} {} {port} {} {}\x01", d.nick, dcc_name(&d.name), dcc_addr(ip), d.size, d.token.clone().unwrap_or_default()))?;
            let (sock, _) = tokio::time::timeout(Duration::from_secs(120), listener.accept())
                .await
                .map_err(|_| format!("DCC {}: {} didn't connect to {ip}:{port} (behind a router, that port must be forwarded to this computer).", d.name, d.nick))?
                .map_err(|e| format!("DCC: {e}"))?;
            sock
        } else {
            tokio::time::timeout(Duration::from_secs(20), tokio::net::TcpStream::connect(d.addr))
                .await
                .map_err(|_| format!("DCC: {} doesn't answer (a firewall?).", d.addr))?
                .map_err(|e| format!("DCC: {}: {e}", d.addr))?
        };
        let part = path.with_file_name(format!("{}.part", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
        // std's files (tokio's fs is not among the workspace's tokio features): 64 KB at a time
        let mut file = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let mut got: u64 = 0;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = match tokio::time::timeout(Duration::from_secs(60), sock.read(&mut buf)).await {
                Ok(Ok(n)) => n,
                Ok(Err(e)) => return Err(format!("DCC {name}: {e}")),
                Err(_) => return Err(format!("DCC {name}: the sender stopped sending.")),
            };
            if n == 0 {
                break;
            }
            std::io::Write::write_all(&mut file, &buf[..n]).map_err(|e| format!("{}: {e}", part.display()))?;
            got += n as u64;
            // the acknowledgement: what came in so far, as 32 bits
            let _ = sock.write_all(&(got as u32).to_be_bytes()).await;
            if d.size > 0 && got >= d.size {
                break;
            }
        }
        std::io::Write::flush(&mut file).map_err(|e| format!("{}: {e}", part.display()))?;
        drop(file);
        if d.size > 0 && got < d.size {
            let _ = std::fs::remove_file(&part);
            return Err(format!("DCC {name}: only {got} of {} bytes came.", d.size));
        }
        std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(json!(path.to_string_lossy()))
    }

    /// Our address for DCC: the one the server saw, else the connection's own; one others can
    /// reach first.
    fn my_ip(&self, srv: &str) -> std::net::IpAddr {
        let (seen, local) = self.st.lock().unwrap().dcc_ip.get(srv).copied().unwrap_or_default();
        [seen, local].into_iter().flatten().find(|ip| reachable(*ip)).or(local).or(seen).unwrap_or(std::net::Ipv4Addr::UNSPECIFIED.into())
    }

    /// Files to a person with DCC SEND (`act` `files` in a private chat). With an address
    /// others can reach, we listen and they connect (normal DCC); behind a router we ask
    /// them to listen instead (passive DCC, with a token). The transfer runs by itself; its
    /// outcome is a line in the chat.
    fn dcc_send(&self, chat: Option<&str>, a: &Value) -> R<Value> {
        let chat = chat.ok_or_else(|| crate::actions::needs_chat("files"))?;
        let (srv, nick) = self.split(chat)?;
        if self.isup(&srv.id).is_chan(&nick) {
            return Err(tr!("IRC sends files only to a person (DCC): open a private chat with them.").into());
        }
        let me = self.this.upgrade().ok_or("IRC: stopping")?;
        let my_nick = self.st.lock().unwrap().servers.get(&srv.id).map(|c| c.nick.clone()).unwrap_or_default();
        let ip = self.my_ip(&srv.id);
        let mut sent = Vec::new();
        for p in a.get("paths").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let path = std::path::PathBuf::from(p);
            let size = std::fs::metadata(&path).map_err(|e| format!("{p}: {e}"))?.len();
            let name = safe_file_name(path.file_name().and_then(|n| n.to_str()).unwrap_or("file"));
            if reachable(ip) {
                let me = me.clone();
                let (srv2, nick2, name2, path2) = (srv.clone(), nick.clone(), name.clone(), path.clone());
                let listener = std::net::TcpListener::bind(std::net::SocketAddr::new(if ip.is_ipv4() { std::net::Ipv4Addr::UNSPECIFIED.into() } else { std::net::Ipv6Addr::UNSPECIFIED.into() }, 0))
                    .map_err(|e| format!("DCC: {e}"))?;
                listener.set_nonblocking(true).map_err(|e| format!("DCC: {e}"))?;
                let port = listener.local_addr().map_err(|e| e.to_string())?.port();
                self.send_raw(&srv.id, format!("PRIVMSG {nick} :\x01DCC SEND {} {} {port} {size}\x01", dcc_name(&name), dcc_addr(ip)))?;
                tokio::spawn(async move {
                    let r = async {
                        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
                        let (sock, _) = tokio::time::timeout(Duration::from_secs(300), listener.accept())
                            .await
                            .map_err(|_| format!("{nick2} didn't take it within five minutes"))?
                            .map_err(|e| e.to_string())?;
                        dcc_push(sock, &path2, size).await
                    }
                    .await;
                    me.dcc_done(&srv2, &nick2, &name2, r);
                });
            } else {
                let token = {
                    let mut st = self.st.lock().unwrap();
                    st.seq = st.seq.max(now() as u64 * 1000) + 1;
                    let token = (st.seq % 1_000_000_000).to_string();
                    st.dcc_out.insert(token.clone(), DccOut { path: path.clone(), name: name.clone(), size, srv: srv.id.clone(), nick: nick.clone() });
                    token
                };
                self.send_raw(&srv.id, format!("PRIVMSG {nick} :\x01DCC SEND {} 0 0 {size} {token}\x01", dcc_name(&name)))?;
            }
            let mut m = self.message(&srv, &nick, &my_nick, &format!("{name} — offered with DCC"), "msg", true, None, None, None);
            m["media"] = json!([{"kind": "file", "name": name, "size": size, "path": p}]);
            sent.push(m);
        }
        Ok(json!(sent))
    }

    /// The end of a DCC transfer of ours, as a line in the chat with them.
    fn dcc_done(&self, srv: &ServerCfg, nick: &str, name: &str, r: R<()>) {
        let text = match r {
            Ok(()) => format!("DCC: {name} is sent to {nick}."),
            Err(e) => format!("DCC: {name} didn't reach {nick}: {e}"),
        };
        self.service(srv, nick, &text);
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
            match parse_dcc_send(arg) {
                // the answer to a passive offer of ours: where to send the file
                Some(d) if d.addr.port() != 0 && d.token.as_ref().is_some_and(|t| self.st.lock().unwrap().dcc_out.get(t).is_some_and(|o| o.srv == srv.id)) => {
                    let out = self.st.lock().unwrap().dcc_out.remove(d.token.as_deref().unwrap_or("")).expect("checked");
                    if let Some(me) = self.this.upgrade() {
                        let srv = srv.clone();
                        tokio::spawn(async move {
                            let target = out.nick.clone();
                            let r = match tokio::time::timeout(Duration::from_secs(20), tokio::net::TcpStream::connect(d.addr)).await {
                                Ok(Ok(sock)) => dcc_push(sock, &out.path, out.size).await,
                                Ok(Err(e)) => Err(format!("{}: {e}", d.addr)),
                                Err(_) => Err(format!("{} doesn't answer (a firewall?)", d.addr)),
                            };
                            me.dcc_done(&srv, &target, &out.name, r);
                        });
                    }
                }
                Some(mut d) => {
                    d.nick = nick.to_string();
                    d.srv = srv.id.clone();
                    if d.addr.port() == 0 && d.token.is_none() {
                        self.info(&format!("{}: {nick} offers a file with passive DCC without a token; ask them for normal DCC.", srv.name));
                    } else {
                        self.dcc_offer(srv, nick, d);
                    }
                }
                None => self.info(&format!("{}: {nick} offers DCC ({}); MultiZilla only receives DCC SEND files.", srv.name, arg.split_whitespace().next().unwrap_or(""))),
            }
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

    /// "send": **bold** and the like as IRC's own codes, then `send_text`.
    fn send(&self, p: &Value) -> R<Sending> {
        let chat = p.get("chat").and_then(Value::as_str).ok_or("no chat")?;
        let text = match (p.get("plain").and_then(Value::as_str), p.get("entities")) {
            (Some(plain), Some(e)) => format::irc_codes(plain, &format::entities_from_json(e)),
            _ => p.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
        };
        let reply = p.get("reply_to").and_then(|v| v.as_str().map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())));
        self.send_text(chat, &text, reply.as_deref(), true)
    }

    /// A message (several lines: several messages; "/me …" as an action). The last one is the
    /// answer; the ones before it go out as events. `reply`: our id of the message it answers
    /// (sent as +draft/reply where the server passes tags on).
    ///
    /// With echo-message the server sends every line back with its msgid: the echo is the
    /// message (its id the msgid), and the answer waits for the last one (`answer`; without,
    /// every echo is an event).
    fn send_text(&self, id: &str, text: &str, reply: Option<&str>, answer: bool) -> R<Sending> {
        let (srv, target) = self.split(id)?;
        let (nick, tags, echo) = self.st.lock().unwrap().servers.get(&srv.id).map(|c| (c.nick.clone(), c.tag_ok("draft/reply"), c.has("echo-message"))).unwrap_or_default();
        let reply_tag = reply.filter(|_| tags).and_then(|r| {
            let st = self.st.lock().unwrap();
            st.sent.get(r).filter(|x| x.srv == srv.id).and_then(|x| x.msgid.clone())
        });
        let room = self.room(&srv.id, "PRIVMSG", &target);
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.is_empty() {
            return Err("empty".into());
        }
        let folded = self.isup(&srv.id).fold(&target);
        let mut last: Option<Value> = None;
        let mut first = true;
        let mut answered = false;
        let mut waiting = None;
        for (n, line) in lines.iter().enumerate() {
            let (pieces, shown) = match line.strip_prefix("/me ") {
                // every piece of a long action is an action of its own
                Some(a) => (split_text(a, room.saturating_sub(9)).into_iter().map(|c| format!("\x01ACTION {c}\x01")).collect::<Vec<_>>(), format!("* {nick} {a}")),
                None => (split_text(line, room), line.to_string()),
            };
            let count = pieces.len();
            for (i, piece) in pieces.into_iter().enumerate() {
                let tag = match (&reply_tag, first) {
                    (Some(mid), true) => format!("@+draft/reply={} ", escape_tag(mid)),
                    _ => String::new(),
                };
                if echo {
                    // the answer waits for the echo of the very last piece
                    let is_last = answer && n + 1 == lines.len() && i + 1 == count;
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    let mut st = self.st.lock().unwrap();
                    st.token += 1;
                    let token = st.token;
                    if let Some(c) = st.servers.get_mut(&srv.id) {
                        c.pending.push_back(Pending {
                            target: folded.clone(),
                            raw: piece.clone(),
                            reply: if first { reply.map(String::from) } else { None },
                            waiter: is_last.then_some(tx),
                            swallow: false,
                            token,
                        });
                        while c.pending.len() > PENDING_MAX {
                            c.pending.pop_front();
                        }
                    }
                    if is_last {
                        waiting = Some((rx, token));
                    }
                }
                first = false;
                self.send_raw(&srv.id, format!("{tag}PRIVMSG {target} :{piece}"))?;
            }
            if echo {
                continue;
            }
            if let Some(prev) = last.take() {
                self.event("message", json!({"message": prev}));
            }
            // the first message is the answer to `reply`
            let m = self.message(&srv, &target, &nick, &shown, "msg", true, None, reply.filter(|_| !answered).map(String::from), None);
            answered = true;
            self.remember(&srv, &m, None, &nick, now_ms());
            last = Some(m);
        }
        match (waiting, last) {
            (Some((rx, token)), _) => {
                // shown this way if the echo doesn't come
                let shown = lines.last().map(|l| l.strip_prefix("/me ").map(|a| format!("* {nick} {a}")).unwrap_or_else(|| l.to_string())).unwrap_or_default();
                let fallback = self.message(&srv, &target, &nick, &shown, "msg", true, None, None, None);
                Ok(Sending::Echo { rx, fallback, srv: srv.id, token })
            }
            (None, Some(m)) => Ok(Sending::Done(m)),
            (None, None) => Ok(Sending::Done(Value::Null)),
        }
    }

    /// The line of ours this echo is (echo-message): taken off the waiting list. None: sent
    /// by another client of ours (a bouncer, the phone).
    fn echoed(&self, srv: &ServerCfg, target: &str, raw: &str) -> Option<Pending> {
        let mut st = self.st.lock().unwrap();
        let c = st.servers.get_mut(&srv.id)?;
        let t = c.isup.fold(target);
        let i = c.pending.iter().position(|p| p.target == t && p.raw == raw)?;
        c.pending.remove(i)
    }

    /// "send" stopped waiting for its echo and showed the message itself: the echo, when it
    /// still comes, shows nothing.
    fn give_up(&self, srv: &str, token: u64) {
        if let Some(c) = self.st.lock().unwrap().servers.get_mut(srv) {
            if let Some(p) = c.pending.iter_mut().find(|p| p.token == token) {
                p.waiter = None;
                p.swallow = true;
            }
        }
    }

    /// The server's history of a chat (CHATHISTORY LATEST/BEFORE): `{"messages", "more"}`, or
    /// null without chathistory (MultiZilla then shows what it kept).
    async fn history(&self, srv: &ServerCfg, target: &str, sub: &str, since: &str) -> R<Value> {
        // tabs opened again at start ask before the server is there: wait for it a little
        for _ in 0..40 {
            if self.st.lock().unwrap().servers.get(&srv.id).is_some_and(|c| c.connected) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let (rx, limit) = {
            let mut st = self.st.lock().unwrap();
            let Some(c) = st.servers.get_mut(&srv.id).filter(|c| c.history()) else { return Ok(Value::Null) };
            let limit = if c.history_max == 0 { HISTORY_PAGE } else { c.history_max.min(HISTORY_PAGE) };
            let (tx, rx) = tokio::sync::oneshot::channel();
            c.history_wait.entry(c.isup.fold(target)).or_default().push_back(tx);
            (rx, limit)
        };
        self.send_raw(&srv.id, format!("CHATHISTORY {sub} {target} {since} {limit}"))?;
        match tokio::time::timeout(HISTORY_WAIT, rx).await {
            Ok(Ok(msgs)) => {
                let more = msgs.len() >= limit;
                Ok(json!({"messages": msgs, "more": more}))
            }
            // no answer, or the server refused (FAIL): what MultiZilla kept
            _ => Ok(Value::Null),
        }
    }

    /// Read (draft/read-marker): MARKREAD up to the newest message read, so the server and
    /// our other clients know. `ids` empty: up to the newest message of the chat.
    fn mark_read(&self, id: &str, ids: &[String]) -> R<Value> {
        let (srv, target) = self.split(id)?;
        let line = {
            let mut st = self.st.lock().unwrap();
            if !st.servers.get(&srv.id).is_some_and(|c| c.connected && c.has("draft/read-marker")) {
                return Ok(Value::Null);
            }
            let key = st.key(&srv.id, &target);
            let at = if ids.is_empty() {
                st.newest.get(&key).copied()
            } else {
                ids.iter().filter_map(|i| st.sent.get(i)).filter(|s| s.srv == srv.id).map(|s| s.at).max()
            };
            let Some(at) = at else { return Ok(Value::Null) };
            let mark = st.marks.entry(key).or_default();
            if at <= *mark {
                return Ok(Value::Null);
            }
            *mark = at;
            format!("MARKREAD {target} {}", timestamp(at))
        };
        self.send_raw(&srv.id, line)?;
        Ok(Value::Null)
    }

    /// Typing in a chat: +typing=active, at most once per 3 seconds, where the server passes
    /// client tags on.
    fn typing(&self, id: &str) -> R<Value> {
        let (srv, target) = self.split(id)?;
        {
            let mut st = self.st.lock().unwrap();
            let Some(c) = st.servers.get_mut(&srv.id).filter(|c| c.connected && c.tag_ok("typing")) else { return Ok(Value::Null) };
            let t = c.isup.fold(&target);
            if c.typing_sent.get(&t).is_some_and(|at| at.elapsed() < TYPING_EVERY) {
                return Ok(Value::Null);
            }
            c.typing_sent.insert(t, Instant::now());
        }
        self.send_raw(&srv.id, format!("@+typing=active TAGMSG {target}"))?;
        Ok(Value::Null)
    }

    /// Deleting messages: for everyone with REDACT (draft/message-redaction), only here
    /// otherwise when asked (`revoke` false).
    fn delete(&self, id: &str, ids: &[String], revoke: bool) -> R<Value> {
        let (srv, target) = self.split(id)?;
        let chat = self.st.lock().unwrap().chat_id(&srv.id, &target);
        if !revoke {
            self.event("message_delete", json!({"chat": chat, "ids": ids}));
            return Ok(Value::Null);
        }
        let (redact, echo) = self.st.lock().unwrap().servers.get(&srv.id).map(|c| (c.has("draft/message-redaction"), c.has("echo-message"))).unwrap_or_default();
        if !redact {
            return Err(crate::actions::not_possible("IRC", "delete"));
        }
        let mids: Vec<(String, String)> = {
            let st = self.st.lock().unwrap();
            ids.iter().filter_map(|i| st.sent.get(i).filter(|s| s.srv == srv.id).and_then(|s| s.msgid.clone()).map(|m| (i.clone(), m))).collect()
        };
        if mids.is_empty() {
            return Err(crate::actions::not_possible("IRC", "delete"));
        }
        for (_, mid) in &mids {
            self.send_raw(&srv.id, format!("REDACT {target} {mid}"))?;
        }
        // with echo-message the server's REDACT comes back and deletes it
        if !echo {
            self.event("message_delete", json!({"chat": chat, "ids": mids.iter().map(|x| x.0.clone()).collect::<Vec<_>>()}));
        }
        Ok(Value::Null)
    }

    /// Keeps a message's server id (IRCv3 msgid), sender and time, for reactions, replies,
    /// MARKREAD and history before it.
    fn remember(&self, srv: &ServerCfg, m: &Value, msgid: Option<String>, sender: &str, at: i64) {
        let Some(id) = m.get("id").and_then(Value::as_str) else { return };
        let mut st = self.st.lock().unwrap();
        if let Some(mid) = &msgid {
            st.by_msgid.insert((srv.id.clone(), mid.clone()), id.to_string());
        }
        if st.sent.insert(id.to_string(), Sent { srv: srv.id.clone(), msgid, sender: sender.to_string(), at }).is_some() {
            // known already (the same message again from history): kept once
            return;
        }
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
        let (tags, me, echo) = {
            let st = self.st.lock().unwrap();
            st.servers.get(&srv.id).map(|c| (c.tag_ok("draft/react"), c.nick.clone(), c.has("echo-message"))).unwrap_or_default()
        };
        let (msgid, sender) = {
            let st = self.st.lock().unwrap();
            st.sent.get(msg).filter(|x| x.srv == srv.id).map(|x| (x.msgid.clone(), x.sender.clone())).unwrap_or_default()
        };
        if let (true, Some(mid)) = (tags, msgid) {
            let kind = if add { "react" } else { "unreact" };
            self.send_raw(&srv.id, format!("@+draft/reply={};+draft/{kind}={} TAGMSG {target}", escape_tag(&mid), escape_tag(emoji)))?;
            // with echo-message it comes back as a TAGMSG of ours; otherwise shown here
            if echo {
                return Ok(Value::Null);
            }
            let chat = self.st.lock().unwrap().chat_id(&srv.id, &target);
            self.event("reaction", json!({"chat": chat, "id": msg, "emoji": emoji, "delta": if add { 1 } else { -1 }, "mine": true}));
            return Ok(Value::Null);
        }
        if !add {
            return Err(crate::actions::not_possible("IRC", "unreact"));
        }
        let isup = self.isup(&srv.id);
        let text = if sender.is_empty() || isup.same(&sender, &me) { emoji.to_string() } else { format!("{sender}: {emoji}") };
        // with echo-message the echo shows it
        if let Sending::Done(m) = self.send_text(id, &text, None, false)? {
            self.event("message", json!({"message": m}));
        }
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
                // with echo-message the server's echo shows it
                if !self.st.lock().unwrap().servers.get(&srv.id).is_some_and(|c| c.has("echo-message")) {
                    self.push(&srv, &first, &me, &format!("[notice] {after}"), "msg", true);
                }
            }
            // "/mode +m" in a channel is about that channel
            "mode" => {
                let line = match (&chan, rest.starts_with(['+', '-']) || rest.is_empty()) {
                    (Some(c), true) => format!("MODE {c} {rest}"),
                    _ => format!("MODE {rest}"),
                };
                self.send_raw(&srv.id, line.trim_end().to_string())?;
            }
            // IRCv3 setname: the real name, at once (the server's SETNAME echo confirms it)
            "setname" => {
                if rest.trim().is_empty() {
                    return Err("/setname <real name>".into());
                }
                let can = self.st.lock().unwrap().servers.get(&srv.id).is_some_and(|c| c.has("setname"));
                if !can {
                    return Err(json!({"text": tr!("{server} can't change the real name while connected (no IRCv3 setname): set it under Preferences › Networks & accounts › IRC."), "vars": {"server": srv.name}}).to_string());
                }
                self.send_raw(&srv.id, format!("SETNAME :{}", rest.trim()))?;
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
                    let key = format!("{ID}:{id}");
                    let mut st = self.st.lock().unwrap();
                    st.chan_keys.remove(&key);
                    st.left.insert(key);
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
    fn dcc_offers() {
        let d = parse_dcc_send("SEND \"my file.txt\" 3232235777 5000 1234").unwrap();
        assert_eq!((d.name.as_str(), d.addr.to_string().as_str(), d.size), ("my file.txt", "192.168.1.1:5000", 1234));
        let d = parse_dcc_send("SEND a.zip ::1 6000").unwrap();
        assert_eq!((d.addr.port(), d.size), (6000, 0));
        assert_eq!(parse_dcc_send("SEND x.bin 3232235777 0 10 77").unwrap().addr.port(), 0);
        assert!(parse_dcc_send("CHAT chat 3232235777 5000").is_none());
        assert_eq!(parse_dcc_send("SEND x.bin 3232235777 0 10 77").unwrap().token.as_deref(), Some("77"));
        assert_eq!(dcc_addr("192.168.1.1".parse().unwrap()), "3232235777");
        assert_eq!(dcc_name("my file.txt"), "\"my file.txt\"");
        assert!(reachable("81.82.83.84".parse().unwrap()) && reachable("2a02:1810::1".parse().unwrap()));
        assert!(!reachable("192.168.1.1".parse().unwrap()) && !reachable("100.64.0.1".parse().unwrap()) && !reachable("fe80::1".parse().unwrap()));
        assert_eq!(safe_file_name("../../evil\\boot.ini"), "boot.ini");
        assert_eq!(safe_file_name("a:b?.txt"), "a_b_.txt");
        assert_eq!(safe_file_name(".."), "file");
    }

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
        assert_eq!(wanted_caps("setname away-notify", false), ["away-notify", "setname"]);
        let t: HashMap<String, String> = [("time".to_string(), "2026-12-12T10:00:00.000Z".to_string())].into();
        assert_eq!(time_ms_of(&t), 1_797_069_600_000);
        assert_eq!(parse_time(&timestamp(1_797_069_600_123)), Some(1_797_069_600_123));
        assert_eq!(timestamp(1_797_069_600_123), "timestamp=2026-12-12T10:00:00.123Z");
        assert_eq!(
            wanted_caps("batch echo-message draft/chathistory draft/read-marker draft/message-redaction draft/event-playback", false),
            ["batch", "echo-message", "draft/chathistory", "draft/read-marker", "draft/message-redaction"]
        );
    }

    #[test]
    fn denies_client_tags() {
        let deny = |s: &str| s.split(',').map(String::from).collect::<Vec<_>>();
        assert!(!tag_denied(&[], "typing"));
        assert!(tag_denied(&deny("typing"), "typing"));
        assert!(tag_denied(&deny("*,-draft/react"), "typing"));
        assert!(!tag_denied(&deny("*,-draft/react"), "draft/react"));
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

    /// IRCv3 against a small server of our own, as Ergo answers: echo-message gives our
    /// message the server's msgid, chathistory comes as a batch, +typing both ways, MARKREAD,
    /// REDACT.
    #[tokio::test]
    async fn speaks_ircv3() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        // every line the server got
        let (seen_tx, mut seen) = mpsc::unbounded_channel::<String>();
        // lines for the server to send
        let (say, mut said) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let (rd, mut wr) = tokio::io::split(sock);
            let mut rd = BufReader::new(rd).lines();
            let caps = "message-tags server-time batch echo-message draft/chathistory draft/read-marker draft/message-redaction";
            loop {
                let line = tokio::select! {
                    l = rd.next_line() => match l { Ok(Some(l)) => l, _ => break },
                    Some(out) = said.recv() => {
                        wr.write_all(format!("{out}\r\n").as_bytes()).await.unwrap();
                        continue;
                    }
                };
                let _ = seen_tx.send(line.clone());
                let t = "time=2026-12-12T10:00:05.000Z";
                let answer: Vec<String> = if line == "CAP LS 302" {
                    vec![format!(":srv CAP * LS :{caps}")]
                } else if line.starts_with("CAP REQ") {
                    vec![format!(":srv CAP me ACK :{caps}")]
                } else if line == "CAP END" {
                    vec![":srv 001 me :hi".into(), ":srv 005 me CHATHISTORY=100 :are supported".into(), ":srv 376 me :end".into()]
                } else if line == "JOIN #x" {
                    vec![":me!u@h JOIN #x".into()]
                } else if let Some(text) = line.strip_prefix("PRIVMSG #x :") {
                    vec![format!("@msgid=m1;{t} :me!u@h PRIVMSG #x :{text}")]
                } else if line == "CHATHISTORY LATEST #x * 50" {
                    vec![
                        ":srv BATCH +b chathistory #x".into(),
                        "@batch=b;msgid=h1;time=2026-12-12T10:00:00.000Z :bob!u@h PRIVMSG #x :old".into(),
                        format!("@batch=b;msgid=m1;{t} :me!u@h PRIVMSG #x :hello"),
                        ":srv BATCH -b".into(),
                    ]
                } else if line == "REDACT #x m1" {
                    vec![":me!u@h REDACT #x m1".into()]
                } else {
                    vec![]
                };
                for a in answer {
                    wr.write_all(format!("{a}\r\n").as_bytes()).await.unwrap();
                }
            }
        });

        let (out, mut rx) = mpsc::unbounded_channel();
        let tx = spawn(out);
        let ask = |n: u64, method: &str, params: Value| {
            tx.send(json!({"id": n, "method": method, "params": params}).to_string()).unwrap();
        };
        // the next answer or event that `ok` likes (others are skipped)
        async fn wait(rx: &mut mpsc::UnboundedReceiver<String>, ok: impl Fn(&Value) -> bool) -> Value {
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let v: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
                    if ok(&v) {
                        return v;
                    }
                }
            })
            .await
            .expect("waited in vain")
        }
        async fn got(seen: &mut mpsc::UnboundedReceiver<String>, want: &str) -> String {
            tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    let l = seen.recv().await.unwrap();
                    if l.starts_with(want) {
                        return l;
                    }
                }
            })
            .await
            .expect(want)
        }
        let cfg = json!({"irc_servers": [{"name": "local", "host": "127.0.0.1", "port": port, "tls": false, "nick": "me", "channels": ["#x"]}]});
        ask(1, "start", json!({"config": cfg}));
        let chat = wait(&mut rx, |v| v["event"] == "chat").await["chat"]["id"].as_str().unwrap().to_string();
        assert_eq!(chat, "local/#x");

        // the answer to "send" is the echo, with the server's msgid as its id
        ask(2, "send", json!({"chat": chat, "text": "hello"}));
        let sent = wait(&mut rx, |v| v["id"] == 2).await;
        assert_eq!((sent["result"]["id"].as_str(), sent["result"]["out"].as_bool()), (Some("m1"), Some(true)));

        // history: the server's batch, our own message with the same id
        ask(3, "open_chat", json!({"chat": chat}));
        let h = wait(&mut rx, |v| v["id"] == 3).await["result"].clone();
        let ids: Vec<&str> = h["messages"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["h1", "m1"]);
        assert_eq!(h["messages"][0]["date"].as_i64(), Some(1_797_069_600));
        assert_eq!(h["more"], false);

        // typing out (once per 3 s) and in
        ask(4, "typing", json!({"chat": chat}));
        ask(5, "typing", json!({"chat": chat}));
        got(&mut seen, "@+typing=active TAGMSG #x").await;
        say.send("@+typing=active :bob!u@h TAGMSG #x".into()).unwrap();
        let t = wait(&mut rx, |v| v["event"] == "typing").await;
        assert_eq!((t["chat"].as_str(), t["name"].as_str(), t["typing"].as_bool()), (Some("local/#x"), Some("bob"), Some(true)));

        // read here: MARKREAD at the message's time; read elsewhere: unread 0 here
        ask(6, "mark_read", json!({"chat": chat, "ids": ["m1"]}));
        assert_eq!(got(&mut seen, "MARKREAD").await, "MARKREAD #x timestamp=2026-12-12T10:00:05.000Z");
        say.send(":srv MARKREAD #x timestamp=2026-12-12T10:00:09.000Z".into()).unwrap();
        let r = wait(&mut rx, |v| v["event"] == "read").await;
        assert_eq!((r["chat"].as_str(), r["unread"].as_i64()), (Some("local/#x"), Some(0)));

        // deleting for everyone: REDACT, and the server's echo deletes it
        ask(7, "delete", json!({"chat": chat, "ids": ["m1"], "revoke": true}));
        got(&mut seen, "REDACT #x m1").await;
        let d = wait(&mut rx, |v| v["event"] == "message_delete").await;
        assert_eq!(d["ids"], json!(["m1"]));
        // typing went out once
        assert!(seen.try_recv().map_or(true, |l| !l.contains("+typing")));
        tx.send(json!({"method": "stop"}).to_string()).unwrap();
    }

    /// A channel you left stays away when the connection comes back, though it is in the settings.
    #[tokio::test]
    async fn stays_out_of_a_channel_you_left() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (out, mut rx) = mpsc::unbounded_channel();
        let tx = spawn(out);
        let cfg = json!({"irc_servers": [{"name": "local", "host": "127.0.0.1", "port": port, "tls": false, "nick": "me", "channels": ["#x", "#y"]}]});
        tx.send(json!({"id": 1, "method": "start", "params": {"config": cfg}}).to_string()).unwrap();
        tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let joined = tokio::time::timeout(Duration::from_secs(60), async {
            let mut joined = Vec::new();
            for round in 0..2 {
                let (sock, _) = listener.accept().await.unwrap();
                let (rd, mut wr) = tokio::io::split(sock);
                let mut rd = BufReader::new(rd).lines();
                let mut joins = Vec::new();
                while let Ok(Some(line)) = rd.next_line().await {
                    if line.starts_with("CAP LS") {
                        wr.write_all(b":srv CAP * LS :\r\n:srv 001 me :hi\r\n").await.unwrap();
                    } else if let Some(ch) = line.strip_prefix("JOIN ") {
                        joins.push(ch.to_string());
                        wr.write_all(format!(":me!u@h JOIN {ch}\r\n:srv PING :{ch}\r\n").as_bytes()).await.unwrap();
                    } else if line == "PONG :#y" {
                        // both joins are handled: leave #x, then the connection drops
                        if round == 1 {
                            break;
                        }
                        tx.send(json!({"id": 2, "method": "act", "params": {"op": "leave", "chat": "local/#x", "args": {}}}).to_string()).unwrap();
                    } else if line.starts_with("PART #x") {
                        // `left` is noted right after the line is queued
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        break;
                    }
                }
                joined.push(joins);
            }
            joined
        })
        .await
        .expect("no second connection");
        assert_eq!(joined, [vec!["#x", "#y"], vec!["#y"]]);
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
