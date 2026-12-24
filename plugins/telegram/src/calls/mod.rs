//! Telegram calls, one to one, with sound: TDLib does the call's setup (the key exchange,
//! ringing, the servers), and this module what Telegram's own apps leave to tgcalls, their
//! call library: the signaling, the connection and the sound.
//!
//! We speak tgcalls' "InstanceV2" protocol, versions 7.0.0 (signaling as one encrypted
//! message per packet) and 8.0.0 and 9.0.0 (acknowledged and resent until acknowledged;
//! module crypto). Its messages (module signaling) go through Telegram as TDLib's
//! `sendCallSignalingData`; the other side's come as `updateNewCallSignalingData`. The
//! connection itself is ordinary WebRTC: ICE through Telegram's STUN and TURN servers (or
//! directly, when the privacy settings allow it), DTLS-SRTP, Opus, and an SCTP data channel
//! for the microphone's state (module media). Telegram's own reflectors, which speak a
//! protocol of their own, aren't used.
//!
//! The call bar is driven by "call" events, as for Signal (docs/plugins/README.md).

mod audio;
mod crypto;
mod media;
mod signaling;

use super::*;
use base64::engine::general_purpose::STANDARD as B64;
use crypto::Crypto;
use media::{Event, Media, Remote};
use signaling::{Content, Message};
use std::time::{Duration, Instant};
use webrtc::peer_connection::{RTCIceServer, RTCPeerConnectionState};

type R<T> = Result<T, String>;

fn err(e: t::Error) -> String {
    e.message
}

/// The versions of tgcalls we speak, as Telegram Desktop lists them (the newest first).
const VERSIONS: [&str; 3] = ["9.0.0", "8.0.0", "7.0.0"];

fn protocol() -> t::CallProtocol {
    t::CallProtocol {
        udp_p2p: true,
        udp_reflector: true,
        min_layer: 65,
        max_layer: 92,
        library_versions: VERSIONS.iter().map(|v| v.to_string()).collect(),
    }
}

/// What the engine of a call is told.
enum In {
    /// signaling data from the other side, as it came
    Signal(Vec<u8>),
    Mute(bool),
    /// the signaling connection wants a packet of its own sent (acks, resends)
    Service(i32),
    Stop,
}

struct Entry {
    net: String,
    id: i32,
    user: i64,
    outgoing: bool,
    state: &'static str,
    engine: Option<mpsc::UnboundedSender<In>>,
    /// signaling that came before the call was ready
    early: Vec<Vec<u8>>,
    connected_at: Option<Instant>,
    muted: bool,
    /// the other side muted its microphone
    remote_muted: bool,
}

fn calls() -> &'static Mutex<Vec<Entry>> {
    static CALLS: OnceLock<Mutex<Vec<Entry>>> = OnceLock::new();
    CALLS.get_or_init(|| Mutex::new(Vec::new()))
}

fn with<T>(net: &str, id: i32, f: impl FnOnce(&mut Entry) -> T) -> Option<T> {
    calls().lock().unwrap().iter_mut().find(|e| e.net == net && e.id == id).map(f)
}

impl Telegram {
    /// The call bar: one call's state (`text` a remark or why it ended, translated).
    fn call_event(&self, id: i32, user: i64, state: &str, text: &str, vars: Value) {
        self.emit(
            "call",
            json!({
                "net": self.net, "chat": self.key(user), "call": format!("{}:{id}", self.net), "state": state,
                "name": self.user_name(user), "text": text, "vars": vars, "video": false, "camera": false,
                "remote_video": false, "video_url": null, "group": false, "participants": [], "tiles": [],
            }),
        );
    }

    fn call_bar(&self, id: i32) {
        let Some((user, state, remote_muted)) = with(&self.net, id, |e| (e.user, e.state, e.remote_muted)) else { return };
        let text = if remote_muted && state == "connected" { tr!("{name} has muted the microphone.") } else { "" };
        self.call_event(id, user, state, text, json!({"name": self.user_name(user)}));
    }

