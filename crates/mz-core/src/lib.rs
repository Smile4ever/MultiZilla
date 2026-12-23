//! What MultiZilla and its plugin programs (plugins/discord) share: the model of chats and
//! messages that the interface gets, formatting to safe HTML, errors that say what could not
//! be done, and WebM → Ogg for voice messages.

/// Marks an English text that the interface translates (tools/i18n.mjs collects them).
#[macro_export]
macro_rules! tr {
    ($s:literal) => {
        $s
    };
}

pub mod actions;
pub mod format;
pub mod model;
#[cfg(feature = "plugin")]
pub mod plugin;

/// "Libera Chat" -> "libera-chat": an IRC server's id, the server part of its chat keys
/// ("irc:libera-chat/#rust"). The IRC plugin and MultiZilla's settings both use it.
pub fn slug(s: &str) -> String {
    let s: String = s.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    s.trim_matches('-').to_string()
}
pub mod voice;

/// Is this a Telegram network id ("tg", "tg-2", …)? Every Telegram account has one; the
/// Telegram plugin (plugins/telegram) serves them all.
pub fn is_tg(net: &str) -> bool {
    net == "tg" || net.strip_prefix("tg-").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Is this a Discord network id ("dc", "dc-2", …)? Each Discord account runs as a program of
/// its own (plugins/discord), "dc-2" as one more account of "dc".
pub fn is_dc(net: &str) -> bool {
    net == "dc" || net.strip_prefix("dc-").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn telegram_networks() {
        assert!(super::is_tg("tg") && super::is_tg("tg-2") && super::is_tg("tg-12"));
        assert!(!super::is_tg("tg-") && !super::is_tg("tgx") && !super::is_tg("tg-a") && !super::is_tg("dc"));
        assert!(super::is_dc("dc") && super::is_dc("dc-2") && !super::is_dc("dc-") && !super::is_dc("dcx") && !super::is_dc("tg"));
    }
}
