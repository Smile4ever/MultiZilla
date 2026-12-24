//! Notifications. Two kinds (Preferences › Notifications):
//!
//! - the system's own: on Windows a toast per chat (Tag = the chat), so a new message
//!   replaces the chat's previous notification instead of piling up, with the sender's photo;
//!   elsewhere the notification plugin;
//! - MultiZilla's own: a small window in the corner of the screen (the `notify` window, see
//!   src/Notify.svelte), the same everywhere, to compare.
//!
//! Clicking either opens the chat.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Runtime};
#[cfg(desktop)]
use tauri::{Emitter, Manager};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    /// chat key: clicking opens it; also what replaces what
    pub chat: String,
    pub title: String,
    pub body: String,
    /// the sender's or chat's photo: a local path, an https url or a data: url
    pub icon: Option<String>,
}

pub const LABEL: &str = "notify";

/// The photo as a local file (the system's notifications only take files).
async fn picture(icon: Option<&str>) -> Option<PathBuf> {
    let icon = icon?;
    if icon.starts_with("https://") {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        icon.hash(&mut h);
        let p = crate::media::temp_dir().join(format!("avatar-{:016x}.img", h.finish()));
        if !p.exists() {
            crate::media::fetch_to(icon, &p).await.ok()?;
        }
        return Some(p);
    }
    if let Some(data) = icon.strip_prefix("data:") {
        use base64::Engine;
        let b64 = data.split_once(",")?.1;
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
        return crate::media::save_temp(&bytes, "avatar.jpg").ok();
    }
    let p = PathBuf::from(icon);
    p.exists().then_some(p)
}

/// Shows `note`: in MultiZilla's own window (`own`), otherwise as the system's notification.
pub async fn show<RT: Runtime>(app: &AppHandle<RT>, note: Note, own: bool) -> Result<(), String> {
    // MultiZilla's own window: desktops only (Android shows one window at a time, full screen)
    #[cfg(desktop)]
    if own {
        return popup(app, note);
    }
    #[cfg(mobile)]
    let _ = own;
    let pic = picture(note.icon.as_deref()).await;
    #[cfg(windows)]
    {
        // a debug build runs without its own app id (as the notification plugin knows): there
        // the plugin, which then borrows PowerShell's
        if !cfg!(debug_assertions) {
            let (app2, n, p) = (app.clone(), note.clone(), pic.clone());
            let done = tauri::async_runtime::spawn_blocking(move || toast(&app2, &n, p.as_deref())).await;
            match done {
                Ok(Ok(())) => return Ok(()),
                Ok(Err(e)) => log::warn!("toast: {e}"),
                Err(e) => log::warn!("toast: {e}"),
            }
        }
    }
    use tauri_plugin_notification::NotificationExt;
    let mut b = app.notification().builder().title(&note.title).body(&note.body);
    if let Some(p) = pic {
        b = b.icon(p.to_string_lossy().to_string());
    }
    b.show().map_err(|e| e.to_string())
}

/// Takes back `chat`'s notification: its messages were read (here or on another device), so
/// what it says is old news. Windows: the toast leaves the notification centre; MultiZilla's
/// own window closes when it shows that chat.
pub async fn withdraw<RT: Runtime>(app: &AppHandle<RT>, chat: String) {
    #[cfg(desktop)]
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.emit("notify-withdraw", &chat);
    }
    #[cfg(windows)]
    if !cfg!(debug_assertions) {
        let id = app.config().identifier.clone();
        let done = tauri::async_runtime::spawn_blocking(move || -> windows::core::Result<()> {
            use windows::core::HSTRING;
            use windows::UI::Notifications::ToastNotificationManager;
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
            // SAFETY: as in toast()
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let tag: String = chat.chars().take(64).collect();
            ToastNotificationManager::History()?.RemoveGroupedTagWithId(&HSTRING::from(tag), &HSTRING::from("chats"), &HSTRING::from(id))
        })
        .await;
        if let Ok(Err(e)) = done {
            log::debug!("withdraw toast: {e}");
        }
    }
    #[cfg(not(any(desktop, windows)))]
    let _ = (app, chat);
}

#[cfg(windows)]
static KEEP: std::sync::Mutex<Vec<windows::UI::Notifications::ToastNotification>> = std::sync::Mutex::new(Vec::new());

/// A Windows toast: tagged with the chat (it replaces that chat's previous one), the photo
/// as round app logo, a click opens the chat.
#[cfg(windows)]
fn toast<RT: Runtime>(app: &AppHandle<RT>, n: &Note, pic: Option<&std::path::Path>) -> windows::core::Result<()> {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    // SAFETY: joins this worker thread to the multithreaded COM apartment, as WinRT needs
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

    let image = pic
        .map(|p| {
            let url = format!("file:///{}", p.to_string_lossy().replace('\\', "/"));
            format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="{}"/>"#, esc(&url))
        })
        .unwrap_or_default();
    let xml = format!(
        r#"<toast launch="{}"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text>{image}</binding></visual></toast>"#,
        esc(&n.chat),
        esc(&n.title),
        esc(&n.body)
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let t = ToastNotification::CreateToastNotification(&doc)?;
    let tag: String = n.chat.chars().take(64).collect();
    t.SetTag(&HSTRING::from(tag))?;
    t.SetGroup(&HSTRING::from("chats"))?;
    let (app2, chat) = (app.clone(), n.chat.clone());
    t.Activated(&TypedEventHandler::new(move |_, _| {
        crate::open_from_notification(&app2, Some(&chat));
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app.config().identifier.as_str()))?.Show(&t)?;
    // the click only arrives while the toast object lives
    let mut keep = KEEP.lock().unwrap();
    keep.push(t);
    if keep.len() > 30 {
        keep.remove(0);
    }
    Ok(())
}

#[cfg(windows)]
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// MultiZilla's own notification: a small window bottom right (top right on macOS), above
/// everything, that doesn't take the focus. A new note replaces what it shows.
#[cfg(desktop)]
fn popup<RT: Runtime>(app: &AppHandle<RT>, note: Note) -> Result<(), String> {
    let payload = serde_json::to_string(&note).map_err(|e| e.to_string())?;
    if let Some(w) = app.get_webview_window(LABEL) {
        w.emit("notify-show", &note).map_err(|e| e.to_string())?;
        let _ = w.show();
        return Ok(());
    }
    let (w, h) = (360.0, 92.0);
    let mut b = tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App(format!("index.html#notify={}", urlencode(&payload)).into()))
        .title("MultiZilla")
        .inner_size(w, h)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .visible(true);
    if let Some(m) = app.primary_monitor().ok().flatten() {
        let wa = m.work_area();
        let scale = m.scale_factor();
        let (ww, wh) = (wa.size.width as f64 / scale, wa.size.height as f64 / scale);
        let (wx, wy) = (wa.position.x as f64 / scale, wa.position.y as f64 / scale);
        let y = if cfg!(target_os = "macos") { wy + 12.0 } else { wy + wh - h - 12.0 };
        b = b.position(wx + ww - w - 12.0, y);
    }
    b.build().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, allow(dead_code))]
fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn urlencode_keeps_json_whole() {
        let s = super::urlencode(r#"{"a":"é &"}"#);
        assert!(!s.contains('"') && !s.contains(' ') && !s.contains('&'));
        assert!(s.starts_with("%7B%22a%22"));
    }
}
