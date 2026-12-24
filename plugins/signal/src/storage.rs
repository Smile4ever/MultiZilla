//! Archived, pinned and muted chats, as Signal keeps them for all of your devices: in the
//! storage service, encrypted with a key that comes from the account's master key (presage
//! keeps that one from linking). The phone writes a record per person and per group
//! (archived, muted until) and one for the account (the pinned chats, at most four, and
//! whether Note to Self is archived).
//!
//! A change writes its record anew under a new id, in a manifest one version up, and then
//! asks your other devices to fetch it (a sync message, sent by the caller). The records are
//! changed field by field in their encoded form, never decoded and encoded again: fields that
//! this program doesn't know (Signal adds them often) stay as the phone wrote them.
//!
//! The crypto is Signal-Android's (`SignalStorageCipher`, `RecordIkm`), as libsignal-service's
//! own `StorageService` has it; that one only hands out decoded records, so it is not used.

use crate::signal::Mgr;
use aes_gcm::aead::Aead;
use aes_gcm::Aes256Gcm;
use base64::prelude::{Engine, BASE64_STANDARD};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use presage::libsignal_service::configuration::Endpoint;
use presage::libsignal_service::master_key::StorageServiceKey;
use presage::libsignal_service::push_service::{HttpAuth, HttpAuthOverride, PushService};
use presage::proto::{ManifestRecord, ReadOperation, StorageItem, StorageItems, StorageManifest, WriteOperation};
use presage::store::StateStore;
use prost::Message;
use rand::RngCore;
use sha2::Sha256;
use std::collections::HashMap;

type R<T> = Result<T, String>;

/// the kinds of record in a manifest (ManifestRecord.Identifier.Type)
const CONTACT: i32 = 1;
const GROUP: i32 = 3;
const ACCOUNT: i32 = 4;
/// the most chats Signal pins
pub const MAX_PINNED: usize = 4;
/// muted for good, as Signal's apps write it (Long.MAX_VALUE)
pub const FOREVER: u64 = i64::MAX as u64;
/// records read per request (Signal's apps ask for at most this many)
const CHUNK: usize = 100;
const ITEM_INFO: &[u8] = b"20240801_SIGNAL_STORAGE_SERVICE_ITEM_";

/// The fields used here, of StorageService.proto.
mod field {
    /// StorageRecord: which record it is
    pub const CONTACT: u32 = 1;
    pub const GROUP: u32 = 3;
    pub const ACCOUNT: u32 = 4;
    /// ContactRecord
    pub const ACI: u32 = 1;
    pub const ACI_BINARY: u32 = 25;
    pub const CONTACT_ARCHIVED: u32 = 11;
    pub const CONTACT_MUTED: u32 = 13;
    /// GroupV2Record
    pub const MASTER_KEY: u32 = 1;
    pub const GROUP_ARCHIVED: u32 = 4;
    pub const GROUP_MUTED: u32 = 6;
    /// AccountRecord
    pub const NOTE_TO_SELF_ARCHIVED: u32 = 5;
    pub const PINNED: u32 = 14;
    /// AccountRecord.PinnedConversation and its Contact
    pub const PINNED_CONTACT: u32 = 1;
    pub const PINNED_GROUP: u32 = 4;
    pub const SERVICE_ID: u32 = 1;
    pub const SERVICE_ID_BINARY: u32 = 3;
    /// ManifestRecord and its Identifier
    pub const VERSION: u32 = 1;
    pub const IDENTIFIER: u32 = 2;
    pub const SOURCE_DEVICE: u32 = 3;
    pub const RAW: u32 = 1;
    pub const TYPE: u32 = 2;
}

/// A chat as the storage service names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    /// by their ACI
    Person(uuid::Uuid),
    /// by its master key
    Group([u8; 32]),
}

/// What the storage service says of a chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub archived: bool,
    /// unix time in milliseconds; 0: not muted
    pub muted_until: u64,
    pub pinned: bool,
}

/// A change to a chat.
#[derive(Clone, Copy, Debug)]
pub enum Change {
    Archive(bool),
    /// until this unix time in milliseconds; 0 unmutes
    Mute(u64),
    Pin(bool),
    /// a setting of the account (an AccountRecord field that is a bool or an enum), not of a
    /// chat; the `Who` of such a change is ignored
    Setting(u32, u64),
}

