//! A call's connection: ICE, DTLS-SRTP and the SCTP data channel through webrtc-rs, as
//! tgcalls' `NativeNetworkingImpl` does them, and the sound over it (module audio).
//!
//! tgcalls doesn't speak SDP: its InitialSetup carries the ICE credentials and the DTLS
//! fingerprint, NegotiateChannels the streams. webrtc-rs wants SDP, so the other side's
//! description is written here from those (one audio stream and the data channel, bundled
//! on one transport, as tgcalls has them), and ours read back from the SDP webrtc-rs makes.
//! The roles match tgcalls': the caller is ICE-controlling and the DTLS client (its setup
//! "actpass", the other side's "passive").

use super::audio::{self, Decoder, Devices, PlayBuf};
use super::signaling::{Content, OPUS_PT};
use bytes::Bytes;
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::media_engine::MIME_TYPE_OPUS;
use rtc::peer_connection::transport::RTCDtlsRole;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{
    register_default_interceptors, MediaEngine, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceCandidateInit, RTCIceServer, RTCIceTransportPolicy, RTCPeerConnectionIceEvent, RTCPeerConnectionState, RTCSessionDescription,
    SettingEngineBuilder,
};
use webrtc::peer_connection::Registry;

type R<T> = Result<T, String>;

fn e(x: impl std::fmt::Display) -> String {
    x.to_string()
}

/// What the connection tells the call.
pub enum Event {
    /// one of our ICE candidates, as an SDP line ("candidate:…")
    Candidate(String),
    State(RTCPeerConnectionState),
    DataOpen,
    Data(Vec<u8>),
}

/// The other side's InitialSetup.
#[derive(Clone)]
pub struct Remote {
    pub ufrag: String,
    pub pwd: String,
    pub hash: String,
    pub fingerprint: String,
    pub setup: String,
}

/// Our own, read from the SDP webrtc-rs made.
pub struct Local {
    pub ufrag: String,
    pub pwd: String,
    pub hash: String,
    pub fingerprint: String,
}

fn local_of(sdp: &str) -> R<Local> {
    let attr = |name: &str| sdp.lines().find_map(|l| l.trim().strip_prefix(name)).map(str::to_string);
    let fp = attr("a=fingerprint:").ok_or("no DTLS fingerprint")?;
    let (hash, fingerprint) = fp.split_once(' ').ok_or("bad DTLS fingerprint")?;
    Ok(Local {
        ufrag: attr("a=ice-ufrag:").ok_or("no ICE ufrag")?,
        pwd: attr("a=ice-pwd:").ok_or("no ICE password")?,
        hash: hash.to_string(),
        fingerprint: fingerprint.trim().to_string(),
    })
}

/// The other side's description as SDP: `mids` in order ("audio" or "application" with its
/// mid), `their` the audio stream they offered.
fn remote_sdp(mids: &[(String, String)], r: &Remote, setup: &str, their: &Content) -> String {
    let mut pts = vec![OPUS_PT];
    for p in &their.payload_types {
        if p.name.eq_ignore_ascii_case("opus") && !pts.contains(&p.id) {
            pts.push(p.id);
        }
    }
    let mut s = String::new();
    s += "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\n";
    s += &format!("a=group:BUNDLE {}\r\n", mids.iter().map(|m| m.1.as_str()).collect::<Vec<_>>().join(" "));
    s += "a=msid-semantic: WMS tgcalls\r\n";
    let transport = format!(
        "c=IN IP4 0.0.0.0\r\na=ice-ufrag:{}\r\na=ice-pwd:{}\r\na=ice-options:trickle\r\na=fingerprint:{} {}\r\na=setup:{}\r\n",
        r.ufrag,
        r.pwd,
        if r.hash.is_empty() { "sha-256" } else { &r.hash },
        r.fingerprint,
        setup
    );
    for (kind, mid) in mids {
        if kind == "audio" {
            s += &format!("m=audio 9 UDP/TLS/RTP/SAVPF {}\r\n", pts.iter().map(u32::to_string).collect::<Vec<_>>().join(" "));
            s += &transport;
            s += "a=rtcp:9 IN IP4 0.0.0.0\r\n";
            s += &format!("a=mid:{mid}\r\na=sendrecv\r\na=rtcp-mux\r\n");
            for pt in &pts {
                s += &format!("a=rtpmap:{pt} opus/48000/2\r\na=fmtp:{pt} minptime=10;useinbandfec=1\r\n");
            }
            s += &format!("a=ssrc:{0} cname:tgcalls\r\na=ssrc:{0} msid:tgcalls audio\r\n", their.ssrc);
        } else {
            s += "m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";
            s += &transport;
            s += &format!("a=mid:{mid}\r\na=sctp-port:5000\r\na=max-message-size:262144\r\n");
        }
    }
    s
}