    fn call_ended(&self, id: i32, user: i64, text: &str) {
        let engine = {
            let mut list = calls().lock().unwrap();
            let i = list.iter().position(|e| e.net == self.net && e.id == id);
            i.map(|i| list.remove(i)).and_then(|e| e.engine)
        };
        if let Some(tx) = engine {
            let _ = tx.send(In::Stop);
        }
        self.call_event(id, user, "ended", text, json!({"name": self.user_name(user)}));
    }

    /// TDLib's `updateCall`: ringing, connecting, ready (the engine starts), ended.
    pub(super) fn on_call(self: &Arc<Self>, client: i32, call: t::Call) {
        let id = call.id;
        let user = call.user_id;
        let known = with(&self.net, id, |_| ()).is_some();
        match call.state {
            enums::CallState::Pending(p) => {
                if !known {
                    // a second call while one goes on: declined, as a busy phone does
                    let busy = calls().lock().unwrap().iter().any(|e| e.state != "ended");
                    if busy && !call.is_outgoing {
                        tokio::spawn(async move {
                            let _ = f::discard_call(id, false, String::new(), 0, false, 0, client).await;
                        });
                        return;
                    }
                    calls().lock().unwrap().push(Entry {
                        net: self.net.clone(),
                        id,
                        user,
                        outgoing: call.is_outgoing,
                        state: "outgoing",
                        engine: None,
                        early: Vec::new(),
                        connected_at: None,
                        muted: false,
                        remote_muted: false,
                    });
                }
                let state = match (call.is_outgoing, p.is_received) {
                    (false, _) => "incoming",
                    (true, true) => "ringing",
                    (true, false) => "outgoing",
                };
                with(&self.net, id, |e| e.state = state);
                self.call_bar(id);
            }
            enums::CallState::ExchangingKeys => {
                with(&self.net, id, |e| e.state = "connecting");
                self.call_bar(id);
            }
            enums::CallState::Ready(ready) => {
                let (tx, rx) = mpsc::unbounded_channel();
                let early = with(&self.net, id, |e| {
                    e.state = "connecting";
                    if e.engine.is_some() {
                        return None;
                    }
                    e.engine = Some(tx.clone());
                    Some(std::mem::take(&mut e.early))
                })
                .flatten();
                let Some(early) = early else { return };
                for s in early {
                    let _ = tx.send(In::Signal(s));
                }
                self.call_bar(id);
                let me = self.clone();
                let outgoing = call.is_outgoing;
                tokio::spawn(async move {
                    let r = me.call_engine(client, id, outgoing, ready, rx, tx).await;
                    if let Err(text) = r {
                        log::warn!("call {id}: {text}");
                        let secs = with(&me.net, id, |e| e.connected_at.map(|t| t.elapsed().as_secs() as i32).unwrap_or(0)).unwrap_or(0);
                        let _ = f::discard_call(id, true, String::new(), secs, false, 0, client).await;
                        me.call_ended(id, user, &text);
                    }
                });
            }
            enums::CallState::HangingUp => {}
            enums::CallState::Discarded(d) => {
                let outgoing = call.is_outgoing;
                let text = match d.reason {
                    enums::CallDiscardReason::Missed if outgoing => tr!("No answer."),
                    enums::CallDiscardReason::Missed => tr!("You missed the call."),
                    enums::CallDiscardReason::Declined if outgoing => tr!("{name} declined the call."),
                    enums::CallDiscardReason::Declined => tr!("You declined the call."),
                    enums::CallDiscardReason::Disconnected => tr!("The call ended: the connection was lost."),
                    enums::CallDiscardReason::UpgradeToGroupCall(_) => tr!("The call became a group call, which MultiZilla can't join yet."),
                    _ => tr!("The call ended."),
                };
                if known {
                    self.call_ended(id, user, text);
                }
            }
            enums::CallState::Error(err) => {
                log::warn!("call {id}: {:?}", err.error);
                if known {
                    self.call_ended(id, user, tr!("The call couldn't connect."));
                }
            }
        }
    }

    /// TDLib's `updateNewCallSignalingData`: for the engine.
    pub(super) fn on_call_signaling(&self, call_id: i32, data: &str) {
        let Ok(bytes) = B64.decode(data) else { return };
        with(&self.net, call_id, |e| match &e.engine {
            Some(tx) => {
                let _ = tx.send(In::Signal(bytes));
            }
            None => e.early.push(bytes),
        });
    }

