//! Everything Telegram can do beyond reading and writing text: files and voice messages,
//! polls, bot buttons, scheduled messages, search and shared media, chat info and member
//! lists, groups and channels, joining, contacts, your profile, privacy, sessions,
//! blocked people, stickers and GIFs, stories and forum topics.
//!
//! One entry point, `act(op, chat, args)`; the interface calls it through the command
//! `act` (lib.rs). Results go back as JSON.

use super::*;
use serde_json::Value;

type R<T> = Result<T, String>;

fn err(e: t::Error) -> String {
    e.message
}

fn arg_str(a: &Value, k: &str) -> String {
    a.get(k).and_then(|v| v.as_str().map(String::from).or_else(|| v.as_i64().map(|n| n.to_string()))).unwrap_or_default()
}

fn arg_i64(a: &Value, k: &str) -> R<i64> {
    let v = a.get(k).ok_or_else(|| format!("missing {k}"))?;
    v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).ok_or_else(|| format!("bad {k}"))
}

/// A file: its id, or "tg-2:<id>" as the interface names the files of another account.
fn arg_file(a: &Value) -> R<i32> {
    let v = a.get("file").ok_or("missing file")?;
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.rsplit(':').next()).and_then(|s| s.parse().ok()))
        .map(|n| n as i32)
        .ok_or_else(|| "bad file".into())
}

fn arg_bool(a: &Value, k: &str) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn ids(a: &Value, k: &str) -> R<Vec<i64>> {
    a.get(k)
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).collect())
        .ok_or_else(|| format!("missing {k}"))
}

/// Text with **markdown** → Telegram's formatted text.
pub fn formatted(text: &str) -> t::FormattedText {
    let (plain, ents) = format::md_entities(text);
    let entities = ents
        .into_iter()
        .map(|e| t::TextEntity {
            offset: e.offset as i32,
            length: e.length as i32,
            r#type: match e.kind.as_str() {
                "bold" => enums::TextEntityType::Bold,
                "italic" => enums::TextEntityType::Italic,
                "strike" => enums::TextEntityType::Strikethrough,
                "spoiler" => enums::TextEntityType::Spoiler,
                "code" => enums::TextEntityType::Code,
                "pre" => enums::TextEntityType::Pre,
                _ => enums::TextEntityType::TextUrl(t::TextEntityTypeTextUrl { url: e.url.unwrap_or_default() }),
            },
        })
        .collect();
    t::FormattedText { text: plain, entities }
}

fn caption(text: &str) -> Option<t::FormattedText> {
    (!text.trim().is_empty()).then(|| formatted(text))
}

fn local(path: &str) -> enums::InputFile {
    enums::InputFile::Local(t::InputFileLocal { path: path.to_string() })
}

fn by_id(id: i32) -> enums::InputFile {
    enums::InputFile::Id(t::InputFileId { id })
}

fn reply_to(a: &Value) -> Option<enums::InputMessageReplyTo> {
    arg_i64(a, "reply").ok().map(|m| {
        enums::InputMessageReplyTo::Message(t::InputMessageReplyToMessage { message_id: m, quote: None, checklist_task_id: 0 })
    })
}

fn send_options(a: &Value) -> Option<t::MessageSendOptions> {
    let silent = arg_bool(a, "silent");
    let date = arg_i64(a, "date").ok();
    (silent || date.is_some()).then(|| t::MessageSendOptions {
        disable_notification: silent,
        scheduling_state: date.map(|d| {
            enums::MessageSchedulingState::SendAtDate(t::MessageSchedulingStateSendAtDate { send_date: d as i32, repeat_period: 0 })
        }),
        ..Default::default()
    })
}

/// The kind of file by its name, for sending it as photo, video, music or file.
fn file_kind(path: &str) -> &'static str {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "webp" => "photo",
        "mp4" | "mov" | "m4v" | "webm" | "mkv" => "video",
        "gif" => "gif",
        "mp3" | "m4a" | "flac" | "wav" | "aac" => "audio",
        _ => "file",
    }
}

fn status_text(s: &enums::UserStatus) -> (bool, String) {
    match s {
        enums::UserStatus::Online(_) => (true, "online".into()),
        enums::UserStatus::Offline(o) => (false, format!("last seen {}", format::stamp(o.was_online as i64, "datum"))),
        enums::UserStatus::Recently(_) => (false, "last seen recently".into()),
        enums::UserStatus::LastWeek(_) => (false, "last seen within a week".into()),
        enums::UserStatus::LastMonth(_) => (false, "last seen within a month".into()),
        enums::UserStatus::Empty => (false, String::new()),
    }
}

fn role(s: &enums::ChatMemberStatus) -> &'static str {
    match s {
        enums::ChatMemberStatus::Creator(_) => "owner",
        enums::ChatMemberStatus::Administrator(_) => "admin",
        enums::ChatMemberStatus::Member(_) => "member",
        enums::ChatMemberStatus::Restricted(_) => "restricted",
        enums::ChatMemberStatus::Left => "left",
        enums::ChatMemberStatus::Banned(_) => "banned",
    }
}

fn privacy_setting(name: &str) -> R<enums::UserPrivacySetting> {
    Ok(match name {
        "status" => enums::UserPrivacySetting::ShowStatus,
        "photo" => enums::UserPrivacySetting::ShowProfilePhoto,
        "forwards" => enums::UserPrivacySetting::ShowLinkInForwardedMessages,
        "phone" => enums::UserPrivacySetting::ShowPhoneNumber,
        "bio" => enums::UserPrivacySetting::ShowBio,
        "birthdate" => enums::UserPrivacySetting::ShowBirthdate,
        "invites" => enums::UserPrivacySetting::AllowChatInvites,
        "calls" => enums::UserPrivacySetting::AllowCalls,
        "voice" => enums::UserPrivacySetting::AllowPrivateVoiceAndVideoNoteMessages,
        "find_by_phone" => enums::UserPrivacySetting::AllowFindingByPhoneNumber,
        _ => return Err(format!("unknown privacy setting {name}")),
    })
}

pub const PRIVACY: [&str; 10] = ["status", "photo", "phone", "forwards", "bio", "birthdate", "invites", "calls", "voice", "find_by_phone"];

impl Telegram {
    fn cl(&self) -> R<i32> {
        self.client().ok_or_else(|| "Telegram is not connected".to_string())
    }

    fn msgs(&self, raw: &[t::Message]) -> Vec<Message> {
        let mut v: Vec<Message> = raw.iter().map(|m| self.convert(m)).collect();
        fill_replies(&mut v);
        v
    }

    fn key_of(&self, chat_id: i64) -> String {
        self.key(chat_id)
    }

    /// A chat we may not know yet: ask TDLib, so it comes in the chat list.
    async fn ensure_chat(&self, chat_id: i64, id: i32) {
        if !self.st.lock().unwrap().chats.contains_key(&chat_id) {
            if let Ok(enums::Chat::Chat(c)) = f::get_chat(chat_id, id).await {
                let mut st = self.st.lock().unwrap();
                st.dirty.insert(c.id);
                st.chats.insert(c.id, c);
            }
        }
    }

    async fn user(&self, uid: i64, id: i32) -> Option<t::User> {
        if let Some(u) = self.st.lock().unwrap().users.get(&uid).cloned() {
            return Some(u);
        }
        match f::get_user(uid, id).await {
            Ok(enums::User::User(u)) => {
                self.st.lock().unwrap().users.insert(uid, u.clone());
                Some(u)
            }
            Err(_) => None,
        }
    }

