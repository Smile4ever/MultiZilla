//! The messages of a call's signaling, as tgcalls' `v2/Signaling.cpp` writes them: JSON
//! objects with an "@type" of "InitialSetup" (ICE credentials and the DTLS fingerprint),
//! "NegotiateChannels" (each side offers the streams it sends, the other answers with the
//! codecs it takes), "Candidates" (ICE candidates, as SDP lines) and "MediaState" (muted,
//! camera; over the data channel).

use serde_json::{json, Value};

/// Opus, as tgcalls offers it: the payload type a call uses unless the other side offers another.
pub const OPUS_PT: u32 = 111;

#[derive(Debug, Clone, PartialEq)]
pub struct PayloadType {
    pub id: u32,
    pub name: String,
    pub clockrate: u32,
    pub channels: u32,
    pub parameters: Vec<(String, String)>,
}

/// A stream one side sends ("audio" or "video"), with its SSRC.
#[derive(Debug, Clone, PartialEq)]
pub struct Content {
    pub kind: String,
    pub ssrc: u32,
    pub payload_types: Vec<PayloadType>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    InitialSetup { ufrag: String, pwd: String, hash: String, fingerprint: String, setup: String },
    NegotiateChannels { exchange_id: u32, contents: Vec<Content> },
    Candidates(Vec<String>),
    MediaState { muted: bool },
}

fn u32_of(v: &Value) -> Option<u32> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64().map(|n| n as u32))
}

fn content_json(c: &Content) -> Value {
    let pts: Vec<Value> = c
        .payload_types
        .iter()
        .map(|p| {
            let params: serde_json::Map<String, Value> = p.parameters.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
            json!({"id": p.id, "name": p.name, "clockrate": p.clockrate, "channels": p.channels, "feedbackTypes": [], "parameters": params})
        })
        .collect();
    let mut o = json!({"type": c.kind, "ssrc": c.ssrc.to_string(), "rtpExtensions": []});
    if !pts.is_empty() {
        o["payloadTypes"] = json!(pts);
    }
    o
}