/// The account's settings that the privacy page shows: AccountRecord's field numbers.
pub mod setting {
    pub const READ_RECEIPTS: u32 = 6;
    pub const SEALED_SENDER_INDICATORS: u32 = 7;
    pub const TYPING_INDICATORS: u32 = 8;
    pub const LINK_PREVIEWS: u32 = 11;
    /// PhoneNumberSharingMode: 0 unknown (as nobody), 1 everybody, 2 nobody
    pub const PHONE_NUMBER_SHARING: u32 = 12;
    /// true: nobody finds you by your number
    pub const UNLISTED_PHONE_NUMBER: u32 = 13;
}

/// The storage service as last read: the manifest and the records used here, decrypted.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    version: u64,
    manifest: Vec<u8>,
    ikm: Vec<u8>,
    /// person or group -> (the record's id, the record)
    records: HashMap<Who, (Vec<u8>, Vec<u8>)>,
    account: Option<(Vec<u8>, Vec<u8>)>,
}

impl Snapshot {
    /// Every chat the storage service says something of. `me`: your own ACI (Note to Self).
    pub fn flags(&self, me: Option<uuid::Uuid>) -> HashMap<Who, Flags> {
        let mut out: HashMap<Who, Flags> = HashMap::new();
        for (who, (_, record)) in &self.records {
            let Some(inner) = inner(record) else { continue };
            let (archived, muted) = match who {
                Who::Person(_) => (field::CONTACT_ARCHIVED, field::CONTACT_MUTED),
                Who::Group(_) => (field::GROUP_ARCHIVED, field::GROUP_MUTED),
            };
            out.insert(*who, Flags { archived: wire::uint_of(inner, archived) != 0, muted_until: wire::uint_of(inner, muted), pinned: false });
        }
        if let Some(account) = self.account.as_ref().and_then(|(_, r)| inner(r)) {
            if let Some(me) = me {
                out.entry(Who::Person(me)).or_default().archived = wire::uint_of(account, field::NOTE_TO_SELF_ARCHIVED) != 0;
            }
            for who in pinned(account) {
                out.entry(who).or_default().pinned = true;
            }
        }
        out
    }

    /// A setting of the account record, as the phone wrote it (None: no account record yet).
    pub fn setting(&self, num: u32) -> Option<u64> {
        self.account.as_ref().and_then(|(_, r)| inner(r)).map(|a| wire::uint_of(a, num))
    }

    /// The new record of a change. None: nothing changes.
    fn edited(&self, who: Who, what: Change, me: Option<uuid::Uuid>) -> R<Option<Edited>> {
        let account = || self.account.as_ref().ok_or_else(|| "Signal: the storage service has no account record yet; open Signal on the phone once".to_string());
        let (kind, old, record) = match (what, who) {
            (Change::Setting(num, value), _) => {
                let (raw, record) = account()?;
                (ACCOUNT, Some(raw.clone()), edit(record, field::ACCOUNT, |a| wire::set_uint(a, num, value))?)
            }
            (Change::Pin(on), _) => {
                let (raw, record) = account()?;
                let entries = pinned(inner(record).ok_or_else(unreadable)?);
                if entries.contains(&who) == on {
                    return Ok(None);
                }
                if on && entries.len() >= MAX_PINNED {
                    return Err(tr!("Signal pins at most four chats: unpin one first.").to_string());
                }
                let add = if on { vec![wire::bytes(field::PINNED, &pin_entry(who))] } else { vec![] };
                let edited = edit(record, field::ACCOUNT, |a| wire::without(a, field::PINNED, |f| pinned_one(f.value) == Some(who), &add))?;
                (ACCOUNT, Some(raw.clone()), edited)
            }
            (Change::Archive(on), Who::Person(u)) if Some(u) == me => {
                let (raw, record) = account()?;
                (ACCOUNT, Some(raw.clone()), edit(record, field::ACCOUNT, |a| wire::set_uint(a, field::NOTE_TO_SELF_ARCHIVED, on as u64))?)
            }
            (Change::Mute(_), Who::Person(u)) if Some(u) == me => return Err(tr!("Signal doesn't mute Note to Self.").to_string()),
            (Change::Archive(_) | Change::Mute(_), _) => {
                let (oneof, archived, muted, kind) = match who {
                    Who::Person(_) => (field::CONTACT, field::CONTACT_ARCHIVED, field::CONTACT_MUTED, CONTACT),
                    Who::Group(_) => (field::GROUP, field::GROUP_ARCHIVED, field::GROUP_MUTED, GROUP),
                };
                let (num, value) = match what {
                    Change::Archive(on) => (archived, on as u64),
                    Change::Mute(until) => (muted, until),
                    Change::Pin(_) | Change::Setting(..) => unreachable!(),
                };
                let (old, record) = match (self.records.get(&who), who) {
                    (Some((raw, record)), _) => (Some(raw.clone()), record.clone()),
                    // a person the phone has no record of yet: a record with only their ACI
                    (None, Who::Person(u)) if value != 0 => (None, wire::bytes(field::CONTACT, &wire::bytes(field::ACI, u.to_string().as_bytes()))),
                    (None, Who::Person(_)) => return Ok(None),
                    (None, Who::Group(_)) => return Err(tr!("This group is not in the phone's Signal storage yet: change it on the phone.").to_string()),
                };
                (kind, old, edit(&record, oneof, |r| wire::set_uint(r, num, value))?)
            }
        };
        if old.as_ref().and_then(|raw| self.record(raw)) == Some(&record) {
            return Ok(None);
        }
        Ok(Some((kind, old, record)))
    }