    /// The local path of a file, downloading it first (small files: photos, avatars).
    async fn file_path(&self, file: &t::File, id: i32) -> Option<String> {
        if file.local.is_downloading_completed {
            return Some(file.local.path.clone());
        }
        match f::download_file(file.id, 16, 0, 0, true, id).await {
            Ok(enums::File::File(x)) if x.local.is_downloading_completed => Some(x.local.path),
            _ => None,
        }
    }

    /// For the video stream: makes sure bytes [offset, offset+len) are there.
    pub async fn ensure_range(&self, file_id: i32, offset: u64, len: u64) -> Option<(String, u64)> {
        let id = self.client()?;
        self.st.lock().unwrap().files.insert(file_id);
        let enums::File::File(file) = f::get_file(file_id, id).await.ok()?;
        let total = file.size.max(file.expected_size).max(0) as u64;
        if file.local.is_downloading_completed {
            return Some((file.local.path, total));
        }
        let have = |x: &t::File| {
            x.local.download_offset as u64 <= offset && (x.local.download_offset + x.local.downloaded_prefix_size) as u64 >= offset + len
        };
        let enums::File::File(x) = f::download_file(file_id, 32, offset as i64, len.max(1) as i64, true, id).await.ok()?;
        if x.local.is_downloading_completed || have(&x) || !x.local.path.is_empty() {
            return Some((x.local.path, total));
        }
        None
    }

    /// Finds a person or chat by @username, name or phone number: the chat id.
    pub async fn find(&self, q: &str) -> R<i64> {
        let id = self.cl()?;
        let q = q.trim();
        if let Some(u) = q.strip_prefix('@').or_else(|| q.strip_prefix("https://t.me/")).or_else(|| q.strip_prefix("t.me/")) {
            return match f::search_public_chat(u.trim_end_matches('/').to_string(), id).await {
                Ok(enums::Chat::Chat(c)) => {
                    let cid = c.id;
                    self.st.lock().unwrap().chats.insert(cid, c);
                    self.st.lock().unwrap().dirty.insert(cid);
                    Ok(cid)
                }
                Err(e) => Err(e.message),
            };
        }
        let lower = q.to_lowercase();
        {
            let st = self.st.lock().unwrap();
            let mut found: Vec<&t::Chat> = st.chats.values().filter(|c| c.title.to_lowercase() == lower).collect();
            if found.is_empty() {
                found = st.chats.values().filter(|c| c.title.to_lowercase().contains(&lower)).collect();
            }
            found.sort_by_key(|c| -(c.last_message.as_ref().map(|m| m.date).unwrap_or(0) as i64));
            if let Some(c) = found.first() {
                return Ok(c.id);
            }
        }
        if let Ok(enums::Users::Users(u)) = f::search_contacts(q.to_string(), 5, id).await {
            if let Some(uid) = u.user_ids.first() {
                if let Ok(enums::Chat::Chat(c)) = f::create_private_chat(*uid, false, id).await {
                    return Ok(c.id);
                }
            }
        }
        if let Ok(enums::Chats::Chats(c)) = f::search_chats_on_server(q.to_string(), 5, id).await {
            if let Some(cid) = c.chat_ids.first() {
                self.ensure_chat(*cid, id).await;
                return Ok(*cid);
            }
        }
        Err(crate::actions::nobody_found(q))
    }

    /// The group or channel `/join` means: @name or a t.me link, otherwise one of your own groups
    /// or channels with exactly that title, otherwise the first public one Telegram finds by
    /// name. Never a person, and never a title that merely contains the text.
    async fn find_group(&self, q: &str) -> R<i64> {
        let id = self.cl()?;
        let q = q.trim();
        let is_group = |c: &t::Chat| matches!(c.r#type, enums::ChatType::BasicGroup(_) | enums::ChatType::Supergroup(_));
        let name = q.strip_prefix('@').or_else(|| q.strip_prefix("https://t.me/")).or_else(|| q.strip_prefix("t.me/"));
        let chat = if let Some(name) = name {
            let enums::Chat::Chat(c) = f::search_public_chat(name.trim_end_matches('/').to_string(), id).await.map_err(err)?;
            let cid = c.id;
            self.st.lock().unwrap().chats.insert(cid, c);
            cid
        } else {
            let lower = q.to_lowercase();
            let own = {
                let st = self.st.lock().unwrap();
                let mut found: Vec<&t::Chat> =
                    st.chats.values().filter(|c| is_group(c) && !c.positions.is_empty() && c.title.to_lowercase() == lower).collect();
                found.sort_by_key(|c| -(c.last_message.as_ref().map(|m| m.date).unwrap_or(0) as i64));
                found.first().map(|c| c.id)
            };
            match own {
                Some(cid) => cid,
                None => {
                    let enums::Chats::Chats(r) = f::search_public_chats(q.to_string(), id).await.map_err(err)?;
                    let mut pick = None;
                    for cid in r.chat_ids {
                        self.ensure_chat(cid, id).await;
                        if self.st.lock().unwrap().chats.get(&cid).is_some_and(is_group) {
                            pick = Some(cid);
                            break;
                        }
                    }
                    pick.ok_or_else(|| tr!("No group or channel found with that name.").to_string())?
                }
            }
        };
        let ok = self.st.lock().unwrap().chats.get(&chat).is_some_and(is_group);
        if !ok {
            return Err(tr!("That is not a group or channel. /query opens a private conversation.").to_string());
        }
        self.st.lock().unwrap().dirty.insert(chat);
        Ok(chat)
    }

    async fn user_of_chat_or_arg(&self, chat: Option<i64>, a: &Value, id: i32) -> R<i64> {
        if let Ok(u) = arg_i64(a, "user") {
            return Ok(u);
        }
        if let Some(q) = a.get("query").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            let cid = self.find(q).await?;
            return self.private_user(cid).ok_or_else(|| tr!("That is not a person.").to_string());
        }
        let cid = chat.ok_or("no chat")?;
        let _ = id;
        self.private_user(cid).ok_or_else(|| tr!("That is not a person.").to_string())
    }

    /// The member of `chat` that `q` names: @username or the exact name, otherwise the one member
    /// whose name contains it. None when no member matches; an error when several do.
    async fn member_named(&self, chat: i64, q: &str, id: i32) -> R<Option<i64>> {
        let q = q.trim();
        let name = q.strip_prefix('@').unwrap_or(q).to_lowercase();
        if name.is_empty() {
            return Ok(None);
        }
        let list = self.members(chat, &name, id).await?;
        let list = list.as_array().cloned().unwrap_or_default();
        let field = |m: &Value, k: &str| m[k].as_str().unwrap_or("").to_lowercase();
        let exact: Vec<&Value> = list.iter().filter(|m| field(m, "username") == name || field(m, "name") == name).collect();
        let pick = if exact.len() == 1 { exact } else { list.iter().filter(|m| field(m, "name").contains(&name)).collect() };
        match pick.as_slice() {
            [] => Ok(None),
            [m] => Ok(m["user"].as_str().and_then(|u| u.parse().ok())),
            many => {
                let names: Vec<&str> = many.iter().filter_map(|m| m["name"].as_str()).take(8).collect();
                Err(json!({"text": tr!("Several members are called “{name}”: {list}. Type more of the name."), "vars": {"name": q, "list": names.join(", ")}})
                    .to_string())
            }
        }
    }

