//! Discord without its web app (experimental: Preferences › Discord › *Connect directly*):
//! the gateway for live events and the REST API, straight from this program. No hidden
//! discord.com window, so none of its memory (half a gigabyte and more).
//!
//! The login still happens in Discord's own window (captcha and two-step verification work
//! there as on the website); the agent hands over the token and the `X-Super-Properties`
//! the web app sends, and the window closes. From then on this module does what the agent
//! did: it answers the same commands (`call`) and turns Discord's gateway events into the
//! agent's reports, so the rest of the plugin (discord.rs, more.rs) works unchanged.
//!
//! Discord doesn't allow other programs on a user account; it may ask for a captcha or
//! verification, or block the account. The interface says so next to the setting.

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::protocol::{frame::coding::CloseCode, Message as WsMessage};

const API: &str = "https://discord.com/api/v9";
const GATEWAY: &str = "wss://gateway.discord.gg";
/// What we look like when the web app didn't tell us (an older login): Chrome on Windows.
const FALLBACK_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

type R<T> = Result<T, String>;

/// An error of the REST API: the HTTP status and Discord's own message.
struct RestError {
    status: u16,
    message: String,
}

impl RestError {
    fn text(&self) -> String {
        if self.message.is_empty() {
            format!("HTTP {}", self.status)
        } else {
            self.message.clone()
        }
    }
}

pub struct Direct {
    http: reqwest::Client,
    token: String,
    /// the X-Super-Properties header (base64) and what it says, for the gateway's identify
    props_header: String,
    props: Value,
    /// reports for the plugin, in the agent's form ({"t": "message", …})
    events: mpsc::UnboundedSender<Value>,
    stop: watch::Sender<bool>,
    /// frames for the gateway of the current connection (None while not connected)
    outbox: std::sync::Mutex<Option<mpsc::UnboundedSender<String>>>,
    /// server id -> requests that wait for its member list (GUILD_MEMBER_LIST_UPDATE)
    member_wait: std::sync::Mutex<HashMap<String, Vec<tokio::sync::oneshot::Sender<Value>>>>,
    /// the gateway session's id (READY): a bot's buttons (interactions) name it
    pub session_id: std::sync::Mutex<Option<String>>,
}

/// A server channel's member list as the gateway sends it (GUILD_MEMBER_LIST_UPDATE, its
/// SYNC operation), in MultiZilla's form: people under their hoisted role or online/offline.
fn member_list(d: &Value, owner: Option<&str>) -> Vec<Value> {
    let mut out = Vec::new();
    for op in d.get("ops").and_then(Value::as_array).into_iter().flatten().filter(|o| o.get("op").and_then(Value::as_str) == Some("SYNC")) {
        let mut group = String::new();
        for item in op.get("items").and_then(Value::as_array).into_iter().flatten() {
            if let Some(g) = item.get("group") {
                group = s(g, "id").unwrap_or_default();
                continue;
            }
            let Some(m) = item.get("member") else { continue };
            let u = m.get("user").cloned().unwrap_or(Value::Null);
            let Some(id) = s(&u, "id") else { continue };
            let name = s(m, "nick").or_else(|| s(&u, "global_name")).or_else(|| s(&u, "username")).unwrap_or_default();
            let status = m.pointer("/presence/status").and_then(Value::as_str).unwrap_or("offline");
            let role = if owner == Some(id.as_str()) { "owner" } else { "member" };
            out.push(json!({"user": id, "name": name, "role": role, "online": status != "offline" && group != "offline",
                "username": s(&u, "username"), "bot": u.get("bot").and_then(Value::as_bool).unwrap_or(false)}));
        }
    }
    out
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str().map(String::from).or_else(|| x.as_i64().map(|n| n.to_string())))
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The client properties: the web app's own (`header`, base64 JSON) or Chrome's.
fn properties(header: Option<&str>) -> (String, Value) {
    let decoded = header
        .and_then(|h| base64::engine::general_purpose::STANDARD.decode(h.trim()).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|v| v.is_object());
    if let (Some(h), Some(v)) = (header, decoded) {
        return (h.trim().to_string(), v);
    }
    let v = json!({
        "os": "Windows", "browser": "Chrome", "device": "", "system_locale": "en-US",
        "browser_user_agent": FALLBACK_UA, "browser_version": "131.0.0.0", "os_version": "10",
        "referrer": "", "referring_domain": "", "referrer_current": "", "referring_domain_current": "",
        "release_channel": "stable", "client_event_source": null
    });
    (base64::engine::general_purpose::STANDARD.encode(v.to_string()), v)
}