    fn record(&self, raw: &[u8]) -> Option<&Vec<u8>> {
        self.records.values().chain(self.account.iter()).find(|(r, _)| r == raw).map(|(_, rec)| rec)
    }

    fn put(&mut self, raw: Vec<u8>, record: Vec<u8>) {
        match parse(&record) {
            Some(Parsed::Account) => self.account = Some((raw, record)),
            Some(Parsed::Chat(who)) => {
                self.records.insert(who, (raw, record));
            }
            None => {}
        }
    }
}

/// A record's kind, the id of the record it replaces (if any), and the record.
type Edited = (i32, Option<Vec<u8>>, Vec<u8>);

fn unreadable() -> String {
    "Signal: a record of the storage service doesn't read".to_string()
}

enum Parsed {
    Account,
    Chat(Who),
}

/// Which record it is (a StorageRecord has one of them).
fn parse(record: &[u8]) -> Option<Parsed> {
    let f = wire::fields(record)?.pop()?;
    match f.num {
        field::CONTACT => person(f.value).map(Parsed::Chat),
        field::GROUP => wire::bytes_of(f.value, field::MASTER_KEY).and_then(|k| <[u8; 32]>::try_from(k).ok()).map(|k| Parsed::Chat(Who::Group(k))),
        field::ACCOUNT => Some(Parsed::Account),
        _ => None,
    }
}

/// The record inside a StorageRecord.
fn inner(record: &[u8]) -> Option<&[u8]> {
    wire::fields(record)?.pop().map(|f| f.value)
}

/// A StorageRecord with its record changed. Refused when the record is split in parts (which
/// protobuf allows, and nothing writes).
fn edit(record: &[u8], oneof: u32, change: impl FnOnce(&[u8]) -> Option<Vec<u8>>) -> R<Vec<u8>> {
    let parts: Vec<_> = wire::fields(record).ok_or_else(unreadable)?.into_iter().filter(|f| f.num == oneof).collect();
    let [part] = parts.as_slice() else { return Err(unreadable()) };
    let changed = change(part.value).ok_or_else(unreadable)?;
    wire::without(record, oneof, |_| true, &[wire::bytes(oneof, &changed)]).ok_or_else(unreadable)
}

/// A ContactRecord's person, by ACI (as text, or the 16 bytes newer apps write).
fn person(contact: &[u8]) -> Option<Who> {
    let text = wire::bytes_of(contact, field::ACI).and_then(|s| std::str::from_utf8(s).ok()).and_then(|s| uuid::Uuid::parse_str(s).ok());
    text.or_else(|| wire::bytes_of(contact, field::ACI_BINARY).and_then(|b| uuid::Uuid::from_slice(b).ok())).map(Who::Person)
}

/// The pinned chats of an AccountRecord, in their order.
fn pinned(account: &[u8]) -> Vec<Who> {
    wire::fields(account).unwrap_or_default().iter().filter(|f| f.num == field::PINNED).filter_map(|f| pinned_one(f.value)).collect()
}