fn content_of(v: &Value) -> Option<Content> {
    let kind = v["type"].as_str()?;
    if kind != "audio" && kind != "video" {
        return None;
    }
    let payload_types = v["payloadTypes"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|p| {
                    Some(PayloadType {
                        id: p["id"].as_u64()? as u32,
                        name: p["name"].as_str()?.to_string(),
                        clockrate: p["clockrate"].as_u64()? as u32,
                        channels: p["channels"].as_u64().unwrap_or(0) as u32,
                        parameters: p["parameters"]
                            .as_object()
                            .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
                            .unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Content { kind: kind.to_string(), ssrc: u32_of(&v["ssrc"])?, payload_types })
}

impl Message {
    pub fn to_bytes(&self) -> Vec<u8> {
        let v = match self {
            Message::InitialSetup { ufrag, pwd, hash, fingerprint, setup } => json!({
                "@type": "InitialSetup", "ufrag": ufrag, "pwd": pwd, "renomination": false,
                "fingerprints": [{"hash": hash, "setup": setup, "fingerprint": fingerprint}],
            }),
            Message::NegotiateChannels { exchange_id, contents } => json!({
                "@type": "NegotiateChannels", "exchangeId": exchange_id.to_string(),
                "contents": contents.iter().map(content_json).collect::<Vec<_>>(),
            }),
            Message::Candidates(list) => json!({
                "@type": "Candidates",
                "candidates": list.iter().map(|c| json!({"sdpString": c})).collect::<Vec<_>>(),
            }),
            Message::MediaState { muted } => json!({
                "@type": "MediaState", "muted": muted, "lowBattery": false,
                "videoState": "inactive", "screencastState": "inactive", "videoRotation": 0,
            }),
        };
        v.to_string().into_bytes()
    }

    pub fn parse(data: &[u8]) -> Option<Message> {
        let v: Value = serde_json::from_slice(data).ok()?;
        match v["@type"].as_str()? {
            "InitialSetup" => {
                let fp = v["fingerprints"].as_array().and_then(|l| l.first()).cloned().unwrap_or(Value::Null);
                Some(Message::InitialSetup {
                    ufrag: v["ufrag"].as_str()?.to_string(),
                    pwd: v["pwd"].as_str()?.to_string(),
                    hash: fp["hash"].as_str().unwrap_or("").to_string(),
                    fingerprint: fp["fingerprint"].as_str().unwrap_or("").to_string(),
                    setup: fp["setup"].as_str().unwrap_or("").to_string(),
                })
            }
            "NegotiateChannels" => Some(Message::NegotiateChannels {
                exchange_id: u32_of(&v["exchangeId"])?,
                contents: v["contents"].as_array().map(|l| l.iter().filter_map(content_of).collect()).unwrap_or_default(),
            }),
            "Candidates" => Some(Message::Candidates(
                v["candidates"].as_array()?.iter().filter_map(|c| c["sdpString"].as_str().map(String::from)).collect(),
            )),
            "MediaState" => Some(Message::MediaState { muted: v["muted"].as_bool().unwrap_or(false) }),
            _ => None,
        }
    }
}

/// Our audio, as we offer it: Opus at 48 kHz, as tgcalls offers it.
pub fn our_audio(ssrc: u32) -> Content {
    Content {
        kind: "audio".into(),
        ssrc,
        payload_types: vec![PayloadType {
            id: OPUS_PT,
            name: "opus".into(),
            clockrate: 48000,
            channels: 2,
            parameters: vec![("minptime".into(), "10".into()), ("useinbandfec".into(), "1".into())],
        }],
    }
}

/// Our answer to the other side's offer: the audio we take (Opus, with their payload type),
/// nothing else (video isn't taken yet, so they don't send it).
pub fn answer(offer: &[Content]) -> Vec<Content> {
    offer
        .iter()
        .filter(|c| c.kind == "audio")
        .filter_map(|c| {
            let opus = c.payload_types.iter().find(|p| p.name.eq_ignore_ascii_case("opus") && p.clockrate == 48000)?;
            let mut pt = our_audio(c.ssrc).payload_types.remove(0);
            pt.id = opus.id;
            Some(Content { kind: "audio".into(), ssrc: c.ssrc, payload_types: vec![pt] })
        })
        .collect()
}

/// Signaling that came gzipped (tgcalls compresses it for 12.0.0 and up).
pub fn gunzip_if_needed(data: Vec<u8>) -> Option<Vec<u8>> {
    if data.len() >= 2 && data[0] == 0x1f && data[1] == 0x8b {
        use std::io::Read;
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&data[..]).take(2 * 1024 * 1024).read_to_end(&mut out).ok()?;
        Some(out)
    } else {
        Some(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let msgs = [
            Message::InitialSetup { ufrag: "u".into(), pwd: "p".into(), hash: "sha-256".into(), fingerprint: "AB:CD".into(), setup: "actpass".into() },
            Message::NegotiateChannels { exchange_id: 4000000000, contents: vec![our_audio(12345)] },
            Message::Candidates(vec!["candidate:1 1 udp 2122260223 192.168.1.2 50000 typ host".into()]),
            Message::MediaState { muted: true },
        ];
        for m in msgs {
            assert_eq!(Message::parse(&m.to_bytes()).unwrap(), m);
        }
    }

    #[test]
    fn parses_tgcalls_json() {
        // as json11 writes it: ssrc and exchangeId as strings, feedback types, extensions
        let s = r#"{"@type":"NegotiateChannels","contents":[{"payloadTypes":[{"channels":2,"clockrate":48000,"feedbackTypes":[{"subtype":"","type":"transport-cc"}],"id":111,"name":"opus","parameters":{"minptime":"10","useinbandfec":"1"}}],"rtpExtensions":[{"id":2,"uri":"http://www.webrtc.org/experiments/rtp-hdrext/abs-send-time"}],"ssrc":"2097131","type":"audio"},{"rtpExtensions":[],"ssrc":"55","type":"video"}],"exchangeId":"77"}"#;
        let Message::NegotiateChannels { exchange_id, contents } = Message::parse(s.as_bytes()).unwrap() else { panic!() };
        assert_eq!(exchange_id, 77);
        assert_eq!(contents.len(), 2);
        assert_eq!(contents[0].ssrc, 2097131);
        let a = answer(&contents);
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].ssrc, a[0].payload_types[0].id), (2097131, 111));
        assert!(Message::parse(br#"{"@type":"Other"}"#).is_none());
    }

    #[test]
    fn gzip() {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(b"{\"@type\":\"MediaState\"}").unwrap();
        let z = e.finish().unwrap();
        assert_eq!(gunzip_if_needed(z).unwrap(), b"{\"@type\":\"MediaState\"}");
        assert_eq!(gunzip_if_needed(b"{}".to_vec()).unwrap(), b"{}");
    }
}