    /// The call bar's and `/call`'s operations: "call" (in a person's chat), "call_accept",
    /// "call_hangup" (also declining), "call_mute" (`args.mute`).
    pub(super) async fn call_act(self: &Arc<Self>, op: &str, chat: Option<i64>, a: &Value) -> R<Value> {
        let client = self.client().ok_or_else(|| tr!("Telegram is not connected").to_string())?;
        // the call the bar means ("tg-2:123"), else this account's
        let id = a.get("call").and_then(Value::as_str).and_then(|c| c.rsplit(':').next()).and_then(|n| n.parse::<i32>().ok());
        let current = || -> Option<(i32, i64, bool, &'static str, Option<Instant>)> {
            let list = calls().lock().unwrap();
            list.iter()
                .find(|e| e.net == self.net && id.is_none_or(|i| i == e.id))
                .map(|e| (e.id, e.user, e.outgoing, e.state, e.connected_at))
        };
        match op {
            "call" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat(op))?;
                if chat <= 0 {
                    return Err(tr!("Calls in Telegram groups aren't possible in MultiZilla yet.").into());
                }
                if calls().lock().unwrap().iter().any(|e| e.state != "ended") {
                    return Err(tr!("There is a call going on already.").into());
                }
                // a private chat's id is the person's
                f::create_call(chat, protocol(), false, client).await.map_err(err)?;
                Ok(Value::Null)
            }
            "call_accept" => {
                let (id, _, outgoing, state, _) = current().ok_or(tr!("There is no call to answer."))?;
                if outgoing || state != "incoming" {
                    return Err(tr!("There is no call to answer.").into());
                }
                with(&self.net, id, |e| e.state = "connecting");
                self.call_bar(id);
                f::accept_call(id, protocol(), client).await.map_err(err)?;
                Ok(Value::Null)
            }
            "call_hangup" => {
                let (id, user, _, state, since) = current().ok_or(tr!("There is no call going on."))?;
                let secs = since.map(|t| t.elapsed().as_secs() as i32).unwrap_or(0);
                let r = f::discard_call(id, false, String::new(), secs, false, 0, client).await;
                let text = if state == "incoming" { tr!("You declined the call.") } else { tr!("The call ended.") };
                self.call_ended(id, user, text);
                r.map_err(err)?;
                Ok(Value::Null)
            }
            "call_mute" => {
                let (id, ..) = current().ok_or(tr!("There is no call going on."))?;
                let on = a.get("mute").and_then(Value::as_bool).unwrap_or(true);
                let tx = with(&self.net, id, |e| {
                    e.muted = on;
                    e.engine.clone()
                })
                .flatten();
                if let Some(tx) = tx {
                    let _ = tx.send(In::Mute(on));
                }
                Ok(Value::Null)
            }
            _ => Err(crate::actions::not_possible("Telegram", op)),
        }
    }

    /// One call, from TDLib's "ready" to the end: signaling, connection, sound. An error is
    /// the text the call bar shows when it ends.
    async fn call_engine(
        self: &Arc<Self>,
        client: i32,
        id: i32,
        outgoing: bool,
        ready: t::CallStateReady,
        mut rx: mpsc::UnboundedReceiver<In>,
        me: mpsc::UnboundedSender<In>,
    ) -> Result<(), String> {
        let version = ready.protocol.library_versions.first().cloned().unwrap_or_default();
        let acked = match version.as_str() {
            "7.0.0" => false,
            "8.0.0" | "9.0.0" => true,
            other => {
                log::warn!("call {id}: tgcalls version {other:?}");
                return Err(tr!("The other side's Telegram uses a kind of call MultiZilla doesn't know.").into());
            }
        };
        let key = B64.decode(&ready.encryption_key).map_err(|e| e.to_string())?;
        let mut sig = Sig { crypto: Crypto::new(&key, outgoing).ok_or("bad call key")?, acked, client, id, me };

        // Telegram's STUN and TURN servers (IPv4; the reflectors aren't ours to use)
        let mut servers = Vec::new();
        for s in &ready.servers {
            if let enums::CallServerType::Webrtc(w) = &s.r#type {
                if s.ip_address.is_empty() {
                    continue;
                }
                let at = format!("{}:{}", s.ip_address, s.port);
                if w.supports_stun {
                    servers.push(RTCIceServer { urls: vec![format!("stun:{at}")], ..Default::default() });
                }
                if w.supports_turn && !w.username.is_empty() {
                    servers.push(RTCIceServer { urls: vec![format!("turn:{at}?transport=udp")], username: w.username.clone(), credential: w.password.clone() });
                }
            }
        }
        log::info!("call {id}: version {version}, {} servers, p2p {}", servers.len(), ready.allow_p2p);
        let (mtx, mut mrx) = mpsc::unbounded_channel::<Event>();
        let mut media = Media::new(outgoing, servers, !ready.allow_p2p, mtx).await.map_err(|e| {
            log::warn!("call {id}: {e}");
            tr!("The call couldn't connect.").to_string()
        })?;
        if let Err(e) = media.start_sound().await {
            log::warn!("call {id}: sound: {e}");
        }
        media.set_muted(with(&self.net, id, |e| e.muted).unwrap_or(false));

        let mut remote: Option<Remote> = None;
        let mut their: Option<Content> = None;
        let mut applied = false;
        let mut candidates: Vec<String> = Vec::new();
        let mut our_offer: Option<u32> = None;
        let mut connected = false;

        if outgoing {
            let local = media.offer().await.map_err(|e| e.to_string())?;
            sig.send(&Message::InitialSetup { ufrag: local.ufrag, pwd: local.pwd, hash: local.hash, fingerprint: local.fingerprint, setup: "actpass".into() }).await;
            let x = rand::random::<u32>();
            our_offer = Some(x);
            sig.send(&Message::NegotiateChannels { exchange_id: x, contents: vec![signaling::our_audio(media.ssrc)] }).await;
        }

        // as tgcalls: 20 seconds to connect, once both sides are ready
        let deadline = tokio::time::sleep(Duration::from_secs(30));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline, if !connected => return Err(tr!("The call couldn't connect.").into()),
                m = rx.recv() => match m {
                    None | Some(In::Stop) => break,
                    Some(In::Mute(on)) => {
                        media.set_muted(on);
                        media.send_data(&Message::MediaState { muted: on }.to_bytes()).await;
                    }
                    Some(In::Service(cause)) => sig.service(cause).await,
                    Some(In::Signal(data)) => {
                        for m in sig.receive(&data) {
                            match m {
                                Message::InitialSetup { ufrag, pwd, hash, fingerprint, setup } => {
                                    remote = Some(Remote { ufrag, pwd, hash, fingerprint, setup });
                                }
                                Message::NegotiateChannels { exchange_id, contents } => {
                                    if our_offer == Some(exchange_id) {
                                        // their answer to ours: they take our audio
                                        our_offer = None;
                                        continue;
                                    }
                                    // their offer (a race with ours: the caller's wins)
                                    if outgoing && our_offer.is_some() {
                                        continue;
                                    }
                                    sig.send(&Message::NegotiateChannels { exchange_id, contents: signaling::answer(&contents) }).await;
                                    if let Some(a) = contents.into_iter().find(|c| c.kind == "audio") {
                                        their = Some(a);
                                    }
                                    if !outgoing && our_offer.is_none() {
                                        let x = rand::random::<u32>();
                                        our_offer = Some(x);
                                        sig.send(&Message::NegotiateChannels { exchange_id: x, contents: vec![signaling::our_audio(media.ssrc)] }).await;
                                    }
                                }
                                Message::Candidates(list) => candidates.extend(list.into_iter().filter(|c| media::usable_candidate(c))),
                                Message::MediaState { muted } => self.call_remote_muted(id, muted),
                            }
                        }
                        // both their setup and their audio: the connection can start
                        if !applied {
                            if let (Some(r), Some(c)) = (&remote, &their) {
                                let local = media.remote(r, c).await.map_err(|e| {
                                    log::warn!("call {id}: {e}");
                                    tr!("The call couldn't connect.").to_string()
                                })?;
                                if let Some(l) = local {
                                    sig.send(&Message::InitialSetup { ufrag: l.ufrag, pwd: l.pwd, hash: l.hash, fingerprint: l.fingerprint, setup: "passive".into() }).await;
                                }
                                applied = true;
                            }
                        }
                        if applied {
                            for c in candidates.drain(..) {
                                media.add_candidate(&c).await;
                            }
                        }
                    }
                },
                ev = mrx.recv() => match ev {
                    None => break,
                    Some(Event::Candidate(c)) => sig.send(&Message::Candidates(vec![c])).await,
                    Some(Event::DataOpen) => {
                        let muted = with(&self.net, id, |e| e.muted).unwrap_or(false);
                        media.send_data(&Message::MediaState { muted }.to_bytes()).await;
                    }
                    Some(Event::Data(d)) => {
                        if let Some(Message::MediaState { muted }) = Message::parse(&d) {
                            self.call_remote_muted(id, muted);
                        }
                    }
                    Some(Event::State(s)) => match s {
                        RTCPeerConnectionState::Connected if !connected => {
                            connected = true;
                            log::info!("call {id}: connected");
                            with(&self.net, id, |e| {
                                e.state = "connected";
                                e.connected_at.get_or_insert_with(Instant::now);
                            });
                            self.call_bar(id);
                        }
                        RTCPeerConnectionState::Failed => {
                            media.close().await;
                            return Err(if connected { tr!("The call ended: the connection was lost.") } else { tr!("The call couldn't connect.") }.into());
                        }
                        _ => {}
                    },
                },
            }
        }
        media.close().await;
        Ok(())
    }

    fn call_remote_muted(&self, id: i32, muted: bool) {
        if with(&self.net, id, |e| std::mem::replace(&mut e.remote_muted, muted) != muted) == Some(true) {
            self.call_bar(id);
        }
    }
}

