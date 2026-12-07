//! MultiZilla: Telegram and Discord side by side, in the style of ChatZilla.
//!
//! Rust keeps the connections (telegram.rs: TDLib; discord.rs: the Discord web app in a
//! hidden window) and the settings (config.rs); the interface (Svelte, src/) shows
//! everything and calls the commands below.

/// Marks a text that the frontend translates (tools/i18n.mjs collects these).
macro_rules! tr {
    ($s:literal) => {
        $s
    };
}

mod config;
mod discord;
mod format;
mod media;
mod model;
mod telegram;

use config::Config;
use discord::Discord;
use model::{split_key, Chat, Message, Net};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State};
use telegram::{parse_chat_id, parse_key_id, Telegram};

static STREAM: OnceLock<Arc<media::Stream>> = OnceLock::new();

/// The local video stream (see media.rs), once it runs.
pub fn stream() -> Option<&'static Arc<media::Stream>> {
    STREAM.get()
}

fn demo() -> bool {
    std::env::args().any(|a| a == "--demo")
}

struct App {
    cfg: Arc<Mutex<Config>>,
    tg: Arc<Telegram>,
    dc: Arc<Discord>,
}

type R<T> = Result<T, String>;

fn key(chat: &str) -> R<(Net, String)> {
    split_key(chat).map(|(n, id)| (n, id.to_string())).ok_or_else(|| format!("unknown chat {chat}"))
}

// ------------------------------------------------------------------ settings & start

/// Everything the interface needs at startup.
#[tauri::command]
fn get_state(app: State<App>) -> Value {
    let cfg = app.cfg.lock().unwrap();
    let mut chats: Vec<Chat> = app.tg.all_chats();
    chats.extend(app.dc.all_chats());
    json!({
        "config": cfg.values,
        "is_new": cfg.is_new,
        "networks": cfg.networks(),
        "has_token": config::read_token().is_some(),
        "has_keys": config::read_keyfile().is_some() || cfg.values.get("api_hash").and_then(|v| v.as_str()).map(|h| h.len() == 32).unwrap_or(false),
        "identity": {"tg": app.tg.identity(), "dc": app.dc.identity()},
        "chats": chats,
        "settings_dir": config::app_dir(),
        "demo": demo(),
        "stream_port": stream().map(|s| s.port),
        "language_arg": std::env::args().skip_while(|a| a != "--lang").nth(1),
    })
}

/// Saves settings (only the keys given).
#[tauri::command]
fn set_config(app: State<App>, values: Map<String, Value>) -> R<()> {
    let mut cfg = app.cfg.lock().unwrap();
    for (k, v) in values {
        cfg.values.insert(k, v);
    }
    cfg.save().map_err(|e| e.to_string())
}

/// Starts the networks you use (or the ones given, e.g. after the wizard).
///
/// Async on purpose (like `dc_start`): on Windows, creating a window (the hidden Discord
/// one) from a synchronous command deadlocks the app.
#[tauri::command]
async fn start_networks(app: State<'_, App>, networks: Option<Vec<String>>) -> R<()> {
    if demo() {
        return Ok(());
    }
    let nets = networks.unwrap_or_else(|| app.cfg.lock().unwrap().networks());
    if nets.iter().any(|n| n == "tg") {
        app.tg.start();
    }
    if nets.iter().any(|n| n == "dc") || config::read_token().is_some() {
        app.dc.start()?;
    }
    Ok(())
}

// ------------------------------------------------------------------ Telegram login

#[tauri::command]
fn tg_start(app: State<App>) {
    app.tg.start();
}

#[tauri::command]
fn tg_set_keys(app: State<App>, api_id: i64, api_hash: String) -> R<()> {
    if api_hash.trim().len() != 32 {
        return Err("api_hash has 32 characters".into());
    }
    app.tg.set_keys(api_id, api_hash.trim().to_string());
    Ok(())
}

#[tauri::command]
async fn tg_phone(app: State<'_, App>, phone: String, adding: bool) -> R<()> {
    app.tg.send_phone(phone, adding).await
}

#[tauri::command]
async fn tg_code(app: State<'_, App>, code: String, adding: bool) -> R<()> {
    app.tg.send_code(code, adding).await
}

#[tauri::command]
async fn tg_password(app: State<'_, App>, password: String, adding: bool) -> R<()> {
    app.tg.send_password(password, adding).await
}

#[tauri::command]
async fn tg_restart_login(app: State<'_, App>, adding: bool) -> R<()> {
    app.tg.restart_login(adding).await
}

#[tauri::command]
async fn tg_logout(app: State<'_, App>) -> R<()> {
    app.tg.logout().await
}

#[tauri::command]
fn tg_add_start(app: State<App>) -> R<()> {
    app.tg.start_adding()
}