impl Direct {
    /// Connects in the background; reports go to `events`.
    pub fn start(token: String, props_header: Option<String>, events: mpsc::UnboundedSender<Value>) -> R<Arc<Direct>> {
        let (props_header, props) = properties(props_header.as_deref());
        let ua = props.get("browser_user_agent").and_then(Value::as_str).unwrap_or(FALLBACK_UA).to_string();
        let http = reqwest::Client::builder()
            .user_agent(ua)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| e.to_string())?;
        let (stop, stopped) = watch::channel(false);
        let me = Arc::new(Direct { http, token, props_header, props, events, stop, outbox: Default::default(), member_wait: Default::default(), session_id: Default::default() });
        let gw = me.clone();
        tokio::spawn(async move { gw.gateway(stopped).await });
        Ok(me)
    }

    pub fn shutdown(&self) {
        let _ = self.stop.send(true);
    }

    fn report(&self, v: Value) {
        let _ = self.events.send(v);
    }

    fn state(&self, text: &str, connected: bool) {
        self.report(json!({"t": "state", "text": text, "connected": connected}));
    }

    // ------------------------------------------------------------ REST

    fn request(&self, method: &str, path: &str) -> reqwest::RequestBuilder {
        let m = reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::GET);
        self.http
            .request(m, format!("{API}{path}"))
            .header("Authorization", &self.token)
            .header("X-Super-Properties", &self.props_header)
            .header("X-Discord-Locale", self.props.get("system_locale").and_then(Value::as_str).unwrap_or("en-US"))
            .header("Origin", "https://discord.com")
            .header("Referer", "https://discord.com/channels/@me")
    }

    /// One call of the REST API. Waits out a rate limit (twice at most); a 401 means the login
    /// is gone, which the plugin hears as "unauthorized".
    async fn rest(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, RestError> {
        for _ in 0..3 {
            let mut req = self.request(method, path);
            if let Some(b) = body {
                req = req.json(b);
            }
            let r = req.send().await.map_err(|e| RestError { status: 0, message: e.to_string() })?;
            let status = r.status().as_u16();
            let text = r.text().await.unwrap_or_default();
            let data: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if status == 429 {
                let wait = data.get("retry_after").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.1, 30.0);
                log::info!("discord: rate limited on {path}, waiting {wait} s");
                tokio::time::sleep(Duration::from_secs_f64(wait)).await;
                continue;
            }
            if status == 401 {
                self.report(json!({"t": "unauthorized"}));
            }
            if !(200..300).contains(&status) {
                let message = s(&data, "message").unwrap_or_default();
                return Err(RestError { status, message });
            }
            return Ok(data);
        }
        Err(RestError { status: 429, message: tr!("Discord asks to slow down: try again in a moment.").into() })
    }

    async fn api(&self, method: &str, path: &str, body: Option<Value>) -> R<Value> {
        self.rest(method, path, body.as_ref()).await.map_err(|e| e.text())
    }

    /// Files (and a voice message) with an optional text, as the web app sends them.
    async fn upload(&self, o: &Value) -> R<Value> {
        let ch = s(o, "channelId").unwrap_or_default();
        let mut payload = json!({"content": s(o, "content").unwrap_or_default(), "nonce": nonce(), "attachments": []});
        if let Some(r) = s(o, "replyId") {
            payload["message_reference"] = json!({"message_id": r, "channel_id": ch});
        }
        let voice = o.get("voice").filter(|v| !v.is_null());
        let mut form = reqwest::multipart::Form::new();
        for (i, f) in o.get("files").and_then(Value::as_array).into_iter().flatten().enumerate() {
            let name = s(f, "name").unwrap_or_else(|| "file".into());
            let bytes = base64::engine::general_purpose::STANDARD.decode(s(f, "b64").unwrap_or_default()).map_err(|e| e.to_string())?;
            let part = reqwest::multipart::Part::bytes(bytes)
                .file_name(name.clone())
                .mime_str(&s(f, "mime").unwrap_or_else(|| "application/octet-stream".into()))
                .map_err(|e| e.to_string())?;
            form = form.part(format!("files[{i}]"), part);
            let mut att = json!({"id": i, "filename": name});
            if let Some(v) = voice {
                att["duration_secs"] = v["duration"].clone();
                att["waveform"] = v["waveform"].clone();
            }
            payload["attachments"].as_array_mut().unwrap().push(att);
        }
        if voice.is_some() {
            payload["flags"] = json!(8192);
            payload.as_object_mut().unwrap().remove("content");
        }
        form = form.text("payload_json", payload.to_string());
        let r = self.request("POST", &format!("/channels/{ch}/messages")).multipart(form).send().await.map_err(|e| e.to_string())?;
        let status = r.status().as_u16();
        let data: Value = r.json().await.unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            return Err(s(&data, "message").unwrap_or_else(|| format!("HTTP {status}")));
        }
        Ok(data)
    }

    /// The agent's commands (agent.js, `handle`), with the same answers.
    pub async fn call(&self, o: &Value) -> R<Value> {
        let c = s(o, "c").unwrap_or_default();
        let ch = s(o, "channelId").unwrap_or_default();
        let mid = s(o, "messageId").unwrap_or_default();
        match c.as_str() {
            "open" => {
                let limit = o.get("limit").and_then(Value::as_i64).unwrap_or(50);
                let mut q = format!("?limit={limit}");
                if let Some(b) = s(o, "before") {
                    q.push_str(&format!("&before={b}"));
                }
                let list = self.api("GET", &format!("/channels/{ch}/messages{q}"), None).await?;
                let more = list.as_array().map(|l| l.len() as i64 >= limit).unwrap_or(false);
                Ok(json!({"msgs": list, "more": more}))
            }
            "send" => {
                let mut body = json!({"content": s(o, "content").unwrap_or_default(), "nonce": nonce(), "tts": false});
                if let Some(r) = s(o, "replyId") {
                    body["message_reference"] = json!({"message_id": r, "channel_id": ch});
                }
                // SUPPRESS_NOTIFICATIONS, as Discord's @silent
                if o.get("silent").and_then(Value::as_bool) == Some(true) {
                    body["flags"] = json!(4096);
                }
                self.api("POST", &format!("/channels/{ch}/messages"), Some(body)).await
            }
            "edit" => self.api("PATCH", &format!("/channels/{ch}/messages/{mid}"), Some(json!({"content": s(o, "content")}))).await,
            "delete" => self.api("DELETE", &format!("/channels/{ch}/messages/{mid}"), None).await.map(|_| Value::Null),
            "react" => {
                let name = s(o, "emojiName").unwrap_or_default();
                let emo = match s(o, "emojiId") {
                    Some(id) => format!("{name}:{id}"),
                    None => urlencode(&name),
                };
                let how = if o.get("add").and_then(Value::as_bool).unwrap_or(true) { "PUT" } else { "DELETE" };
                self.api(how, &format!("/channels/{ch}/messages/{mid}/reactions/{emo}/@me"), None).await.map(|_| Value::Null)
            }
            "ack" => {
                let _ = self.rest("POST", &format!("/channels/{ch}/messages/{mid}/ack"), Some(&json!({"token": null}))).await;
                Ok(Value::Null)
            }
            "typing" => {
                let _ = self.rest("POST", &format!("/channels/{ch}/typing"), None).await;
                Ok(Value::Null)
            }
            "roles" => self.api("GET", &format!("/guilds/{}/roles", s(o, "guildId").unwrap_or_default()), None).await,
            "pin" => {
                let pin = o.get("pin").and_then(Value::as_bool).unwrap_or(true);
                let how = if pin { "PUT" } else { "DELETE" };
                match self.rest(how, &format!("/channels/{ch}/messages/pins/{mid}"), None).await {
                    Ok(_) => {}
                    Err(e) if e.status == 404 || e.status == 405 => {
                        self.api(how, &format!("/channels/{ch}/pins/{mid}"), None).await?;
                    }
                    Err(e) => return Err(e.text()),
                }
                Ok(json!(pin))
            }
            "pins" => self.api("GET", &format!("/channels/{ch}/pins"), None).await,
            "search" => {
                let mut qs = "?sort_by=timestamp&sort_order=desc".to_string();
                if let Some(q) = s(o, "query").filter(|q| !q.is_empty()) {
                    qs.push_str(&format!("&content={}", urlencode(&q)));
                }
                if let Some(h) = s(o, "has") {
                    qs.push_str(&format!("&has={}", urlencode(&h)));
                }
                let base = match s(o, "guildId") {
                    Some(g) => format!("/guilds/{g}/messages/search"),
                    None => format!("/channels/{ch}/messages/search"),
                };
                let r = self.api("GET", &format!("{base}{qs}"), None).await?;
                let flat: Vec<Value> = r
                    .get("messages")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|g| g.get(0).cloned())
                    .collect();
                Ok(json!({"msgs": flat}))
            }
            "leave" => {
                let path = if o.get("group").and_then(Value::as_bool).unwrap_or(false) {
                    format!("/channels/{ch}")
                } else {
                    format!("/users/@me/guilds/{}", s(o, "guildId").unwrap_or_default())
                };
                self.api("DELETE", &path, Some(json!({"lurking": false}))).await.map(|_| Value::Null)
            }
            "closedm" => self.api("DELETE", &format!("/channels/{ch}"), None).await.map(|_| Value::Null),
            "opendm" => self.api("POST", "/users/@me/channels", Some(json!({"recipients": [s(o, "userId")]}))).await,
            "user" => {
                let uid = s(o, "userId").unwrap_or_default();
                match self.api("GET", &format!("/users/{uid}/profile?with_mutual_guilds=true"), None).await {
                    Ok(p) => Ok(p),
                    Err(_) => Ok(json!({"user": self.api("GET", &format!("/users/{uid}"), None).await?})),
                }
            }
            "mute" => {
                let guild = s(o, "guildId").unwrap_or_else(|| "@me".into());
                let muted = o.get("muted").and_then(Value::as_bool).unwrap_or(false);
                let payload = match s(o, "channelId") {
                    Some(c) => {
                        let config = s(o, "until").map(|u| json!({"selected_time_window": -1, "end_time": u}));
                        json!({"channel_overrides": {c: {"muted": muted, "mute_config": config}}})
                    }
                    None => json!({"muted": muted}),
                };
                self.api("PATCH", &format!("/users/@me/guilds/{guild}/settings"), Some(payload)).await?;
                Ok(json!(muted))
            }
            "rest" => {
                let body = o.get("body").filter(|b| !b.is_null()).cloned();
                self.api(&s(o, "method").unwrap_or_else(|| "GET".into()), &s(o, "path").unwrap_or_default(), body).await
            }
            "upload" => self.upload(o).await,
            // a server's member list: asked for the way Discord's app asks (op 14, the first
            // hundred of a channel), answered by GUILD_MEMBER_LIST_UPDATE
            "members" => {
                let guild = s(o, "guildId").ok_or("Discord: which server?")?;
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.member_wait.lock().unwrap().entry(guild.clone()).or_default().push(tx);
                let frame = json!({"op": 14, "d": {"guild_id": guild, "typing": true, "activities": true, "threads": false, "channels": {ch.clone(): [[0, 99]]}}});
                let sent = self.outbox.lock().unwrap().as_ref().is_some_and(|out| out.send(frame.to_string()).is_ok());
                if !sent {
                    return Err(tr!("Discord isn't connected.").into());
                }
                let d = tokio::time::timeout(Duration::from_secs(10), rx).await.map_err(|_| tr!("Discord didn't send the member list.").to_string())?.map_err(|e| e.to_string())?;
                Ok(json!(member_list(&d, s(o, "ownerId").as_deref())))
            }
            "logout" => {
                let _ = self.rest("POST", "/auth/logout", Some(&json!({"provider": null, "voip_provider": null}))).await;
                Ok(Value::Null)
            }
            other => Err(format!("unknown command {other}")),
        }
    }

    // ------------------------------------------------------------ the gateway

    /// Connected until told to stop: resumes the session after a dropped connection, logs in
    /// anew when Discord says the session is gone.
    async fn gateway(self: Arc<Self>, mut stop: watch::Receiver<bool>) {
        let mut session = Session::default();
        let mut wait = 0u64;
        loop {
            if *stop.borrow() {
                return;
            }
            if wait > 0 {
                self.state(tr!("connecting…"), false);
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(wait)) => {}
                    _ = stop.changed() => return,
                }
            }
            match self.connection(&mut session, &mut stop).await {
                End::Stop => return,
                End::Fatal(text) => {
                    self.state(&text, false);
                    return;
                }
                End::Again { ok } => wait = if ok { 1 } else { (wait * 2).clamp(2, 60) },
            }
        }
    }

    async fn connection(&self, session: &mut Session, stop: &mut watch::Receiver<bool>) -> End {
        let base = session.resume_url.clone().filter(|_| session.id.is_some()).unwrap_or_else(|| GATEWAY.to_string());
        let url = format!("{}/?encoding=json&v=9", base.trim_end_matches('/'));
        let tls = match tls_config() {
            Ok(c) => c,
            Err(e) => return End::Fatal(e),
        };
        let connector = tokio_tungstenite::Connector::Rustls(tls);
        let ws = tokio::select! {
            r = tokio_tungstenite::connect_async_tls_with_config(url.as_str(), None, false, Some(connector)) => r,
            _ = stop.changed() => return End::Stop,
        };
        let (mut ws, _) = match ws {
            Ok(x) => x,
            Err(e) => {
                log::warn!("discord gateway: {e}");
                return End::Again { ok: false };
            }
        };
        let mut beat = tokio::time::interval(Duration::from_secs(3600));
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        *self.outbox.lock().unwrap() = Some(out_tx);
        let mut acked = true;
        let mut ok = false;
        loop {
            let frame = tokio::select! {
                f = ws.next() => f,
                Some(out) = out_rx.recv() => {
                    let _ = ws.send(WsMessage::text(out)).await;
                    continue;
                }
                _ = beat.tick() => {
                    if !acked {
                        log::warn!("discord gateway: no heartbeat answer, reconnecting");
                        let _ = ws.close(None).await;
                        return End::Again { ok };
                    }
                    acked = false;
                    let _ = ws.send(WsMessage::text(json!({"op": 1, "d": session.seq}).to_string())).await;
                    continue;
                }
                _ = stop.changed() => {
                    let _ = ws.close(None).await;
                    return End::Stop;
                }
            };
            let text = match frame {
                Some(Ok(WsMessage::Text(t))) => t.to_string(),
                Some(Ok(WsMessage::Close(c))) => {
                    let code = c.as_ref().map(|c| u16::from(c.code)).unwrap_or(0);
                    log::warn!("discord gateway closed: {code} {}", c.as_ref().map(|c| c.reason.to_string()).unwrap_or_default());
                    return match code {
                        4004 => {
                            self.report(json!({"t": "unauthorized"}));
                            End::Stop
                        }
                        4010..=4014 => End::Fatal(tr!("Discord refused the connection").into()),
                        // the session can't be resumed: log in anew
                        4007 | 4009 => {
                            session.id = None;
                            End::Again { ok }
                        }
                        _ => End::Again { ok },
                    };
                }
                Some(Ok(_)) => continue,
                Some(Err(e)) => {
                    log::warn!("discord gateway: {e}");
                    return End::Again { ok };
                }
                None => return End::Again { ok },
            };
            let Ok(p) = serde_json::from_str::<Value>(&text) else { continue };
            if let Some(n) = p.get("s").and_then(Value::as_i64) {
                session.seq = Some(n);
            }
            match p.get("op").and_then(Value::as_i64).unwrap_or(-1) {
                // hello: the heartbeat, then log in or resume
                10 => {
                    let ms = p.pointer("/d/heartbeat_interval").and_then(Value::as_u64).unwrap_or(41250);
                    beat = tokio::time::interval_at(
                        tokio::time::Instant::now() + Duration::from_millis(ms / 2),
                        Duration::from_millis(ms),
                    );
                    let hello = match (&session.id, session.seq) {
                        (Some(id), Some(seq)) => json!({"op": 6, "d": {"token": self.token, "session_id": id, "seq": seq}}),
                        _ => {
                            self.state(tr!("connecting…"), false);
                            json!({"op": 2, "d": {
                                "token": self.token,
                                "capabilities": 0,
                                "properties": self.props,
                                "presence": {"status": "unknown", "since": 0, "activities": [], "afk": false},
                                "compress": false,
                                "client_state": {"guild_versions": {}}
                            }})
                        }
                    };
                    if ws.send(WsMessage::text(hello.to_string())).await.is_err() {
                        return End::Again { ok };
                    }
                }
                11 => acked = true,
                // Discord asks for a heartbeat now
                1 => {
                    let _ = ws.send(WsMessage::text(json!({"op": 1, "d": session.seq}).to_string())).await;
                }
                // reconnect (and resume)
                7 => {
                    let _ = ws.close(Some(close_frame())).await;
                    return End::Again { ok: true };
                }
                // invalid session: resumable or not
                9 => {
                    if !p.get("d").and_then(Value::as_bool).unwrap_or(false) {
                        session.id = None;
                        session.seq = None;
                    }
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                    let _ = ws.close(Some(close_frame())).await;
                    return End::Again { ok: true };
                }
                0 => {
                    let t = p.get("t").and_then(Value::as_str).unwrap_or("");
                    let d = p.get("d").cloned().unwrap_or(Value::Null);
                    match t {
                        "READY" => {
                            session.id = s(&d, "session_id");
                            *self.session_id.lock().unwrap() = session.id.clone();
                            session.resume_url = s(&d, "resume_gateway_url");
                            session.me = d.pointer("/user/id").and_then(Value::as_str).unwrap_or("").to_string();
                            ok = true;
                            for ev in ready_events(&d) {
                                self.report(ev);
                            }
                        }
                        "RESUMED" => {
                            ok = true;
                            self.state(tr!("connected"), true);
                        }
                        // a member list someone waits for
                        "GUILD_MEMBER_LIST_UPDATE" => {
                            let waiting = s(&d, "guild_id").and_then(|g| self.member_wait.lock().unwrap().remove(&g)).unwrap_or_default();
                            for w in waiting {
                                let _ = w.send(d.clone());
                            }
                        }
                        _ => {
                            if let Some(ev) = dispatch(t, d, &session.me) {
                                self.report(ev);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[derive(Default)]
struct Session {
    id: Option<String>,
    seq: Option<i64>,
    resume_url: Option<String>,
    me: String,
}

enum End {
    Stop,
    Fatal(String),
    /// connect again; `ok` when this connection got as far as READY (no long wait then)
    Again { ok: bool },
}

/// A close that keeps the session resumable (not 1000 or 1001).
fn close_frame() -> tokio_tungstenite::tungstenite::protocol::CloseFrame {
    tokio_tungstenite::tungstenite::protocol::CloseFrame { code: CloseCode::from(4000), reason: "reconnect".into() }
}

fn nonce() -> String {
    // a snowflake of now, as the web app sends
    let ms = chrono::Utc::now().timestamp_millis() - 1_420_070_400_000;
    ((ms as u64) << 22).to_string()
}

/// TLS for the gateway with rustls' aws-lc provider, named here so the program needn't pick
/// a process-wide default (reqwest brings ring as well).
fn tls_config() -> R<Arc<rustls::ClientConfig>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// READY in the agent's reports: who you are, the DMs and servers with their channels, your
/// friends and blocks, what you read and muted, who is online; then "ready".
/// Discord sends some of it deduplicated (user ids pointing into `users`): both forms work.
fn ready_events(d: &Value) -> Vec<Value> {
    let users: HashMap<String, Value> = d
        .get("users")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|u| Some((s(u, "id")?, u.clone())))
        .collect();
    let user = |id: &str| users.get(id).cloned().unwrap_or_else(|| json!({"id": id}));
    let mut out = vec![json!({"t": "me", "user": d.get("user").cloned().unwrap_or(Value::Null), "session": d.get("auth_session_id_hash")})];

    let dms: Vec<Value> = d
        .get("private_channels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|ch| {
            let mut ch = ch.clone();
            if ch.get("recipients").is_none() {
                let rec: Vec<Value> = ch
                    .get("recipient_ids")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(user)
                    .collect();
                ch["recipients"] = json!(rec);
            }
            ch
        })
        .collect();
    out.push(json!({"t": "dialogs", "kind": "dm", "channels": dms}));

    for g in d.get("guilds").and_then(Value::as_array).into_iter().flatten() {
        if g.get("unavailable").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        out.push(guild_dialogs(g));
    }

    let relationships: Vec<Value> = d
        .get("relationships")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|r| {
            let mut r = r.clone();
            if r.get("user").is_none() {
                let id = s(&r, "user_id").or_else(|| s(&r, "id")).unwrap_or_default();
                r["user"] = user(&id);
            }
            r
        })
        .collect();
    out.push(json!({"t": "relationships", "list": relationships}));

    let read = d.get("read_state").map(|r| r.get("entries").unwrap_or(r)).and_then(Value::as_array).cloned().unwrap_or_default();
    out.push(json!({"t": "read_states", "entries": read}));

    let settings = d
        .get("user_guild_settings")
        .map(|r| r.get("entries").unwrap_or(r))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let muted = |v: &Value| v.get("muted").and_then(Value::as_bool).unwrap_or(false);
    let guilds: Vec<String> = settings.iter().filter(|e| muted(e)).filter_map(|e| s(e, "guild_id")).collect();
    let channels: Vec<String> = settings
        .iter()
        .flat_map(|e| e.get("channel_overrides").and_then(Value::as_array).cloned().unwrap_or_default())
        .filter(muted)
        .filter_map(|c| s(&c, "channel_id"))
        .collect();
    out.push(json!({"t": "mutes", "guilds": guilds, "channels": channels}));

    out.push(json!({"t": "ready"}));

    // friends online now
    let presences = d
        .get("presences")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| d.pointer("/merged_presences/friends").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    for p in presences {
        let uid = p.pointer("/user/id").and_then(Value::as_str).map(String::from).or_else(|| s(&p, "user_id"));
        if let Some(uid) = uid {
            out.push(json!({"t": "presence", "userId": uid, "status": p.get("status")}));
        }
    }
    out
}

/// A server and its channels in the agent's form; newer gateways put name and icon in
/// `properties`.
fn guild_dialogs(g: &Value) -> Value {
    let props = g.get("properties").cloned().unwrap_or(Value::Null);
    let pick = |k: &str| g.get(k).filter(|v| !v.is_null()).or_else(|| props.get(k)).cloned().unwrap_or(Value::Null);
    let guild = json!({"id": s(g, "id"), "name": pick("name"), "icon": pick("icon"), "owner_id": pick("owner_id")});
    // the active threads you are in come beside the channels (after them: a thread names its
    // parent channel)
    let mut channels = g.get("channels").and_then(Value::as_array).cloned().unwrap_or_default();
    channels.extend(g.get("threads").and_then(Value::as_array).into_iter().flatten().filter(|t| t.get("member").is_some()).cloned());
    json!({"t": "dialogs", "kind": "guild", "guild": guild, "channels": channels})
}

/// A gateway event in the agent's form (agent.js, `subscribe`).
fn dispatch(t: &str, mut d: Value, me: &str) -> Option<Value> {
    let ch = s(&d, "channel_id");
    Some(match t {
        "MESSAGE_CREATE" | "MESSAGE_UPDATE" => {
            // the author's server nickname comes beside the message
            if let Some(member) = d.get("member").cloned() {
                if d.get("author").is_some_and(Value::is_object) {
                    d["author"]["member"] = member;
                }
            }
            json!({"t": if t == "MESSAGE_CREATE" { "message" } else { "edit" }, "msg": d})
        }
        "MESSAGE_DELETE" => json!({"t": "delete", "channelId": ch, "ids": [s(&d, "id")]}),
        "MESSAGE_DELETE_BULK" => json!({"t": "delete", "channelId": ch, "ids": d.get("ids")}),
        "MESSAGE_REACTION_ADD" | "MESSAGE_REACTION_REMOVE" => {
            let uid = s(&d, "user_id").unwrap_or_default();
            let e = d.get("emoji").cloned().unwrap_or(Value::Null);
            json!({"t": "reaction", "channelId": ch, "messageId": s(&d, "message_id"), "userId": uid,
                "add": t == "MESSAGE_REACTION_ADD", "emoji": {"id": e.get("id"), "name": e.get("name")}, "me": uid == me})
        }
        "TYPING_START" => {
            let uid = s(&d, "user_id")?;
            if uid == me {
                return None;
            }
            let m = d.get("member");
            let name = m
                .and_then(|m| s(m, "nick"))
                .or_else(|| m.and_then(|m| m.get("user")).and_then(|u| s(u, "global_name").or_else(|| s(u, "username"))));
            json!({"t": "typing", "channelId": ch, "userId": uid, "name": name})
        }
        "PRESENCE_UPDATE" => json!({"t": "presence", "userId": d.pointer("/user/id"), "status": d.get("status")}),
        "MESSAGE_ACK" => json!({"t": "ack", "channelId": ch, "messageId": s(&d, "message_id")}),
        // a friend or block added or removed: RELATIONSHIP_UPDATE only changes a nickname
        "RELATIONSHIP_ADD" | "RELATIONSHIP_REMOVE" => {
            json!({"t": "relationship", "add": t == "RELATIONSHIP_ADD", "id": s(&d, "id")?, "type": d.get("type"), "user": d.get("user")})
        }
        "CHANNEL_CREATE" | "THREAD_CREATE" => json!({"t": "channel", "channel": d}),
        "CHANNEL_UPDATE" => json!({"t": "channel_update", "channel": d}),
        "CHANNEL_DELETE" | "THREAD_DELETE" => json!({"t": "gone", "channelId": s(&d, "id")}),
        // left a thread (or removed from it): it goes from the list
        "THREAD_MEMBERS_UPDATE" if d.get("removed_member_ids").and_then(Value::as_array).is_some_and(|l| l.iter().any(|u| u.as_str() == Some(me))) => {
            json!({"t": "gone", "channelId": s(&d, "id")})
        }
        "GUILD_DELETE" => {
            if d.get("unavailable").and_then(Value::as_bool).unwrap_or(false) {
                return None;
            }
            json!({"t": "gone", "guildId": s(&d, "id")})
        }
        // a server you joined (or one that is available again)
        "GUILD_CREATE" => {
            let mut v = guild_dialogs(&d);
            v["t"] = json!("guild_added");
            v
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_lists() {
        let d = json!({"guild_id": "5", "ops": [{"op": "SYNC", "range": [0, 99], "items": [
            {"group": {"id": "online", "count": 1}},
            {"member": {"nick": "Boss", "user": {"id": "1", "username": "boss"}, "presence": {"status": "online"}}},
            {"group": {"id": "offline", "count": 1}},
            {"member": {"user": {"id": "2", "username": "ann", "global_name": "Ann"}, "presence": {"status": "offline"}}}
        ]}, {"op": "UPDATE", "items": []}]});
        let l = member_list(&d, Some("1"));
        assert_eq!(l.len(), 2);
        assert_eq!((l[0]["name"].as_str(), l[0]["role"].as_str(), l[0]["online"].as_bool()), (Some("Boss"), Some("owner"), Some(true)));
        assert_eq!((l[1]["name"].as_str(), l[1]["online"].as_bool()), (Some("Ann"), Some(false)));
    }

    #[test]
    fn ready_both_forms() {
        let d = json!({
            "user": {"id": "1", "username": "me"},
            "users": [{"id": "2", "username": "friend"}],
            "private_channels": [{"id": "10", "type": 1, "recipient_ids": ["2"]}],
            "guilds": [{"id": "5", "properties": {"name": "Server", "icon": null}, "channels": [{"id": "50", "type": 0, "name": "general"}]},
                       {"id": "6", "unavailable": true}],
            "relationships": [{"id": "2", "type": 1, "user_id": "2"}],
            "read_state": {"entries": [{"id": "10", "last_message_id": "9", "mention_count": 1}]},
            "user_guild_settings": {"entries": [{"guild_id": "5", "muted": false, "channel_overrides": [{"channel_id": "50", "muted": true}]}]}
        });
        let ev = ready_events(&d);
        let kinds: Vec<&str> = ev.iter().filter_map(|e| e["t"].as_str()).collect();
        assert_eq!(kinds, ["me", "dialogs", "dialogs", "relationships", "read_states", "mutes", "ready"]);
        assert_eq!(ev[1]["channels"][0]["recipients"][0]["username"], "friend");
        assert_eq!(ev[2]["guild"]["name"], "Server");
        assert_eq!(ev[3]["list"][0]["user"]["username"], "friend");
        assert_eq!(ev[5]["channels"][0], "50");
    }

    #[test]
    fn events() {
        let m = dispatch("MESSAGE_CREATE", json!({"id": "1", "channel_id": "2", "author": {"id": "3"}, "member": {"nick": "Nick"}}), "9").unwrap();
        assert_eq!(m["t"], "message");
        assert_eq!(m["msg"]["author"]["member"]["nick"], "Nick");
        assert!(dispatch("TYPING_START", json!({"channel_id": "2", "user_id": "9"}), "9").is_none());
        let r = dispatch("MESSAGE_REACTION_ADD", json!({"channel_id": "2", "message_id": "4", "user_id": "9", "emoji": {"name": "👍"}}), "9").unwrap();
        assert_eq!(r["me"], true);
        assert!(dispatch("GUILD_DELETE", json!({"id": "5", "unavailable": true}), "9").is_none());
        let b = dispatch("RELATIONSHIP_ADD", json!({"id": "6", "type": 2, "user": {"id": "6", "username": "spam"}}), "9").unwrap();
        assert_eq!((b["t"].as_str(), b["add"].as_bool(), b["type"].as_i64()), (Some("relationship"), Some(true), Some(2)));
        assert_eq!(dispatch("RELATIONSHIP_REMOVE", json!({"id": "6", "type": 2}), "9").unwrap()["add"], json!(false));
        // threads: the ones you are in come with the channels, and leaving one removes it
        let g = guild_dialogs(&json!({"id": "5", "name": "S", "channels": [{"id": "50", "type": 0}],
            "threads": [{"id": "51", "type": 11, "parent_id": "50", "member": {}}, {"id": "52", "type": 11, "parent_id": "50"}]}));
        assert_eq!(g["channels"].as_array().map(Vec::len), Some(2));
        assert_eq!(dispatch("THREAD_CREATE", json!({"id": "53", "type": 11}), "9").unwrap()["t"], "channel");
        let left = dispatch("THREAD_MEMBERS_UPDATE", json!({"id": "51", "removed_member_ids": ["9"]}), "9").unwrap();
        assert_eq!((left["t"].as_str(), left["channelId"].as_str()), (Some("gone"), Some("51")));
        assert!(dispatch("THREAD_MEMBERS_UPDATE", json!({"id": "51", "removed_member_ids": ["8"]}), "9").is_none());
    }

    #[test]
    fn properties_fallback_and_own() {
        let (h, v) = properties(None);
        assert_eq!(v["browser"], "Chrome");
        let (h2, v2) = properties(Some(&h));
        assert_eq!(h2, h);
        assert_eq!(v2, v);
        assert_eq!(properties(Some("not base64!")).1["browser"], "Chrome");
    }
}