/// The m-lines of our offer, in order: what the answer must follow.
fn mids_of(sdp: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut kind: Option<String> = None;
    for l in sdp.lines() {
        let l = l.trim();
        if let Some(m) = l.strip_prefix("m=") {
            kind = m.split(' ').next().map(String::from);
        } else if let (Some(mid), Some(k)) = (l.strip_prefix("a=mid:"), &kind) {
            out.push((k.clone(), mid.to_string()));
        }
    }
    out
}

/// A candidate of the other side we can use. tgcalls' Telegram reflectors ("….reflector")
/// speak a protocol of their own, and TCP isn't used for calls.
pub fn usable_candidate(c: &str) -> bool {
    let low = c.to_ascii_lowercase();
    !low.contains(".reflector") && !low.contains(".local ") && !low.contains(" tcp ")
}

struct Handler {
    tx: mpsc::UnboundedSender<Event>,
    dc: Arc<Mutex<Option<Arc<dyn DataChannel>>>>,
    play: Arc<Mutex<PlayBuf>>,
    /// what the speakers play, for the echo canceller (the microphone's path)
    render: std::sync::mpsc::Sender<Vec<f32>>,
}

fn watch_data_channel(dc: Arc<dyn DataChannel>, tx: mpsc::UnboundedSender<Event>) {
    tokio::spawn(async move {
        while let Some(ev) = dc.poll().await {
            match ev {
                DataChannelEvent::OnOpen => {
                    let _ = tx.send(Event::DataOpen);
                }
                DataChannelEvent::OnMessage(m) => {
                    let _ = tx.send(Event::Data(m.data.to_vec()));
                }
                DataChannelEvent::OnClose => break,
                _ => {}
            }
        }
    });
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        match event.candidate.to_json() {
            Ok(c) => {
                let _ = self.tx.send(Event::Candidate(c.candidate));
            }
            Err(err) => log::debug!("call: candidate: {err}"),
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let _ = self.tx.send(Event::State(state));
    }

    async fn on_data_channel(&self, dc: Arc<dyn DataChannel>) {
        *self.dc.lock().unwrap() = Some(dc.clone());
        watch_data_channel(dc, self.tx.clone());
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        let play = self.play.clone();
        let render = self.render.clone();
        tokio::spawn(async move {
            let mut dec = match Decoder::new() {
                Ok(d) => d,
                Err(err) => return log::warn!("call: {err}"),
            };
            let mut last_seq: Option<u16> = None;
            while let Some(ev) = track.poll().await {
                let TrackRemoteEvent::OnRtpPacket(p) = ev else { continue };
                let seq = p.header.sequence_number;
                // a packet older than one already played: too late
                if let Some(l) = last_seq {
                    let d = seq.wrapping_sub(l);
                    if d == 0 || d > 0x8000 {
                        continue;
                    }
                    // a gap of a few: Opus fills it
                    for _ in 1..d.min(4) {
                        let s = dec.decode(None);
                        play.lock().unwrap().push(&s);
                        let _ = render.send(s);
                    }
                }
                last_seq = Some(seq);
                let s = dec.decode(Some(&p.payload));
                play.lock().unwrap().push(&s);
                let _ = render.send(s);
            }
        });
    }
}