#[tauri::command]
async fn tg_add_cancel(app: State<'_, App>) -> R<()> {
    app.tg.cancel_adding().await;
    Ok(())
}

#[tauri::command]
async fn tg_switch(app: State<'_, App>, account: String) -> R<()> {
    app.tg.switch_account(account).await;
    Ok(())
}

#[tauri::command]
fn identity(app: State<App>, net: String) -> Value {
    match net.as_str() {
        "tg" => json!(app.tg.identity()),
        _ => json!(app.dc.identity()),
    }
}

// ------------------------------------------------------------------ Discord

#[tauri::command]
async fn dc_start(app: State<'_, App>) -> R<()> {
    app.cfg.lock().unwrap().set_network("dc", true);
    app.dc.start()
}

#[tauri::command]
fn dc_logout(app: State<App>) {
    app.dc.logout();
}

#[tauri::command]
fn dc_show(app: State<App>) {
    app.dc.show_window();
}

/// From the agent in the Discord window (only allowed for discord.com).
#[tauri::command]
fn dc_event(app: State<App>, webview: tauri::Webview, payload: String) {
    if webview.label() == discord::LABEL {
        app.dc.on_event(&payload);
    }
}

// ------------------------------------------------------------------ chats & messages

#[tauri::command]
async fn open_chat(app: State<'_, App>, chat: String) -> R<Value> {
    let (net, id) = key(&chat)?;
    let (msgs, more) = match net {
        Net::Tg => {
            let (cid, topic) = parse_key_id(&id)?;
            app.tg.open_chat(cid, topic, 50).await?
        }
        Net::Dc => app.dc.open_chat(&id, None).await?,
    };
    Ok(json!({"messages": msgs, "more": more}))
}

#[tauri::command]
async fn load_older(app: State<'_, App>, chat: String, before: String) -> R<Value> {
    let (net, id) = key(&chat)?;
    let (msgs, more) = match net {
        Net::Tg => {
            let (cid, topic) = parse_key_id(&id)?;
            app.tg.history(cid, topic, parse_chat_id(&before)?, 50).await?
        }
        Net::Dc => app.dc.open_chat(&id, Some(before)).await?,
    };
    Ok(json!({"messages": msgs, "more": more}))
}

#[tauri::command]
async fn close_chat(app: State<'_, App>, chat: String) -> R<()> {
    let (net, id) = key(&chat)?;
    match net {
        Net::Tg => {
            let (cid, topic) = parse_key_id(&id)?;
            app.tg.close_chat(cid, topic).await
        }
        Net::Dc => app.dc.close_chat(&id),
    }
    Ok(())
}

#[tauri::command]
async fn send_text(app: State<'_, App>, chat: String, text: String, reply_to: Option<String>, silent: Option<bool>) -> R<Message> {
    let (net, id) = key(&chat)?;
    match net {
        Net::Tg => {
            let reply = reply_to.map(|r| parse_chat_id(&r)).transpose()?;
            let (cid, topic) = parse_key_id(&id)?;
            app.tg.send_text(cid, topic, text, reply, silent.unwrap_or(false)).await
        }
        Net::Dc => app.dc.send_text(&id, text, reply_to).await,
    }
}

#[tauri::command]
async fn edit_text(app: State<'_, App>, chat: String, id: String, text: String) -> R<Message> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.edit_text(parse_key_id(&cid)?.0, parse_chat_id(&id)?, text).await,
        Net::Dc => app.dc.edit_text(&cid, &id, text).await,
    }
}

#[tauri::command]
async fn delete_messages(app: State<'_, App>, chat: String, ids: Vec<String>, revoke: bool) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => {
            let ids = ids.iter().map(|i| parse_chat_id(i)).collect::<R<Vec<i64>>>()?;
            app.tg.delete(parse_key_id(&cid)?.0, ids, revoke).await
        }
        Net::Dc => app.dc.delete(&cid, ids).await,
    }
}

#[tauri::command]
async fn react(app: State<'_, App>, chat: String, id: String, emoji: String, add: bool) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.react(parse_key_id(&cid)?.0, parse_chat_id(&id)?, emoji, add).await,
        Net::Dc => app.dc.react(&cid, &id, &emoji, add).await,
    }
}

#[tauri::command]
async fn mark_read(app: State<'_, App>, chat: String, ids: Vec<String>) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => {
            let ids = ids.iter().map(|i| parse_chat_id(i)).collect::<R<Vec<i64>>>()?;
            app.tg.mark_read(parse_key_id(&cid)?.0, ids).await
        }
        Net::Dc => {
            if let Some(last) = ids.last() {
                app.dc.mark_read(&cid, last);
            }
            Ok(())
        }
    }
}

#[tauri::command]
async fn typing(app: State<'_, App>, chat: String) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.typing(parse_key_id(&cid)?.0).await,
        Net::Dc => app.dc.typing(&cid),
    }
    Ok(())
}

