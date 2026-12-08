//! MultiZilla: Telegram, Discord, Matrix and IRC side by side, in the style of ChatZilla.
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

mod actions;
mod config;
mod discord;
mod format;
mod irc;
mod matrix;
mod media;
mod notify;
mod plugins;
mod spell;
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

/// When this build was made (build.rs; toolsuild.bat passes the local time).
pub const BUILD_TIME: &str = env!("MZ_BUILD_TIME");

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
    plugins: Arc<plugins::Plugins>,
}

type R<T> = Result<T, String>;

fn key(chat: &str) -> R<(Net, String)> {
    split_key(chat).map(|(n, id)| (n, id.to_string())).ok_or_else(|| format!("unknown chat {chat}"))
}

// ------------------------------------------------------------------ settings & start

/// Everything the interface needs at startup.
#[tauri::command]
fn get_state(app: State<App>) -> Value {
    // the plugins first: they read the settings themselves, and the settings lock is not
    // re-entrant (holding it here while they ask for it again froze the start)
    let plugins = app.plugins.describe();
    let mut chats: Vec<Chat> = app.tg.all_chats();
    chats.extend(app.dc.all_chats());
    chats.extend(app.plugins.all_chats());
    let mut identity = app.plugins.identities();
    identity.insert("tg".into(), json!(app.tg.identity()));
    identity.insert("dc".into(), json!(app.dc.identity()));
    let cfg = app.cfg.lock().unwrap();
    json!({
        "config": cfg.values,
        "is_new": cfg.is_new,
        "networks": cfg.networks(),
        "has_token": config::read_token().is_some(),
        "has_keys": config::read_keyfile().is_some() || cfg.values.get("api_hash").and_then(|v| v.as_str()).map(|h| h.len() == 32).unwrap_or(false),
        "identity": identity,
        "plugins": plugins,
        "chats": chats,
        "settings_dir": config::app_dir(),
        "demo": demo(),
        "stream_port": stream().map(|s| s.port),
        "language_arg": std::env::args().skip_while(|a| a != "--lang").nth(1),
        "version": env!("CARGO_PKG_VERSION"),
        "build_time": BUILD_TIME,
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

/// (Re)connects the IRC servers in the settings (after changing them in Preferences).
/// IRC is a built-in plugin, so this is the same as starting a plugin.
#[tauri::command]
fn irc_start(app: State<App>) -> R<()> {
    app.plugins.start(irc::ID)
}

#[tauri::command]
fn irc_stop(app: State<App>) {
    app.plugins.stop(irc::ID);
}

/// An IRC server out of the settings at once: its channels and kept messages forgotten, the
/// other servers reconnected (IRC off when none is left).
#[tauri::command]
fn irc_remove_server(app: State<App>, id: String) -> R<()> {
    let left = {
        let mut cfg = app.cfg.lock().unwrap();
        if !irc::remove_server(&mut cfg, &id) {
            return Err(format!("IRC: {}: {id}", tr!("no such server")));
        }
        let left = irc::has_servers(&cfg);
        if !left {
            cfg.set_network(irc::ID, false);
        }
        cfg.save().map_err(|e| e.to_string())?;
        left
    };
    app.plugins.forget(&format!("{}:{id}/", irc::ID));
    if left {
        app.plugins.start(irc::ID)
    } else {
        app.plugins.stop(irc::ID);
        Ok(())
    }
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
    let irc_servers = irc::has_servers(&app.cfg.lock().unwrap());
    if nets.iter().any(|n| n == irc::ID) && irc_servers {
        app.plugins.start(irc::ID)?;
    }
    app.plugins.start_all();
    if nets.iter().any(|n| n == "dc") || config::read_token().is_some() {
        app.dc.start()?;
    }
    Ok(())
}

// ------------------------------------------------------------------ plugins

/// The plugins found, their settings and state (Preferences › Plugins).
#[tauri::command]
fn plugins_list(app: State<App>) -> Value {
    app.plugins.describe()
}

/// (Re)starts a plugin, e.g. after its settings changed.
#[tauri::command]
fn plugin_start(app: State<App>, id: String) -> R<()> {
    app.plugins.start(&id)
}

#[tauri::command]
fn plugin_stop(app: State<App>, id: String) {
    app.plugins.stop(&id);
}

/// The answer to "a new plugin was found: activate it?": stored, and started if yes.
#[tauri::command]
fn plugin_decide(app: State<App>, id: String, enable: bool) -> R<()> {
    app.plugins.decide(&id, enable)
}

/// One more account of a plugin (a second Matrix account): its id.
#[tauri::command]
fn plugin_add_account(app: State<App>, of: String) -> R<String> {
    app.plugins.add_account(&of)
}

/// An account of a plugin away (logged out, session and chats gone).
#[tauri::command]
async fn plugin_remove_account(app: State<'_, App>, id: String) -> R<()> {
    let plugins = app.plugins.clone();
    plugins.remove_account(&id).await
}

/// The plugins folder in the settings folder, made if needed: its path.
#[tauri::command]
fn plugins_folder() -> R<String> {
    let dir = plugins::folders().remove(0);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().to_string())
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

/// Log in with the QR code (`phone` false) or with phone number and code.
#[tauri::command]
async fn tg_login_with(app: State<'_, App>, phone: bool, adding: bool) -> R<()> {
    app.tg.login_with(phone, adding).await
}

#[tauri::command]
async fn tg_restart_login(app: State<'_, App>, adding: bool) -> R<()> {
    app.tg.restart_login(adding).await
}

/// A Telegram account out of MultiZilla (logged out at Telegram, its data here deleted).
/// The answer: whether the logout at Telegram itself worked.
#[tauri::command]
async fn tg_remove_account(app: State<'_, App>, account: String) -> R<bool> {
    app.tg.remove_account(account).await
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
        "dc" => json!(app.dc.identity()),
        other => json!(app.plugins.identities().get(other)),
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
    if app.plugins.owns(&chat).is_some() {
        let (msgs, more) = app.plugins.open_chat(&chat).await?;
        return Ok(json!({"messages": msgs, "more": more}));
    }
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
    if app.plugins.owns(&chat).is_some() {
        let (msgs, more) = app.plugins.load_older(&chat, &before).await?;
        return Ok(json!({"messages": msgs, "more": more}));
    }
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
    if app.plugins.owns(&chat).is_some() {
        app.plugins.notify(&chat, "close_chat");
        return Ok(());
    }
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
    if app.plugins.owns(&chat).is_some() {
        return app.plugins.send_text(&chat, text, reply_to).await;
    }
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
    if app.plugins.owns(&chat).is_some() {
        app.plugins.ask(&chat, "edit", json!({"id": id, "text": text})).await?;
        let mut m = Message { chat: chat.clone(), id, html: format::linkify(&text), text, out: true, edited: true, kind: "msg".into(), ..Default::default() };
        m.date = chrono::Utc::now().timestamp();
        return Ok(m);
    }
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.edit_text(parse_key_id(&cid)?.0, parse_chat_id(&id)?, text).await,
        Net::Dc => app.dc.edit_text(&cid, &id, text).await,
    }
}

#[tauri::command]
async fn delete_messages(app: State<'_, App>, chat: String, ids: Vec<String>, revoke: bool) -> R<()> {
    if app.plugins.owns(&chat).is_some() {
        return app.plugins.ask(&chat, "delete", json!({"ids": ids, "revoke": revoke})).await.map(|_| ());
    }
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
    if app.plugins.owns(&chat).is_some() {
        return app.plugins.ask(&chat, "react", json!({"id": id, "emoji": emoji, "add": add})).await.map(|_| ());
    }
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.react(parse_key_id(&cid)?.0, parse_chat_id(&id)?, emoji, add).await,
        Net::Dc => app.dc.react(&cid, &id, &emoji, add).await,
    }
}

#[tauri::command]
async fn mark_read(app: State<'_, App>, chat: String, ids: Vec<String>) -> R<()> {
    if app.plugins.owns(&chat).is_some() {
        app.plugins.mark_read(&chat, &ids);
        return Ok(());
    }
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
    if app.plugins.owns(&chat).is_some() {
        app.plugins.notify(&chat, "typing");
        return Ok(());
    }
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.typing(parse_key_id(&cid)?.0).await,
        Net::Dc => app.dc.typing(&cid),
    }
    Ok(())
}

