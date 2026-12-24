//! What Discord can do beyond text, through the agent's REST calls: files and voice
//! messages, polls, forwarding, links, search and shared media, chat info, kicking and
//! banning, invites, joining, profiles, blocking.

use super::*;
use base64::Engine;

type R<T> = Result<T, String>;

fn arg_str(a: &Value, k: &str) -> String {
    a.get(k).and_then(|v| v.as_str().map(String::from).or_else(|| v.as_i64().map(|n| n.to_string()))).unwrap_or_default()
}

fn arg_bool(a: &Value, k: &str) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn strs(a: &Value, k: &str) -> Vec<String> {
    a.get(k)
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(|v| v.as_str().map(String::from).or_else(|| v.as_i64().map(|n| n.to_string()))).collect())
        .unwrap_or_default()
}

fn mime_of(name: &str) -> &'static str {
    let ext = std::path::Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Discord's free limit per upload.
const MAX_UPLOAD: u64 = 10 * 1024 * 1024;

impl Discord {
    async fn rest(&self, method: &str, path: &str, body: Option<Value>) -> R<Value> {
        self.call(json!({"c": "rest", "method": method, "path": path, "body": body})).await
    }

    fn guild(&self, channel: &str) -> Option<String> {
        self.st.lock().unwrap().guild_of.get(channel).cloned()
    }

    fn convert_list(&self, raw: &Value) -> Vec<Message> {
        raw.as_array().map(|l| l.iter().map(|m| self.convert(m)).collect()).unwrap_or_default()
    }

    /// A person by id, @username or display name, among the people MultiZilla saw.
    fn find_user(&self, q: &str) -> Option<String> {
        let q = q.trim().trim_start_matches('@').to_lowercase();
        if q.chars().all(|c| c.is_ascii_digit()) && q.len() >= 15 {
            return Some(q);
        }
        let st = self.st.lock().unwrap();
        st.chats
            .values()
            .find(|c| c.user_id.is_some() && (c.title.to_lowercase() == q || c.username.as_deref().map(str::to_lowercase).as_deref() == Some(q.as_str())))
            .and_then(|c| c.user_id.clone())
            .or_else(|| st.users.iter().find(|(_, n)| n.to_lowercase() == q).map(|(id, _)| id.clone()))
    }

    /// A person by id, @username, display name or nickname: first among the people MultiZilla
    /// saw, then among everyone Discord itself knows (friends, members of your servers, people
    /// who wrote in channels you opened), the members of `channel`'s server weighing in.
    async fn lookup_user(&self, q: &str, channel: Option<&str>) -> R<String> {
        if let Some(u) = self.find_user(q) {
            return Ok(u);
        }
        let guild = channel.and_then(|c| self.guild(c));
        let hits = self.call(json!({"c": "finduser", "query": q, "guildId": guild})).await.unwrap_or(Value::Null);
        hits.as_array()
            .and_then(|l| l.first())
            .and_then(|h| s(h, "id"))
            .ok_or_else(|| crate::actions::nobody_found(q))
    }

    async fn dm_with(&self, user: &str) -> R<String> {
        let existing = self.st.lock().unwrap().chats.values().find(|c| c.user_id.as_deref() == Some(user)).map(|c| c.key.clone());
        if let Some(k) = existing {
            return Ok(k);
        }
        let ch = self.call(json!({"c": "opendm", "userId": user})).await?;
        let chat = self.dm_chat(&ch);
        let key = chat.key.clone();
        self.st.lock().unwrap().chats.insert(key.clone(), chat.clone());
        self.emit("chats", json!({"net": self.net(), "chats": [chat]}));
        Ok(key)
    }