#[tauri::command]
async fn set_pinned(app: State<'_, App>, chat: String, pinned: bool) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.set_pinned(parse_key_id(&cid)?.0, pinned).await,
        Net::Dc => {
            app.dc.set_pinned(&cid, pinned);
            Ok(())
        }
    }
}

#[tauri::command]
async fn set_muted(app: State<'_, App>, chat: String, seconds: i32) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.set_muted(parse_key_id(&cid)?.0, seconds).await,
        Net::Dc => app.dc.act("mute", Some(&cid), &json!({"seconds": seconds})).await.map(|_| ()),
    }
}

#[tauri::command]
async fn pin_message(app: State<'_, App>, chat: String, id: String, pin: bool) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.pin_message(parse_key_id(&cid)?.0, parse_chat_id(&id)?, pin).await,
        Net::Dc => app.dc.pin_message(&cid, &id, pin).await,
    }
}

/// A Telegram file (photo, attachment): its local path once downloaded. wait: until done.
#[tauri::command]
async fn download(app: State<'_, App>, file: String, wait: Option<bool>) -> R<Option<String>> {
    let id: i32 = file.parse().map_err(|_| "bad file id".to_string())?;
    app.tg.download(id, wait.unwrap_or(false)).await
}

/// Everything else the interface can ask a network: `op` with arguments (see
/// telegram_more.rs and discord_more.rs). `chat` is the tab's chat, or `net` without one.
#[tauri::command]
async fn act(app: State<'_, App>, op: String, chat: Option<String>, net: Option<String>, args: Option<Value>) -> R<Value> {
    let args = args.unwrap_or(Value::Null);
    let (n, id) = match &chat {
        Some(c) => {
            let (n, id) = key(c)?;
            (n, Some(id))
        }
        None => (if net.as_deref() == Some("dc") { Net::Dc } else { Net::Tg }, None),
    };
    match n {
        Net::Tg => {
            let c = id.as_deref().map(parse_key_id).transpose()?;
            app.tg.act(&op, c, &args).await
        }
        Net::Dc => app.dc.act(&op, id.as_deref(), &args).await,
    }
}

// ------------------------------------------------------------------ files

/// Bytes from the interface (a recording, a pasted image) as a temporary file: its path.
#[tauri::command]
fn save_temp(data: String, name: String) -> R<String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    media::save_temp(&bytes, &name).map(|p| p.to_string_lossy().to_string())
}