pub struct Media {
    pc: Arc<dyn PeerConnection>,
    pub ssrc: u32,
    track: Arc<TrackLocalStaticSample>,
    sender: Arc<dyn webrtc::rtp_transceiver::RtpSender>,
    dc: Arc<Mutex<Option<Arc<dyn DataChannel>>>>,
    muted: Arc<AtomicBool>,
    play: Arc<Mutex<PlayBuf>>,
    render: Mutex<Option<std::sync::mpsc::Receiver<Vec<f32>>>>,
    devices: Option<Devices>,
    outgoing: bool,
}

fn opus_codec() -> RTCRtpCodec {
    RTCRtpCodec { mime_type: MIME_TYPE_OPUS.to_owned(), clock_rate: 48000, channels: 2, sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(), rtcp_feedback: vec![] }
}

impl Media {
    /// `servers`: STUN and TURN; `relay_only` when the call may not go directly (Telegram's
    /// privacy setting, p2p not allowed).
    pub async fn new(outgoing: bool, servers: Vec<RTCIceServer>, relay_only: bool, tx: mpsc::UnboundedSender<Event>) -> R<Media> {
        let mut me = MediaEngine::default();
        // Opus under every payload type the other side may use (theirs come in the SDP)
        for pt in [OPUS_PT, 109, 120] {
            me.register_codec(RTCRtpCodecParameters { rtp_codec: opus_codec(), payload_type: pt as u8 }, RtpCodecKind::Audio)
                .map_err(e)?;
        }
        let registry = register_default_interceptors(Registry::new(), &mut me).map_err(e)?;
        let mut cfg = RTCConfigurationBuilder::new().with_ice_servers(servers);
        if relay_only {
            cfg = cfg.with_ice_transport_policy(RTCIceTransportPolicy::Relay);
        }
        // the one called answers as the DTLS server ("passive"), as tgcalls does
        let settings = SettingEngineBuilder::new().with_answering_dtls_role(RTCDtlsRole::Server).build();
        let dc = Arc::new(Mutex::new(None));
        let play = Arc::new(Mutex::new(PlayBuf::default()));
        let (render_tx, render) = std::sync::mpsc::channel();
        let handler = Arc::new(Handler { tx: tx.clone(), dc: dc.clone(), play: play.clone(), render: render_tx });
        let pc = PeerConnectionBuilder::new()
            .with_configuration(cfg.build())
            .with_media_engine(me)
            .with_setting_engine(settings)
            .with_interceptor_registry(registry)
            .with_handler(handler)
            .with_udp_addrs(vec!["0.0.0.0:0"])
            .build()
            .await
            .map_err(e)?;
        let pc: Arc<dyn PeerConnection> = Arc::new(pc);

        // as tgcalls: a random SSRC below 2^31
        let ssrc = loop {
            let s = rand::random::<u32>() & 0x7fff_ffff;
            if s != 0 {
                break s;
            }
        };
        let track = Arc::new(
            TrackLocalStaticSample::new(
                Instant::now(),
                MediaStreamTrack::new(
                    "tgcalls".to_owned(),
                    "audio0".to_owned(),
                    "audio".to_owned(),
                    RtpCodecKind::Audio,
                    vec![RTCRtpEncodingParameters {
                        rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                        codec: opus_codec(),
                        ..Default::default()
                    }],
                ),
            )
            .map_err(e)?,
        );
        let sender = pc.add_track(Arc::clone(&track) as Arc<dyn TrackLocal>).await.map_err(e)?;
        // the caller opens the data channel (id 0, "data"), as tgcalls' opener does
        if outgoing {
            let ch = pc.create_data_channel("data", None).await.map_err(e)?;
            *dc.lock().unwrap() = Some(ch.clone());
            watch_data_channel(ch, tx);
        }
        Ok(Media { pc, ssrc, track, sender, dc, muted: Arc::new(AtomicBool::new(false)), play, render: Mutex::new(Some(render)), devices: None, outgoing })
    }

    /// The caller's offer, made and set: our InitialSetup comes from it.
    pub async fn offer(&self) -> R<Local> {
        let offer = self.pc.create_offer(None).await.map_err(e)?;
        let sdp = offer.sdp.clone();
        self.pc.set_local_description(offer).await.map_err(e)?;
        local_of(&sdp)
    }

