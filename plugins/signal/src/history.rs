//! The messages from before linking: Signal's "transfer message history" (link and sync).
//!
//! The QR code says that this device can take an archive (`capabilities=backup5`). When the
//! user picks "Transfer message history" on the phone, the provisioning message carries a
//! one-time backup key, the phone uploads an encrypted archive of its chats, and the server
//! tells the new device where it is (`GET /v1/devices/transfer_archive`, a long poll). The
//! archive is Signal's backup format: IV, AES-256-CBC of a gzip of varint-delimited protobuf
//! frames, then an HMAC-SHA256; the keys come from the backup key and the account's ACI.
//! Only the parts of backup.proto (libsignal rust/message-backup) that MultiZilla shows are
//! declared here.

use presage::libsignal_service::configuration::SignalServers;
use presage::libsignal_service::content::{Content, ContentBody, Metadata};
use presage::libsignal_service::libsignal_account_keys::BackupKey;
use presage::libsignal_service::protocol::{Aci, DeviceId, ServiceId};
use presage::libsignal_service::push_service::{HttpAuth, HttpAuthOverride, PushService};
use presage::proto::{attachment_pointer, body_range, data_message, sync_message, AttachmentPointer, BodyRange as PBodyRange, DataMessage, GroupContextV2, SyncMessage};
use presage::store::Thread;
use std::collections::HashMap;
use std::time::Duration;

type R<T> = Result<T, String>;

/// The provisioning link of the QR code, saying that this device takes a message archive.
pub fn with_sync(mut url: url::Url) -> url::Url {
    url.query_pairs_mut().append_pair("capabilities", "backup5");
    url
}

/// What the server says about the archive.
pub enum Archive {
    /// on this CDN, under this key
    At(u32, String),
    /// the phone didn't send one (the user chose not to, or it failed)
    None(String),
}

fn auth(aci: &Aci, device: DeviceId, password: &str) -> HttpAuthOverride {
    HttpAuthOverride::Identified(HttpAuth { username: format!("{}.{}", aci.service_id_string(), u32::from(device)), password: password.to_string() })
}

/// Waits (long polls, up to `give_up`) until the phone has uploaded the archive.
pub async fn wait(aci: &Aci, device: DeviceId, password: &str, give_up: Duration) -> R<Archive> {
    let service = PushService::new(SignalServers::Production, None, "MultiZilla");
    let until = std::time::Instant::now() + give_up;
    while std::time::Instant::now() < until {
        let endpoint = presage::libsignal_service::configuration::Endpoint::service("/v1/devices/transfer_archive?timeout=55");
        let r = service.request(reqwest::Method::GET, endpoint, auth(aci, device, password)).map_err(|e| e.to_string())?.send().await;
        let r = match r {
            Ok(r) => r,
            // a long poll that the network dropped: ask again
            Err(e) if e.is_timeout() => continue,
            Err(e) => return Err(e.to_string()),
        };
        match r.status().as_u16() {
            204 => continue,
            200 => {
                let v: serde_json::Value = r.json().await.map_err(|e| e.to_string())?;
                if let Some(e) = v["error"].as_str() {
                    return Ok(Archive::None(e.to_string()));
                }
                let cdn = v["cdn"].as_u64().ok_or("no cdn in the answer")? as u32;
                let key = v["key"].as_str().ok_or("no key in the answer")?.to_string();
                return Ok(Archive::At(cdn, key));
            }
            s => return Err(format!("HTTP {s}")),
        }
    }
    Ok(Archive::None("TIMEOUT".into()))
}

/// The encrypted archive itself.
pub async fn download(cdn: u32, key: &str) -> R<Vec<u8>> {
    let service = PushService::new(SignalServers::Production, None, "MultiZilla");
    let endpoint = presage::libsignal_service::configuration::Endpoint::cdn(cdn, format!("attachments/{key}"));
    let r = service.request(reqwest::Method::GET, endpoint, HttpAuthOverride::Unidentified).map_err(|e| e.to_string())?.send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status().as_u16()));
    }
    Ok(r.bytes().await.map_err(|e| e.to_string())?.to_vec())
}