/// A PinnedConversation's chat. A PNI or a phone number only: not one of MultiZilla's chats.
fn pinned_one(entry: &[u8]) -> Option<Who> {
    if let Some(k) = wire::bytes_of(entry, field::PINNED_GROUP) {
        return <[u8; 32]>::try_from(k).ok().map(Who::Group);
    }
    let c = wire::bytes_of(entry, field::PINNED_CONTACT)?;
    let text = wire::bytes_of(c, field::SERVICE_ID).and_then(|s| std::str::from_utf8(s).ok()).and_then(|s| uuid::Uuid::parse_str(s).ok());
    text.or_else(|| wire::bytes_of(c, field::SERVICE_ID_BINARY).and_then(|b| uuid::Uuid::from_slice(b).ok())).map(Who::Person)
}

fn pin_entry(who: Who) -> Vec<u8> {
    match who {
        Who::Person(u) => wire::bytes(field::PINNED_CONTACT, &[wire::bytes(field::SERVICE_ID, u.to_string().as_bytes()), wire::bytes(field::SERVICE_ID_BINARY, u.as_bytes())].concat()),
        Who::Group(k) => wire::bytes(field::PINNED_GROUP, &k),
    }
}

/// The manifest of the next version: the record `old` swapped for `new`.
fn next_manifest(manifest: &[u8], version: u64, device: u32, old: Option<&[u8]>, new: &[u8], kind: i32) -> Option<Vec<u8>> {
    let id = [wire::bytes(field::RAW, new), wire::uint(field::TYPE, kind as u64)].concat();
    let m = wire::without(manifest, field::IDENTIFIER, |f| old.is_some() && wire::bytes_of(f.value, field::RAW) == old, &[wire::bytes(field::IDENTIFIER, &id)])?;
    let m = wire::set_uint(&m, field::VERSION, version)?;
    wire::set_uint(&m, field::SOURCE_DEVICE, device as u64)
}

// ------------------------------------------------------------ crypto

fn mac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key).expect("any key length");
    for p in parts {
        mac.update(p);
    }
    mac.finalize().into_bytes().into()
}

fn manifest_key(key: &[u8; 32], version: u64) -> [u8; 32] {
    mac(key, &[b"Manifest_", version.to_string().as_bytes()])
}

/// A record's key: from the manifest's record IKM, or (older accounts) from the storage key.
fn item_key(key: &[u8; 32], raw: &[u8], ikm: &[u8]) -> [u8; 32] {
    if ikm.is_empty() {
        return mac(key, &[b"Item_", BASE64_STANDARD.encode(raw).as_bytes()]);
    }
    let mut okm = [0u8; 32];
    Hkdf::<Sha256>::new(None, ikm).expand_multi_info(&[ITEM_INFO, raw], &mut okm).expect("32 bytes of HKDF");
    okm
}

/// AES-256-GCM, the 12-byte IV in front.
fn open(key: &[u8; 32], blob: &[u8]) -> Option<Vec<u8>> {
    let (iv, ct) = blob.split_first_chunk::<12>()?;
    <Aes256Gcm as aes_gcm::KeyInit>::new(key.into()).decrypt(iv.into(), ct).ok()
}

fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let mut iv = [0u8; 12];
    rand::rng().fill_bytes(&mut iv);
    let ct = <Aes256Gcm as aes_gcm::KeyInit>::new(key.into()).encrypt((&iv).into(), plain).expect("AES-GCM encrypts");
    [iv.as_slice(), &ct].concat()
}

// ------------------------------------------------------------ the server

struct Conn {
    push: PushService,
    auth: HttpAuth,
    key: [u8; 32],
}

fn failed(what: &str, e: impl std::fmt::Display) -> String {
    format!("Signal: {what} of the storage service: {e}")
}

async fn connect(m: &Mgr) -> R<Conn> {
    let master = m.store().fetch_master_key().await.map_err(|e| failed("the key", e))?;
    let master = master.ok_or_else(|| tr!("Signal gave no storage key when this computer was linked: link it again to archive, pin and mute.").to_string())?;
    let key = StorageServiceKey::from_master_key(&master).inner;
    let push = crate::groups::identified(m)?;
    let r = push.request(reqwest::Method::GET, Endpoint::service("/v1/storage/auth"), HttpAuthOverride::NoOverride).map_err(|e| failed("the login", e))?.send().await.map_err(|e| failed("the login", e))?;
    if !r.status().is_success() {
        return Err(failed("the login", r.status()));
    }
    let v: serde_json::Value = r.json().await.map_err(|e| failed("the login", e))?;
    let s = |k: &str| v[k].as_str().map(String::from).ok_or_else(|| failed("the login", "no user or password"));
    Ok(Conn { auth: HttpAuth { username: s("username")?, password: s("password")? }, push, key })
}