    /// The other side's InitialSetup and audio: for the caller the answer to its offer; for
    /// the one called the offer, answered at once (our InitialSetup comes from the answer).
    pub async fn remote(&self, r: &Remote, their: &Content) -> R<Option<Local>> {
        if self.outgoing {
            let local = self.pc.local_description().await.ok_or("no offer")?;
            // the one called says "passive" (it is the DTLS server); "active" would make us the server
            let setup = if r.setup == "active" { "active" } else { "passive" };
            let sdp = remote_sdp(&mids_of(&local.sdp), r, setup, their);
            self.pc.set_remote_description(RTCSessionDescription::answer(sdp).map_err(e)?).await.map_err(e)?;
            Ok(None)
        } else {
            let mids = vec![("audio".to_string(), "0".to_string()), ("application".to_string(), "1".to_string())];
            let sdp = remote_sdp(&mids, r, "actpass", their);
            self.pc.set_remote_description(RTCSessionDescription::offer(sdp).map_err(e)?).await.map_err(e)?;
            let answer = self.pc.create_answer(None).await.map_err(e)?;
            let sdp = answer.sdp.clone();
            self.pc.set_local_description(answer).await.map_err(e)?;
            Ok(Some(local_of(&sdp)?))
        }
    }

    pub async fn add_candidate(&self, c: &str) {
        let init = RTCIceCandidateInit { candidate: c.to_string(), sdp_mid: Some(String::new()), sdp_mline_index: Some(0), ..Default::default() };
        if let Err(err) = self.pc.add_ice_candidate(init).await {
            log::debug!("call: their candidate {c}: {err}");
        }
    }

    pub fn set_muted(&self, on: bool) {
        self.muted.store(on, Ordering::Relaxed);
    }

    /// A message over the data channel (MediaState), once it is open.
    pub async fn send_data(&self, text: &[u8]) {
        let dc = self.dc.lock().unwrap().clone();
        if let Some(dc) = dc {
            if let Err(err) = dc.send_text(&String::from_utf8_lossy(text)).await {
                log::debug!("call: data channel: {err}");
            }
        }
    }

    /// Opens the microphone and the speakers and sends the microphone's sound.
    pub async fn start_sound(&mut self) -> R<()> {
        let Some(render) = self.render.lock().unwrap().take() else { return Ok(()) };
        let (capture_tx, capture) = std::sync::mpsc::channel();
        let (packets_tx, mut packets) = mpsc::unbounded_channel::<Vec<u8>>();
        audio::microphone_path(capture, render, self.muted.clone(), packets_tx)?;
        self.devices = Some(Devices::open(capture_tx, self.play.clone())?);
        let track = self.track.clone();
        let sender = self.sender.clone();
        let ssrc = self.ssrc;
        tokio::spawn(async move {
            let mut pt: Option<u8> = None;
            while let Some(data) = packets.recv().await {
                // the payload type the answer settled (ours, OPUS_PT)
                if pt.is_none() {
                    pt = sender.get_parameters().await.ok().and_then(|p| p.rtp_parameters.codecs.first().map(|c| c.payload_type));
                }
                let Some(pt) = pt else { continue };
                let sample = Sample { data: Bytes::from(data), duration: Duration::from_millis(20), ..Sample::new(Instant::now()) };
                if let Err(err) = track.sample_writer(ssrc, pt).write_sample(&sample).await {
                    log::trace!("call: sending sound: {err}");
                }
            }
        });
        Ok(())
    }