    async fn search_in(&self, guild: Option<&str>, channel: Option<&str>, query: &str, has: Option<&str>, offset: i64) -> R<(Vec<Message>, i64)> {
        let mut qs = format!("?sort_by=timestamp&sort_order=desc&offset={offset}");
        if !query.is_empty() {
            qs.push_str(&format!("&content={}", urlencode(query)));
        }
        if let Some(h) = has {
            qs.push_str(&format!("&has={h}"));
        }
        let path = match (guild, channel) {
            (Some(g), Some(c)) => format!("/guilds/{g}/messages/search{qs}&channel_id={c}"),
            (Some(g), None) => format!("/guilds/{g}/messages/search{qs}"),
            (None, Some(c)) => format!("/channels/{c}/messages/search{qs}"),
            (None, None) => return Ok((vec![], 0)),
        };
        let r = self.rest("GET", &path, None).await?;
        let total = r.get("total_results").and_then(Value::as_i64).unwrap_or(0);
        let msgs = r
            .get("messages")
            .and_then(Value::as_array)
            .map(|groups| groups.iter().filter_map(|g| g.get(0)).map(|m| self.convert(m)).collect())
            .unwrap_or_default();
        Ok((msgs, total))
    }

    pub async fn act(self: &Arc<Self>, op: &str, channel: Option<&str>, a: &Value) -> R<Value> {
        let need = || channel.map(String::from).ok_or_else(|| crate::actions::needs_chat(op));
        match op {
            "files" | "voice" => {
                let ch = need()?;
                let paths = if op == "voice" { vec![arg_str(a, "path")] } else { strs(a, "paths") };
                let mut files = Vec::new();
                let mut voice = Value::Null;
                for p in &paths {
                    let (path, name) = if op == "voice" && !p.ends_with(".ogg") {
                        let ogg = std::path::Path::new(p).with_extension("ogg");
                        let secs = mz_core::voice::webm_to_ogg(std::path::Path::new(p), &ogg)?;
                        let wave: Vec<u8> = a
                            .get("waveform")
                            .and_then(Value::as_array)
                            .map(|l| l.iter().filter_map(|v| v.as_u64()).map(|x| (x.min(31) * 8) as u8).collect())
                            .unwrap_or_default();
                        voice = json!({"duration": secs, "waveform": base64::engine::general_purpose::STANDARD.encode(wave)});
                        (ogg.to_string_lossy().to_string(), "voice-message.ogg".to_string())
                    } else {
                        let name = std::path::Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
                        (p.clone(), name)
                    };
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    if size > MAX_UPLOAD {
                        return Err(format!("{name} is larger than Discord allows (10 MB)."));
                    }
                    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                    files.push(json!({"name": name, "mime": mime_of(&name), "b64": base64::engine::general_purpose::STANDARD.encode(bytes)}));
                }
                let reply = a.get("reply").and_then(|v| v.as_str()).map(String::from);
                let r = self
                    .call(json!({"c": "upload", "channelId": ch, "files": files, "content": arg_str(a, "caption"), "replyId": reply,
                        "voice": if voice.is_null() { Value::Null } else { voice }}))
                    .await?;
                Ok(json!([self.convert(&r)]))
            }
            // who reacted with this emoji (names), for the tooltip on a reaction
            "reactors" => {
                let ch = need()?;
                let emoji: String = arg_str(a, "emoji").bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
                let r = self.rest("GET", &format!("/channels/{ch}/messages/{}/reactions/{emoji}?limit=50", arg_str(a, "id")), None).await?;
                let names: Vec<String> = r
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|u| u.get("global_name").and_then(Value::as_str).or_else(|| u.get("username").and_then(Value::as_str)).unwrap_or("?").to_string())
                    .collect();
                let total = names.len();
                Ok(json!({"names": names, "total": total}))
            }
            "poll" => {
                let ch = need()?;
                let answers: Vec<Value> = strs(a, "options").iter().map(|o| json!({"poll_media": {"text": o}})).collect();
                let body = json!({"content": "", "poll": {"question": {"text": arg_str(a, "question")}, "answers": answers,
                    "duration": 24, "allow_multiselect": arg_bool(a, "multiple"), "layout_type": 1}});
                let r = self.rest("POST", &format!("/channels/{ch}/messages"), Some(body)).await?;
                Ok(json!(self.convert(&r)))
            }
            "vote" => {
                let ch = need()?;
                let ids: Vec<i64> = strs(a, "options").iter().filter_map(|s| s.parse().ok()).collect();
                self.rest("PUT", &format!("/channels/{ch}/polls/{}/answers/@me", arg_str(a, "id")), Some(json!({"answer_ids": ids})))
                    .await?;
                Ok(Value::Null)
            }
            "stop_poll" => {
                let ch = need()?;
                self.rest("POST", &format!("/channels/{ch}/polls/{}/expire", arg_str(a, "id")), None).await?;
                Ok(Value::Null)
            }
            "forward" => {
                let ch = need()?;
                let to = arg_str(a, "to");
                for id in strs(a, "ids") {
                    let body = json!({"message_reference": {"type": 1, "message_id": id, "channel_id": ch}});
                    self.rest("POST", &format!("/channels/{to}/messages"), Some(body)).await?;
                }
                Ok(Value::Null)
            }
            "link" => {
                let ch = need()?;
                let g = self.guild(&ch).unwrap_or_else(|| "@me".into());
                Ok(json!(format!("https://discord.com/channels/{g}/{ch}/{}", arg_str(a, "id"))))
            }
            "around" => {
                let ch = need()?;
                let r = self.rest("GET", &format!("/channels/{ch}/messages?around={}&limit=50", arg_str(a, "id")), None).await?;
                let mut msgs = self.convert_list(&r);
                msgs.reverse();
                Ok(json!({"messages": msgs, "more": true}))
            }
            "search" => {
                let q = arg_str(a, "query");
                let offset = a.get("next").and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
                let (msgs, total) = if let Some(ch) = channel {
                    let g = self.guild(ch);
                    self.search_in(g.as_deref(), Some(ch), &q, None, offset).await?
                } else {
                    // every server you are in (Discord has no search across everything)
                    let guilds: Vec<String> = {
                        let st = self.st.lock().unwrap();
                        let mut g: Vec<String> = st.guild_of.values().cloned().collect();
                        g.sort();
                        g.dedup();
                        g
                    };
                    let mut all = Vec::new();
                    let mut total = 0;
                    for g in guilds.iter().take(15) {
                        if let Ok((m, t)) = self.search_in(Some(g), None, &q, None, offset).await {
                            all.extend(m);
                            total += t;
                        }
                    }
                    all.sort_by_key(|m| -m.date);
                    (all, total)
                };
                let next = (offset + 25 < total).then(|| (offset + 25).to_string());
                Ok(json!({"messages": msgs, "next": next, "total": total}))
            }
            "shared" => {
                let ch = need()?;
                let has = match arg_str(a, "kind").as_str() {
                    "files" => "file",
                    "links" => "link",
                    "music" | "voice" => "sound",
                    _ => "image",
                };
                let offset = a.get("next").and_then(|v| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
                let g = self.guild(&ch);
                let (msgs, total) = self.search_in(g.as_deref(), Some(&ch), "", Some(has), offset).await?;
                let next = (offset + 25 < total).then(|| (offset + 25).to_string());
                Ok(json!({"messages": msgs, "next": next, "total": total}))
            }
            "info" => {
                let ch = need()?;
                let chat = self.st.lock().unwrap().chats.get(&self.key(&ch)).cloned();
                let mut v = json!({});
                if let Some(uid) = chat.as_ref().and_then(|c| c.user_id.clone()) {
                    v = self.whois(&uid).await.unwrap_or(json!({}));
                } else if let Some(g) = self.guild(&ch) {
                    let c = self.rest("GET", &format!("/channels/{ch}"), None).await.unwrap_or(Value::Null);
                    let gi = self.rest("GET", &format!("/guilds/{g}?with_counts=true"), None).await.unwrap_or(Value::Null);
                    v = json!({"description": s(&c, "topic"), "members": gi.get("approximate_member_count"),
                        "online": gi.get("approximate_presence_count"),
                        "link": format!("https://discord.com/channels/{g}/{ch}")});
                } else {
                    // a group DM: people can be added (the member list's +)
                    let c = self.rest("GET", &format!("/channels/{ch}"), None).await.unwrap_or(Value::Null);
                    v = json!({"members": c.get("recipients").and_then(Value::as_array).map(|r| r.len() + 1), "can_add": true});
                }
                let pins = self.call(json!({"c": "pins", "channelId": ch})).await.unwrap_or(Value::Null);
                let pinned = pins.as_array().and_then(|l| l.first()).or_else(|| pins.pointer("/items/0/message")).map(|m| self.convert(m));
                v["pinned"] = json!(pinned);
                Ok(v)
            }
            "members" => {
                let ch = need()?;
                // a server's channel: the member list as Discord's app gets it (connected
                // directly; the web window's agent doesn't know "members")
                if let Some(g) = self.guild(&ch) {
                    let owner = self.st.lock().unwrap().guild_owner.get(&g).cloned();
                    let list = self.call(json!({"c": "members", "guildId": g, "channelId": ch, "ownerId": owner})).await.map_err(|e| {
                        if e.contains("unknown command") { tr!("Discord's member lists of servers need the direct connection (Preferences › Discord).").to_string() } else { e }
                    })?;
                    let q = arg_str(a, "query").to_lowercase();
                    let list: Vec<Value> = list.as_array().into_iter().flatten().filter(|m| q.is_empty() || m["name"].as_str().is_some_and(|n| n.to_lowercase().contains(&q))).cloned().collect();
                    return Ok(json!(list));
                }
                // the people of a group DM are known
                let c = self.rest("GET", &format!("/channels/{ch}"), None).await?;
                let list: Vec<Value> = c
                    .get("recipients")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|u| json!({"user": s(u, "id"), "name": s(u, "global_name").or_else(|| s(u, "username")), "role": "member",
                        "username": s(u, "username"), "online": false}))
                    .collect();
                if list.is_empty() {
                    return Err(tr!("Discord doesn't give member lists of servers to other apps.").into());
                }
                Ok(json!(list))
            }
            "kick" | "ban" | "unban" => {
                let ch = need()?;
                let g = self.guild(&ch).ok_or(tr!("Only in a server."))?;
                let user = a.get("user").and_then(Value::as_str).map(String::from);
                let user = match user {
                    Some(u) => u,
                    None => self.lookup_user(&arg_str(a, "query"), Some(&ch)).await?,
                };
                match op {
                    "kick" => self.rest("DELETE", &format!("/guilds/{g}/members/{user}"), None).await?,
                    "ban" => self.rest("PUT", &format!("/guilds/{g}/bans/{user}"), Some(json!({}))).await?,
                    _ => self.rest("DELETE", &format!("/guilds/{g}/bans/{user}"), None).await?,
                };
                Ok(Value::Null)
            }
            "op" | "deop" => Err(tr!("On Discord, roles are given in the server settings.").into()),
            "title" => {
                let ch = need()?;
                let name = arg_str(a, "text");
                let name = if self.guild(&ch).is_some() { name.to_lowercase().replace(' ', "-") } else { name };
                self.rest("PATCH", &format!("/channels/{ch}"), Some(json!({"name": name}))).await?;
                Ok(Value::Null)
            }
            "topic" => {
                let ch = need()?;
                self.rest("PATCH", &format!("/channels/{ch}"), Some(json!({"topic": arg_str(a, "text")}))).await?;
                Ok(Value::Null)
            }
            "invite_link" => {
                let ch = need()?;
                let r = self.rest("POST", &format!("/channels/{ch}/invites"), Some(json!({"max_age": 86400, "max_uses": 0}))).await?;
                Ok(json!(format!("https://discord.gg/{}", s(&r, "code").unwrap_or_default())))
            }
            // a voice or video call: Discord's own window, at this conversation, where its
            // call buttons work (MultiZilla has no call engine of its own)
            "call" => {
                let ch = need()?;
                let path = match self.guild(&ch) {
                    Some(g) => format!("/channels/{g}/{ch}"),
                    None => format!("/channels/@me/{ch}"),
                };
                // connected directly: Discord's window opens at that conversation (or goes
                // there when it is open already)
                if self.direct().is_some() {
                    if self.st.lock().unwrap().window {
                        self.send(json!({"event": "webview_eval", "js": format!("window.__mzcmd && window.__mzcmd({})", json!({"c": "goto", "path": path}))}));
                        self.show_window();
                    } else {
                        self.open_window(&format!("https://discord.com{path}"), true);
                    }
                    return Ok(Value::Null);
                }
                self.call(json!({"c": "goto", "path": path})).await?;
                self.show_window();
                Ok(Value::Null)
            }
            "leave" | "delete_chat" => {
                let ch = need()?;
                match self.guild(&ch) {
                    Some(g) if op == "leave" => self.call(json!({"c": "leave", "guildId": g})).await?,
                    Some(_) => return Err(tr!("Leave the server instead (/leave).").into()),
                    None => self.call(json!({"c": "closedm", "channelId": ch})).await?,
                };
                Ok(Value::Null)
            }
            "find" => {
                let q = arg_str(a, "query");
                let lower = q.trim().to_lowercase();
                let hit = self.st.lock().unwrap().chats.values().find(|c| c.title.to_lowercase() == lower).map(|c| c.key.clone());
                if let Some(k) = hit {
                    return Ok(json!(k));
                }
                let user = self.lookup_user(&q, channel).await?;
                Ok(json!(self.dm_with(&user).await?))
            }
            "open_user" => Ok(json!(self.dm_with(&arg_str(a, "user")).await?)),
            "join_check" => {
                let code = invite_code(&arg_str(a, "target")).ok_or(tr!("That is not a Discord invite."))?;
                let r = self.rest("GET", &format!("/invites/{code}?with_counts=true"), None).await?;
                let title = r.pointer("/guild/name").or(r.pointer("/channel/name")).and_then(Value::as_str).unwrap_or("").to_string();
                let gid = r.pointer("/guild/id").and_then(Value::as_str).map(String::from);
                let member = gid.map(|g| self.st.lock().unwrap().guild_of.values().any(|x| *x == g)).unwrap_or(false);
                Ok(json!({"title": title, "members": r.get("approximate_member_count"), "description": r.pointer("/guild/description"), "member": member}))
            }
            "join" => {
                let code = invite_code(&arg_str(a, "target")).ok_or(tr!("That is not a Discord invite."))?;
                self.rest("POST", &format!("/invites/{code}"), Some(json!({}))).await?;
                Ok(Value::Null)
            }
            "whois" => {
                let user = match a.get("user").and_then(Value::as_str) {
                    Some(u) => u.to_string(),
                    None => {
                        let q = arg_str(a, "query");
                        if q.is_empty() {
                            let ch = need()?;
                            self.st.lock().unwrap().chats.get(&self.key(&ch)).and_then(|c| c.user_id.clone()).ok_or(tr!("That is not a person."))?
                        } else {
                            self.lookup_user(&q, channel).await?
                        }
                    }
                };
                self.whois(&user).await
            }
            "blocked" => {
                let list: Vec<Value> = self.st.lock().unwrap().blocked.iter().map(|(id, n)| json!({"user": id, "name": n})).collect();
                Ok(json!(list))
            }
            "block" => {
                let user = match a.get("user").and_then(Value::as_str) {
                    Some(u) => u.to_string(),
                    None => {
                        let ch = need()?;
                        self.st.lock().unwrap().chats.get(&self.key(&ch)).and_then(|c| c.user_id.clone()).ok_or(tr!("That is not a person."))?
                    }
                };
                if arg_bool(a, "on") {
                    self.rest("PUT", &format!("/users/@me/relationships/{user}"), Some(json!({"type": 2}))).await?;
                    // Discord's own event for it may have come first
                    let mut st = self.st.lock().unwrap();
                    let name = st.users.get(&user).cloned().unwrap_or_default();
                    st.blocked.retain(|(u, _)| *u != user);
                    st.blocked.push((user, name));
                } else {
                    self.rest("DELETE", &format!("/users/@me/relationships/{user}"), None).await?;
                    self.st.lock().unwrap().blocked.retain(|(u, _)| *u != user);
                }
                Ok(Value::Null)
            }
            "me_full" => {
                let me = self.st.lock().unwrap().me.clone().unwrap_or(Value::Null);
                let id = s(&me, "id").unwrap_or_default();
                let p = self.call(json!({"c": "user", "userId": id})).await.unwrap_or(Value::Null);
                Ok(json!({"name": s(&me, "global_name").unwrap_or_default(), "username": s(&me, "username"),
                    "bio": p.pointer("/user_profile/bio").or(p.pointer("/user/bio")).and_then(Value::as_str).unwrap_or(""),
                    "email": s(&me, "email"), "phone": s(&me, "phone")}))
            }
            "set_name" => {
                let r = self.rest("PATCH", "/users/@me", Some(json!({"global_name": arg_str(a, "name")}))).await?;
                self.st.lock().unwrap().me = Some(r);
                if let Some(who) = self.identity() {
                    self.emit("me", json!({"net": self.net(), "identity": who}));
                }
                Ok(Value::Null)
            }
            // your avatar (/photo, Preferences), or without a server a group DM's icon (Manage)
            "set_photo" => {
                let path = arg_str(a, "path");
                let name = std::path::Path::new(&path).file_name().and_then(|n| n.to_str()).unwrap_or("photo").to_string();
                let bytes = std::fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
                if bytes.len() as u64 > MAX_UPLOAD {
                    return Err(format!("{name} is larger than Discord allows (10 MB)."));
                }
                let data = format!("data:{};base64,{}", mime_of(&name), base64::engine::general_purpose::STANDARD.encode(bytes));
                match channel {
                    Some(ch) if self.guild(ch).is_some() => Err(tr!("A server's icon is changed in the server settings.").into()),
                    Some(ch) => self.rest("PATCH", &format!("/channels/{ch}"), Some(json!({"icon": data}))).await.map(|_| Value::Null),
                    None => {
                        let r = self.rest("PATCH", "/users/@me", Some(json!({"avatar": data}))).await?;
                        self.st.lock().unwrap().me = Some(r);
                        if let Some(who) = self.identity() {
                            self.emit("me", json!({"net": self.net(), "identity": who}));
                        }
                        Ok(Value::Null)
                    }
                }
            }
            "set_bio" => {
                self.rest("PATCH", "/users/@me/profile", Some(json!({"bio": arg_str(a, "bio")}))).await?;
                Ok(Value::Null)
            }
            "mute" => {
                let ch = need()?;
                let secs = a.get("seconds").and_then(Value::as_i64).unwrap_or(0);
                let until = (secs > 0 && secs < 365 * 86400)
                    .then(|| (chrono::Utc::now() + chrono::Duration::seconds(secs)).to_rfc3339());
                self.call(json!({"c": "mute", "guildId": self.guild(&ch), "channelId": ch, "muted": secs > 0, "until": until})).await?;
                let chat = {
                    let mut st = self.st.lock().unwrap();
                    st.chats.get_mut(&self.key(&ch)).map(|c| {
                        c.muted = secs > 0;
                        c.clone()
                    })
                };
                if let Some(c) = chat {
                    self.emit("chats", json!({"net": self.net(), "chats": [c]}));
                }
                Ok(Value::Null)
            }
            "schedule" => Err(tr!("Discord has no scheduled messages.").into()),
            // a group DM with people you know (Discord has no other groups without a server),
            // named when a name is given
            "new_group" => {
                let users: Vec<String> = a.get("users").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
                if users.len() < 2 {
                    return Err(tr!("A Discord group needs at least two other people.").into());
                }
                let ch = self.rest("POST", "/users/@me/channels", Some(json!({"recipients": users}))).await?;
                let id = s(&ch, "id").ok_or("Discord: no channel")?;
                let title = arg_str(a, "title");
                let ch = if title.trim().is_empty() { ch } else { self.rest("PATCH", &format!("/channels/{id}"), Some(json!({"name": title.trim()}))).await.unwrap_or(ch) };
                let chat = self.dm_chat(&ch);
                let key = chat.key.clone();
                self.st.lock().unwrap().chats.insert(key.clone(), chat.clone());
                self.emit("chats", json!({"net": self.net(), "chats": [chat]}));
                Ok(json!(key))
            }
            // people into a group DM (not a server's channel: that goes with an invite)
            "invite" => {
                let ch = need()?;
                if self.guild(&ch).is_some() {
                    return Err(tr!("Invite people to a server with an invite link.").into());
                }
                for name in a.get("names").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) {
                    let user = self.lookup_user(name, Some(&ch)).await?;
                    self.rest("PUT", &format!("/channels/{ch}/recipients/{user}"), Some(json!({}))).await.map_err(|e| format!("{name}: {e}"))?;
                }
                Ok(json!(0))
            }
            // your sessions (Discord's Settings › Devices) and logging one out
            "sessions" => {
                let r = self.rest("GET", "/auth/sessions", None).await?;
                let here = self.st.lock().unwrap().session_hash.clone();
                let list: Vec<Value> = r
                    .get("user_sessions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|x| {
                        let id = s(x, "id_hash").unwrap_or_default();
                        let info = x.get("client_info").cloned().unwrap_or(Value::Null);
                        let active = s(x, "approx_last_used_time").and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok()).map(|t| t.timestamp()).unwrap_or(0);
                        json!({"current": here.as_deref() == Some(id.as_str()), "id": id, "app": s(&info, "platform").unwrap_or_else(|| "Discord".into()),
                            "device": s(&info, "os").unwrap_or_default(), "location": s(&info, "location").unwrap_or_default(), "ip": "", "active": active})
                    })
                    .collect();
                Ok(json!(list))
            }
            "terminate" => {
                self.rest("POST", "/auth/sessions/logout", Some(json!({"session_id_hashes": [arg_str(a, "id")]}))).await?;
                Ok(Value::Null)
            }
            // stickers for the picker: this server's first, then Discord's own packs, then your
            // other servers (using those needs Nitro; Discord says so when it refuses)
            "sticker_sets" => {
                let here = channel.and_then(|c| self.guild(c));
                let mut guilds: Vec<(String, String)> = self.st.lock().unwrap().guild_names.iter().map(|(g, n)| (g.clone(), n.clone())).collect();
                guilds.sort_by_key(|(g, n)| (Some(g) != here.as_ref(), n.to_lowercase()));
                let mut out: Vec<Value> = Vec::new();
                let (first, rest) = guilds.split_at(usize::from(here.is_some()).min(guilds.len()));
                out.extend(first.iter().map(|(g, n)| json!({"id": format!("g:{g}"), "title": n, "thumb": null})));
                if let Ok(r) = self.rest("GET", "/sticker-packs", None).await {
                    for p in r.get("sticker_packs").and_then(Value::as_array).into_iter().flatten() {
                        let cover = p.get("stickers").and_then(Value::as_array).and_then(|l| {
                            let want = s(p, "cover_sticker_id");
                            l.iter().find(|x| s(x, "id") == want).or(l.first()).and_then(sticker_url)
                        });
                        out.push(json!({"id": format!("p:{}", s(p, "id").unwrap_or_default()), "title": s(p, "name").unwrap_or_default(), "thumb": cover}));
                    }
                }
                out.extend(rest.iter().map(|(g, n)| json!({"id": format!("g:{g}"), "title": n, "thumb": null})));
                Ok(json!(out))
            }
            "sticker_set" => {
                let id = arg_str(a, "id");
                let list = match id.split_once(':') {
                    Some(("g", g)) => self.rest("GET", &format!("/guilds/{g}/stickers"), None).await?,
                    Some(("p", p)) => self.rest("GET", &format!("/sticker-packs/{p}"), None).await?.get("stickers").cloned().unwrap_or(Value::Null),
                    _ => return Err("Discord: which stickers?".into()),
                };
                let out: Vec<Value> = list
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|x| x.get("available").and_then(Value::as_bool) != Some(false))
                    .map(|x| {
                        // Lottie stickers can't be shown as a picture: their name stands in
                        let path = sticker_url(x);
                        let emoji = if path.is_some() { s(x, "tags").unwrap_or_default() } else { s(x, "name").unwrap_or_default() };
                        json!({"file": s(x, "id").unwrap_or_default(), "emoji": emoji, "width": 160, "height": 160, "path": path})
                    })
                    .collect();
                Ok(json!(out))
            }
            "sticker" => {
                let ch = need()?;
                let r = self.rest("POST", &format!("/channels/{ch}/messages"), Some(json!({"sticker_ids": [arg_str(a, "file")]}))).await?;
                Ok(json!(self.convert(&r)))
            }
            // GIFs as Discord's own picker finds them (Tenor): trending, or a search
            "gifs" => {
                let q = arg_str(a, "query");
                let q = q.trim();
                let path = if q.is_empty() {
                    "/gifs/trending-gifs?media_format=mp4&locale=en-US".to_string()
                } else {
                    format!("/gifs/search?q={}&media_format=mp4&provider=tenor&locale=en-US", urlencode(q))
                };
                let r = self.rest("GET", &path, None).await?;
                let out: Vec<Value> = r
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|g| {
                        Some(json!({"file": s(g, "url")?, "width": g.get("width"), "height": g.get("height"), "duration": 0,
                            "thumb": s(g, "gif_src").or_else(|| s(g, "preview")), "preview": s(g, "preview")}))
                    })
                    .take(60)
                    .collect();
                Ok(json!(out))
            }
            // a GIF goes as its link, as Discord's own picker sends it
            "gif" => {
                let ch = need()?;
                Ok(json!(self.send_text(&ch, arg_str(a, "file"), None, false).await?))
            }
            // a bot's button: an interaction, as Discord's app sends it, naming the gateway
            // session (the direct connection's, or the web app's)
            "button" => {
                let ch = need()?;
                let b: Value = serde_json::from_str(&arg_str(a, "data")).map_err(|_| "Discord: not a button of a bot".to_string())?;
                let session = match self.direct() {
                    Some(d) => d.session_id.lock().unwrap().clone(),
                    None => self.call(json!({"c": "session"})).await.ok().and_then(|v| v.as_str().map(String::from)),
                }
                .ok_or_else(|| tr!("Discord isn't connected yet: try the button again in a moment.").to_string())?;
                let nonce = ((chrono::Utc::now().timestamp_millis() - 1_420_070_400_000) << 22).to_string();
                self.rest("POST", "/interactions", Some(json!({
                    "type": 3, "nonce": nonce, "guild_id": self.guild(&ch), "channel_id": ch, "message_flags": b["f"], "message_id": arg_str(a, "id"),
                    "application_id": b["a"], "session_id": session, "data": {"component_type": 2, "custom_id": b["c"]},
                }))).await?;
                Ok(Value::Null)
            }
            "scheduled" | "send_now" | "topics" | "comments" | "archive" | "add_contact"
            | "set_username" | "privacy" | "privacy_set"
            | "stories" | "story" | "contacts" | "location" | "contact" => {
                Err(crate::actions::not_possible("Discord", op))
            }
            "draft" | "read_mentions" | "stream" | "cancel_download" => Ok(Value::Null),
            _ => Err(crate::actions::not_possible("Discord", op)),
        }
    }

    async fn whois(&self, user: &str) -> R<Value> {
        let p = self.call(json!({"c": "user", "userId": user})).await?;
        let u = p.get("user").cloned().unwrap_or(Value::Null);
        let uid = s(&u, "id").unwrap_or_else(|| user.to_string());
        let mutual: Vec<String> = p
            .get("mutual_guilds")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|g| s(g, "id"))
            .filter_map(|g| self.st.lock().unwrap().guild_names.get(&g).cloned())
            .collect();
        let (online, contact, blocked) = {
            let st = self.st.lock().unwrap();
            (
                st.chats.values().any(|c| c.user_id.as_deref() == Some(uid.as_str()) && c.online),
                st.friends.contains(&uid),
                st.blocked.iter().any(|(u, _)| *u == uid),
            )
        };
        Ok(json!({
            "name": s(&u, "global_name").or_else(|| s(&u, "username")),
            "username": s(&u, "username"),
            "bio": p.pointer("/user_profile/bio").or(u.get("bio")).and_then(Value::as_str),
            "user": uid,
            "photo": s(&u, "avatar").map(|a| format!("{CDN}/avatars/{uid}/{a}.png?size=160")),
            "online": online,
            "seen": "",
            "common": mutual.len(),
            "servers": mutual,
            "bot": u.get("bot").and_then(Value::as_bool).unwrap_or(false),
            "contact": contact,
            "blocked": blocked,
            "since": snowflake_time(Some(&uid)),
        }))
    }
}

fn invite_code(t: &str) -> Option<String> {
    let t = t.trim().trim_end_matches('/');
    let code = t.rsplit('/').next()?;
    (!code.is_empty() && (t.contains("discord.gg") || t.contains("discord.com/invite") || !t.contains('.'))).then(|| code.to_string())
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A sticker's picture: PNG and APNG as .png, GIF as .gif; Lottie (3) has none MultiZilla
/// can show.
fn sticker_url(x: &Value) -> Option<String> {
    let id = s(x, "id")?;
    match x.get("format_type").and_then(Value::as_i64).unwrap_or(1) {
        3 => None,
        4 => Some(format!("https://media.discordapp.net/stickers/{id}.gif?size=160")),
        _ => Some(format!("https://media.discordapp.net/stickers/{id}.png?size=160")),
    }
}