impl Conn {
    fn ask(&self, method: reqwest::Method, path: &str) -> R<reqwest::RequestBuilder> {
        self.push.request(method, Endpoint::storage(path.to_string()), HttpAuthOverride::Identified(self.auth.clone())).map_err(|e| failed("a request", e))
    }

    /// The manifest's version and record, or None when the account has none yet.
    async fn manifest(&self) -> R<Option<(u64, Vec<u8>)>> {
        let r = self.ask(reqwest::Method::GET, "/v1/storage/manifest")?.send().await.map_err(|e| failed("the manifest", e))?;
        if r.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !r.status().is_success() {
            return Err(failed("the manifest", r.status()));
        }
        let body = r.bytes().await.map_err(|e| failed("the manifest", e))?;
        let m = StorageManifest::decode(body.as_ref()).map_err(|e| failed("the manifest", e))?;
        let plain = open(&manifest_key(&self.key, m.version), &m.value).ok_or_else(|| failed("the manifest", "it doesn't decrypt"))?;
        Ok(Some((m.version, plain)))
    }

    /// The records by id, decrypted (one that doesn't decrypt is left out).
    async fn read(&self, ids: &[Vec<u8>], ikm: &[u8]) -> R<Vec<(Vec<u8>, Vec<u8>)>> {
        let mut out = vec![];
        for chunk in ids.chunks(CHUNK) {
            let body = ReadOperation { read_key: chunk.to_vec() }.encode_to_vec();
            let r = self.ask(reqwest::Method::PUT, "/v1/storage/read")?.header("Content-Type", "application/x-protobuf").body(body).send().await.map_err(|e| failed("the records", e))?;
            if !r.status().is_success() {
                return Err(failed("the records", r.status()));
            }
            let body = r.bytes().await.map_err(|e| failed("the records", e))?;
            for item in StorageItems::decode(body.as_ref()).map_err(|e| failed("the records", e))?.items {
                match open(&item_key(&self.key, &item.key, ikm), &item.value) {
                    Some(plain) => out.push((item.key, plain)),
                    None => log::warn!("signal: a storage record doesn't decrypt"),
                }
            }
        }
        Ok(out)
    }