#[tauri::command]
async fn set_pinned(app: State<'_, App>, chat: String, pinned: bool) -> R<()> {
    if app.plugins.owns(&chat).is_some() {
        return app.plugins.ask(&chat, "set_pinned", json!({"pinned": pinned})).await.map(|_| ());
    }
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
    if app.plugins.owns(&chat).is_some() {
        return app.plugins.ask(&chat, "set_muted", json!({"seconds": seconds})).await.map(|_| ());
    }
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.set_muted(parse_key_id(&cid)?.0, seconds).await,
        Net::Dc => app.dc.act("mute", Some(&cid), &json!({"seconds": seconds})).await.map(|_| ()),
    }
}

#[tauri::command]
async fn pin_message(app: State<'_, App>, chat: String, id: String, pin: bool) -> R<()> {
    if app.plugins.owns(&chat).is_some() {
        return app.plugins.ask(&chat, "pin_message", json!({"id": id, "pin": pin})).await.map(|_| ());
    }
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
    // a plugin's chat, or a plugin's network without a chat ("chat": null)
    if let Some(target) = chat.as_deref().or(net.as_deref()).filter(|k| app.plugins.owns(k).is_some()) {
        return app.plugins.ask(target, "act", json!({"op": op, "args": args.unwrap_or(Value::Null), "chat": null})).await;
    }
    let args = args.unwrap_or(Value::Null);
    let (n, id) = match &chat {
        Some(c) => {
            let (n, id) = key(c)?;
            (n, Some(id))
        }
        None => (
            match net.as_deref() {
                Some("dc") => Net::Dc,
                _ => Net::Tg,
            },
            None,
        ),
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

/// Save as…: a local file (Telegram) or an https url (Discord) to where you chose. A name
/// without extension gets the one of the file itself. Returns where it went.
#[tauri::command]
async fn save_file(src: String, dst: String) -> R<String> {
    let mut dst = std::path::PathBuf::from(dst);
    if dst.extension().is_none() {
        let bare = src.split(['?', '#']).next().unwrap_or(&src);
        if let Some(ext) = std::path::Path::new(bare).extension() {
            dst.set_extension(ext);
        }
    }
    if src.starts_with("https://") {
        media::fetch_to(&src, &dst).await?;
    } else {
        std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
    }
    Ok(dst.to_string_lossy().to_string())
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
    if !matches!(name.as_str(), "contacts" | "geocache" | "friends" | "sent") {
        return Value::Null;
    }
    std::fs::read_to_string(config::app_dir().join(format!("{name}.json")))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null)
}

#[tauri::command]
fn store_set(name: String, value: Value) -> R<()> {
    if !matches!(name.as_str(), "contacts" | "geocache" | "friends" | "sent") {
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

/// Opens MultiZilla's own files with the program Windows (or the desktop) has for them: the
/// log, the settings file, the settings folder. From Rust, because the log folder is outside
/// the folders the interface may open (that gave "not allowed").
#[tauri::command]
fn open_own(app: tauri::AppHandle, what: String) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    let path = match what.as_str() {
        "log" => app.path().app_log_dir().map_err(|e| e.to_string())?.join("multizilla.log"),
        "log_dir" => app.path().app_log_dir().map_err(|e| e.to_string())?,
        "settings" => config::app_dir().join("config.json"),
        "settings_dir" => config::app_dir(),
        _ => return Err(format!("unknown: {what}")),
    };
    if !path.exists() {
        return Err(format!("{} does not exist", path.display()));
    }
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ notifications

/// A notification (see notify.rs): the system's own, or MultiZilla's own window (`own`).
/// Async: MultiZilla's own creates a window, which deadlocks a synchronous command on Windows.
#[tauri::command]
async fn notify(app: tauri::AppHandle, note: notify::Note, own: bool) -> R<()> {
    notify::show(&app, note, own).await
}

/// From MultiZilla's own notification window: clicked (open `chat`) or done (closed, timed out).
#[tauri::command]
fn notify_done(app: tauri::AppHandle, webview: tauri::Webview, chat: Option<String>) {
    if webview.label() != notify::LABEL {
        return;
    }
    if chat.is_some() {
        open_from_notification(&app, chat.as_deref());
    } else if let Some(w) = app.get_webview_window(notify::LABEL) {
        let _ = w.hide();
    }
}

/// A notification was clicked: MultiZilla to the front, with that chat open.
pub(crate) fn open_from_notification(app: &tauri::AppHandle, chat: Option<&str>) {
    if let Some(w) = app.get_webview_window(notify::LABEL) {
        let _ = w.hide();
    }
    show_main(app);
    if let Some(chat) = chat {
        let _ = app.emit_to("main", "open-chat", json!({"chat": chat}));
    }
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

/// A red badge with the number in white (9+ above nine), for the taskbar button.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn badge(n: i64) -> tauri::image::Image<'static> {
    // 3×5 digits, each row 3 bits (left = 4); the last one is the plus of "9+"
    const DIGITS: [[u8; 5]; 11] = [
        [7, 5, 5, 5, 7], [2, 6, 2, 2, 7], [7, 1, 7, 4, 7], [7, 1, 3, 1, 7], [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7], [7, 4, 7, 5, 7], [7, 1, 1, 2, 2], [7, 5, 7, 5, 7], [7, 5, 7, 1, 7], [0, 2, 7, 2, 0],
    ];
    const S: u32 = 32;
    let mut px = vec![0u8; (S * S * 4) as usize];
    let c = (S as f32 - 1.0) / 2.0;
    for y in 0..S {
        for x in 0..S {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let i = ((y * S + x) * 4) as usize;
            if d <= c + 0.5 {
                let (r, g, b) = if d <= c - 1.5 { (0xE0, 0x24, 0x24) } else { (0xFF, 0xFF, 0xFF) };
                px[i..i + 4].copy_from_slice(&[r, g, b, 0xFF]);
            }
        }
    }
    let glyphs: Vec<usize> = if n > 9 { vec![9, 10] } else { vec![n.max(0) as usize] };
    let scale: u32 = if glyphs.len() == 1 { 4 } else { 3 };
    let (gw, gh) = (3 * scale, 5 * scale);
    let total = glyphs.len() as u32 * gw + (glyphs.len() as u32 - 1) * scale;
    let (x0, y0) = ((S - total) / 2, (S - gh) / 2);
    for (k, g) in glyphs.iter().enumerate() {
        let gx = x0 + k as u32 * (gw + scale);
        for (row, bits) in DIGITS[*g].iter().enumerate() {
            for col in 0..3u32 {
                if bits & (4 >> col) == 0 {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let (x, y) = (gx + col * scale + dx, y0 + row as u32 * scale + dy);
                        let i = ((y * S + x) * 4) as usize;
                        px[i..i + 4].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
                    }
                }
            }
        }
    }
    tauri::image::Image::new_owned(px, S, S)
}

/// Unread count on the tray icon (a red dot and the number in the tooltip) and on the
/// taskbar button (a badge with the number; Windows: overlay icon, elsewhere the badge count).
#[tauri::command]
fn set_tray(app: tauri::AppHandle, unread: i64, notify: bool, tooltip: String) {
    if let Some(t) = app.try_state::<Tray>() {
        let _ = t.icon.set_icon(Some(if unread > 0 { t.dotted.clone() } else { t.plain.clone() }));
        let _ = t.icon.set_tooltip(Some(tooltip));
        let _ = t.notify.set_checked(notify);
    }
    if let Some(w) = app.get_webview_window("main") {
        #[cfg(target_os = "windows")]
        let _ = w.set_overlay_icon(if unread > 0 { Some(badge(unread)) } else { None });
        #[cfg(not(target_os = "windows"))]
        let _ = w.set_badge_count(if unread > 0 { Some(unread) } else { None });
    }
}

// ------------------------------------------------------------------ spelling (Windows)

/// The languages Windows can check (BCP 47 tags); an error where there is no spell checker.
#[tauri::command]
async fn spell_languages() -> R<Vec<String>> {
    tauri::async_runtime::spawn_blocking(spell::languages).await.map_err(|e| e.to_string())?
}

/// The errors in `text`, in whichever of `langs` fits it best.
#[tauri::command]
async fn spell_check(text: String, langs: Vec<String>) -> R<spell::Checked> {
    tauri::async_runtime::spawn_blocking(move || spell::check(text, langs)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn spell_suggest(word: String, lang: String) -> R<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || spell::suggest(word, lang)).await.map_err(|e| e.to_string())?
}

/// Add the word to the dictionary of Windows, or (`ignore`) only accept it until MultiZilla closes.
#[tauri::command]
async fn spell_learn(word: String, lang: String, ignore: bool) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || spell::learn(word, lang, ignore)).await.map_err(|e| e.to_string())?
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
    #[allow(unused_mut)]
    let mut builder = TrayIconBuilder::with_id("main");
    // In the Flatpak the desktop's panel can't read the sandbox's own runtime folder, where
    // the icon picture is written by default; $XDG_RUNTIME_DIR/app/<id> is shared with it.
    #[cfg(target_os = "linux")]
    if let (Ok(id), Ok(run)) = (std::env::var("FLATPAK_ID"), std::env::var("XDG_RUNTIME_DIR")) {
        builder = builder.temp_dir_path(std::path::Path::new(&run).join("app").join(id).join("tray-icon"));
    }
    let icon = builder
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
            // a click shows the window, the next one hides it again
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                let app = tray.app_handle();
                let shown = app
                    .get_webview_window("main")
                    .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
                    .unwrap_or(false);
                if shown {
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = w.hide();
                    }
                } else {
                    show_main(app);
                }
            }
        })
        .build(app)?;
    app.manage(Tray { icon, notify, plain, dotted });
    Ok(())
}

