//! Signal calls, one to one and audio only, through RingRTC: Signal's own call library with
//! its prebuilt WebRTC (feature `prebuilt_webrtc`), the same that Signal Desktop uses.
//!
//! RingRTC runs on threads of its own. What it wants sent (offer, answer, ICE, hangup, busy)
//! and every change of a call's state come here over a channel, and are handled on the
//! plugin's own thread, where presage lives: signaling goes out as Signal's CallMessage,
//! states go to MultiZilla as "call" events (the call bar). CallMessages that come in go
//! to RingRTC with the identity keys of both sides, which its SRTP keys depend on.

use super::{now_ms, Mgr, Signal, R};
use presage::libsignal_service::content::{Content, ContentBody};
use presage::libsignal_service::protocol::{IdentityKeyStore, ProtocolAddress, ServiceId};
use presage::proto::{call_message, CallMessage};
use presage::store::Store;
use ringrtc::{
    bin::utils::audio::set_default_audio_devices,
    common::{CallConfig, CallId, CallMediaType, DeviceId, Result as RtcResult},
    core::{
        call_manager::CallManager,
        endpoint::{IceConfig, LocalMedia},
        group_call,
        signaling::{self, HangupType},
    },
    lite::{http, sfu::UserId},
    native::{CallState, CallStateHandler, GroupUpdate, GroupUpdateHandler, NativeCallContext, NativePlatform, SignalingSender},
    webrtc::{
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
    fn send_call_message(&self, _: UserId, _: Vec<u8>, _: group_call::SignalingMessageUrgency) -> RtcResult<()> {
        Ok(())
    }
    fn send_call_message_to_group(&self, _: group_call::GroupId, _: Vec<u8>, _: group_call::SignalingMessageUrgency, _: HashSet<UserId>) -> RtcResult<()> {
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
    fn handle_remote_video_state(&self, _: &str, _: bool) -> RtcResult<()> {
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
    fn handle_group_update(&self, _: GroupUpdate) -> RtcResult<()> {
        Ok(())
    }
}

impl http::Delegate for Bridge {
    fn send_request(&self, _: u32, _: http::Request) {}
}

/// RingRTC, set up on the first call: the microphone and speakers are the system's defaults.
struct Engine {
    cm: CallManager<NativePlatform>,
    media: LocalMedia,
}

/// The call going on (one at a time, as in Signal).
#[derive(Clone)]
struct Current {
    call: u64,
}

impl Engine {
    fn new(bridge: Bridge) -> R<Engine> {
        let mut factory = PeerConnectionFactory::new(&pcf::AudioConfig::default(), false, "", None).map_err(|e| format!("Signal calls: {e}"))?;
        set_default_audio_devices(&mut factory).map_err(|e| format!("Signal calls: no microphone or speakers ({e})"))?;
        let audio = factory.create_outgoing_audio_track().map_err(|e| format!("Signal calls: {e}"))?;
        // false: RingRTC waits until each signaling message is out (message_sent)
        let platform = NativePlatform::new(Box::new(bridge.clone()), false, Box::new(bridge.clone()), Box::new(bridge.clone()));
        let cm = CallManager::new(platform, http::DelegatingClient::new(bridge), factory, None).map_err(|e| format!("Signal calls: {e}"))?;
        Ok(Engine { cm, media: LocalMedia { outgoing_audio_track: audio, outgoing_video_track: None } })
    }
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
    static CURRENT: RefCell<Option<Current>> = const { RefCell::new(None) };
}

fn with_cm<T>(f: impl FnOnce(&mut CallManager<NativePlatform>) -> T) -> Option<T> {
    ENGINE.with(|e| e.borrow_mut().as_mut().map(|e| f(&mut e.cm)))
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
        let engine = Engine::new(Bridge(tx))?;
        ENGINE.with(|e| *e.borrow_mut() = Some(engine));
        let me = self.clone();
        tokio::task::spawn_local(async move {
            while let Some(ask) = rx.recv().await {
                match ask {
                    Ask::Send { to, call, device, msg } => me.send_signaling(&to, call, device, msg).await,
                    Ask::State { peer, call, state } => me.call_state(&peer, call, state).await,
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
        // our own other devices: their offers are not for us
        if self.st.borrow().me.is_some_and(|me| ServiceId::from(me) == sender) {
            return;
        }
        let peer = sender.service_id_string();
        let device: DeviceId = u32::from(c.metadata.sender_device);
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

    /// A call's state changed: proceed (with Signal's relays) where RingRTC waits for that,
    /// and tell MultiZilla.
    async fn call_state(&self, peer: &str, call: u64, state: CallState) {
        let name = self.name_of(peer);
        let say = |state: &str, video: bool, text: &str| {
            self.event("call", json!({"chat": peer, "call": call.to_string(), "state": state, "name": name, "video": video, "text": text}));
        };
        match state {
            CallState::Incoming(kind) | CallState::Outgoing(kind) => {
                let incoming = matches!(state, CallState::Incoming(_));
                CURRENT.with(|c| *c.borrow_mut() = Some(Current { call }));
                let ice = self.ice_servers().await;
                let media = ENGINE.with(|e| e.borrow().as_ref().map(|e| e.media.clone()));
                if let Some(media) = media {
                    let ice = IceConfig { hide_ip: false, ice_servers: IceServers::new(ice) };
                    with_cm(|cm| cm.proceed(CallId::new(call), NativeCallContext, CallConfig::default(), None, media, ice, None));
                }
                let video = kind == CallMediaType::Video;
                if incoming {
                    say("incoming", video, if video { tr!("video call (MultiZilla answers it with sound only)") } else { "" });
                } else {
                    say("outgoing", false, "");
                }
            }
            CallState::Ringing => say("ringing", false, ""),
            CallState::Connecting => say("connecting", false, ""),
            CallState::Connected => say("connected", false, ""),
            CallState::Ended(reason, _) => {
                CURRENT.with(|c| *c.borrow_mut() = None);
                say("ended", false, end_text(&format!("{reason:?}")));
            }
            CallState::Rejected(_) => {
                CURRENT.with(|c| *c.borrow_mut() = None);
                say("ended", false, tr!("The call ended."));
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

    /// MultiZilla's call buttons: "call" (a person), "call_accept", "call_hangup" (also
    /// declining), "call_mute" ({"mute": true|false}).
    pub(super) async fn call_act(self: &Rc<Self>, op: &str, chat: Option<&str>, args: &Value) -> R<Value> {
        match op {
            "call" => {
                let chat = chat.ok_or_else(|| crate::actions::needs_chat("call"))?;
                if chat.starts_with('g') && !chat.contains('-') {
                    return Err(tr!("Signal: group calls don't work in MultiZilla yet.").to_string());
                }
                if CURRENT.with(|c| c.borrow().is_some()) {
                    return Err(tr!("There is a call going on already.").to_string());
                }
                let m = self.ready().await?;
                self.engine()?;
                let device = u32::from(m.device_id());
                with_cm(|cm| cm.create_outgoing_call(chat.to_string(), new_call_id(), CallMediaType::Audio, device));
                Ok(Value::Null)
            }
            "call_accept" => {
                let call = CURRENT.with(|c| c.borrow().clone()).ok_or_else(|| tr!("There is no call to answer.").to_string())?;
                with_cm(|cm| cm.accept_call(CallId::new(call.call)));
                Ok(Value::Null)
            }
            "call_hangup" => {
                if CURRENT.with(|c| c.borrow().is_some()) {
                    with_cm(|cm| cm.hangup());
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
                Ok(json!(mute))
            }
            _ => Err(crate::actions::not_possible("Signal", op)),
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
}