    async fn load(&self) -> R<Snapshot> {
        let Some((version, manifest)) = self.manifest().await? else { return Ok(Snapshot::default()) };
        let rec = ManifestRecord::decode(manifest.as_slice()).map_err(|e| failed("the manifest", e))?;
        let ids: Vec<Vec<u8>> = rec.identifiers.iter().filter(|i| matches!(i.r#type, CONTACT | GROUP | ACCOUNT)).map(|i| i.raw.clone()).collect();
        let mut snap = Snapshot { version, ikm: rec.record_ikm.clone(), manifest, ..Default::default() };
        for (raw, record) in self.read(&ids, &rec.record_ikm).await? {
            snap.put(raw, record);
        }
        Ok(snap)
    }

    /// One record in, one out, at the next version. false: someone else wrote first.
    async fn write(&self, version: u64, manifest: &[u8], item: StorageItem, delete: Vec<Vec<u8>>) -> R<bool> {
        let op = WriteOperation {
            manifest: Some(StorageManifest { version, value: seal(&manifest_key(&self.key, version), manifest) }),
            insert_item: vec![item],
            delete_key: delete,
            clear_all: false,
        };
        let r = self.ask(reqwest::Method::PUT, "/v1/storage")?.header("Content-Type", "application/x-protobuf").body(op.encode_to_vec()).send().await.map_err(|e| failed("saving", e))?;
        if r.status() == reqwest::StatusCode::CONFLICT {
            return Ok(false);
        }
        if !r.status().is_success() {
            return Err(failed("saving", r.status()));
        }
        Ok(true)
    }
}

/// Everything the storage service says of chats.
pub async fn load(m: &Mgr) -> R<Snapshot> {
    connect(m).await?.load().await
}

/// Makes a change, from the snapshot read last (read again when the server has a newer one).
/// Gives the storage service as it is now.
pub async fn change(m: &Mgr, snap: Option<Snapshot>, who: Who, what: Change, me: Option<uuid::Uuid>) -> R<Snapshot> {
    let c = connect(m).await?;
    let mut snap = match snap {
        Some(s) if s.version > 0 => s,
        _ => c.load().await?,
    };
    for _ in 0..3 {
        if snap.version == 0 {
            return Err(tr!("The phone keeps no Signal storage for this account yet: open Signal on the phone once.").to_string());
        }
        let Some((kind, old, record)) = snap.edited(who, what, me)? else { return Ok(snap) };
        let mut raw = vec![0u8; 16];
        rand::rng().fill_bytes(&mut raw);
        let device = m.registration_data().device_id.unwrap_or(1);
        let next = snap.version + 1;
        let manifest = next_manifest(&snap.manifest, next, device, old.as_deref(), &raw, kind).ok_or_else(unreadable)?;
        let item = StorageItem { key: raw.clone(), value: seal(&item_key(&c.key, &raw, &snap.ikm), &record) };
        if c.write(next, &manifest, item, old.into_iter().collect()).await? {
            snap.version = next;
            snap.manifest = manifest;
            snap.put(raw, record);
            return Ok(snap);
        }
        // another device was first: its version, and the change again
        snap = c.load().await?;
    }
    Err(failed("saving", "other devices keep changing it; try again"))
}

/// Protobuf's encoding, as far as the changes here need it: a message as its fields.
pub(crate) mod wire {
    pub struct Field<'a> {
        pub num: u32,
        /// the whole field: key and value
        pub entry: &'a [u8],
        /// the bytes of a length-delimited field
        pub value: &'a [u8],
        /// the number of a varint field
        pub int: u64,
    }

    fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *b.get(*i)?;
            *i += 1;
            v |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    /// The fields of a message, in their order. None: not a message.
    pub fn fields(b: &[u8]) -> Option<Vec<Field<'_>>> {
        let mut out = vec![];
        let mut i = 0;
        while i < b.len() {
            let start = i;
            let key = varint(b, &mut i)?;
            let num = u32::try_from(key >> 3).ok().filter(|&n| n > 0)?;
            let (value, int) = match key & 7 {
                0 => {
                    let s = i;
                    let v = varint(b, &mut i)?;
                    (&b[s..i], v)
                }
                1 => {
                    let v = b.get(i..i + 8)?;
                    i += 8;
                    (v, 0)
                }
                2 => {
                    let len = usize::try_from(varint(b, &mut i)?).ok()?;
                    let v = b.get(i..i.checked_add(len)?)?;
                    i += len;
                    (v, 0)
                }
                5 => {
                    let v = b.get(i..i + 4)?;
                    i += 4;
                    (v, 0)
                }
                // groups: not in Signal's protos
                _ => return None,
            };
            out.push(Field { num, entry: &b[start..i], value, int });
        }
        Some(out)
    }

