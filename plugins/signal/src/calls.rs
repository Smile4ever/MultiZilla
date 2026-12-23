//! Signal calls, one to one and in groups, with sound and video, through RingRTC: Signal's own
//! call library with its prebuilt WebRTC (feature `prebuilt_webrtc`), the same that Signal
//! Desktop uses.
//!
//! RingRTC runs on threads of its own. What it wants sent (offer, answer, ICE, hangup, busy)
//! and every change of a call's state come here over a channel, and are handled on the
//! plugin's own thread, where presage lives: signaling goes out as Signal's CallMessage,
//! states go to MultiZilla as "call" events (the call bar). CallMessages that come in go
//! to RingRTC with the identity keys of both sides, which its SRTP keys depend on.
//!
//! A group call goes through Signal's call server (the SFU, module `group`): RingRTC asks it
//! over HTTP, which the plugin does for it, with the group server's proof that you are a
//! member. Ringing a group and the members' own messages about the call are opaque
//! CallMessages, sent to one member or to the whole group.
//!
//! Video doesn't fit in JSON lines on stdout: pictures go over a WebSocket of their own on
//! 127.0.0.1 (module `video`), whose address with a secret path the "call" events carry.
//! The window shows the other side's pictures and sends the camera's: RingRTC has no camera
//! capturer of its own outside Signal's apps.

use super::{now_ms, Mgr, Signal, R};
use presage::libsignal_service::content::{Content, ContentBody};
use presage::libsignal_service::protocol::{Aci, IdentityKeyStore, ProtocolAddress, ServiceId};
use presage::proto::{call_message, CallMessage, DataMessage, GroupContextV2};
use presage::store::{ContentsStore, Store};
use ringrtc::{
    bin::utils::audio::set_default_audio_devices,
    common::{CallConfig, CallId, CallMediaType, DeviceId, Result as RtcResult},
    core::{
        call_manager::{CallManager, CreateGroupCallParams},
        endpoint::{IceConfig, LocalMedia},
        group_call,
        signaling::{self, HangupType},
    },
    lite::{
        http,
        sfu::{DemuxId, GroupMember, PeekInfo, UserId},
    },
    native::{CallState, CallStateHandler, GroupUpdate, GroupUpdateHandler, NativeCallContext, NativePlatform, SignalingSender},
    webrtc::{
        media::{VideoFrame, VideoPixelFormat, VideoSink, VideoSource},
        peer_connection::AudioLevel,
        peer_connection_factory::{self as pcf, IceServer, IceServers, PeerConnectionFactory},
        peer_connection_observer::NetworkRoute,
    },
};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::mpsc;

/// What RingRTC asks from its threads.
enum Ask {
    Send { to: String, call: u64, device: Option<DeviceId>, msg: signaling::Message },
    State { peer: String, call: u64, state: CallState },
    /// the other side turned its camera on or off
    RemoteVideo { peer: String, on: bool },
    /// an opaque call message (group calls, rings) for one person or a whole group
    Opaque { to: Option<UserId>, group: Option<group_call::GroupId>, data: Vec<u8>, urgent: bool },
    /// a group call changed, or rings
    Group(GroupUpdate),
    /// RingRTC wants the call server asked
    Http { id: u32, request: http::Request },
}

/// RingRTC's side of the channel: signaling, states, and the group-call parts it needs but
/// a one-to-one call never uses.
#[derive(Clone)]
struct Bridge(mpsc::UnboundedSender<Ask>);

impl SignalingSender for Bridge {
    fn send_signaling(&self, recipient_id: &str, call_id: CallId, receiver_device_id: Option<DeviceId>, msg: signaling::Message) -> RtcResult<()> {
        let _ = self.0.send(Ask::Send { to: recipient_id.to_string(), call: call_id.as_u64(), device: receiver_device_id, msg });
        Ok(())
    }
    fn send_call_message(&self, recipient: UserId, data: Vec<u8>, urgency: group_call::SignalingMessageUrgency) -> RtcResult<()> {
        let urgent = matches!(urgency, group_call::SignalingMessageUrgency::HandleImmediately);
        let _ = self.0.send(Ask::Opaque { to: Some(recipient), group: None, data, urgent });
        Ok(())
    }
    // the override (only some members) is for rings Signal resends: everyone gets it here
    fn send_call_message_to_group(&self, group: group_call::GroupId, data: Vec<u8>, urgency: group_call::SignalingMessageUrgency, _: HashSet<UserId>) -> RtcResult<()> {
        let urgent = matches!(urgency, group_call::SignalingMessageUrgency::HandleImmediately);
        let _ = self.0.send(Ask::Opaque { to: None, group: Some(group), data, urgent });
        Ok(())
    }
    fn send_call_message_to_adhoc_group(&self, _: Vec<u8>, _: group_call::SignalingMessageUrgency, _: u64, _: HashMap<UserId, Vec<u8>>) -> RtcResult<()> {
        Ok(())
    }
}

impl CallStateHandler for Bridge {
    fn handle_call_state(&self, remote_peer_id: &str, call_id: CallId, state: CallState) -> RtcResult<()> {
        let _ = self.0.send(Ask::State { peer: remote_peer_id.to_string(), call: call_id.as_u64(), state });
        Ok(())
    }
    fn handle_remote_audio_state(&self, _: &str, _: bool) -> RtcResult<()> {
        Ok(())
    }
    fn handle_remote_video_state(&self, remote_peer_id: &str, enabled: bool) -> RtcResult<()> {
        let _ = self.0.send(Ask::RemoteVideo { peer: remote_peer_id.to_string(), on: enabled });
        Ok(())
    }
    fn handle_remote_sharing_screen(&self, _: &str, _: bool) -> RtcResult<()> {
        Ok(())
    }
    fn handle_network_route(&self, _: &str, _: NetworkRoute) -> RtcResult<()> {
        Ok(())
    }
    fn handle_audio_levels(&self, _: &str, _: AudioLevel, _: AudioLevel) -> RtcResult<()> {
        Ok(())
    }
    fn handle_low_bandwidth_for_video(&self, _: &str, _: bool) -> RtcResult<()> {
        Ok(())
    }
}

impl GroupUpdateHandler for Bridge {
    fn handle_group_update(&self, update: GroupUpdate) -> RtcResult<()> {
        let _ = self.0.send(Ask::Group(update));
        Ok(())
    }
}

impl http::Delegate for Bridge {
    fn send_request(&self, id: u32, request: http::Request) {
        let _ = self.0.send(Ask::Http { id, request });
    }
}

/// RingRTC, set up on the first call: the microphone and speakers are the system's defaults;
/// the camera's pictures come from MultiZilla's window (`video`).
struct Engine {
    cm: CallManager<NativePlatform>,
    media: LocalMedia,
}