/// The cursor is on the taskbar (outside the work area of its screen): a minimize that
/// happens now comes from clicking MultiZilla's taskbar button.
fn cursor_on_taskbar(app: &tauri::AppHandle) -> bool {
    let Ok(c) = app.cursor_position() else { return false };
    let Ok(Some(m)) = app.monitor_from_point(c.x, c.y) else { return false };
    let wa = m.work_area();
    let (x, y) = (c.x as i64, c.y as i64);
    let inside = x >= wa.position.x as i64
        && y >= wa.position.y as i64
        && x < wa.position.x as i64 + wa.size.width as i64
        && y < wa.position.y as i64 + wa.size.height as i64;
    !inside
}

/// Minimizing: the taskbar button toggles, as for every Windows program (a click shows
/// MultiZilla, the next one minimizes it), and that minimize stays on the taskbar: never to
/// the tray, or the button you just clicked would vanish. The minimize button of the window
/// goes to the tray when the preference says so.
fn on_minimized(app: &tauri::AppHandle, w: &tauri::Window) {
    if cursor_on_taskbar(app) {
        return;
    }
    let to_tray = app.state::<App>().cfg.lock().unwrap().values.get("minimize_to_tray").and_then(|v| v.as_bool()).unwrap_or(false);
    if to_tray {
        let _ = w.hide();
    }
}