/// Save as…: a local file (Telegram) or an https url (Discord) to where you chose.
#[tauri::command]
async fn save_file(src: String, dst: String) -> R<()> {
    if src.starts_with("https://") {
        media::fetch_to(&src, std::path::Path::new(&dst)).await
    } else {
        std::fs::copy(&src, &dst).map(|_| ()).map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn write_text(path: String, text: String) -> R<()> {
    media::write_text(std::path::Path::new(&path), &text)
}

/// A file you chose to import (Google Contacts CSV or vCard).
#[tauri::command]
fn read_text(path: String) -> R<String> {
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if meta.len() > 50 * 1024 * 1024 {
        return Err("file too large".into());
    }
    std::fs::read_to_string(&path).map_err(|e| e.to_string())
}

/// Small JSON files of MultiZilla's own in the settings folder: contacts, geocache, friends.
#[tauri::command]
fn store_get(name: String) -> Value {
    if !matches!(name.as_str(), "contacts" | "geocache" | "friends") {
        return Value::Null;
    }
    std::fs::read_to_string(config::app_dir().join(format!("{name}.json")))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
}

#[tauri::command]
fn store_set(name: String, value: Value) -> R<()> {
    if !matches!(name.as_str(), "contacts" | "geocache" | "friends") {
        return Err("unknown store".into());
    }
    let path = config::app_dir().join(format!("{name}.json"));
    if value.is_null() {
        let _ = std::fs::remove_file(path);
        return Ok(());
    }
    config::write_atomic(&path, serde_json::to_string(&value).map_err(|e| e.to_string())?.as_bytes()).map_err(|e| e.to_string())
}

#[tauri::command]
async fn geocode(address: String) -> R<Option<(f64, f64)>> {
    media::geocode(&address).await
}

/// Opening this file may run something: the interface asks first.
#[tauri::command]
fn is_risky(path: String) -> bool {
    media::risky(&path)
}

#[tauri::command]
fn log_path(app: tauri::AppHandle) -> Option<String> {
    app.path().app_log_dir().ok().map(|d| d.join("multizilla.log").to_string_lossy().to_string())
}

// ------------------------------------------------------------------ tray

struct Tray {
    icon: TrayIcon,
    notify: CheckMenuItem<tauri::Wry>,
    plain: tauri::image::Image<'static>,
    dotted: tauri::image::Image<'static>,
}

/// The app icon with a red dot top right: there are unread messages.
fn with_dot(img: &tauri::image::Image<'_>) -> tauri::image::Image<'static> {
    let (w, h) = (img.width(), img.height());
    let mut px = img.rgba().to_vec();
    let r = w.min(h) as f32 * 0.22;
    let (cx, cy) = (w as f32 - r - 0.5, r + 0.5);
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            if d <= r + 1.0 {
                let i = ((y * w + x) * 4) as usize;
                let (cr, cg, cb) = if d <= r - 1.2 { (0xE0, 0x24, 0x24) } else { (0xFF, 0xFF, 0xFF) };
                px[i] = cr;
                px[i + 1] = cg;
                px[i + 2] = cb;
                px[i + 3] = 0xFF;
            }
        }
    }
    tauri::image::Image::new_owned(px, w, h)
}

/// Unread count on the tray icon (a red dot and the number in the tooltip).
#[tauri::command]
fn set_tray(app: tauri::AppHandle, unread: i64, notify: bool, tooltip: String) {
    if let Some(t) = app.try_state::<Tray>() {
        let _ = t.icon.set_icon(Some(if unread > 0 { t.dotted.clone() } else { t.plain.clone() }));
        let _ = t.icon.set_tooltip(Some(tooltip));
        let _ = t.notify.set_checked(notify);
    }
}

#[tauri::command]
fn quit(app: tauri::AppHandle) {
    app.exit(0);
}

/// Linux: a tray icon only works with (ayatana-)appindicator; without it Tauri would stop.
fn tray_possible() -> bool {
    #[cfg(target_os = "linux")]
    {
        ["libayatana-appindicator3.so.1", "libappindicator3.so.1", "libayatana-appindicator3.so", "libappindicator3.so"]
            .iter()
            // SAFETY: only loads the library to see that it is there; nothing in it is called
            .any(|name| unsafe { libloading::Library::new(name) }.is_ok())
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    if !tray_possible() {
        log::warn!("no tray icon: appindicator is not installed");
        return Ok(());
    }
    let show = MenuItem::with_id(app, "show", "MultiZilla", true, None::<&str>)?;
    let next = MenuItem::with_id(app, "next", "Next unread chat", true, None::<&str>)?;
    let notify = CheckMenuItem::with_id(app, "notify", "Notifications", true, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &next, &notify, &PredefinedMenuItem::separator(app)?, &quit])?;
    let plain = app.default_window_icon().cloned().map(|i| i.to_owned()).unwrap_or_else(|| tauri::image::Image::new_owned(vec![0; 4], 1, 1));
    let dotted = with_dot(&plain);
    let icon = TrayIconBuilder::with_id("main")
        .icon(plain.clone())
        .tooltip("MultiZilla")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| {
            let id = e.id().as_ref().to_string();
            if id == "quit" {
                app.exit(0);
                return;
            }
            show_main(app);
            let _ = app.emit("tray", json!({"action": id}));
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    app.manage(Tray { icon, notify, plain, dotted });
    Ok(())
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir { file_name: Some("multizilla".into()) }),
                ])
                .max_file_size(2_000_000)
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .setup(|app| {
            let cfg = Arc::new(Mutex::new(Config::load()));
            let handle = app.handle().clone();
            let tg = Telegram::new(handle.clone(), cfg.clone());
            app.manage(App { tg: tg.clone(), dc: Discord::new(handle, cfg.clone()), cfg });
            if let Err(e) = build_tray(app) {
                log::warn!("no tray icon: {e}");
            }
            // videos play while they download
            let ensure: media::Ensure = Arc::new(move |file, offset, len| {
                let tg = tg.clone();
                Box::pin(async move { tg.ensure_range(file, offset, len).await })
            });
            tauri::async_runtime::spawn(async move {
                if let Some(s) = media::start_stream(ensure).await {
                    let _ = STREAM.set(s);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_config,
            start_networks,
            tg_start,
            tg_set_keys,
            tg_phone,
            tg_code,
            tg_password,
            tg_restart_login,
            tg_logout,
            tg_add_start,
            tg_add_cancel,
            tg_switch,
            identity,
            dc_start,
            dc_logout,
            dc_show,
            dc_event,
            open_chat,
            load_older,
            close_chat,
            send_text,
            edit_text,
            delete_messages,
            react,
            mark_read,
            typing,
            set_pinned,
            set_muted,
            pin_message,
            download,
            act,
            save_temp,
            save_file,
            write_text,
            read_text,
            store_get,
            store_set,
            geocode,
            is_risky,
            log_path,
            set_tray,
            quit,
        ])
        .run(tauri::generate_context!())
        .expect("error while running MultiZilla");
}