/// The call going on (one at a time, as in Signal).
#[derive(Clone)]
struct Current {
    call: u64,
    peer: String,
    /// as MultiZilla's call bar knows it: incoming, outgoing, ringing, connecting, connected
    state: &'static str,
    /// a video call (offered as one), so the bar shows pictures
    video: bool,
    /// our camera goes out
    camera: bool,
    /// the other side's camera is on
    remote: bool,
}

impl Engine {
    fn new(bridge: Bridge) -> R<Engine> {
        let mut factory = PeerConnectionFactory::new(&pcf::AudioConfig::default(), false, "", None).map_err(|e| format!("Signal calls: {e}"))?;
        set_default_audio_devices(&mut factory).map_err(|e| format!("Signal calls: no microphone or speakers ({e})"))?;
        let audio = factory.create_outgoing_audio_track().map_err(|e| format!("Signal calls: {e}"))?;
        // the camera's track, off until a video call or the camera button turns it on
        let source = factory.create_outgoing_video_source().map_err(|e| format!("Signal calls: video: {e}"))?;
        let camera = factory.create_outgoing_video_track(&source).map_err(|e| format!("Signal calls: video: {e}"))?;
        camera.set_enabled(false);
        video::set_camera_source(source);
        // false: RingRTC waits until each signaling message is out (message_sent)
        let platform = NativePlatform::new(Box::new(bridge.clone()), false, Box::new(bridge.clone()), Box::new(bridge.clone()));
        let cm = CallManager::new(platform, http::DelegatingClient::new(bridge), factory, None).map_err(|e| format!("Signal calls: {e}"))?;
        Ok(Engine { cm, media: LocalMedia { outgoing_audio_track: audio, outgoing_video_track: Some(camera) } })
    }
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
    static CURRENT: RefCell<Option<Current>> = const { RefCell::new(None) };
    static GROUP: RefCell<Option<group::Call>> = const { RefCell::new(None) };
    static RING: RefCell<Option<group::Ring>> = const { RefCell::new(None) };
}

/// A call going on or ringing, of either kind (one at a time, as in Signal).
fn busy() -> bool {
    CURRENT.with(|c| c.borrow().is_some()) || GROUP.with(|g| g.borrow().is_some()) || RING.with(|r| r.borrow().is_some())
}

fn with_cm<T>(f: impl FnOnce(&mut CallManager<NativePlatform>) -> T) -> Option<T> {
    ENGINE.with(|e| e.borrow_mut().as_mut().map(|e| f(&mut e.cm)))
}

/// Our camera on or off: its track, and the other side hears of it (Signal shows a still
/// avatar instead). Before the call connects there is no connection to tell yet: `call_state`
/// tells again once connected.
fn set_camera(on: bool) {
    ENGINE.with(|e| {
        if let Some(e) = e.borrow_mut().as_mut() {
            if let Some(track) = &e.media.outgoing_video_track {
                track.set_enabled(on);
            }
            if let Ok(mut c) = e.cm.active_connection() {
                let _ = c.update_sender_status(signaling::SenderStatus { video_enabled: Some(on), ..Default::default() });
            }
        }
    });
}

/// A random call id, as RingRTC makes them.
fn new_call_id() -> CallId {
    CallId::random()
}

/// What MultiZilla shows of a call's end.
fn end_text(reason: &str) -> &'static str {
    match reason {
        "LocalHangup" | "RemoteHangup" => tr!("The call ended."),
        "RemoteHangupAccepted" => tr!("Answered on another device."),
        "RemoteHangupDeclined" => tr!("Declined on another device."),
        "RemoteHangupBusy" | "RemoteBusy" => tr!("Busy."),
        "Timeout" => tr!("No answer."),
        "ConnectionFailure" => tr!("The call couldn't connect."),
        "SignalingFailure" => tr!("The call couldn't reach the other side."),
        _ => tr!("The call ended."),
    }
}