    pub async fn close(&mut self) {
        self.devices = None;
        let _ = self.pc.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telegram::calls::signaling::our_audio;

    #[test]
    fn sdp_of_their_setup() {
        let r = Remote { ufrag: "abcd".into(), pwd: "p".repeat(24), hash: "sha-256".into(), fingerprint: "AA:BB".into(), setup: "passive".into() };
        let mut their = our_audio(42);
        their.payload_types[0].id = 109;
        let mids = vec![("audio".into(), "0".into()), ("application".into(), "1".into())];
        let sdp = remote_sdp(&mids, &r, "passive", &their);
        assert!(sdp.contains("a=group:BUNDLE 0 1\r\n"));
        assert!(sdp.contains("m=audio 9 UDP/TLS/RTP/SAVPF 111 109\r\n"));
        assert!(sdp.contains("a=ssrc:42 cname:tgcalls"));
        assert!(sdp.contains("a=fingerprint:sha-256 AA:BB\r\na=setup:passive"));
        assert!(sdp.contains("m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n"));
        assert_eq!(mids_of(&sdp), mids);
        let l = local_of(&sdp).unwrap();
        assert_eq!((l.ufrag.as_str(), l.hash.as_str(), l.fingerprint.as_str()), ("abcd", "sha-256", "AA:BB"));
    }

    fn remote_of(l: Local, setup: &str) -> Remote {
        Remote { ufrag: l.ufrag, pwd: l.pwd, hash: l.hash, fingerprint: l.fingerprint, setup: setup.into() }
    }

    /// Both sides ours, on this computer: the descriptions written from InitialSetup must give
    /// a connection with the roles tgcalls uses, the data channel included.
    #[tokio::test(flavor = "multi_thread")]
    async fn two_sides_connect() {
        let (atx, mut arx) = mpsc::unbounded_channel();
        let (btx, mut brx) = mpsc::unbounded_channel();
        let a = Media::new(true, vec![], false, atx).await.unwrap();
        let b = Media::new(false, vec![], false, btx).await.unwrap();
        let la = a.offer().await.unwrap();
        let lb = b.remote(&remote_of(la, "actpass"), &our_audio(a.ssrc)).await.unwrap().unwrap();
        assert!(a.remote(&remote_of(lb, "passive"), &our_audio(b.ssrc)).await.unwrap().is_none());
        let (mut a_ok, mut b_ok, mut got) = (false, false, false);
        let deadline = tokio::time::sleep(Duration::from_secs(20));
        tokio::pin!(deadline);
        while !(a_ok && b_ok && got) {
            tokio::select! {
                _ = &mut deadline => panic!("no connection: caller {a_ok}, called {b_ok}, data {got}"),
                Some(ev) = arx.recv() => match ev {
                    Event::Candidate(c) => b.add_candidate(&c).await,
                    Event::State(RTCPeerConnectionState::Connected) => a_ok = true,
                    Event::DataOpen => a.send_data(b"{\"@type\":\"MediaState\",\"muted\":true}").await,
                    _ => {}
                },
                Some(ev) = brx.recv() => match ev {
                    Event::Candidate(c) => a.add_candidate(&c).await,
                    Event::State(RTCPeerConnectionState::Connected) => b_ok = true,
                    Event::Data(d) => got = d.starts_with(b"{\"@type\":\"MediaState\""),
                    _ => {}
                },
            }
        }
        // sound: Opus packets from the caller end up in the other side's speakers' buffer
        let mut enc = super::audio::Encoder::new().unwrap();
        let tone: Vec<f32> = (0..audio::PACKET).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        let pt = a.sender.get_parameters().await.unwrap().rtp_parameters.codecs[0].payload_type;
        assert_eq!(pt as u32, OPUS_PT);
        for _ in 0..50 {
            let sample = Sample { data: Bytes::from(enc.encode(&tone).unwrap()), duration: Duration::from_millis(20), ..Sample::new(Instant::now()) };
            a.track.sample_writer(a.ssrc, pt).write_sample(&sample).await.unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
            if b.play.lock().unwrap().buffered() > 0 {
                return;
            }
        }
        panic!("no sound came through");
    }

    #[test]
    fn candidates_we_use() {
        assert!(usable_candidate("candidate:1 1 udp 2122260223 192.168.1.2 50000 typ host generation 0"));
        assert!(!usable_candidate("candidate:1 1 udp 1 reflector-3-7.reflector 1400 typ relay"));
        assert!(!usable_candidate("candidate:1 1 tcp 1518280447 192.168.1.2 9 typ host tcptype active"));
    }
}
