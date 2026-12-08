//! What the interface gets from both networks: chats and messages in one shape.
//!
//! Ids are strings everywhere: Discord ids have 17 to 19 digits, more than a JavaScript
//! number holds exactly. A chat is known by its key: "tg:<id>" or "dc:<id>".

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Net {
    Tg,
    Dc,
}

impl Net {
    pub fn prefix(self) -> &'static str {
        match self {
            Net::Tg => "tg",
            Net::Dc => "dc",
        }
    }
    pub fn key(self, id: impl std::fmt::Display) -> String {
        format!("{}:{}", self.prefix(), id)
    }
}

/// "tg:123" -> (Tg, "123"); IRC and plugins ("irc:…", "<plugin>:…") go through plugins.rs
pub fn split_key(key: &str) -> Option<(Net, &str)> {
    let (p, id) = key.split_once(':')?;
    match p {
        "tg" => Some((Net::Tg, id)),
        "dc" => Some((Net::Dc, id)),
        _ => None,
    }
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Chat {
    pub key: String,
    pub net: String,
    pub id: String,
    pub title: String,
    /// "private", "group", "channel" or "bot"
    pub kind: String,
    pub username: Option<String>,
    pub user_id: Option<String>,
    pub unread: i64,
    pub mentions: i64,
    pub muted: bool,
    pub pinned: bool,
    /// order among the pinned chats (lower = higher up)
    pub pin_order: i64,
    pub archived: bool,
    /// unix time of the last activity, for sorting
    pub rank: i64,
    /// unix time of the last message you sent here (0: not known), for sorting friends
    pub sent: i64,
    pub last_text: String,
    /// local file or https url of the photo
    pub photo: Option<String>,
    /// a contact / Discord friend
    pub contact: bool,
    /// you sent something here in the last `friend_days` days
    pub friend: bool,
    pub online: bool,
    /// Discord server name, Telegram folder ids
    pub server: Option<String>,
    pub folders: Vec<i32>,
    pub can_send: bool,
    /// half-typed message, kept by Telegram for all your apps
    pub draft: String,
    /// a forum group: its messages are in topics
    pub forum: bool,
    /// has stories you haven't seen
    pub stories: bool,
    /// Discord: the server's id (for search, kick, ban)
    pub guild: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Media {
    /// "photo", "video", "gif", "sticker", "voice", "audio", "file", "location", "poll", "contact"
    pub kind: String,
    pub name: String,
    pub size: i64,
    pub width: i32,
    pub height: i32,
    pub duration: i32,
    /// small preview as a data: url (Telegram's minithumbnail), shown before the download
    pub preview: Option<String>,
    /// local path once downloaded, or an https url (Discord)
    pub path: Option<String>,
    /// to download it: TDLib file id, or the Discord url
    pub file: Option<String>,
    pub mime: Option<String>,
    /// voice messages: 0–31 per bar
    pub waveform: Option<Vec<u8>>,
    /// Telegram videos, GIFs and files: TDLib file id of the sharp thumbnail, downloaded by
    /// itself; once there, its path replaces the blurry `preview`
    pub thumb: Option<String>,
    /// songs: artist and title from the file's tags (Windows' media controls show them)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PollOption {
    /// Telegram: the index; Discord: the answer id
    pub id: String,
    pub text: String,
    pub votes: i64,
    pub percent: i64,
    pub chosen: bool,
    pub correct: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Poll {
    pub question: String,
    pub options: Vec<PollOption>,
    pub total: i64,
    pub multiple: bool,
    pub anonymous: bool,
    pub quiz: bool,
    pub closed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Button {
    pub text: String,
    /// "callback" (asks the bot), "url" (a link), "other" (only shown)
    pub kind: String,
    /// callback data (base64) or the url
    pub data: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Reaction {
    pub emoji: String,
    pub count: i64,
    pub mine: bool,
    /// who reacted, as far as known without asking (Telegram: the last few)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub who: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ReplyTo {
    pub id: String,
    pub sender: String,
    pub snippet: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Message {
    pub chat: String,
    pub id: String,
    /// unix seconds
    pub date: i64,
    pub sender_id: Option<String>,
    pub sender: String,
    pub out: bool,
    /// "msg", "join", "part" or "service"
    pub kind: String,
    /// safe HTML (escaped, only simple tags), and the same as plain text
    pub html: String,
    pub text: String,
    pub media: Vec<Media>,
    pub reply: Option<ReplyTo>,
    pub reactions: Vec<Reaction>,
    pub edited: bool,
    pub pinned: bool,
    pub mentioned: bool,
    pub forwarded: Option<String>,
    /// ✓ (sent) / ✓✓ (read by the other side), own messages only
    pub read: bool,
    /// messages of one album share this
    pub album: Option<String>,
    pub poll: Option<Poll>,
    /// buttons under a bot message, in rows
    pub buttons: Vec<Vec<Button>>,
    /// channel posts: number of comments (None = no comments possible)
    pub comments: Option<i64>,
    /// scheduled messages: when they go out
    pub scheduled: Option<i64>,
    /// also belongs in this tab (an open topic or comment thread)
    pub thread: Option<String>,
}

impl Message {
    pub fn snippet(&self, n: usize) -> String {
        let mut s: String = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.is_empty() {
            if let Some(m) = self.media.first() {
                s = if m.name.is_empty() { m.kind.clone() } else { m.name.clone() };
            }
        }
        if s.chars().count() > n {
            s = s.chars().take(n).collect::<String>() + "…";
        }
        s
    }
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct Identity {
    pub name: String,
    pub username: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(Net::Dc.key("1234567890123456789"), "dc:1234567890123456789");
        assert_eq!(split_key("tg:-1001"), Some((Net::Tg, "-1001")));
        assert_eq!(split_key("xx:1"), None);
    }

    #[test]
    fn snippets() {
        let mut m = Message { text: "hello   wide\nworld".into(), ..Default::default() };
        assert_eq!(m.snippet(80), "hello wide world");
        assert_eq!(m.snippet(5), "hello…");
        m.text.clear();
        m.media.push(Media { kind: "photo".into(), ..Default::default() });
        assert_eq!(m.snippet(10), "photo");
    }
}