    fn put_varint(out: &mut Vec<u8>, mut v: u64) {
        while v >= 0x80 {
            out.push(v as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    pub fn uint(num: u32, v: u64) -> Vec<u8> {
        let mut out = vec![];
        put_varint(&mut out, (num as u64) << 3);
        put_varint(&mut out, v);
        out
    }

    pub fn bytes(num: u32, data: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        put_varint(&mut out, ((num as u64) << 3) | 2);
        put_varint(&mut out, data.len() as u64);
        out.extend_from_slice(data);
        out
    }

    /// The message without the fields `num` that `drop` picks, and `add` at the end.
    pub fn without(b: &[u8], num: u32, drop: impl Fn(&Field) -> bool, add: &[Vec<u8>]) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(b.len() + 32);
        for f in fields(b)? {
            if !(f.num == num && drop(&f)) {
                out.extend_from_slice(f.entry);
            }
        }
        add.iter().for_each(|a| out.extend_from_slice(a));
        Some(out)
    }

    /// A number (or bool) field set; 0 is left out, as proto3 writes it.
    pub fn set_uint(b: &[u8], num: u32, v: u64) -> Option<Vec<u8>> {
        let add = if v == 0 { vec![] } else { vec![uint(num, v)] };
        without(b, num, |_| true, &add)
    }

    /// The last of a field (the one that counts).
    fn last(b: &[u8], num: u32) -> Option<Field<'_>> {
        fields(b)?.into_iter().rev().find(|f| f.num == num)
    }

    pub fn uint_of(b: &[u8], num: u32) -> u64 {
        last(b, num).map(|f| f.int).unwrap_or(0)
    }

    pub fn bytes_of(b: &[u8], num: u32) -> Option<&[u8]> {
        last(b, num).map(|f| f.value).filter(|v| !v.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presage::proto::account_record::{pinned_conversation, PinnedConversation};
    use presage::proto::{manifest_record, storage_record, AccountRecord, ContactRecord, GroupV2Record, StorageRecord};

    fn person(n: u8) -> uuid::Uuid {
        uuid::Uuid::from_bytes([n; 16])
    }

    fn contact(n: u8, archived: bool) -> Vec<u8> {
        StorageRecord { record: Some(storage_record::Record::Contact(ContactRecord { aci: person(n).to_string(), archived, given_name: "Ann".into(), ..Default::default() })) }.encode_to_vec()
    }

    fn snapshot() -> Snapshot {
        let pin = |n: u8| PinnedConversation { identifier: Some(pinned_conversation::Identifier::Contact(pinned_conversation::Contact { service_id: person(n).to_string(), ..Default::default() })) };
        let account = StorageRecord { record: Some(storage_record::Record::Account(AccountRecord { given_name: "Me".into(), pinned_conversations: vec![pin(1), pin(2)], ..Default::default() })) }.encode_to_vec();
        let group = StorageRecord { record: Some(storage_record::Record::GroupV2(GroupV2Record { master_key: vec![7; 32], muted_until_timestamp: 5, ..Default::default() })) }.encode_to_vec();
        let mut s = Snapshot { version: 3, ..Default::default() };
        s.put(vec![1], contact(1, true));
        s.put(vec![2], account);
        s.put(vec![3], group);
        s
    }

    #[test]
    fn records_say_archived_muted_and_pinned() {
        let f = snapshot().flags(None);
        assert_eq!(f[&Who::Person(person(1))], Flags { archived: true, muted_until: 0, pinned: true });
        assert_eq!(f[&Who::Person(person(2))], Flags { archived: false, muted_until: 0, pinned: true });
        assert_eq!(f[&Who::Group([7; 32])].muted_until, 5);
    }

    #[test]
    fn a_setting_changes_only_its_field() {
        let s = snapshot();
        assert_eq!(s.setting(setting::TYPING_INDICATORS), Some(0));
        let (kind, old, record) = s.edited(Who::Person(person(9)), Change::Setting(setting::TYPING_INDICATORS, 1), None).unwrap().unwrap();
        assert_eq!((kind, old), (ACCOUNT, Some(vec![2])));
        let Some(storage_record::Record::Account(a)) = StorageRecord::decode(record.as_slice()).unwrap().record else { panic!("no account record") };
        assert!(a.typing_indicators);
        assert_eq!((a.given_name.as_str(), a.pinned_conversations.len()), ("Me", 2));
        // the same value again: nothing to write
        let mut s = s;
        s.put(vec![2], record);
        assert!(s.edited(Who::Person(person(9)), Change::Setting(setting::TYPING_INDICATORS, 1), None).unwrap().is_none());
    }

    #[test]
    fn fields_nobody_knows_stay() {
        // field 999 of a ContactRecord: something a newer Signal writes
        let mut c = ContactRecord { aci: person(1).to_string(), ..Default::default() }.encode_to_vec();
        c.extend(wire::bytes(999, b"keep me"));
        let record = wire::bytes(field::CONTACT, &c);
        let mut s = Snapshot { version: 1, ..Default::default() };
        s.put(vec![1], record);
        let (kind, old, edited) = s.edited(Who::Person(person(1)), Change::Mute(42), None).unwrap().unwrap();
        assert_eq!((kind, old), (CONTACT, Some(vec![1])));
        let inner = inner(&edited).unwrap();
        assert_eq!(wire::bytes_of(inner, 999), Some(&b"keep me"[..]));
        assert_eq!(wire::uint_of(inner, field::CONTACT_MUTED), 42);
        let decoded = StorageRecord::decode(edited.as_slice()).unwrap();
        let Some(storage_record::Record::Contact(c)) = decoded.record else { panic!() };
        assert_eq!(c.muted_until_timestamp, 42);
    }

    #[test]
    fn unarchiving_and_pinning() {
        let s = snapshot();
        let (_, _, edited) = s.edited(Who::Person(person(1)), Change::Archive(false), None).unwrap().unwrap();
        let Some(storage_record::Record::Contact(c)) = StorageRecord::decode(edited.as_slice()).unwrap().record else { panic!() };
        assert!(!c.archived);
        assert_eq!(c.given_name, "Ann");
        // already archived: nothing to do
        assert!(s.edited(Who::Person(person(1)), Change::Archive(true), None).unwrap().is_none());
        let (kind, old, edited) = s.edited(Who::Group([7; 32]), Change::Pin(true), None).unwrap().unwrap();
        assert_eq!((kind, old), (ACCOUNT, Some(vec![2])));
        assert_eq!(pinned(inner(&edited).unwrap()), vec![Who::Person(person(1)), Who::Person(person(2)), Who::Group([7; 32])]);
        let (_, _, edited) = s.edited(Who::Person(person(1)), Change::Pin(false), None).unwrap().unwrap();
        let Some(storage_record::Record::Account(a)) = StorageRecord::decode(edited.as_slice()).unwrap().record else { panic!() };
        assert_eq!(a.pinned_conversations.len(), 1);
        assert_eq!(a.given_name, "Me");
    }

    #[test]
    fn at_most_four_pins() {
        let mut s = snapshot();
        for n in [3u8, 4] {
            let (_, old, edited) = s.edited(Who::Person(person(n)), Change::Pin(true), None).unwrap().unwrap();
            s.put(old.unwrap(), edited);
        }
        assert!(s.edited(Who::Person(person(5)), Change::Pin(true), None).is_err());
    }

    #[test]
    fn someone_without_a_record_gets_one() {
        let s = snapshot();
        assert!(s.edited(Who::Person(person(9)), Change::Archive(false), None).unwrap().is_none());
        let (kind, old, edited) = s.edited(Who::Person(person(9)), Change::Archive(true), None).unwrap().unwrap();
        assert_eq!((kind, old), (CONTACT, None));
        let Some(storage_record::Record::Contact(c)) = StorageRecord::decode(edited.as_slice()).unwrap().record else { panic!() };
        assert_eq!((c.aci, c.archived), (person(9).to_string(), true));
        assert!(s.edited(Who::Group([8; 32]), Change::Archive(true), None).is_err());
    }

    #[test]
    fn note_to_self_is_archived_in_the_account() {
        let s = snapshot();
        let me = person(6);
        let (kind, _, edited) = s.edited(Who::Person(me), Change::Archive(true), Some(me)).unwrap().unwrap();
        assert_eq!(kind, ACCOUNT);
        let mut s2 = s.clone();
        s2.put(vec![2], edited);
        assert!(s2.flags(Some(me))[&Who::Person(me)].archived);
    }

    #[test]
    fn the_manifest_swaps_one_record() {
        let id = |raw: Vec<u8>, t: i32| manifest_record::Identifier { raw, r#type: t };
        let m = ManifestRecord { version: 3, source_device: 1, identifiers: vec![id(vec![1], CONTACT), id(vec![2], ACCOUNT)], record_ikm: vec![9; 32] }.encode_to_vec();
        let next = next_manifest(&m, 4, 3, Some(&[1]), &[5, 5], CONTACT).unwrap();
        let r = ManifestRecord::decode(next.as_slice()).unwrap();
        assert_eq!((r.version, r.source_device, r.record_ikm), (4, 3, vec![9; 32]));
        assert_eq!(r.identifiers, vec![id(vec![2], ACCOUNT), id(vec![5, 5], CONTACT)]);
    }

    #[test]
    fn records_and_manifests_decrypt() {
        let key = [3u8; 32];
        let blob = seal(&item_key(&key, &[1, 2], &[4; 32]), b"record");
        assert_eq!(open(&item_key(&key, &[1, 2], &[4; 32]), &blob).as_deref(), Some(&b"record"[..]));
        assert!(open(&item_key(&key, &[1, 2], &[]), &blob).is_none());
        // the same keys as libsignal-service's StorageService
        let sk = StorageServiceKey { inner: key };
        let rec = ManifestRecord { version: 7, ..Default::default() };
        let m = presage::libsignal_service::StorageService::encrypt_manifest(&sk, &rec);
        assert_eq!(open(&manifest_key(&key, 7), &m.value), Some(rec.encode_to_vec()));
        let item = presage::libsignal_service::StorageService::encrypt_item(&sk, vec![1, 2], &StorageRecord::default(), Some(&[4u8; 32][..]));
        assert!(open(&item_key(&key, &[1, 2], &[4; 32]), &item.value).is_some());
        let legacy = presage::libsignal_service::StorageService::encrypt_item(&sk, vec![1, 2], &StorageRecord::default(), None);
        assert!(open(&item_key(&key, &[1, 2], &[]), &legacy.value).is_some());
    }
}