impl Signal {
    /// RingRTC, started the first time a call needs it.
    fn engine(self: &Rc<Self>) -> R<()> {
        if ENGINE.with(|e| e.borrow().is_some()) {
            return Ok(());
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<Ask>();
        let mut engine = Engine::new(Bridge(tx))?;
        // whose rings and group-call messages are ours
        if let Some(me) = self.st.borrow().me {
            let _ = engine.cm.set_self_uuid(me.service_id_binary());
        }
        ENGINE.with(|e| *e.borrow_mut() = Some(engine));
        let me = self.clone();
        tokio::task::spawn_local(async move {
            while let Some(ask) = rx.recv().await {
                match ask {
                    Ask::Send { to, call, device, msg } => me.send_signaling(&to, call, device, msg).await,
                    Ask::State { peer, call, state } => me.call_state(&peer, call, state).await,
                    Ask::RemoteVideo { peer, on } => {
                        let now = CURRENT.with(|c| {
                            let mut c = c.borrow_mut();
                            let c = c.as_mut().filter(|c| c.peer == peer)?;
                            c.remote = on;
                            Some(c.clone())
                        });
                        if let Some(c) = now {
                            me.say_call(&c, "");
                        }
                    }
                    Ask::Opaque { to, group, data, urgent } => me.send_opaque(to, group, data, urgent).await,
                    Ask::Group(update) => me.group_update(update).await,
                    Ask::Http { id, request } => {
                        // its own task: a slow call server doesn't hold up signaling
                        tokio::task::spawn_local(async move {
                            let response = group::http(request).await;
                            with_cm(|cm| cm.received_http_response(id, response));
                        });
                    }
                }
            }
        });
        Ok(())
    }

    /// A CallMessage from someone (or from your own phone): to RingRTC.
    pub(super) async fn call_message(self: &Rc<Self>, m: &Mgr, c: &Content) {
        let ContentBody::CallMessage(msg) = &c.body else { return };
        let mine = u32::from(m.device_id());
        if msg.destination_device_id.is_some_and(|d| d != mine) {
            return;
        }
        let sender = c.metadata.sender;
        let device: DeviceId = u32::from(c.metadata.sender_device);
        // group calls and rings: RingRTC reads them (also from our own other devices, which
        // answer or decline a ring there)
        if let Some(data) = msg.opaque.as_ref().and_then(|o| o.data.clone()) {
            if let Err(e) = self.engine() {
                self.log(&format!("call: {e}"));
                return;
            }
            let ServiceId::Aci(aci) = sender else { return };
            let age = Duration::from_millis(now_ms().saturating_sub(c.metadata.server_timestamp.timestamp_millis().max(0) as u64));
            with_cm(|cm| cm.received_call_message(aci.service_id_binary(), device, mine, data, age));
            return;
        }
        // our own other devices: their offers are not for us
        if self.st.borrow().me.is_some_and(|me| ServiceId::from(me) == sender) {
            return;
        }
        let peer = sender.service_id_string();
        if msg.offer.is_some() || msg.answer.is_some() {
            if let Err(e) = self.engine() {
                self.log(&e);
                self.event("call", json!({"chat": peer, "state": "ended", "name": self.name_of(&peer), "text": e}));
                return;
            }
        } else if ENGINE.with(|e| e.borrow().is_none()) {
            return;
        }
        let keys = self.identity_keys(m, &sender, device).await;
        if let Some(o) = &msg.offer {
            let (Some(id), Some(opaque)) = (o.id, o.opaque.clone()) else { return };
            let video = o.r#type() == call_message::offer::Type::OfferVideoCall;
            let Ok(offer) = signaling::Offer::new(if video { CallMediaType::Video } else { CallMediaType::Audio }, opaque) else { return };
            let Some((ours, theirs)) = keys.clone() else {
                self.log("call: no identity key for the caller");
                return;
            };
            let age = Duration::from_millis(now_ms().saturating_sub(c.metadata.server_timestamp.timestamp_millis().max(0) as u64));
            let received = signaling::ReceivedOffer { offer, age, sender_device_id: device, receiver_device_id: mine, sender_identity_key: theirs, receiver_identity_key: ours };
            with_cm(|cm| cm.received_offer(peer.clone(), CallId::new(id), received));
        }
        if let Some(a) = &msg.answer {
            let (Some(id), Some(opaque)) = (a.id, a.opaque.clone()) else { return };
            let (Some((ours, theirs)), Ok(answer)) = (keys, signaling::Answer::new(opaque)) else { return };
            let received = signaling::ReceivedAnswer { answer, sender_device_id: device, sender_identity_key: theirs, receiver_identity_key: ours };
            with_cm(|cm| cm.received_answer(peer.clone(), CallId::new(id), received));
        }
        if let Some(id) = msg.ice_update.first().and_then(|i| i.id) {
            let candidates = msg.ice_update.iter().filter_map(|i| i.opaque.clone()).map(signaling::IceCandidate::new).collect();
            let received = signaling::ReceivedIce { ice: signaling::Ice { candidates }, sender_device_id: device };
            with_cm(|cm| cm.received_ice(peer.clone(), CallId::new(id), received));
        }
        if let Some(h) = &msg.hangup {
            let Some(id) = h.id else { return };
            let typ = HangupType::from_i32(h.r#type.unwrap_or(0)).unwrap_or(HangupType::Normal);
            let hangup = signaling::Hangup::from_type_and_device_id(typ, h.device_id.unwrap_or(0));
            with_cm(|cm| cm.received_hangup(peer.clone(), CallId::new(id), signaling::ReceivedHangup { hangup, sender_device_id: device }));
        }
        if let Some(id) = msg.busy.as_ref().and_then(|b| b.id) {
            with_cm(|cm| cm.received_busy(peer.clone(), CallId::new(id), signaling::ReceivedBusy { sender_device_id: device }));
        }
    }

    /// Both identity keys as RingRTC takes them: the 32 bytes of the key, without Signal's
    /// type byte (as Signal Desktop and Android pass them).
    async fn identity_keys(&self, m: &Mgr, peer: &ServiceId, device: DeviceId) -> Option<(Vec<u8>, Vec<u8>)> {
        let store = m.store().aci_protocol_store();
        let ours = store.get_identity_key_pair().await.ok()?.identity_key().serialize();
        let address = ProtocolAddress::new(peer.service_id_string(), device.try_into().ok()?);
        let theirs = store.get_identity(&address).await.ok().flatten()?.serialize();
        Some((ours.get(1..)?.to_vec(), theirs.get(1..)?.to_vec()))
    }

    /// What RingRTC wants sent, as a CallMessage to that person.
    async fn send_signaling(&self, to: &str, call: u64, device: Option<DeviceId>, msg: signaling::Message) {
        let id = Some(call);
        let mut body = CallMessage { destination_device_id: device, ..Default::default() };
        match msg {
            signaling::Message::Offer(o) => {
                let typ = if o.call_media_type == CallMediaType::Video { call_message::offer::Type::OfferVideoCall } else { call_message::offer::Type::OfferAudioCall };
                body.offer = Some(call_message::Offer { id, r#type: Some(typ as i32), opaque: Some(o.opaque) });
            }
            signaling::Message::Answer(a) => body.answer = Some(call_message::Answer { id, opaque: Some(a.opaque) }),
            signaling::Message::Ice(ice) => {
                body.ice_update = ice.candidates.into_iter().map(|c| call_message::IceUpdate { id, opaque: Some(c.opaque) }).collect();
            }
            signaling::Message::Hangup(h) => {
                let (typ, dev) = h.to_type_and_device_id();
                body.hangup = Some(call_message::Hangup { id, r#type: Some(typ as i32), device_id: dev });
            }
            signaling::Message::Busy => body.busy = Some(call_message::Busy { id }),
        }
        let sent = match (self.manager(), ServiceId::parse_from_service_id_string(to)) {
            (Ok(mut m), Some(to)) => m.send_message(to, ContentBody::CallMessage(body), now_ms()).await.map_err(|e| e.to_string()),
            (Err(e), _) => Err(e),
            (_, None) => Err(format!("not a person: {to}")),
        };
        match sent {
            Ok(_) => with_cm(|cm| cm.message_sent(CallId::new(call))),
            Err(e) => {
                self.log(&format!("call: sending to {to}: {e}"));
                with_cm(|cm| cm.message_send_failure(CallId::new(call)))
            }
        };
    }

    /// The call bar's view of a call: its state, and the pictures (the address of the video
    /// socket, while there is one).
    fn say_call(&self, c: &Current, text: &str) {
        let url = if c.state == "ended" { None } else { video::url() };
        self.event(
            "call",
            json!({"chat": c.peer, "call": c.call.to_string(), "state": c.state, "name": self.name_of(&c.peer), "video": c.video,
                   "camera": c.camera, "remote_video": c.remote, "video_url": url, "text": text}),
        );
    }

    /// A call's state changed: proceed (with Signal's relays) where RingRTC waits for that,
    /// and tell MultiZilla.
    async fn call_state(&self, peer: &str, call: u64, state: CallState) {
        // the call's state as it was, with the new state in it
        let next = |state: &'static str| {
            CURRENT.with(|c| {
                let mut c = c.borrow_mut();
                let now = c.get_or_insert_with(|| Current { call, peer: peer.to_string(), state, video: false, camera: false, remote: false });
                now.state = state;
                now.clone()
            })
        };
        match state {
            CallState::Incoming(kind) | CallState::Outgoing(kind) => {
                let incoming = matches!(state, CallState::Incoming(_));
                let video = kind == CallMediaType::Video;
                // an outgoing video call has its camera on from the start ("call" turns it on)
                let current = Current { call, peer: peer.to_string(), state: if incoming { "incoming" } else { "outgoing" }, video, camera: !incoming && video, remote: false };
                CURRENT.with(|c| *c.borrow_mut() = Some(current.clone()));
                let ice = self.ice_servers().await;
                let media = ENGINE.with(|e| e.borrow().as_ref().map(|e| e.media.clone()));
                if let Some(media) = media {
                    let ice = IceConfig { hide_ip: false, ice_servers: IceServers::new(ice) };
                    let sink: Box<dyn VideoSink> = Box::new(video::Sink);
                    with_cm(|cm| cm.proceed(CallId::new(call), NativeCallContext, CallConfig::default(), None, media, ice, Some(sink)));
                }
                if let Err(e) = video::serve() {
                    self.log(&format!("call: video: {e}"));
                }
                self.say_call(&current, "");
            }
            CallState::Ringing => self.say_call(&next("ringing"), ""),
            CallState::Connecting => self.say_call(&next("connecting"), ""),
            CallState::Connected => {
                let c = next("connected");
                // now there is a connection to tell whether our camera is on
                set_camera(c.camera);
                self.say_call(&c, "");
            }
            CallState::Ended(reason, _) => {
                let c = next("ended");
                CURRENT.with(|c| *c.borrow_mut() = None);
                set_camera(false);
                self.say_call(&c, end_text(&format!("{reason:?}")));
            }
            CallState::Rejected(_) => {
                let c = next("ended");
                CURRENT.with(|c| *c.borrow_mut() = None);
                set_camera(false);
                self.say_call(&c, tr!("The call ended."));
            }
            CallState::Concluded => {}
        }
    }

    /// Signal's TURN relays for this call (without them, a call through a firewall fails).
    async fn ice_servers(&self) -> Vec<IceServer> {
        let Ok(m) = self.manager() else { return vec![] };
        match m.calling_relays().await {
            Ok(relays) => relays
                .into_iter()
                .flat_map(|r| {
                    let host = r.hostname.clone().unwrap_or_default();
                    let mut out = vec![IceServer::new(r.username.clone(), r.password.clone(), String::new(), r.urls.clone())];
                    if !r.urls_with_ips.is_empty() {
                        out.push(IceServer::new(r.username, r.password, host, r.urls_with_ips));
                    }
                    out
                })
                .collect(),
            Err(e) => {
                self.log(&format!("call: relays: {e}"));
                vec![]
            }
        }
    }

    /// MultiZilla's call buttons: "call" (a person; {"video": true} for a video call),
    /// "call_accept" ({"video": false} answers a video call without the camera),
    /// "call_hangup" (also declining), "call_mute" ({"mute": true|false}), "call_video"
    /// (the camera: {"on": true|false}).
    pub(super) async fn call_act(self: &Rc<Self>, op: &str, chat: Option<&str>, args: &Value) -> R<Value> {
        match op {
            "call" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("call"))?;
                if busy() {
                    return Err(tr!("There is a call going on already.").to_string());
                }
                let video = args["video"].as_bool().unwrap_or(false);
                let group = self.st.borrow().groups.get(chat).copied();
                if let Some(key) = group {
                    return self.start_group_call(chat, key, video).await.map(|_| Value::Null);
                }
                let m = self.ready().await?;
                self.engine()?;
                let device = u32::from(m.device_id());
                set_camera(video);
                let kind = if video { CallMediaType::Video } else { CallMediaType::Audio };
                with_cm(|cm| cm.create_outgoing_call(chat.to_string(), new_call_id(), kind, device));
                Ok(Value::Null)
            }
            "call_accept" => {
                // a group ringing: join its call
                if let Some(ring) = RING.with(|r| r.borrow().clone()) {
                    let video = args["video"].as_bool().unwrap_or(false);
                    return self.start_group_call(&ring.chat, ring.key, video).await.map(|_| Value::Null);
                }
                let call = CURRENT.with(|c| c.borrow().clone()).ok_or_else(|| tr!("There is no call to answer.").to_string())?;
                // a video call is answered with the camera on, unless the window says otherwise
                let camera = args["video"].as_bool().unwrap_or(call.video);
                CURRENT.with(|c| c.borrow_mut().as_mut().map(|c| c.camera = camera));
                set_camera(camera);
                with_cm(|cm| cm.accept_call(CallId::new(call.call)));
                Ok(Value::Null)
            }
            "call_hangup" => {
                if CURRENT.with(|c| c.borrow().is_some()) {
                    with_cm(|cm| cm.hangup());
                }
                if let Some(g) = GROUP.with(|g| g.borrow().clone()) {
                    with_cm(|cm| {
                        cm.leave(g.client);
                        cm.disconnect(g.client);
                    });
                }
                // a group ringing: declined, also on your other devices
                if let Some(ring) = RING.with(|r| r.borrow_mut().take()) {
                    with_cm(|cm| cm.cancel_group_ring(ring.group_id.clone(), ring.ring_id, Some(group_call::RingCancelReason::DeclinedByUser)));
                    self.say_ring(&ring, "ended", tr!("You declined the call."));
                }
                Ok(Value::Null)
            }
            "call_mute" => {
                let mute = args["mute"].as_bool().unwrap_or(true);
                ENGINE.with(|e| {
                    if let Some(e) = e.borrow().as_ref() {
                        e.media.outgoing_audio_track.set_enabled(!mute);
                    }
                });
                if let Some(g) = GROUP.with(|g| g.borrow().clone()) {
                    with_cm(|cm| cm.set_outgoing_audio_muted(g.client, mute));
                }
                Ok(json!(mute))
            }
            "call_video" => {
                let on = args["on"].as_bool().unwrap_or(true);
                let group = GROUP.with(|g| {
                    let mut g = g.borrow_mut();
                    let g = g.as_mut()?;
                    g.camera = on;
                    Some(g.clone())
                });
                if let Some(g) = group {
                    ENGINE.with(|e| {
                        if let Some(track) = e.borrow().as_ref().and_then(|e| e.media.outgoing_video_track.clone()) {
                            track.set_enabled(on);
                        }
                    });
                    with_cm(|cm| cm.set_outgoing_video_muted(g.client, !on));
                    self.say_group(&g, "");
                    return Ok(json!(on));
                }
                let now = CURRENT.with(|c| {
                    let mut c = c.borrow_mut();
                    let c = c.as_mut()?;
                    c.camera = on;
                    Some(c.clone())
                });
                let now = now.ok_or_else(|| tr!("There is no call going on.").to_string())?;
                set_camera(on);
                self.say_call(&now, "");
                Ok(json!(on))
            }
            _ => Err(crate::actions::not_possible("Signal", op)),
        }
    }

    /// An opaque call message from RingRTC: to one member, or to the whole group.
    async fn send_opaque(&self, to: Option<UserId>, group: Option<group_call::GroupId>, data: Vec<u8>, urgent: bool) {
        let urgency = if urgent { call_message::opaque::Urgency::HandleImmediately } else { call_message::opaque::Urgency::Droppable };
        let body = CallMessage { opaque: Some(call_message::Opaque { data: Some(data), urgency: Some(urgency as i32) }), ..Default::default() };
        let Ok(mut m) = self.manager() else { return };
        let sent = match (to, group) {
            (Some(uuid), _) => match <[u8; 16]>::try_from(uuid.as_slice()) {
                Ok(b) => m.send_message(ServiceId::from(Aci::from_uuid_bytes(b)), ContentBody::CallMessage(body), now_ms()).await.map(|_| ()).map_err(|e| e.to_string()),
                Err(_) => Err("not a person".to_string()),
            },
            (None, Some(id)) => match self.group_key(&id) {
                Some(key) => m.send_message_to_group(&key, ContentBody::CallMessage(body), now_ms()).await.map(|_| ()).map_err(|e| e.to_string()),
                None => Err("a group MultiZilla doesn't know".to_string()),
            },
            _ => return,
        };
        if let Err(e) = sent {
            self.log(&format!("call: a call message: {e}"));
        }
    }

    /// A group's key from its id as RingRTC knows it (the group identifier).
    fn group_key(&self, id: &[u8]) -> Option<[u8; 32]> {
        self.st.borrow().groups.get(&format!("g{}", super::hex(id))).copied()
    }

    /// Starts or joins a group's call: connected to Signal's call server, then in it. Rings
    /// the group when nobody is in the call yet (see `peeked`).
    async fn start_group_call(self: &Rc<Self>, chat: &str, key: [u8; 32], video: bool) -> R<()> {
        let m = self.ready().await?;
        self.engine()?;
        let group_id = group::id_of(&key);
        let media = ENGINE.with(|e| e.borrow().as_ref().map(|e| e.media.clone())).ok_or("Signal calls: not started")?;
        let camera = media.outgoing_video_track.clone().ok_or("Signal calls: no video track")?;
        camera.set_enabled(video);
        let params = CreateGroupCallParams {
            group_id,
            sfu_url: group::SFU.to_string(),
            hkdf_extra_info: vec![],
            audio_levels_interval: None,
            dred_duration: 0,
            svc_config: None,
            outgoing_audio_track: media.outgoing_audio_track.clone(),
            outgoing_video_track: camera,
            incoming_video_sink: Some(Box::new(video::Sink)),
        };
        let client = with_cm(|cm| cm.create_group_call_client(params)).ok_or("Signal calls: not started")?.map_err(|e| format!("Signal: the group call: {e}"))?;
        let title = m.store().group(key).await.ok().flatten().map(|g| g.title).unwrap_or_default();
        // a ring we answer: RingRTC tells the ringer's devices when we join
        let answered = RING.with(|r| r.borrow_mut().take()).is_some();
        let call = group::Call { client, chat: chat.to_string(), key, title, video, camera: video, joined: false, ring: !answered, era: None, devices: vec![] };
        GROUP.with(|g| *g.borrow_mut() = Some(call.clone()));
        if let Err(e) = video::serve() {
            self.log(&format!("call: video: {e}"));
        }
        self.say_group(&call, "");
        match self.group_access(key).await {
            Ok((proof, members)) => with_cm(|cm| {
                cm.set_membership_proof(client, proof);
                cm.set_group_members(client, members);
                cm.set_outgoing_audio_muted(client, false);
                cm.set_outgoing_video_muted(client, !video);
                cm.connect(client);
                cm.join(client);
            }),
            Err(e) => {
                with_cm(|cm| cm.delete_group_call_client(client));
                GROUP.with(|g| *g.borrow_mut() = None);
                set_camera(false);
                self.say_group_as(&call, "ended", &e);
                return Err(e);
            }
        };
        Ok(())
    }

    /// The membership proof and the members, as RingRTC takes them.
    async fn group_access(&self, key: [u8; 32]) -> R<(Vec<u8>, Vec<GroupMember>)> {
        let m = self.ready().await?;
        let (proof, members) = super::groups::call_access(&m, key).await?;
        Ok((proof, members.into_iter().map(|(user_id, member_id)| GroupMember { user_id, member_id }).collect()))
    }

    /// The call bar's view of a group call: who is in it, and their pictures.
    fn say_group(&self, g: &group::Call, text: &str) {
        let state = if g.joined { "connected" } else { "connecting" };
        self.say_group_as(g, state, text);
    }

    fn say_group_as(&self, g: &group::Call, state: &str, text: &str) {
        let me = self.st.borrow().me.map(|a| a.service_id_binary());
        let name = |user: &[u8]| <[u8; 16]>::try_from(user).map(|b| self.name_of(&Aci::from_uuid_bytes(b).service_id_string())).unwrap_or_default();
        // the others (your own other devices count too)
        let people: Vec<&group::Device> = g.devices.iter().filter(|d| Some(&d.user) != me.as_ref()).collect();
        let mut participants: Vec<String> = people.iter().map(|d| name(&d.user)).collect();
        participants.dedup();
        let tiles: Vec<Value> = people.iter().filter(|d| d.video).map(|d| json!({"demux": d.demux, "name": name(&d.user)})).collect();
        let url = if state == "ended" { None } else { video::url() };
        let remote = !tiles.is_empty();
        let text = if text.is_empty() && g.joined && state != "ended" {
            if participants.is_empty() {
                tr!("Nobody else is in the call yet.").to_string()
            } else {
                participants.join(", ")
            }
        } else {
            text.to_string()
        };
        self.event(
            "call",
            json!({"chat": g.chat, "call": format!("g{}", g.client), "state": state, "name": g.title, "video": g.video, "camera": g.camera,
                   "remote_video": remote, "video_url": url, "text": text, "group": true, "participants": participants, "tiles": tiles}),
        );
    }

    /// A group ringing you, for the call bar.
    fn say_ring(&self, r: &group::Ring, state: &str, text: &str) {
        let who = <[u8; 16]>::try_from(r.sender.as_slice()).map(|b| self.name_of(&Aci::from_uuid_bytes(b).service_id_string())).unwrap_or_default();
        let (text, vars) = if text.is_empty() { (tr!("{name} calls the group"), json!({"name": who})) } else { (text, Value::Null) };
        self.event("call", json!({"chat": r.chat, "call": format!("r{}", i64::from(r.ring_id)), "state": state, "name": r.title, "video": false, "text": text, "vars": vars, "group": true}));
    }

    /// What RingRTC says about a group call or a ring.
    async fn group_update(self: &Rc<Self>, update: GroupUpdate) {
        let mine = |client: group_call::ClientId| GROUP.with(|g| g.borrow().as_ref().is_some_and(|g| g.client == client));
        match update {
            GroupUpdate::RequestMembershipProof(client) | GroupUpdate::RequestGroupMembers(client) => {
                let Some(key) = GROUP.with(|g| g.borrow().as_ref().filter(|g| g.client == client).map(|g| g.key)) else { return };
                match self.group_access(key).await {
                    Ok((proof, members)) => {
                        with_cm(|cm| {
                            cm.set_membership_proof(client, proof);
                            cm.set_group_members(client, members);
                        });
                    }
                    Err(e) => self.log(&format!("call: {e}")),
                }
            }
            GroupUpdate::JoinStateChanged(client, state) if mine(client) => {
                let joined = matches!(state, group_call::JoinState::Joined(_));
                let Some((g, was)) = GROUP.with(|g| {
                    let mut g = g.borrow_mut();
                    let g = g.as_mut()?;
                    let was = g.joined;
                    g.joined = joined;
                    Some((g.clone(), was))
                }) else {
                    return;
                };
                if joined && !was {
                    self.tell_group(&g).await;
                }
                if matches!(state, group_call::JoinState::Pending(_)) {
                    self.say_group(&g, tr!("Waiting for an admin to let you in."));
                } else {
                    self.say_group(&g, "");
                }
            }
            GroupUpdate::RemoteDeviceStatesChanged(client, states) if mine(client) => {
                let devices: Vec<group::Device> = states.iter().map(|d| group::Device { demux: d.demux_id, user: d.user_id.clone(), video: d.heartbeat_state.video_muted == Some(false) }).collect();
                // pictures of everyone with a camera on, smaller when there are many
                let wanted = group::video_requests(&devices);
                video::set_many(wanted.len() > 2);
                with_cm(|cm| cm.request_video(client, wanted, 0));
                let Some(g) = GROUP.with(|g| {
                    let mut g = g.borrow_mut();
                    let g = g.as_mut()?;
                    g.devices = devices;
                    Some(g.clone())
                }) else {
                    return;
                };
                self.say_group(&g, "");
            }
            GroupUpdate::PeekChanged { client_id, peek_info } if mine(client_id) => self.peeked(client_id, &peek_info),
            GroupUpdate::Ended(client, reason, _) if mine(client) => {
                with_cm(|cm| cm.delete_group_call_client(client));
                set_camera(false);
                video::set_many(false);
                if let Some(g) = GROUP.with(|g| g.borrow_mut().take()) {
                    self.say_group_as(&g, "ended", group::end_text(&format!("{reason:?}")));
                }
            }
            GroupUpdate::Ring { group_id, ring_id, sender_id, update } => {
                let Some(key) = self.group_key(&group_id) else { return };
                let chat = super::group_chat(&key);
                match update {
                    group_call::RingUpdate::Requested => {
                        if busy() {
                            let _ = with_cm(|cm| cm.cancel_group_ring(group_id, ring_id, Some(group_call::RingCancelReason::Busy)));
                            return;
                        }
                        let title = match self.manager() {
                            Ok(m) => m.store().group(key).await.ok().flatten().map(|g| g.title).unwrap_or_default(),
                            Err(_) => String::new(),
                        };
                        let ring = group::Ring { chat, key, group_id, ring_id, sender: sender_id, title };
                        RING.with(|r| *r.borrow_mut() = Some(ring.clone()));
                        self.say_ring(&ring, "incoming", "");
                    }
                    other => {
                        let Some(ring) = RING.with(|r| r.borrow().clone()).filter(|r| r.ring_id == ring_id) else { return };
                        RING.with(|r| *r.borrow_mut() = None);
                        let text = match other {
                            group_call::RingUpdate::AcceptedOnAnotherDevice => tr!("Answered on another device."),
                            group_call::RingUpdate::DeclinedOnAnotherDevice => tr!("Declined on another device."),
                            group_call::RingUpdate::BusyLocally | group_call::RingUpdate::BusyOnAnotherDevice => tr!("Busy."),
                            _ => tr!("No answer."),
                        };
                        self.say_ring(&ring, "ended", text);
                    }
                }
            }
            _ => {}
        }
    }

    /// Who is in the call, as the call server says: its era for the group's chat, and a ring
    /// for the group when you started it alone.
    fn peeked(&self, client: group_call::ClientId, peek: &PeekInfo) {
        let ring = GROUP.with(|g| {
            let mut g = g.borrow_mut();
            let g = g.as_mut()?;
            g.era = peek.era_id.clone();
            let ring = g.ring && g.joined && peek.unique_users().len() <= 1;
            if g.joined {
                g.ring = false;
            }
            Some(ring)
        });
        if ring == Some(true) {
            with_cm(|cm| cm.group_ring(client, None));
        }
    }

    /// Tells the group's chat that you are in its call (Signal shows "… is in the call").
    async fn tell_group(&self, g: &group::Call) {
        let Ok(mut m) = self.manager() else { return };
        let ts = now_ms();
        let dm = DataMessage {
            timestamp: Some(ts),
            group_v2: Some(GroupContextV2 { master_key: Some(g.key.to_vec()), revision: None, group_change: None }),
            group_call_update: Some(presage::proto::data_message::GroupCallUpdate { era_id: g.era.clone() }),
            ..Default::default()
        };
        if let Err(e) = m.send_message_to_group(&g.key, ContentBody::DataMessage(dm), ts).await {
            self.log(&format!("call: telling the group: {e}"));
        }
    }

    /// A call still going when the plugin stops or the account goes: hung up.
    #[allow(dead_code)]
    pub(super) fn hang_up_all(&self) {
        if CURRENT.with(|c| c.borrow().is_some()) {
            with_cm(|cm| cm.hangup());
        }
        let _ = with_cm(|cm| cm.close());
    }
}

/// The parts of a group call that are not RingRTC's: its state for the call bar, the call
/// server's address and the HTTP requests RingRTC hands over.
mod group {
    use super::{group_call, http, DemuxId, UserId};
    use presage::libsignal_service::prelude::{GroupMasterKey, GroupSecretParams};

    /// Signal's call server for group calls, as Signal's apps use it.
    pub(super) const SFU: &str = "https://sfu.voip.signal.org";

    /// A group's id as RingRTC knows it: the group identifier, as in the chat's id.
    pub(super) fn id_of(key: &[u8; 32]) -> group_call::GroupId {
        GroupSecretParams::derive_from_master_key(GroupMasterKey::new(*key)).get_group_identifier().to_vec()
    }

    #[derive(Clone)]
    pub(super) struct Device {
        pub demux: DemuxId,
        pub user: UserId,
        /// its camera is on
        pub video: bool,
    }

    /// The group call you are in (or joining).
    #[derive(Clone)]
    pub(super) struct Call {
        pub client: group_call::ClientId,
        pub chat: String,
        pub key: [u8; 32],
        pub title: String,
        pub video: bool,
        pub camera: bool,
        pub joined: bool,
        /// ring the group once in, when nobody else is (you started it)
        pub ring: bool,
        pub era: Option<String>,
        pub devices: Vec<Device>,
    }

    /// A group ringing you.
    #[derive(Clone)]
    pub(super) struct Ring {
        pub chat: String,
        pub key: [u8; 32],
        pub group_id: group_call::GroupId,
        pub ring_id: group_call::RingId,
        pub sender: UserId,
        pub title: String,
    }

    /// The pictures to ask the call server for: everyone with a camera on, at 640×480 for up
    /// to two, at 320×240 for more.
    pub(super) fn video_requests(devices: &[Device]) -> Vec<group_call::VideoRequest> {
        let on: Vec<&Device> = devices.iter().filter(|d| d.video).collect();
        let (width, height) = if on.len() > 2 { (320, 240) } else { (640, 480) };
        on.iter().map(|d| group_call::VideoRequest { demux_id: d.demux, width, height, framerate: None }).collect()
    }

    /// Why a group call ended, as the call bar says it.
    pub(super) fn end_text(reason: &str) -> &'static str {
        match reason {
            "DeviceExplicitlyDisconnected" => tr!("You left the call."),
            "ServerExplicitlyDisconnected" | "RemovedFromCall" => tr!("The call ended for you."),
            "HasMaxDevices" => tr!("The call is full."),
            "DeniedRequestToJoinCall" => tr!("An admin didn't let you in."),
            "BlockedFromCall" => tr!("You can't join this call."),
            r if r.contains("Timeout") || r.contains("Fail") || r.contains("Error") => tr!("The call couldn't connect."),
            _ => tr!("The call ended."),
        }
    }

    /// A request RingRTC wants made to the call server; None when it didn't get through.
    pub(super) async fn http(request: http::Request) -> Option<http::Response> {
        let method = match request.method {
            http::Method::Get => reqwest::Method::GET,
            http::Method::Put => reqwest::Method::PUT,
            http::Method::Post => reqwest::Method::POST,
            http::Method::Delete => reqwest::Method::DELETE,
        };
        let mut builder = reqwest::Client::new().request(method, &request.url);
        for (k, v) in &request.headers {
            builder = builder.header(k, v);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        match builder.send().await {
            Ok(r) => {
                let code = r.status().as_u16();
                let body = r.bytes().await.map(|b| b.to_vec()).unwrap_or_default();
                Some(http::Response { status: code.into(), body })
            }
            Err(e) => {
                log::warn!("call server: {e}");
                None
            }
        }
    }
}

/// Pictures between RingRTC and MultiZilla's window, over a WebSocket on 127.0.0.1 with a
/// secret path (the "video_url" of the call events). Two connections, each one way, each on
/// a thread of its own:
///
/// - `<url>/in`: the other side's pictures, as binary messages of width, height and whose
///   picture it is (u32, little endian: RingRTC's demux id, one per device in a group call)
///   and then the RGBA pixels. At most about 20 a second per device, and 640×480 (320×240
///   with more than two cameras): what the window doesn't take in time is skipped.
/// - `<url>/out`: the camera's pictures from the window, in the same form, for RingRTC.
mod video {
    use super::{DemuxId, VideoFrame, VideoPixelFormat, VideoSink, VideoSource, R};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use tungstenite::handshake::server::{ErrorResponse, Request, Response};
    use tungstenite::{Message, WebSocket};

    /// Where the other side's pictures go: the window's `/in` connection, if open.
    static VIEWER: Mutex<Option<mpsc::SyncSender<Vec<u8>>>> = Mutex::new(None);
    /// Where the camera's pictures go: RingRTC's video source.
    static CAMERA: Mutex<Option<VideoSource>> = Mutex::new(None);
    /// When the last picture of each device went to the window.
    static LAST: Mutex<Option<HashMap<DemuxId, Instant>>> = Mutex::new(None);
    /// Many cameras at once: smaller pictures.
    static MANY: AtomicBool = AtomicBool::new(false);
    static URL: OnceLock<String> = OnceLock::new();

    const MAX_W: u32 = 640;
    const MAX_H: u32 = 480;
    /// pictures from the window: no bigger than this (a camera in full HD at most)
    const LIMIT: u32 = 1920;

    pub(super) fn set_many(many: bool) {
        MANY.store(many, Ordering::Relaxed);
    }

    pub(super) fn set_camera_source(source: VideoSource) {
        *CAMERA.lock().unwrap() = Some(source);
    }

    pub(super) fn url() -> Option<String> {
        URL.get().cloned()
    }

    /// The socket, started on the first call.
    pub(super) fn serve() -> R<String> {
        if let Some(url) = URL.get() {
            return Ok(url.clone());
        }
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("video socket: {e}"))?;
        let port = listener.local_addr().map_err(|e| format!("video socket: {e}"))?.port();
        let secret = format!("{:032x}", rand::random::<u128>());
        let path = format!("/{secret}");
        std::thread::Builder::new()
            .name("signal-video".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let path = path.clone();
                    let _ = std::thread::Builder::new().name("signal-video-conn".into()).spawn(move || connection(stream, &path));
                }
            })
            .map_err(|e| format!("video socket: {e}"))?;
        let url = format!("ws://127.0.0.1:{port}/{secret}");
        Ok(URL.get_or_init(|| url).clone())
    }