    fn private_user(&self, chat_id: i64) -> Option<i64> {
        let st = self.st.lock().unwrap();
        match &st.chats.get(&chat_id)?.r#type {
            enums::ChatType::Private(p) => Some(p.user_id),
            enums::ChatType::Secret(s) => Some(s.user_id),
            _ => None,
        }
    }

    async fn send_content(&self, chat: i64, topic: Option<Topic>, a: &Value, content: enums::InputMessageContent) -> R<Value> {
        let id = self.cl()?;
        match f::send_message(chat, topic.map(Topic::td), reply_to(a), send_options(a), content, id).await {
            Ok(enums::Message::Message(m)) => {
                sent_at(&mut self.st.lock().unwrap().friends, chat, m.date as i64);
                let mut msg = self.convert(&m);
                if let Some(tp) = topic {
                    msg.chat = format!("{}{}", self.key_of(chat), tp.suffix());
                }
                Ok(json!(msg))
            }
            Err(e) => Err(e.message),
        }
    }

    fn input_file(&self, path: &str, caption_text: &str, as_file: bool) -> enums::InputMessageContent {
        let cap = caption(caption_text);
        let kind = if as_file { "file" } else { file_kind(path) };
        match kind {
            "photo" => enums::InputMessageContent::InputMessagePhoto(t::InputMessagePhoto {
                photo: local(path),
                thumbnail: None,
                added_sticker_file_ids: vec![],
                width: 0,
                height: 0,
                caption: cap,
                show_caption_above_media: false,
                self_destruct_type: None,
                has_spoiler: false,
            }),
            "video" => enums::InputMessageContent::InputMessageVideo(t::InputMessageVideo {
                video: local(path),
                thumbnail: None,
                cover: None,
                start_timestamp: 0,
                added_sticker_file_ids: vec![],
                duration: 0,
                width: 0,
                height: 0,
                supports_streaming: true,
                caption: cap,
                show_caption_above_media: false,
                self_destruct_type: None,
                has_spoiler: false,
            }),
            "gif" => enums::InputMessageContent::InputMessageAnimation(t::InputMessageAnimation {
                animation: local(path),
                thumbnail: None,
                added_sticker_file_ids: vec![],
                duration: 0,
                width: 0,
                height: 0,
                caption: cap,
                show_caption_above_media: false,
                has_spoiler: false,
            }),
            "audio" => enums::InputMessageContent::InputMessageAudio(t::InputMessageAudio {
                audio: local(path),
                album_cover_thumbnail: None,
                duration: 0,
                title: String::new(),
                performer: String::new(),
                caption: cap,
            }),
            _ => enums::InputMessageContent::InputMessageDocument(t::InputMessageDocument {
                document: local(path),
                thumbnail: None,
                disable_content_type_detection: false,
                caption: cap,
            }),
        }
    }

    /// The interface's actions; `chat` is the chat of the tab (if any).
    pub async fn act(self: &Arc<Self>, op: &str, chat: Option<(i64, Option<Topic>)>, a: &Value) -> R<Value> {
        let id = self.cl()?;
        let cid = chat.map(|c| c.0);
        let topic = chat.and_then(|c| c.1);
        let need = || cid.ok_or_else(|| crate::actions::needs_chat(op));
        match op {
            // ------------------------------------------------ calls (calls/mod.rs)
            "call" | "call_accept" | "call_hangup" | "call_mute" => self.call_act(op, cid, a).await,
            // ------------------------------------------------ sending more than text
            "files" => {
                let chat = need()?;
                let paths: Vec<String> = a
                    .get("paths")
                    .and_then(Value::as_array)
                    .map(|l| l.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                if paths.is_empty() {
                    return Err("no files".into());
                }
                let cap = arg_str(a, "caption");
                let as_file = arg_bool(a, "as_file");
                let media: Vec<bool> = paths.iter().map(|p| matches!(file_kind(p), "photo" | "video")).collect();
                // 2–10 photos and videos together: one album
                if !as_file && paths.len() > 1 && paths.len() <= 10 && media.iter().all(|m| *m) {
                    let contents: Vec<_> = paths
                        .iter()
                        .enumerate()
                        .map(|(i, p)| self.input_file(p, if i == 0 { &cap } else { "" }, false))
                        .collect();
                    let r = f::send_message_album(chat, topic.map(Topic::td), reply_to(a), send_options(a), contents, id)
                        .await
                        .map_err(err)?;
                    let enums::Messages::Messages(ms) = r;
                    let list: Vec<t::Message> = ms.messages.into_iter().flatten().collect();
                    return Ok(json!(self.msgs(&list)));
                }
                let mut sent = Vec::new();
                for (i, p) in paths.iter().enumerate() {
                    let content = self.input_file(p, if i == 0 { &cap } else { "" }, as_file);
                    sent.push(self.send_content(chat, topic, a, content).await?);
                }
                Ok(json!(sent))
            }
            "voice" => {
                let chat = need()?;
                let path = arg_str(a, "path");
                let (file, duration) = if path.ends_with(".ogg") || path.ends_with(".oga") {
                    (path.clone(), arg_i64(a, "duration").unwrap_or(0) as i32)
                } else {
                    let ogg = std::path::Path::new(&path).with_extension("ogg");
                    let secs = media::webm_to_ogg(std::path::Path::new(&path), &ogg)?;
                    (ogg.to_string_lossy().to_string(), secs.round().max(1.0) as i32)
                };
                let wave: Vec<u8> = a
                    .get("waveform")
                    .and_then(Value::as_array)
                    .map(|l| l.iter().filter_map(|v| v.as_u64().map(|x| x.min(31) as u8)).collect())
                    .unwrap_or_default();
                let content = enums::InputMessageContent::InputMessageVoiceNote(t::InputMessageVoiceNote {
                    voice_note: local(&file),
                    duration,
                    waveform: base64::engine::general_purpose::STANDARD.encode(media::pack_waveform(&wave)),
                    caption: None,
                    self_destruct_type: None,
                });
                self.send_content(chat, topic, a, content).await
            }
            "sticker" => {
                let chat = need()?;
                let content = enums::InputMessageContent::InputMessageSticker(t::InputMessageSticker {
                    sticker: by_id(arg_file(a)?),
                    thumbnail: None,
                    width: arg_i64(a, "width").unwrap_or(0) as i32,
                    height: arg_i64(a, "height").unwrap_or(0) as i32,
                    emoji: arg_str(a, "emoji"),
                });
                self.send_content(chat, topic, a, content).await
            }
            "gif" => {
                let chat = need()?;
                let content = enums::InputMessageContent::InputMessageAnimation(t::InputMessageAnimation {
                    animation: by_id(arg_file(a)?),
                    thumbnail: None,
                    added_sticker_file_ids: vec![],
                    duration: arg_i64(a, "duration").unwrap_or(0) as i32,
                    width: arg_i64(a, "width").unwrap_or(0) as i32,
                    height: arg_i64(a, "height").unwrap_or(0) as i32,
                    caption: None,
                    show_caption_above_media: false,
                    has_spoiler: false,
                });
                self.send_content(chat, topic, a, content).await
            }
            "location" => {
                let chat = need()?;
                let lat = a.get("lat").and_then(Value::as_f64).ok_or("lat")?;
                let lon = a.get("lon").and_then(Value::as_f64).ok_or("lon")?;
                let content = enums::InputMessageContent::InputMessageLocation(t::InputMessageLocation {
                    location: t::Location { latitude: lat, longitude: lon, horizontal_accuracy: 0.0 },
                    live_period: 0,
                    heading: 0,
                    proximity_alert_radius: 0,
                });
                self.send_content(chat, topic, a, content).await
            }
            "contact" => {
                let chat = need()?;
                let content = enums::InputMessageContent::InputMessageContact(t::InputMessageContact {
                    contact: t::Contact {
                        phone_number: arg_str(a, "phone"),
                        first_name: arg_str(a, "first"),
                        last_name: arg_str(a, "last"),
                        vcard: String::new(),
                        user_id: arg_i64(a, "user").unwrap_or(0),
                    },
                });
                self.send_content(chat, topic, a, content).await
            }
            "poll" => {
                let chat = need()?;
                let options: Vec<t::FormattedText> = a
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|l| l.iter().filter_map(|v| v.as_str()).map(|s| t::FormattedText { text: s.into(), entities: vec![] }).collect())
                    .unwrap_or_default();
                let correct = arg_i64(a, "correct").ok();
                let r#type = match correct {
                    Some(c) => enums::PollType::Quiz(t::PollTypeQuiz { correct_option_id: c as i32, explanation: t::FormattedText::default() }),
                    None => enums::PollType::Regular(t::PollTypeRegular { allow_multiple_answers: arg_bool(a, "multiple") }),
                };
                let content = enums::InputMessageContent::InputMessagePoll(t::InputMessagePoll {
                    question: t::FormattedText { text: arg_str(a, "question"), entities: vec![] },
                    options,
                    is_anonymous: a.get("anonymous").and_then(Value::as_bool).unwrap_or(true),
                    r#type,
                });
                self.send_content(chat, topic, a, content).await
            }
            "vote" => {
                let opts: Vec<i32> = ids(a, "options")?.into_iter().map(|x| x as i32).collect();
                f::set_poll_answer(need()?, arg_i64(a, "id")?, opts, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "stop_poll" => {
                f::stop_poll(need()?, arg_i64(a, "id")?, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "button" => {
                let payload = enums::CallbackQueryPayload::Data(t::CallbackQueryPayloadData { data: arg_str(a, "data") });
                let enums::CallbackQueryAnswer::CallbackQueryAnswer(r) =
                    f::get_callback_query_answer(need()?, arg_i64(a, "id")?, payload, id).await.map_err(err)?;
                Ok(json!({"text": r.text, "alert": r.show_alert, "url": r.url}))
            }
            "forward" => {
                let (to, to_topic) = parse_key_id(&arg_str(a, "to"))?;
                let r = f::forward_messages(to, to_topic.map(Topic::td), need()?, ids(a, "ids")?, None, false, false, id)
                    .await
                    .map_err(err)?;
                let enums::Messages::Messages(ms) = r;
                Ok(json!(ms.total_count))
            }
            "link" => {
                let enums::MessageLink::MessageLink(l) =
                    f::get_message_link(need()?, arg_i64(a, "id")?, 0, false, topic.is_some(), id).await.map_err(err)?;
                Ok(json!(l.link))
            }

            // ------------------------------------------------ scheduled messages
            "schedule" => {
                let content = enums::InputMessageContent::InputMessageText(t::InputMessageText {
                    text: formatted(&arg_str(a, "text")),
                    link_preview_options: None,
                    clear_draft: false,
                });
                self.send_content(need()?, topic, a, content).await
            }
            "scheduled" => {
                let enums::Messages::Messages(ms) = f::get_chat_scheduled_messages(need()?, id).await.map_err(err)?;
                let list: Vec<t::Message> = ms.messages.into_iter().flatten().collect();
                Ok(json!(self.msgs(&list)))
            }
            "send_now" => {
                f::edit_message_scheduling_state(need()?, arg_i64(a, "id")?, None, id).await.map_err(err)?;
                Ok(Value::Null)
            }

            // ------------------------------------------------ reading
            "around" => {
                let chat = need()?;
                let mid = arg_i64(a, "id")?;
                let r = match topic {
                    None => f::get_chat_history(chat, mid, -25, 50, false, id).await,
                    Some(Topic::Forum(ft)) => f::get_forum_topic_history(chat, ft, mid, -25, 50, id).await,
                    Some(Topic::Thread(th)) => f::get_message_thread_history(chat, th, mid, -25, 50, id).await,
                }
                .map_err(err)?;
                let enums::Messages::Messages(ms) = r;
                let mut list: Vec<t::Message> = ms.messages.into_iter().flatten().collect();
                list.reverse();
                let mut msgs = self.msgs(&list);
                if let Some(tp) = topic {
                    for m in &mut msgs {
                        m.chat = format!("{}{}", self.key_of(chat), tp.suffix());
                    }
                }
                Ok(json!({"messages": msgs, "more": true}))
            }
            "search" => {
                let q = arg_str(a, "query");
                let limit = 50;
                if let Some(chat) = cid {
                    let from = arg_i64(a, "next").unwrap_or(0);
                    let enums::FoundChatMessages::FoundChatMessages(r) =
                        f::search_chat_messages(chat, topic.map(Topic::td), q, None, from, 0, limit, None, id)
                            .await
                            .map_err(err)?;
                    let next = (r.next_from_message_id != 0).then(|| r.next_from_message_id.to_string());
                    Ok(json!({"messages": self.msgs(&r.messages), "next": next, "total": r.total_count}))
                } else {
                    let offset = arg_str(a, "next");
                    let enums::FoundMessages::FoundMessages(r) =
                        f::search_messages(None, q, offset, limit, None, None, 0, 0, id).await.map_err(err)?;
                    for m in &r.messages {
                        self.ensure_chat(m.chat_id, id).await;
                    }
                    let next = (!r.next_offset.is_empty()).then_some(r.next_offset);
                    Ok(json!({"messages": self.msgs(&r.messages), "next": next, "total": r.total_count}))
                }
            }
            "shared" => {
                let chat = need()?;
                let filter = match arg_str(a, "kind").as_str() {
                    "files" => enums::SearchMessagesFilter::Document,
                    "links" => enums::SearchMessagesFilter::Url,
                    "music" => enums::SearchMessagesFilter::Audio,
                    "voice" => enums::SearchMessagesFilter::VoiceAndVideoNote,
                    "gifs" => enums::SearchMessagesFilter::Animation,
                    _ => enums::SearchMessagesFilter::PhotoAndVideo,
                };
                let from = arg_i64(a, "next").unwrap_or(0);
                let enums::FoundChatMessages::FoundChatMessages(r) =
                    f::search_chat_messages(chat, None, String::new(), None, from, 0, 60, Some(filter), id)
                        .await
                        .map_err(err)?;
                // the same file the message shows (photo) or its sharp thumbnail (video): a
                // smaller size of the photo would never replace the blurry preview
                for m in &r.messages {
                    self.download_media(id, m);
                }
                let next = (r.next_from_message_id != 0).then(|| r.next_from_message_id.to_string());
                Ok(json!({"messages": self.msgs(&r.messages), "next": next, "total": r.total_count}))
            }
            "info" => self.info(need()?, id).await,
            "members" => self.members(need()?, &arg_str(a, "query"), id).await,
            "draft" => {
                let text = arg_str(a, "text");
                let draft = (!text.is_empty()).then(|| t::DraftMessage {
                    reply_to: None,
                    date: now() as i32,
                    input_message_text: enums::InputMessageContent::InputMessageText(t::InputMessageText {
                        text: t::FormattedText { text, entities: vec![] },
                        link_preview_options: None,
                        clear_draft: false,
                    }),
                    effect_id: 0,
                    suggested_post_info: None,
                });
                f::set_chat_draft_message(need()?, topic.map(Topic::td), draft, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "archive" => {
                let list = if arg_bool(a, "on") { ChatList::Archive } else { ChatList::Main };
                f::add_chat_to_list(need()?, list, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "read_mentions" => {
                f::read_all_chat_mentions(need()?, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "topics" => {
                let enums::ForumTopics::ForumTopics(r) = f::get_forum_topics(need()?, String::new(), 0, 0, 0, 100, id).await.map_err(err)?;
                let chat = need()?;
                let list: Vec<Value> = r
                    .topics
                    .iter()
                    .map(|tp| {
                        json!({
                            "key": format!("{}~f{}", self.key_of(chat), tp.info.forum_topic_id),
                            "name": tp.info.name,
                            "unread": tp.unread_count,
                            "closed": tp.info.is_closed,
                            "pinned": tp.is_pinned,
                            "last": tp.last_message.as_ref().map(|m| self.convert(m).snippet(60)),
                        })
                    })
                    .collect();
                Ok(json!(list))
            }
            "comments" => {
                let enums::MessageThreadInfo::MessageThreadInfo(r) =
                    f::get_message_thread(need()?, arg_i64(a, "id")?, id).await.map_err(err)?;
                self.ensure_chat(r.chat_id, id).await;
                Ok(json!(format!("{}~t{}", self.key_of(r.chat_id), r.message_thread_id)))
            }
            // a group that no longer exists (or that you were removed from) can't be left:
            // then it only goes out of the list
            "leave" => {
                let chat = need()?;
                if f::leave_chat(chat, id).await.is_err() {
                    f::delete_chat_history(chat, true, false, id).await.map_err(err)?;
                    self.drop_chat(chat).await;
                }
                Ok(Value::Null)
            }
            "delete_chat" => {
                let chat = need()?;
                let private = self.private_user(chat).is_some();
                if private {
                    f::delete_chat_history(chat, true, true, id).await.map_err(err)?;
                } else if f::delete_chat(chat, id).await.is_err() && f::leave_chat(chat, id).await.is_err() {
                    f::delete_chat_history(chat, true, false, id).await.map_err(err)?;
                    self.drop_chat(chat).await;
                }
                Ok(Value::Null)
            }

            // ------------------------------------------------ groups and channels
            "new_group" => {
                let title = arg_str(a, "title");
                let users = ids(a, "users").unwrap_or_default();
                let chat = if arg_bool(a, "channel") || users.is_empty() {
                    let enums::Chat::Chat(c) = f::create_new_supergroup_chat(title, false, arg_bool(a, "channel"), arg_str(a, "description"), None, 0, false, id)
                        .await
                        .map_err(err)?;
                    if !users.is_empty() {
                        let _ = f::add_chat_members(c.id, users, id).await;
                    }
                    c.id
                } else {
                    let enums::CreatedBasicGroupChat::CreatedBasicGroupChat(c) =
                        f::create_new_basic_group_chat(users, title, 0, id).await.map_err(err)?;
                    c.chat_id
                };
                self.ensure_chat(chat, id).await;
                Ok(json!(self.key_of(chat)))
            }
            "invite" => {
                let mut users = ids(a, "users").unwrap_or_default();
                if let Some(names) = a.get("names").and_then(Value::as_array) {
                    for n in names.iter().filter_map(Value::as_str) {
                        let c = self.find(n).await?;
                        users.push(self.private_user(c).ok_or_else(|| format!("{n} is not a person"))?);
                    }
                }
                let enums::FailedToAddMembers::FailedToAddMembers(r) = f::add_chat_members(need()?, users, id).await.map_err(err)?;
                Ok(json!(r.failed_to_add_members.len()))
            }
            "kick" | "ban" | "unban" | "op" | "deop" => {
                let chat = need()?;
                // a name means a member of this group, not whoever has that name somewhere on
                // Telegram; only /unban looks further, as banned people are no longer members
                let q = arg_str(a, "query");
                let uid = match self.member_named(chat, &q, id).await? {
                    Some(uid) => uid,
                    None if op != "unban" && !q.trim().is_empty() => {
                        return Err(json!({"text": tr!("“{name}” is not a member of this group."), "vars": {"name": q.trim()}}).to_string());
                    }
                    None => self.user_of_chat_or_arg(None, a, id).await?,
                };
                let who = enums::MessageSender::User(t::MessageSenderUser { user_id: uid });
                let status = match op {
                    "kick" => {
                        f::set_chat_member_status(chat, who.clone(), enums::ChatMemberStatus::Banned(t::ChatMemberStatusBanned { banned_until_date: 0 }), id)
                            .await
                            .map_err(err)?;
                        enums::ChatMemberStatus::Left
                    }
                    "ban" => enums::ChatMemberStatus::Banned(t::ChatMemberStatusBanned { banned_until_date: 0 }),
                    "unban" | "deop" => enums::ChatMemberStatus::Member(t::ChatMemberStatusMember { member_until_date: 0 }),
                    _ => enums::ChatMemberStatus::Administrator(t::ChatMemberStatusAdministrator {
                        custom_title: String::new(),
                        can_be_edited: true,
                        rights: t::ChatAdministratorRights {
                            can_manage_chat: true,
                            can_change_info: true,
                            can_post_messages: true,
                            can_edit_messages: true,
                            can_delete_messages: true,
                            can_invite_users: true,
                            can_restrict_members: true,
                            can_pin_messages: true,
                            can_manage_topics: true,
                            can_promote_members: false,
                            can_manage_video_chats: true,
                            can_post_stories: false,
                            can_edit_stories: false,
                            can_delete_stories: false,
                            can_manage_direct_messages: false,
                            is_anonymous: false,
                        },
                    }),
                };
                // unban: back to "left", so they can join again but aren't added
                let status = if op == "unban" { enums::ChatMemberStatus::Left } else { status };
                f::set_chat_member_status(chat, who, status, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "title" => {
                f::set_chat_title(need()?, arg_str(a, "text"), id).await.map_err(err)?;
                Ok(Value::Null)
            }
            // /autodelete: messages disappear this many seconds after they are sent (0: off)
            "autodelete" => {
                let secs = a.get("seconds").and_then(Value::as_i64).unwrap_or(0).clamp(0, i32::MAX as i64) as i32;
                // Telegram takes whole days, up to a year (only secret chats take less)
                if secs != 0 && (secs % 86400 != 0 || secs > 365 * 86400) {
                    return Err(tr!("Telegram deletes messages after whole days: from 1d to 365d.").to_string());
                }
                f::set_chat_message_auto_delete_time(need()?, secs, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "topic" => {
                f::set_chat_description(need()?, arg_str(a, "text"), id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "invite_link" => {
                let enums::ChatInviteLink::ChatInviteLink(l) =
                    f::create_chat_invite_link(need()?, String::new(), 0, 0, false, id).await.map_err(err)?;
                Ok(json!(l.invite_link))
            }

            // ------------------------------------------------ finding people and chats
            "find" => Ok(json!(self.key_of(self.find(&arg_str(a, "query")).await?))),
            // /secret: a new secret chat (end-to-end encrypted, on this device only) with the
            // person of a private chat; answers its chat key
            "secret_chat" => {
                let chat = need()?;
                let user = self.private_user(chat).ok_or_else(|| tr!("A secret chat is with one person: open a private chat first, or name someone.").to_string())?;
                let enums::Chat::Chat(c) = f::create_new_secret_chat(user, id).await.map_err(err)?;
                let cid = c.id;
                self.st.lock().unwrap().chats.insert(cid, c);
                self.st.lock().unwrap().dirty.insert(cid);
                Ok(json!(self.key_of(cid)))
            }
            "open_user" => {
                let enums::Chat::Chat(c) = f::create_private_chat(arg_i64(a, "user")?, false, id).await.map_err(err)?;
                let cid = c.id;
                self.st.lock().unwrap().chats.insert(cid, c);
                self.st.lock().unwrap().dirty.insert(cid);
                Ok(json!(self.key_of(cid)))
            }
            // public groups and channels by name, for Join a group or channel (same answer as
            // IRC's and Matrix's "directory"); Telegram wants a few letters before it searches
            "directory" => {
                let q = arg_str(a, "query");
                let q = q.trim().trim_start_matches('@');
                if q.chars().count() < 2 {
                    return Ok(json!({"rooms": [], "total": null}));
                }
                let enums::Chats::Chats(r) = f::search_public_chats(q.to_string(), id).await.map_err(err)?;
                for cid in &r.chat_ids {
                    self.ensure_chat(*cid, id).await;
                }
                let st = self.st.lock().unwrap();
                let rooms: Vec<Value> = r
                    .chat_ids
                    .iter()
                    .filter_map(|cid| {
                        let c = st.chats.get(cid)?;
                        // only supergroups and channels are public; people and bots are not for joining
                        let enums::ChatType::Supergroup(x) = &c.r#type else { return None };
                        let sg = st.supergroups.get(&x.supergroup_id);
                        let name = sg.and_then(|s| s.usernames.as_ref()).and_then(|u| u.active_usernames.first().cloned())?;
                        Some(json!({
                            "id": format!("@{name}"),
                            "name": c.title,
                            "topic": "",
                            "members": sg.map(|s| s.member_count).filter(|n| *n > 0),
                            "joined": !c.positions.is_empty(),
                            "key": self.key_of(*cid),
                        }))
                    })
                    .collect();
                let total = rooms.len();
                Ok(json!({"rooms": rooms, "total": total}))
            }
            "join_check" => {
                let target = arg_str(a, "target");
                if target.contains("/+") || target.contains("joinchat/") {
                    let enums::ChatInviteLinkInfo::ChatInviteLinkInfo(i) = f::check_chat_invite_link(target, id).await.map_err(err)?;
                    return Ok(json!({"title": i.title, "members": i.member_count, "description": i.description,
                        "member": i.chat_id != 0 && self.st.lock().unwrap().chats.get(&i.chat_id).is_some_and(|c| !c.positions.is_empty()),
                        "key": (i.chat_id != 0).then(|| self.key_of(i.chat_id))}));
                }
                let chat = self.find_group(&target).await?;
                let (title, member) = {
                    let st = self.st.lock().unwrap();
                    let c = st.chats.get(&chat);
                    let member = c.map(|c| !c.positions.is_empty()).unwrap_or(false);
                    (c.map(|c| c.title.clone()).unwrap_or_default(), member)
                };
                let info = self.info(chat, id).await.unwrap_or(Value::Null);
                Ok(json!({"title": title, "members": info["members"], "description": info["description"], "member": member, "key": self.key_of(chat)}))
            }
            "join" => {
                let target = arg_str(a, "target");
                let chat = if target.contains("/+") || target.contains("joinchat/") {
                    let enums::Chat::Chat(c) = f::join_chat_by_invite_link(target, id).await.map_err(err)?;
                    c.id
                } else {
                    let c = self.find_group(&target).await?;
                    f::join_chat(c, id).await.map_err(err)?;
                    c
                };
                self.ensure_chat(chat, id).await;
                Ok(json!(self.key_of(chat)))
            }
            "add_contact" => {
                let c = t::ImportedContact {
                    phone_number: arg_str(a, "phone"),
                    first_name: arg_str(a, "first"),
                    last_name: arg_str(a, "last"),
                    note: t::FormattedText::default(),
                };
                let enums::ImportedContacts::ImportedContacts(r) = f::import_contacts(vec![c], id).await.map_err(err)?;
                let uid = *r.user_ids.first().filter(|u| **u != 0).ok_or(tr!("That number isn't on Telegram."))?;
                let enums::Chat::Chat(c) = f::create_private_chat(uid, false, id).await.map_err(err)?;
                let cid = c.id;
                self.st.lock().unwrap().chats.insert(cid, c);
                self.st.lock().unwrap().dirty.insert(cid);
                Ok(json!(self.key_of(cid)))
            }
            // who reacted with this emoji (names), for the tooltip on a reaction
            "reactors" => {
                let emoji = arg_str(a, "emoji").replace('\u{FE0F}', "");
                let kind = enums::ReactionType::Emoji(t::ReactionTypeEmoji { emoji });
                let enums::AddedReactions::AddedReactions(r) =
                    f::get_message_added_reactions(need()?, arg_i64(a, "id")?, Some(kind), String::new(), 50, id).await.map_err(err)?;
                let st = self.st.lock().unwrap();
                let names: Vec<String> = r.reactions.iter().map(|x| sender_title(&st, &x.sender_id)).collect();
                Ok(json!({"names": names, "total": r.total_count}))
            }
            "whois" => {
                let uid = self.user_of_chat_or_arg(cid, a, id).await?;
                self.whois(uid, id).await
            }
            "contacts" => {
                let enums::Users::Users(r) = f::get_contacts(id).await.map_err(err)?;
                let mut out = Vec::new();
                for uid in r.user_ids {
                    if let Some(u) = self.user(uid, id).await {
                        out.push(json!({"user": uid.to_string(), "name": user_title(&u), "first": u.first_name, "last": u.last_name,
                            "phone": (!u.phone_number.is_empty()).then(|| format!("+{}", u.phone_number))}));
                    }
                }
                Ok(json!(out))
            }

            // ------------------------------------------------ your account
            "me_full" => {
                let me = self.st.lock().unwrap().me.clone().ok_or("not logged in")?;
                let enums::UserFullInfo::UserFullInfo(full) = f::get_user_full_info(me.id, id).await.map_err(err)?;
                let photo = match me.profile_photo.as_ref() {
                    Some(p) => self.file_path(&p.small, id).await,
                    None => None,
                };
                Ok(json!({"first": me.first_name, "last": me.last_name,
                    "username": me.usernames.as_ref().and_then(|u| u.active_usernames.first().cloned()).unwrap_or_default(),
                    "bio": full.bio.map(|b| b.text).unwrap_or_default(), "phone": format!("+{}", me.phone_number), "photo": photo}))
            }
            "set_name" => {
                f::set_name(arg_str(a, "first"), arg_str(a, "last"), id).await.map_err(err)?;
                self.refresh_me(id).await;
                Ok(Value::Null)
            }
            "set_username" => {
                f::set_username(arg_str(a, "username").trim_start_matches('@').to_string(), id).await.map_err(err)?;
                self.refresh_me(id).await;
                Ok(Value::Null)
            }
            "set_bio" => {
                f::set_bio(arg_str(a, "bio"), id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "set_photo" => {
                let photo = enums::InputChatPhoto::Static(t::InputChatPhotoStatic { photo: local(&arg_str(a, "path")) });
                f::set_profile_photo(photo, true, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "privacy" => {
                let mut out = serde_json::Map::new();
                for name in PRIVACY {
                    let enums::UserPrivacySettingRules::UserPrivacySettingRules(r) =
                        f::get_user_privacy_setting_rules(privacy_setting(name)?, id).await.map_err(err)?;
                    let level = r
                        .rules
                        .iter()
                        .find_map(|x| match x {
                            enums::UserPrivacySettingRule::AllowAll => Some("everybody"),
                            enums::UserPrivacySettingRule::AllowContacts => Some("contacts"),
                            enums::UserPrivacySettingRule::RestrictAll => Some("nobody"),
                            _ => None,
                        })
                        .unwrap_or("nobody");
                    let exceptions = r.rules.iter().filter(|x| !matches!(x, enums::UserPrivacySettingRule::AllowAll | enums::UserPrivacySettingRule::AllowContacts | enums::UserPrivacySettingRule::RestrictAll)).count();
                    out.insert(name.into(), json!({"level": level, "exceptions": exceptions}));
                }
                Ok(Value::Object(out))
            }
            "privacy_set" => {
                let setting = privacy_setting(&arg_str(a, "setting"))?;
                let enums::UserPrivacySettingRules::UserPrivacySettingRules(old) =
                    f::get_user_privacy_setting_rules(setting.clone(), id).await.map_err(err)?;
                // keep the exceptions you set in the Telegram app; replace only the base rule
                let mut rules: Vec<enums::UserPrivacySettingRule> = old
                    .rules
                    .into_iter()
                    .filter(|x| !matches!(x, enums::UserPrivacySettingRule::AllowAll | enums::UserPrivacySettingRule::AllowContacts | enums::UserPrivacySettingRule::RestrictAll))
                    .collect();
                rules.push(match arg_str(a, "level").as_str() {
                    "everybody" => enums::UserPrivacySettingRule::AllowAll,
                    "contacts" => enums::UserPrivacySettingRule::AllowContacts,
                    _ => enums::UserPrivacySettingRule::RestrictAll,
                });
                f::set_user_privacy_setting_rules(setting, t::UserPrivacySettingRules { rules }, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "sessions" => {
                let enums::Sessions::Sessions(r) = f::get_active_sessions(id).await.map_err(err)?;
                let list: Vec<Value> = r
                    .sessions
                    .iter()
                    .map(|s| {
                        json!({"id": s.id.to_string(), "current": s.is_current, "app": format!("{} {}", s.application_name, s.application_version),
                            "device": format!("{} · {} {}", s.device_model, s.platform, s.system_version), "location": s.location,
                            "ip": s.ip_address, "active": s.last_active_date, "since": s.log_in_date})
                    })
                    .collect();
                Ok(json!(list))
            }
            "terminate" => {
                f::terminate_session(arg_i64(a, "id")?, id).await.map_err(err)?;
                Ok(Value::Null)
            }
            "blocked" => {
                let enums::MessageSenders::MessageSenders(r) =
                    f::get_blocked_message_senders(enums::BlockList::Main, 0, 100, id).await.map_err(err)?;
                let mut out = Vec::new();
                for s in r.senders {
                    if let MessageSender::User(u) = s {
                        let name = self.user(u.user_id, id).await.map(|x| user_title(&x)).unwrap_or_else(|| u.user_id.to_string());
                        out.push(json!({"user": u.user_id.to_string(), "name": name}));
                    }
                }
                Ok(json!(out))
            }
            "block" => {
                let uid = self.user_of_chat_or_arg(cid, a, id).await?;
                let list = arg_bool(a, "on").then_some(enums::BlockList::Main);
                f::set_message_sender_block_list(enums::MessageSender::User(t::MessageSenderUser { user_id: uid }), list, id)
                    .await
                    .map_err(err)?;
                Ok(Value::Null)
            }

            // ------------------------------------------------ stickers, GIFs, stories
            "sticker_sets" => {
                let enums::StickerSets::StickerSets(r) = f::get_installed_sticker_sets(enums::StickerType::Regular, id).await.map_err(err)?;
                let mut out = Vec::new();
                for s in r.sets {
                    let cover = s.covers.first().cloned();
                    let thumb = match &cover {
                        Some(c) => self.file_path(c.thumbnail.as_ref().map(|t| &t.file).unwrap_or(&c.sticker), id).await,
                        None => None,
                    };
                    out.push(json!({"id": s.id.to_string(), "title": s.title, "thumb": thumb}));
                }
                Ok(json!(out))
            }
            "sticker_set" => {
                let enums::StickerSet::StickerSet(s) = f::get_sticker_set(arg_i64(a, "id")?, id).await.map_err(err)?;
                let mut out = Vec::new();
                for st in s.stickers {
                    let animated = !matches!(st.format, enums::StickerFormat::Webp);
                    let shown = if animated { st.thumbnail.as_ref().map(|t| t.file.clone()) } else { Some(st.sticker.clone()) };
                    let path = match &shown {
                        Some(file) => self.file_path(file, id).await,
                        None => None,
                    };
                    out.push(json!({"file": st.sticker.id, "emoji": st.emoji, "width": st.width, "height": st.height, "path": path}));
                }
                Ok(json!(out))
            }
            "gifs" => {
                let enums::Animations::Animations(r) = f::get_saved_animations(id).await.map_err(err)?;
                let mut out = Vec::new();
                for g in r.animations.iter().take(60) {
                    let thumb = match &g.thumbnail {
                        Some(t) => self.file_path(&t.file, id).await,
                        None => None,
                    };
                    out.push(json!({"file": g.animation.id, "width": g.width, "height": g.height, "duration": g.duration,
                        "thumb": thumb, "preview": g.minithumbnail.as_ref().map(mini_url)}));
                }
                Ok(json!(out))
            }
            "stories" => {
                let _ = f::load_active_stories(enums::StoryList::Main, id).await;
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                let list: Vec<(i64, i32, Vec<t::StoryInfo>)> =
                    self.st.lock().unwrap().stories.iter().map(|(c, (r, l))| (*c, *r, l.clone())).collect();
                let mut out = Vec::new();
                for (chat, read, stories) in list {
                    self.ensure_chat(chat, id).await;
                    let (title, photo) = {
                        let st = self.st.lock().unwrap();
                        let c = st.chats.get(&chat);
                        let photo = c
                            .and_then(|c| c.photo.as_ref())
                            .and_then(|p| p.small.local.is_downloading_completed.then(|| p.small.local.path.clone()));
                        (c.map(|c| c.title.clone()).unwrap_or_default(), photo)
                    };
                    out.push(json!({"chat": self.key_of(chat), "title": title, "photo": photo,
                        "unseen": stories.iter().any(|s| s.story_id > read),
                        "stories": stories.iter().map(|s| json!({"id": s.story_id, "date": s.date})).collect::<Vec<_>>()}));
                }
                Ok(json!(out))
            }
            "story" => {
                let chat = need()?;
                let sid = arg_i64(a, "id")? as i32;
                let enums::Story::Story(s) = f::get_story(chat, sid, false, id).await.map_err(err)?;
                let _ = f::open_story(chat, sid, id).await;
                let caption = s.caption.text.clone();
                let media = match &s.content {
                    enums::StoryContent::Photo(p) => {
                        let best = p.photo.sizes.iter().max_by_key(|x| x.width).cloned();
                        let path = match &best {
                            Some(b) => self.file_path(&b.photo, id).await,
                            None => None,
                        };
                        json!({"kind": "photo", "path": path, "width": best.as_ref().map(|b| b.width), "height": best.as_ref().map(|b| b.height)})
                    }
                    enums::StoryContent::Video(v) => {
                        let file = v.video.video.id;
                        self.stream_mime(file, "video/mp4");
                        json!({"kind": "video", "file": self.file_ref(file), "width": v.video.width, "height": v.video.height, "duration": v.video.duration})
                    }
                    _ => json!({"kind": "unsupported"}),
                };
                Ok(json!({"id": sid, "date": s.date, "caption": caption, "media": media}))
            }
            "file" => {
                let fid = arg_file(a)?;
                let enums::File::File(x) = f::get_file(fid, id).await.map_err(err)?;
                Ok(json!({"path": x.local.is_downloading_completed.then_some(x.local.path), "size": x.size.max(x.expected_size),
                    "done": x.local.downloaded_size}))
            }
            "stream" => {
                let fid = arg_file(a)?;
                self.stream_mime(fid, &arg_str(a, "mime"));
                Ok(Value::Null)
            }
            "cancel_download" => {
                let _ = f::cancel_download_file(arg_file(a)?, false, id).await;
                Ok(Value::Null)
            }
            _ => Err(crate::actions::not_possible("Telegram", op)),
        }
    }

    fn stream_mime(&self, file: i32, mime: &str) {
        // MultiZilla's video stream (media.rs) serves the file with this type
        let mime = if mime.is_empty() { "video/mp4" } else { mime };
        self.app.send(json!({"event": "stream_mime", "file": self.file_ref(file), "mime": mime}));
    }

    async fn refresh_me(&self, id: i32) {
        if let Ok(enums::User::User(me)) = f::get_me(id).await {
            self.st.lock().unwrap().me = Some(me.clone());
            self.emit("me", json!({"net": self.net, "identity": identity(&me)}));
        }
    }

    /// The facts in the header: members, online, admins, link, description; for a person:
    /// bio, phone, username, last seen.
    async fn info(&self, chat: i64, id: i32) -> R<Value> {
        let c = self.st.lock().unwrap().chats.get(&chat).cloned().ok_or("unknown chat")?;
        let pinned = match f::get_chat_pinned_message(chat, id).await {
            Ok(enums::Message::Message(m)) => Some(self.convert(&m)),
            Err(_) => None,
        };
        let mut v = match &c.r#type {
            enums::ChatType::Private(p) => self.whois(p.user_id, id).await?,
            enums::ChatType::Secret(s) => self.whois(s.user_id, id).await?,
            enums::ChatType::BasicGroup(g) => {
                let enums::BasicGroupFullInfo::BasicGroupFullInfo(i) = f::get_basic_group_full_info(g.basic_group_id, id).await.map_err(err)?;
                let online = {
                    let st = self.st.lock().unwrap();
                    i.members
                        .iter()
                        .filter(|m| match &m.member_id {
                            MessageSender::User(u) => st.users.get(&u.user_id).map(|x| matches!(x.status, enums::UserStatus::Online(_))).unwrap_or(false),
                            _ => false,
                        })
                        .count()
                };
                let admins = i.members.iter().filter(|m| matches!(m.status, enums::ChatMemberStatus::Creator(_) | enums::ChatMemberStatus::Administrator(_))).count();
                let me_role = self.my_role(chat, id).await;
                json!({"members": i.members.len(), "online": online, "admins": admins, "description": i.description,
                    "link": i.invite_link.map(|l| l.invite_link), "role": me_role})
            }
            enums::ChatType::Supergroup(g) => {
                let enums::SupergroupFullInfo::SupergroupFullInfo(i) = f::get_supergroup_full_info(g.supergroup_id, id).await.map_err(err)?;
                let (username, status) = {
                    let st = self.st.lock().unwrap();
                    let sg = st.supergroups.get(&g.supergroup_id);
                    (
                        sg.and_then(|s| s.usernames.as_ref()).and_then(|u| u.active_usernames.first().cloned()),
                        sg.map(|s| role(&s.status)).unwrap_or("member"),
                    )
                };
                let link = username.as_ref().map(|u| format!("https://t.me/{u}")).or(i.invite_link.map(|l| l.invite_link));
                json!({"members": i.member_count, "admins": i.administrator_count, "description": i.description,
                    "link": link, "role": status, "can_members": i.can_get_members, "linked": (i.linked_chat_id != 0).then(|| self.key_of(i.linked_chat_id))})
            }
        };
        v["pinned"] = json!(pinned);
        Ok(v)
    }

    async fn my_role(&self, chat: i64, id: i32) -> &'static str {
        let me = self.st.lock().unwrap().me.as_ref().map(|m| m.id).unwrap_or(0);
        match f::get_chat_member(chat, MessageSender::User(t::MessageSenderUser { user_id: me }), id).await {
            Ok(enums::ChatMember::ChatMember(m)) => role(&m.status),
            Err(_) => "member",
        }
    }

    async fn members(&self, chat: i64, query: &str, id: i32) -> R<Value> {
        let c = self.st.lock().unwrap().chats.get(&chat).cloned().ok_or("unknown chat")?;
        let list: Vec<t::ChatMember> = match &c.r#type {
            enums::ChatType::BasicGroup(g) => {
                let enums::BasicGroupFullInfo::BasicGroupFullInfo(i) = f::get_basic_group_full_info(g.basic_group_id, id).await.map_err(err)?;
                i.members
            }
            enums::ChatType::Supergroup(g) => {
                let filter = (!query.is_empty()).then(|| enums::SupergroupMembersFilter::Search(t::SupergroupMembersFilterSearch { query: query.into() }));
                let enums::ChatMembers::ChatMembers(r) = f::get_supergroup_members(g.supergroup_id, filter, 0, 200, id).await.map_err(err)?;
                r.members
            }
            _ => return Ok(json!([])),
        };
        let mut out = Vec::new();
        for m in list {
            if let MessageSender::User(u) = &m.member_id {
                if let Some(user) = self.user(u.user_id, id).await {
                    let (online, _) = status_text(&user.status);
                    out.push(json!({"user": u.user_id.to_string(), "name": user_title(&user), "role": role(&m.status), "online": online,
                        "username": user.usernames.as_ref().and_then(|x| x.active_usernames.first().cloned()),
                        "bot": matches!(user.r#type, enums::UserType::Bot(_))}));
                }
            }
        }
        if !query.is_empty() {
            let q = query.to_lowercase();
            // the name or the @username (Telegram's own search matches both)
            let has = |v: &Value, k: &str| v[k].as_str().is_some_and(|n| n.to_lowercase().contains(&q));
            out.retain(|v| has(v, "name") || has(v, "username"));
        }
        Ok(json!(out))
    }

    async fn whois(&self, uid: i64, id: i32) -> R<Value> {
        let u = self.user(uid, id).await.ok_or("unknown user")?;
        let enums::UserFullInfo::UserFullInfo(full) = f::get_user_full_info(uid, id).await.map_err(err)?;
        let (online, seen) = status_text(&u.status);
        let photo = match u.profile_photo.as_ref() {
            Some(p) => self.file_path(&p.small, id).await,
            None => None,
        };
        let birth = full.birthdate.as_ref().map(|b| {
            if b.year > 0 {
                format!("{:02}/{:02}/{}", b.day, b.month, b.year)
            } else {
                format!("{:02}/{:02}", b.day, b.month)
            }
        });
        // the groups you share, to open them from here
        let mut groups = Vec::new();
        if full.group_in_common_count > 0 {
            if let Ok(enums::Chats::Chats(r)) = f::get_groups_in_common(uid, 0, 50, id).await {
                for cid in r.chat_ids {
                    let known = self.st.lock().unwrap().chats.get(&cid).map(|c| c.title.clone());
                    let title = match known {
                        Some(t) => t,
                        None => match f::get_chat(cid, id).await {
                            Ok(enums::Chat::Chat(c)) => {
                                let t = c.title.clone();
                                self.st.lock().unwrap().chats.insert(cid, c);
                                t
                            }
                            Err(_) => continue,
                        },
                    };
                    groups.push(json!({"key": self.key_of(cid), "title": title}));
                }
            }
        }
        Ok(json!({
            "groups": groups,
            "name": user_title(&u),
            "username": u.usernames.as_ref().and_then(|x| x.active_usernames.first().cloned()),
            "phone": (!u.phone_number.is_empty()).then(|| format!("+{}", u.phone_number)),
            "bio": full.bio.map(|b| b.text),
            "user": uid.to_string(),
            "online": online,
            "seen": seen,
            "photo": photo,
            "birthdate": birth,
            "common": full.group_in_common_count,
            "bot": matches!(u.r#type, enums::UserType::Bot(_)),
            "contact": u.is_contact,
            "blocked": full.block_list.is_some(),
        }))
    }
}