/// An attachment without a digest (the archive gives a plaintext hash instead): the
/// attachment's own HMAC is checked while decrypting.
pub async fn attachment(a: &AttachmentPointer) -> R<Vec<u8>> {
    use futures::AsyncReadExt;
    let mut service = PushService::new(SignalServers::Production, None, "MultiZilla");
    let mut dl = service.get_attachment(a).await.map_err(|e| e.to_string())?;
    let mut data = vec![];
    dl.stream.read_to_end(&mut data).await.map_err(|e| e.to_string())?;
    let key: [u8; 64] = a.key().try_into().map_err(|_| "the attachment has no key".to_string())?;
    presage::libsignal_service::attachment_cipher::decrypt_in_place(key, &mut data).map_err(|e| e.to_string())?;
    if let Some(size) = a.size {
        data.truncate(size as usize);
    }
    Ok(data)
}

// ------------------------------------------------------------------ decrypting

const MAGIC: &[u8] = b"SBACKUP\x01";

fn keys(backup_key: &[u8; 32], aci: &Aci) -> ([u8; 32], [u8; 32]) {
    use hkdf::Hkdf;
    use sha2::Sha256;
    let id = BackupKey::<1>(*backup_key).derive_backup_id(aci);
    let mut okm = [0u8; 64];
    Hkdf::<Sha256>::new(None, backup_key)
        .expand_multi_info(&[b"20241007_SIGNAL_BACKUP_ENCRYPT_MESSAGE_BACKUP:".as_slice(), &id.0], &mut okm)
        .expect("64 bytes is a valid length");
    let (mut hmac, mut aes) = ([0u8; 32], [0u8; 32]);
    hmac.copy_from_slice(&okm[..32]);
    aes.copy_from_slice(&okm[32..]);
    (hmac, aes)
}

/// The archive's frames, decrypted and unpacked.
pub fn decrypt(backup_key: &[u8; 32], aci: &Aci, file: &[u8]) -> R<Vec<u8>> {
    use aes::cipher::{block_padding::Pkcs7, BlockModeDecrypt, KeyIvInit};
    use hmac::{KeyInit, Mac};
    use std::io::Read;
    if file.starts_with(MAGIC) {
        return Err("the archive is in the backup format with forward secrecy, which MultiZilla can't read yet".into());
    }
    if file.len() < 16 + 32 {
        return Err("the archive is empty".into());
    }
    let (hmac_key, aes_key) = keys(backup_key, aci);
    let (body, tag) = file.split_at(file.len() - 32);
    let mut mac = <hmac::Hmac<sha2::Sha256> as KeyInit>::new_from_slice(&hmac_key).expect("any key length");
    mac.update(body);
    mac.verify_slice(tag).map_err(|_| "the archive doesn't match its key (HMAC)".to_string())?;
    let (iv, ct) = body.split_at(16);
    let plain = cbc::Decryptor::<aes::Aes256>::new_from_slices(&aes_key, iv)
        .map_err(|e| e.to_string())?
        .decrypt_padded_vec::<Pkcs7>(ct)
        .map_err(|_| "the archive doesn't decrypt".to_string())?;
    let mut out = vec![];
    flate2::read::GzDecoder::new(plain.as_slice()).read_to_end(&mut out).map_err(|e| format!("the archive doesn't unpack: {e}"))?;
    Ok(out)
}

/// The varint-delimited frames of `data`.
fn frames(mut data: &[u8]) -> R<Vec<&[u8]>> {
    let mut out = vec![];
    while !data.is_empty() {
        let len = prost::encoding::decode_varint(&mut data).map_err(|e| e.to_string())? as usize;
        if len > data.len() {
            return Err("the archive ends in the middle of a frame".into());
        }
        let (f, rest) = data.split_at(len);
        out.push(f);
        data = rest;
    }
    Ok(out)
}

// ------------------------------------------------------------------ backup.proto, in part