    /// Which way a connection goes, from the path it asked for (anything else is refused).
    pub(super) fn direction(asked: &str, path: &str) -> Option<bool> {
        let rest = asked.strip_prefix(path)?;
        match rest {
            "/in" => Some(true),
            "/out" => Some(false),
            _ => None,
        }
    }

    fn connection(stream: TcpStream, path: &str) {
        let _ = stream.set_nodelay(true);
        let mut inward = None;
        let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
            match direction(req.uri().path(), path) {
                Some(d) => {
                    inward = Some(d);
                    Ok(resp)
                }
                None => {
                    let mut no = ErrorResponse::new(None);
                    *no.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
                    Err(no)
                }
            }
        };
        let Ok(ws) = tungstenite::accept_hdr(stream, check) else { return };
        match inward {
            Some(true) => to_window(ws),
            Some(false) => from_window(ws),
            None => {}
        }
    }

    /// The other side's pictures to the window, until it goes (a newer window connection
    /// takes its place: this one's channel then closes).
    fn to_window<S: Read + Write>(mut ws: WebSocket<S>) {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(4);
        *VIEWER.lock().unwrap() = Some(tx);
        while let Ok(frame) = rx.recv() {
            if ws.send(Message::Binary(frame.into())).is_err() {
                break;
            }
        }
    }

    /// The camera's pictures from the window, to RingRTC.
    fn from_window<S: Read + Write>(mut ws: WebSocket<S>) {
        loop {
            match ws.read() {
                Ok(Message::Binary(b)) => {
                    if let Some((w, h, rgba)) = parse(&b) {
                        if let Some(source) = CAMERA.lock().unwrap().as_ref() {
                            source.push_frame(VideoFrame::copy_from_slice(w, h, VideoPixelFormat::Rgba, rgba));
                        }
                    }
                }
                Ok(Message::Close(_)) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }

    /// A picture from the window: width, height, then exactly that many RGBA pixels.
    pub(super) fn parse(b: &[u8]) -> Option<(u32, u32, &[u8])> {
        let w = u32::from_le_bytes(b.get(0..4)?.try_into().ok()?);
        let h = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?);
        let ok = (2..=LIMIT).contains(&w) && (2..=LIMIT).contains(&h) && w % 2 == 0 && h % 2 == 0;
        let rgba = b.get(8..)?;
        (ok && rgba.len() == (w * h * 4) as usize).then_some((w, h, rgba))
    }

    /// The size a picture goes to the window at: within 640×480 (or half that, for many), as
    /// it was, even sides.
    pub(super) fn fit(w: u32, h: u32, many: bool) -> (u32, u32) {
        let (max_w, max_h) = if many { (MAX_W / 2, MAX_H / 2) } else { (MAX_W, MAX_H) };
        let scale = (max_w as f64 / w.max(1) as f64).min(max_h as f64 / h.max(1) as f64).min(1.0);
        let even = |x: f64| ((x as u32) & !1).max(2);
        (even(w as f64 * scale), even(h as f64 * scale))
    }

    /// RingRTC's side: called on a WebRTC thread for each picture of the other side.
    #[derive(Clone)]
    pub(super) struct Sink;

    impl VideoSink for Sink {
        fn on_video_frame(&self, demux: DemuxId, frame: VideoFrame) {
            let Some(tx) = VIEWER.lock().unwrap().clone() else { return };
            {
                let mut last = LAST.lock().unwrap();
                let last = last.get_or_insert_with(HashMap::new);
                if last.get(&demux).is_some_and(|t| t.elapsed() < Duration::from_millis(50)) {
                    return;
                }
                last.insert(demux, Instant::now());
            }
            let frame = frame.apply_rotation();
            let (w, h) = fit(frame.width(), frame.height(), MANY.load(Ordering::Relaxed));
            let frame = if (w, h) == (frame.width(), frame.height()) { frame } else { frame.scale(w, h) };
            let mut out = vec![0u8; 12 + (w * h * 4) as usize];
            out[0..4].copy_from_slice(&w.to_le_bytes());
            out[4..8].copy_from_slice(&h.to_le_bytes());
            out[8..12].copy_from_slice(&demux.to_le_bytes());
            if frame.to_rgba(&mut out[12..]) {
                // full: the window hasn't taken the last one yet, this one is skipped
                let _ = tx.try_send(out);
            }
        }
        fn box_clone(&self) -> Box<dyn VideoSink> {
            Box::new(self.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WebRTC really starts, with this computer's microphone and speakers (cargo test --
    /// --ignored: it needs sound devices, which a build server doesn't have).
    #[test]
    #[ignore]
    fn webrtc_starts() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut engine = Engine::new(Bridge(tx)).expect("engine");
        engine.media.outgoing_audio_track.set_enabled(false);
        engine.cm.close().expect("close");
    }

    #[test]
    fn ends_say_why() {
        assert_eq!(end_text("Timeout"), "No answer.");
        assert_eq!(end_text("RemoteHangupAccepted"), "Answered on another device.");
        assert_eq!(end_text("Whatever"), "The call ended.");
    }

    #[test]
    fn pictures_fit_the_window() {
        assert_eq!(video::fit(1280, 720, false), (640, 360));
        assert_eq!(video::fit(480, 640, false), (360, 480));
        assert_eq!(video::fit(320, 240, false), (320, 240));
        assert_eq!(video::fit(641, 3, false), (640, 2));
        assert_eq!(video::fit(1280, 720, true), (320, 180));
    }

    #[test]
    fn camera_pictures_are_checked() {
        let mut b = vec![];
        b.extend(4u32.to_le_bytes());
        b.extend(2u32.to_le_bytes());
        b.extend([0u8; 32]);
        assert_eq!(video::parse(&b).map(|(w, h, p)| (w, h, p.len())), Some((4, 2, 32)));
        assert!(video::parse(&b[..b.len() - 1]).is_none());
        b[0] = 3;
        assert!(video::parse(&b).is_none());
    }

    /// The other side's picture reaches the window: through the socket, made smaller.
    #[test]
    fn pictures_reach_the_window() {
        let url = video::serve().expect("socket");
        let addr = url.trim_start_matches("ws://").split('/').next().unwrap().to_string();
        let wrong = std::net::TcpStream::connect(&addr).unwrap();
        assert!(tungstenite::client(format!("ws://{addr}/nope/in"), wrong).is_err());
        let stream = std::net::TcpStream::connect(&addr).unwrap();
        let (mut ws, _) = tungstenite::client(format!("{url}/in"), stream).expect("window connects");
        let picture = vec![200u8; 1280 * 720 * 4];
        let sent = std::thread::spawn(move || {
            // until the connection's thread is listening; then one more, past the 50 ms gap
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(60));
                video::Sink.on_video_frame(7, VideoFrame::copy_from_slice(1280, 720, VideoPixelFormat::Rgba, &picture));
            }
        });
        let got = ws.read().expect("a picture").into_data();
        assert_eq!(&got[0..12], &[128, 2, 0, 0, 104, 1, 0, 0, 7, 0, 0, 0]); // 640 × 360, device 7
        assert_eq!(got.len(), 12 + 640 * 360 * 4);
        drop(ws);
        sent.join().unwrap();
    }

    #[test]
    fn many_cameras_come_smaller() {
        let d = |demux, video| group::Device { demux, user: vec![], video };
        let two = group::video_requests(&[d(1, true), d(2, false), d(3, true)]);
        assert_eq!(two.iter().map(|r| (r.demux_id, r.width)).collect::<Vec<_>>(), vec![(1, 640), (3, 640)]);
        let three = group::video_requests(&[d(1, true), d(2, true), d(3, true)]);
        assert!(three.iter().all(|r| r.height == 240));
        assert_eq!(group::end_text("DeviceExplicitlyDisconnected"), "You left the call.");
    }

    #[test]
    fn only_the_secret_path_opens() {
        assert_eq!(video::direction("/abc/in", "/abc"), Some(true));
        assert_eq!(video::direction("/abc/out", "/abc"), Some(false));
        assert_eq!(video::direction("/abd/in", "/abc"), None);
        assert_eq!(video::direction("/abc", "/abc"), None);
    }
}