/// The signaling connection of one call: encrypted, through TDLib.
struct Sig {
    crypto: Crypto,
    acked: bool,
    client: i32,
    id: i32,
    me: mpsc::UnboundedSender<In>,
}

impl Sig {
    async fn send(&mut self, m: &Message) {
        let data = m.to_bytes();
        log::debug!("call {}: → {}", self.id, String::from_utf8_lossy(&data));
        let packet = if self.acked { self.crypto.send_acked(&data) } else { Some(self.crypto.encrypt_raw(&data)) };
        self.timers();
        if let Some(p) = packet {
            self.out(p).await;
        }
    }

    async fn service(&mut self, cause: i32) {
        let packet = self.crypto.service(cause);
        self.timers();
        if let Some(p) = packet {
            self.out(p).await;
        }
    }

    async fn out(&self, packet: Vec<u8>) {
        if let Err(e) = f::send_call_signaling_data(self.id, B64.encode(packet), self.client).await {
            log::warn!("call {}: signaling: {}", self.id, e.message);
        }
    }

    /// What the connection asked for: a service packet later (or at once).
    fn timers(&mut self) {
        for (delay, cause) in self.crypto.wants.drain(..) {
            let me = self.me.clone();
            tokio::spawn(async move {
                if delay > 0 {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
                let _ = me.send(In::Service(cause));
            });
        }
    }

    /// The messages of a packet from the other side.
    fn receive(&mut self, packet: &[u8]) -> Vec<Message> {
        let raw = if self.acked {
            self.crypto.receive_acked(packet).unwrap_or_default()
        } else {
            self.crypto.decrypt_raw(packet).into_iter().collect()
        };
        self.timers();
        let mut out = Vec::new();
        for r in raw {
            let Some(data) = signaling::gunzip_if_needed(r) else { continue };
            log::debug!("call {}: ← {}", self.id, String::from_utf8_lossy(&data));
            match Message::parse(&data) {
                Some(m) => out.push(m),
                None => log::debug!("call {}: a signaling message we don't know", self.id),
            }
        }
        if out.is_empty() && !packet.is_empty() {
            log::debug!("call {}: signaling packet of {} bytes gave nothing", self.id, packet.len());
        }
        out
    }
}