mod pb {
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Frame {
        #[prost(message, optional, tag = "2")]
        pub recipient: Option<Recipient>,
        #[prost(message, optional, tag = "3")]
        pub chat: Option<Chat>,
        #[prost(message, optional, tag = "4")]
        pub chat_item: Option<ChatItem>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Recipient {
        #[prost(uint64, tag = "1")]
        pub id: u64,
        #[prost(message, optional, tag = "2")]
        pub contact: Option<Contact>,
        #[prost(message, optional, tag = "3")]
        pub group: Option<Group>,
        #[prost(message, optional, tag = "5")]
        pub self_: Option<Empty>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Empty {}
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Name {
        #[prost(string, tag = "1")]
        pub given: String,
        #[prost(string, tag = "2")]
        pub family: String,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Contact {
        #[prost(bytes = "vec", optional, tag = "1")]
        pub aci: Option<Vec<u8>>,
        #[prost(string, optional, tag = "3")]
        pub username: Option<String>,
        #[prost(uint64, optional, tag = "4")]
        pub e164: Option<u64>,
        #[prost(string, optional, tag = "11")]
        pub profile_given_name: Option<String>,
        #[prost(string, optional, tag = "12")]
        pub profile_family_name: Option<String>,
        #[prost(message, optional, tag = "16")]
        pub nickname: Option<Name>,
        #[prost(string, tag = "18")]
        pub system_given_name: String,
        #[prost(string, tag = "19")]
        pub system_family_name: String,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Group {
        #[prost(bytes = "vec", tag = "1")]
        pub master_key: Vec<u8>,
        #[prost(message, optional, tag = "5")]
        pub snapshot: Option<GroupSnapshot>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct GroupSnapshot {
        #[prost(message, optional, tag = "2")]
        pub title: Option<GroupAttributeBlob>,
        #[prost(uint32, tag = "6")]
        pub version: u32,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct GroupAttributeBlob {
        #[prost(string, optional, tag = "1")]
        pub title: Option<String>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Chat {
        #[prost(uint64, tag = "1")]
        pub id: u64,
        #[prost(uint64, tag = "2")]
        pub recipient_id: u64,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct ChatItem {
        #[prost(uint64, tag = "1")]
        pub chat_id: u64,
        #[prost(uint64, tag = "2")]
        pub author_id: u64,
        #[prost(uint64, tag = "3")]
        pub date_sent: u64,
        #[prost(uint64, optional, tag = "4")]
        pub expire_start_date: Option<u64>,
        #[prost(uint64, optional, tag = "5")]
        pub expires_in_ms: Option<u64>,
        #[prost(message, optional, tag = "8")]
        pub incoming: Option<Empty>,
        #[prost(message, optional, tag = "9")]
        pub outgoing: Option<Empty>,
        #[prost(message, optional, tag = "11")]
        pub standard_message: Option<StandardMessage>,
        #[prost(message, optional, tag = "13")]
        pub sticker_message: Option<StickerMessage>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Text {
        #[prost(string, tag = "1")]
        pub body: String,
        #[prost(message, repeated, tag = "2")]
        pub body_ranges: Vec<BodyRange>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct BodyRange {
        #[prost(uint32, tag = "1")]
        pub start: u32,
        #[prost(uint32, tag = "2")]
        pub length: u32,
        #[prost(bytes = "vec", optional, tag = "3")]
        pub mention_aci: Option<Vec<u8>>,
        #[prost(int32, optional, tag = "4")]
        pub style: Option<i32>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct StandardMessage {
        #[prost(message, optional, tag = "1")]
        pub quote: Option<Quote>,
        #[prost(message, optional, tag = "2")]
        pub text: Option<Text>,
        #[prost(message, repeated, tag = "3")]
        pub attachments: Vec<MessageAttachment>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Quote {
        #[prost(uint64, optional, tag = "1")]
        pub target_sent_timestamp: Option<u64>,
        #[prost(uint64, tag = "2")]
        pub author_id: u64,
        #[prost(message, optional, tag = "3")]
        pub text: Option<Text>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct MessageAttachment {
        #[prost(message, optional, tag = "1")]
        pub pointer: Option<FilePointer>,
        /// 1 voice message, 2 borderless, 3 gif
        #[prost(int32, tag = "2")]
        pub flag: i32,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct FilePointer {
        #[prost(string, optional, tag = "4")]
        pub content_type: Option<String>,
        #[prost(bytes = "vec", optional, tag = "5")]
        pub incremental_mac: Option<Vec<u8>>,
        #[prost(uint32, optional, tag = "6")]
        pub incremental_mac_chunk_size: Option<u32>,
        #[prost(string, optional, tag = "7")]
        pub file_name: Option<String>,
        #[prost(uint32, optional, tag = "8")]
        pub width: Option<u32>,
        #[prost(uint32, optional, tag = "9")]
        pub height: Option<u32>,
        #[prost(string, optional, tag = "10")]
        pub caption: Option<String>,
        #[prost(string, optional, tag = "11")]
        pub blur_hash: Option<String>,
        #[prost(message, optional, tag = "13")]
        pub locator_info: Option<LocatorInfo>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct LocatorInfo {
        #[prost(bytes = "vec", tag = "1")]
        pub key: Vec<u8>,
        #[prost(uint32, tag = "3")]
        pub size: u32,
        #[prost(string, optional, tag = "4")]
        pub transit_cdn_key: Option<String>,
        #[prost(uint32, optional, tag = "5")]
        pub transit_cdn_number: Option<u32>,
        #[prost(uint64, optional, tag = "6")]
        pub transit_tier_upload_timestamp: Option<u64>,
        #[prost(bytes = "vec", optional, tag = "11")]
        pub encrypted_digest: Option<Vec<u8>>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct StickerMessage {
        #[prost(message, optional, tag = "1")]
        pub sticker: Option<Sticker>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Sticker {
        #[prost(bytes = "vec", tag = "1")]
        pub pack_id: Vec<u8>,
        #[prost(bytes = "vec", tag = "2")]
        pub pack_key: Vec<u8>,
        #[prost(uint32, tag = "3")]
        pub sticker_id: u32,
        #[prost(string, optional, tag = "4")]
        pub emoji: Option<String>,
        #[prost(message, optional, tag = "5")]
        pub data: Option<FilePointer>,
    }
}

// ------------------------------------------------------------------ into presage's store

/// Who a recipient of the archive is.
enum Who {
    Me,
    Person(Aci),
    Group([u8; 32]),
}

/// What the archive holds, ready for the store.
#[derive(Default)]
pub struct Imported {
    /// the messages, as the store keeps received and sent ones
    pub messages: Vec<(Thread, Content)>,
    /// service id -> name, for people the store may not know
    pub names: HashMap<String, String>,
    /// group master key -> title
    pub groups: Vec<([u8; 32], String)>,
}

fn uuid_of(b: &[u8]) -> Option<uuid::Uuid> {
    uuid::Uuid::from_slice(b).ok()
}

fn name_of(c: &pb::Contact) -> String {
    let join = |a: &str, b: &str| format!("{a} {b}").trim().to_string();
    let candidates = [
        c.nickname.as_ref().map(|n| join(&n.given, &n.family)).unwrap_or_default(),
        join(&c.system_given_name, &c.system_family_name),
        join(c.profile_given_name.as_deref().unwrap_or(""), c.profile_family_name.as_deref().unwrap_or("")),
        c.username.clone().unwrap_or_default(),
        c.e164.map(|n| format!("+{n}")).unwrap_or_default(),
    ];
    candidates.into_iter().find(|n| !n.is_empty()).unwrap_or_default()
}

fn pointer(f: &pb::FilePointer, flag: i32) -> AttachmentPointer {
    let l = f.locator_info.clone().unwrap_or_default();
    let flags = match flag {
        1 => attachment_pointer::Flags::VoiceMessage as u32,
        2 => attachment_pointer::Flags::Borderless as u32,
        3 => attachment_pointer::Flags::Gif as u32,
        _ => 0,
    };
    AttachmentPointer {
        attachment_identifier: l.transit_cdn_key.clone().map(attachment_pointer::AttachmentIdentifier::CdnKey),
        cdn_number: l.transit_cdn_number,
        key: (!l.key.is_empty()).then_some(l.key),
        digest: l.encrypted_digest,
        size: Some(l.size),
        content_type: f.content_type.clone(),
        file_name: f.file_name.clone(),
        width: f.width,
        height: f.height,
        caption: f.caption.clone(),
        blur_hash: f.blur_hash.clone(),
        incremental_mac: f.incremental_mac.clone(),
        chunk_size: f.incremental_mac_chunk_size,
        upload_timestamp: l.transit_tier_upload_timestamp,
        flags: (flags != 0).then_some(flags),
        ..Default::default()
    }
}

fn ranges(t: &pb::Text) -> Vec<PBodyRange> {
    t.body_ranges
        .iter()
        .filter_map(|r| {
            let value = match (&r.mention_aci, r.style) {
                (Some(a), _) => body_range::AssociatedValue::MentionAci(uuid_of(a)?.to_string()),
                (None, Some(s)) if s > 0 => body_range::AssociatedValue::Style(s),
                _ => return None,
            };
            Some(PBodyRange { start: Some(r.start), length: Some(r.length), associated_value: Some(value) })
        })
        .collect()
}

/// The archive's chats and messages as presage contents. `now` (ms) drops messages whose
/// disappearing timer ran out.
pub fn read(data: &[u8], me: Aci, device: DeviceId, now: u64) -> R<Imported> {
    use prost::Message;
    let list = frames(data)?;
    let mut who: HashMap<u64, Who> = HashMap::new();
    let mut chats: HashMap<u64, u64> = HashMap::new();
    let mut out = Imported::default();
    // the first frame is BackupInfo
    for f in list.into_iter().skip(1) {
        let Ok(f) = pb::Frame::decode(f) else { continue };
        if let Some(r) = f.recipient {
            if r.self_.is_some() {
                who.insert(r.id, Who::Me);
            } else if let Some(c) = r.contact {
                if let Some(aci) = c.aci.as_deref().and_then(uuid_of).map(Aci::from) {
                    let name = name_of(&c);
                    if !name.is_empty() {
                        out.names.insert(aci.service_id_string(), name);
                    }
                    who.insert(r.id, Who::Person(aci));
                }
            } else if let Some(g) = r.group {
                if let Ok(key) = <[u8; 32]>::try_from(g.master_key.as_slice()) {
                    let title = g.snapshot.and_then(|s| s.title).and_then(|t| t.title).unwrap_or_default();
                    out.groups.push((key, title));
                    who.insert(r.id, Who::Group(key));
                }
            }
        } else if let Some(c) = f.chat {
            chats.insert(c.id, c.recipient_id);
        } else if let Some(item) = f.chat_item {
            if let (Some(start), Some(len)) = (item.expire_start_date, item.expires_in_ms) {
                if len > 0 && start + len <= now {
                    continue;
                }
            }
            let Some(chat_who) = chats.get(&item.chat_id).and_then(|r| who.get(r)) else { continue };
            let thread = match chat_who {
                Who::Me => Thread::Contact(ServiceId::from(me)),
                Who::Person(a) => Thread::Contact(ServiceId::from(*a)),
                Who::Group(k) => Thread::Group(*k),
            };
            let mut dm = DataMessage { timestamp: Some(item.date_sent), ..Default::default() };
            if let Thread::Group(k) = &thread {
                dm.group_v2 = Some(GroupContextV2 { master_key: Some(k.to_vec()), revision: None, group_change: None });
            }
            if let Some(s) = &item.standard_message {
                if let Some(t) = &s.text {
                    dm.body = Some(t.body.clone());
                    dm.body_ranges = ranges(t);
                }
                dm.attachments = s.attachments.iter().filter_map(|a| a.pointer.as_ref().map(|p| pointer(p, a.flag))).collect();
                if let Some(q) = &s.quote {
                    let author = match who.get(&q.author_id) {
                        Some(Who::Me) => Some(me),
                        Some(Who::Person(a)) => Some(*a),
                        _ => None,
                    };
                    dm.quote = q.target_sent_timestamp.map(|id| data_message::Quote {
                        id: Some(id),
                        author_aci: author.map(|a| a.service_id_string()),
                        text: q.text.as_ref().map(|t| t.body.clone()),
                        ..Default::default()
                    });
                }
            } else if let Some(st) = item.sticker_message.as_ref().and_then(|s| s.sticker.as_ref()) {
                dm.sticker = Some(data_message::Sticker {
                    pack_id: Some(st.pack_id.clone()),
                    pack_key: Some(st.pack_key.clone()),
                    sticker_id: Some(st.sticker_id),
                    emoji: st.emoji.clone(),
                    data: st.data.as_ref().map(|p| pointer(p, 0)),
                });
            } else {
                // calls, group changes, deleted messages, payments, …: not shown
                continue;
            }
            let author = match who.get(&item.author_id) {
                Some(Who::Me) => me,
                Some(Who::Person(a)) => *a,
                _ => continue,
            };
            let outgoing = item.outgoing.is_some() || author == me;
            let when = chrono::DateTime::from_timestamp_millis(item.date_sent as i64).unwrap_or_default();
            let destination = match &thread {
                Thread::Contact(c) if outgoing => *c,
                _ => ServiceId::from(me),
            };
            let body = if outgoing {
                ContentBody::SynchronizeMessage(SyncMessage {
                    content: Some(sync_message::Content::Sent(sync_message::Sent {
                        destination_service_id: matches!(thread, Thread::Contact(_)).then(|| destination.service_id_string()),
                        timestamp: Some(item.date_sent),
                        message: Some(dm),
                        ..Default::default()
                    })),
                    ..Default::default()
                })
            } else {
                ContentBody::DataMessage(dm)
            };
            let metadata = Metadata {
                sender: ServiceId::from(author),
                destination,
                sender_device: device,
                pni_verified: None,
                client_timestamp: when,
                server_timestamp: when,
                needs_receipt: false,
                unidentified_sender: false,
                was_plaintext: false,
                server_guid: None,
            };
            out.messages.push((thread, Content { metadata, body }));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    /// Encrypts frames the way the phone does, to check that `decrypt` and `read` undo it.
    fn archive(backup_key: &[u8; 32], aci: &Aci, frames: &[Vec<u8>]) -> Vec<u8> {
        use aes::cipher::{block_padding::Pkcs7, BlockModeEncrypt, KeyIvInit};
        use hmac::{KeyInit, Mac};
        use std::io::Write;
        let mut plain = vec![];
        for f in frames {
            prost::encoding::encode_varint(f.len() as u64, &mut plain);
            plain.extend_from_slice(f);
        }
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
        gz.write_all(&plain).unwrap();
        let plain = gz.finish().unwrap();
        let (hmac_key, aes_key) = keys(backup_key, aci);
        let iv = [7u8; 16];
        let ct = cbc::Encryptor::<aes::Aes256>::new_from_slices(&aes_key, &iv).unwrap().encrypt_padded_vec::<Pkcs7>(&plain);
        let mut file = iv.to_vec();
        file.extend(ct);
        let mut mac = <hmac::Hmac<sha2::Sha256> as KeyInit>::new_from_slice(&hmac_key).unwrap();
        mac.update(&file);
        file.extend(mac.finalize().into_bytes());
        file
    }

    #[test]
    fn link_sync_archive() {
        let me = Aci::from_uuid_bytes([1; 16]);
        let ann = Aci::from_uuid_bytes([2; 16]);
        let key = [9u8; 32];
        let frame = |f: pb::Frame| f.encode_to_vec();
        let text = |s: &str| Some(pb::Text { body: s.into(), body_ranges: vec![pb::BodyRange { start: 0, length: 2, mention_aci: None, style: Some(1) }] });
        let frames = vec![
            vec![8, 1], // BackupInfo { version: 1 }
            frame(pb::Frame { recipient: Some(pb::Recipient { id: 1, self_: Some(pb::Empty {}), ..Default::default() }), ..Default::default() }),
            frame(pb::Frame {
                recipient: Some(pb::Recipient {
                    id: 2,
                    contact: Some(pb::Contact { aci: Some(vec![2; 16]), profile_given_name: Some("Ann".into()), ..Default::default() }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            frame(pb::Frame { chat: Some(pb::Chat { id: 10, recipient_id: 2 }), ..Default::default() }),
            frame(pb::Frame {
                chat_item: Some(pb::ChatItem {
                    chat_id: 10,
                    author_id: 2,
                    date_sent: 1000,
                    incoming: Some(pb::Empty {}),
                    standard_message: Some(pb::StandardMessage { text: text("hi there"), ..Default::default() }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            frame(pb::Frame {
                chat_item: Some(pb::ChatItem {
                    chat_id: 10,
                    author_id: 1,
                    date_sent: 2000,
                    outgoing: Some(pb::Empty {}),
                    standard_message: Some(pb::StandardMessage { text: text("hello"), ..Default::default() }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            // a disappearing message whose time is up
            frame(pb::Frame {
                chat_item: Some(pb::ChatItem {
                    chat_id: 10,
                    author_id: 2,
                    date_sent: 3000,
                    expire_start_date: Some(3000),
                    expires_in_ms: Some(1000),
                    incoming: Some(pb::Empty {}),
                    standard_message: Some(pb::StandardMessage { text: text("gone"), ..Default::default() }),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        ];
        let file = archive(&key, &me, &frames);
        assert!(decrypt(&[8u8; 32], &me, &file).is_err(), "another key");
        let data = decrypt(&key, &me, &file).unwrap();
        let got = read(&data, me, DeviceId::try_from(2u32).unwrap(), 10_000).unwrap();
        assert_eq!(got.names.get(&ann.service_id_string()).map(String::as_str), Some("Ann"));
        assert_eq!(got.messages.len(), 2);
        let (thread, first) = &got.messages[0];
        assert_eq!(*thread, Thread::Contact(ServiceId::from(ann)));
        let ContentBody::DataMessage(d) = &first.body else { panic!("incoming is a data message") };
        assert_eq!((d.body.as_deref(), d.body_ranges.len()), (Some("hi there"), 1));
        assert!(matches!(&got.messages[1].1.body, ContentBody::SynchronizeMessage(_)), "outgoing is a sent transcript");
    }
}