/// You opened MultiZilla: its notifications have done their job, take them away (Windows:
/// from the action centre; Linux: the ones still on screen).
fn clear_notifications(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window(notify::LABEL) {
        let _ = w.hide();
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        // SAFETY: joins this (short-lived) thread to the multithreaded COM apartment, as WinRT needs
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let id = windows::core::HSTRING::from(app.config().identifier.as_str());
        if let Err(e) = windows::UI::Notifications::ToastNotificationManager::History().and_then(|h| h.ClearWithId(&id)) {
            log::debug!("clearing notifications: {e}");
        }
    }
    #[cfg(not(windows))]
    {
        use tauri_plugin_notification::NotificationExt;
        let _ = app.notification().remove_all_active();
    }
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
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .setup(|app| {
            log::info!("MultiZilla {} (built {BUILD_TIME})", env!("CARGO_PKG_VERSION"));
            let cfg = Arc::new(Mutex::new(Config::load()));
            let handle = app.handle().clone();
            let tg = Telegram::new(handle.clone(), cfg.clone());
            let plugins = plugins::Plugins::new(handle.clone(), cfg.clone());
            app.manage(App { tg: tg.clone(), dc: Discord::new(handle, cfg.clone()), plugins, cfg });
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
        .on_window_event(|w, e| {
            if w.label() != "main" {
                return;
            }
            match e {
                tauri::WindowEvent::Resized(_) if w.is_minimized().unwrap_or(false) => on_minimized(w.app_handle(), w),
                tauri::WindowEvent::Focused(true) => {
                    // off the window's own thread: the WinRT call may take a moment
                    let app = w.app_handle().clone();
                    std::thread::spawn(move || clear_notifications(&app));
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            plugins_list,
            plugin_start,
            plugin_decide,
            plugin_stop,
            plugin_add_account,
            plugin_remove_account,
            plugins_folder,
            set_config,
            start_networks,
            tg_start,
            tg_set_keys,
            tg_phone,
            tg_code,
            tg_password,
            tg_restart_login,
            tg_login_with,
            tg_remove_account,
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
            open_own,
            irc_start,
            irc_stop,
            irc_remove_server,
            notify,
            notify_done,
            spell_languages,
            spell_check,
            spell_suggest,
            spell_learn,
            quit,
        ])
        .build(tauri::generate_context!())
        .expect("error while running MultiZilla")
        .run(|app, event| {
            // plugins are programs of their own: on Windows they would outlive MultiZilla
            if let tauri::RunEvent::Exit = event {
                if let Some(a) = app.try_state::<App>() {
                    a.plugins.stop_all();
                    a.plugins.save_history();
                }
            }
        });
}
