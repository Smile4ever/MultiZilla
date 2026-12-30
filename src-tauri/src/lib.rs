//! MultiZilla: Telegram, Discord, Matrix and IRC side by side, in the style of ChatZilla.
//!
//! Rust keeps the connections (plugins.rs: every network is a plugin program of its own,
//! Telegram in plugins/telegram, Discord, IRC and Matrix next to it) and the settings
//! (config.rs); the interface (Svelte, src/) shows everything and calls the commands below.

/// Marks a text that the frontend translates (tools/i18n.mjs collects these).
macro_rules! tr {
    ($s:literal) => {
        $s
    };
}

mod autostart;
mod config;
mod crash;
// shared with the plugin programs (plugins/discord): crates/mz-core
use mz_core::{actions, format, model};
mod links;
mod media;
mod notify;
mod plugins;
mod process;
mod spell;
mod tgkeys;
mod themes;
mod update;

use config::Config;
use model::{Chat, Message};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex, OnceLock};
// the tray icon and its menu: desktops only (Android has neither)
#[cfg(desktop)]
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
#[cfg(desktop)]
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

/// The engine that shows the interface: the system WebView (WebView2, WebKitGTK, WKWebView),
/// or on Windows the Servo engine (experimental, see crates/tauri-runtime-servo), as the
/// setting "engine" says ("servo"); read once at the start, a change counts from the next.
#[cfg(windows)]
type Servo = tauri_runtime_servo::ServoRuntime<tauri::EventLoopMessage>;

static SERVO: OnceLock<bool> = OnceLock::new();

fn uses_servo() -> bool {
    SERVO.get().copied().unwrap_or(false)
}

/// The engine's name (and version, where it says) for About.
fn engine() -> String {
    if uses_servo() {
        return "Servo".into();
    }
    let name = if cfg!(windows) {
        "WebView2"
    } else if cfg!(target_os = "macos") {
        "WKWebView"
    } else if cfg!(target_os = "android") {
        "Android System WebView"
    } else {
        "WebKitGTK"
    };
    match tauri::webview_version() {
        Ok(version) => format!("{name} {version}"),
        Err(_) => name.into(),
    }
}

/// When this build was made: tools\build.bat passes the local time in MZ_BUILD_TIME (read
/// here, not in build.rs, so a new minute recompiles only this crate), otherwise the time
/// build.rs last ran.
pub const BUILD_TIME: &str = match option_env!("MZ_BUILD_TIME") {
    Some(t) => t,
    None => env!("MZ_BUILD_STAMP"),
};

static STREAM: OnceLock<Arc<media::Stream>> = OnceLock::new();

/// The local video stream (see media.rs), once it runs.
pub fn stream() -> Option<&'static Arc<media::Stream>> {
    STREAM.get()
}

/// Demo mode: `--demo`, or MZ_DEMO=1 (Android has no arguments: MainActivity sets it for
/// `adb shell am start -n org.itsafeature.MultiZilla/.MainActivity --ez demo true`).
fn demo() -> bool {
    std::env::args().any(|a| a == "--demo") || std::env::var("MZ_DEMO").is_ok_and(|v| v == "1")
}

struct App {
    cfg: Arc<Mutex<Config>>,
    /// every network, Telegram included (plugins/telegram)
    plugins: Arc<plugins::Plugins>,
}

type R<T> = Result<T, String>;


// ------------------------------------------------------------------ settings & start

/// Everything the interface needs at startup.
#[tauri::command]
fn get_state(app: State<App>) -> Value {
    // the plugins first: they read the settings themselves, and the settings lock is not
    // re-entrant (holding it here while they ask for it again froze the start)
    let plugins = app.plugins.describe();
    let chats: Vec<Chat> = app.plugins.all_chats();
    let identity = app.plugins.identities();
    let cfg = app.cfg.lock().unwrap();
    json!({
        "config": cfg.values,
        "is_new": cfg.is_new,
        "networks": cfg.networks(),
        "has_token": config::discord_logged_in(),
        "identity": identity,
        "plugins": plugins,
        "chats": chats,
        "settings_dir": config::app_dir(),
        "demo": demo(),
        "stream_port": stream().map(|s| s.port),
        "language_arg": std::env::args().skip_while(|a| a != "--lang").nth(1),
        "version": env!("CARGO_PKG_VERSION"),
        "build_time": BUILD_TIME,
        "engine": engine(),
        "servo_possible": cfg!(windows),
        "windows": cfg!(windows),
        "mobile": cfg!(mobile),
        "crash": crash::report(),
    })
}

/// Saves settings (only the keys given). Telegram's go to the Telegram plugin as well.
#[tauri::command]
fn set_config(app: State<App>, values: Map<String, Value>) -> R<()> {
    let tg: Map<String, Value> = values.iter().filter(|(k, _)| plugins::TG_KEYS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    let notify = values.contains_key("notify_online");
    // starting with Windows: the registry first, so a refusal leaves the setting as it was
    if let Some(on) = values.get("autostart").and_then(|v| v.as_bool()) {
        if !demo() {
            autostart::set(on)?;
        }
    }
    {
        let mut cfg = app.cfg.lock().unwrap();
        for (k, v) in values {
            cfg.values.insert(k, v);
        }
        cfg.save().map_err(|e| e.to_string())?;
    }
    if !tg.is_empty() {
        app.plugins.tell(plugins::TELEGRAM, "config", json!({"values": tg}));
    }
    // /notify for IRC: the plugin watches those nicks
    if notify {
        let list = plugins::irc_notify(&app.cfg.lock().unwrap().values);
        app.plugins.tell(plugins::IRC, "config", json!({"values": {"irc_notify": list}}));
    }
    Ok(())
}

/// (Re)connects the IRC servers in the settings (after changing them in Preferences).
/// IRC is a plugin (plugins/irc), so this is the same as (re)starting a plugin. `gone`: the
/// chats of channels taken out of the settings, forgotten while IRC is stopped.
#[tauri::command]
fn irc_start(app: State<App>, gone: Option<Vec<String>>) -> R<()> {
    app.plugins.switch_on(plugins::IRC);
    if let Some(keys) = gone.filter(|k| !k.is_empty()) {
        app.plugins.stop(plugins::IRC);
        app.plugins.forget_chats(&keys);
    }
    app.plugins.start(plugins::IRC)
}

/// The irc:// link MultiZilla was started with (once; later ones come as "open-link").
#[tauri::command]
fn take_link() -> Option<String> {
    links::take()
}

/// Whether MultiZilla opens irc:// links (Windows).
#[tauri::command]
fn irc_links() -> bool {
    links::registered()
}

#[tauri::command]
fn set_irc_links(on: bool) -> R<()> {
    links::set(on)
}

#[tauri::command]
fn irc_stop(app: State<App>) {
    app.plugins.stop(plugins::IRC);
}

/// An IRC server out of the settings at once: its channels and kept messages forgotten, the
/// other servers reconnected (IRC off when none is left).
#[tauri::command]
fn irc_remove_server(app: State<App>, id: String) -> R<()> {
    let left = {
        let mut cfg = app.cfg.lock().unwrap();
        if !cfg.remove_irc_server(&id) {
            return Err(format!("IRC: {}: {id}", tr!("no such server")));
        }
        let left = cfg.has_irc_servers();
        if !left {
            cfg.set_network(plugins::IRC, false);
        }
        cfg.save().map_err(|e| e.to_string())?;
        left
    };
    app.plugins.forget(&format!("{}:{id}/", plugins::IRC));
    if left {
        app.plugins.start(plugins::IRC)
    } else {
        app.plugins.stop(plugins::IRC);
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
    log::info!("starting networks: {}", nets.join(", "));
    // switched off in Preferences › Plugins: not started, whatever else is set up
    let on = |id: &str| app.plugins.is_on(id);
    if nets.iter().any(|n| n == plugins::TELEGRAM) && on(plugins::TELEGRAM) {
        start_telegram(&app).await?;
    }
    let irc_servers = app.cfg.lock().unwrap().has_irc_servers();
    if nets.iter().any(|n| n == plugins::IRC) && irc_servers && on(plugins::IRC) {
        app.plugins.start(plugins::IRC)?;
    }
    app.plugins.start_all();
    if (nets.iter().any(|n| n == plugins::DISCORD) || config::discord_logged_in()) && on(plugins::DISCORD) && !app.plugins.running(plugins::DISCORD) {
        app.plugins.start(plugins::DISCORD)?;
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

/// The themes found (themes.rs), what was wrong with others, and the user's themes folder.
#[tauri::command]
fn themes_list() -> Value {
    let (list, problems) = themes::discover();
    for p in &problems {
        log::warn!("theme: {p}");
    }
    json!({"themes": list, "problems": problems, "folder": themes::folders().remove(0)})
}

/// The themes folder in the settings folder, made if needed: its path.
#[tauri::command]
fn themes_folder() -> R<String> {
    let dir = themes::folders().remove(0);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.to_string_lossy().to_string())
}

// ------------------------------------------------------------------ Telegram

/// Telegram (the plugin in plugins/telegram): every account connects; without an API key or
/// a login, the interface gets the login's first step ("tg-auth").
async fn start_telegram(app: &App) -> R<()> {
    if app.plugins.running(plugins::TELEGRAM) {
        log::info!("Telegram: plugin runs, connecting every account");
        app.plugins.ask(plugins::TELEGRAM, "act", json!({"op": "start_all"})).await.map(|_| ()).inspect_err(|e| log::warn!("Telegram: accounts not connected: {e}"))
    } else {
        log::info!("Telegram: starting the plugin");
        app.plugins.start(plugins::TELEGRAM).map_err(|e| {
            log::warn!("Telegram: plugin not started: {e}");
            format!("Telegram: {e}")
        })
    }
}

/// One of the Telegram plugin's own operations (the login, the accounts, files).
async fn tg(app: &App, op: &str, args: Value) -> R<Value> {
    app.plugins.ask(plugins::TELEGRAM, "act", json!({"op": op, "args": args})).await
}

#[tauri::command]
async fn tg_start(app: State<'_, App>) -> R<()> {
    app.plugins.switch_on(plugins::TELEGRAM);
    start_telegram(&app).await
}

#[tauri::command]
async fn tg_set_keys(app: State<'_, App>, api_id: i64, api_hash: String) -> R<()> {
    // user variables (Windows) and MultiZilla's environment; the running plugin gets the
    // key in memory, a plugin started later from the environment
    tgkeys::save(api_id, api_hash.trim())?;
    if app.plugins.running(plugins::TELEGRAM) {
        tg(&app, "set_keys", json!({"api_id": api_id, "api_hash": api_hash.trim()})).await?;
    }
    start_telegram(&app).await
}

#[tauri::command]
async fn tg_phone(app: State<'_, App>, phone: String, adding: bool) -> R<()> {
    tg(&app, "login_phone", json!({"phone": phone, "adding": adding})).await.map(|_| ())
}

#[tauri::command]
async fn tg_code(app: State<'_, App>, code: String, adding: bool) -> R<()> {
    tg(&app, "login_code", json!({"code": code, "adding": adding})).await.map(|_| ())
}

#[tauri::command]
async fn tg_password(app: State<'_, App>, password: String, adding: bool) -> R<()> {
    tg(&app, "login_password", json!({"password": password, "adding": adding})).await.map(|_| ())
}

/// Log in with the QR code (`phone` false) or with phone number and code.
#[tauri::command]
async fn tg_login_with(app: State<'_, App>, phone: bool, adding: bool) -> R<()> {
    tg(&app, "login_with", json!({"phone": phone, "adding": adding})).await.map(|_| ())
}

#[tauri::command]
async fn tg_restart_login(app: State<'_, App>, adding: bool) -> R<()> {
    tg(&app, "restart_login", json!({"adding": adding})).await.map(|_| ())
}

/// A Telegram account out of MultiZilla (logged out at Telegram, its data here deleted).
/// The answer: whether the logout at Telegram itself worked.
#[tauri::command]
async fn tg_remove_account(app: State<'_, App>, account: String) -> R<bool> {
    Ok(tg(&app, "remove_account", json!({"account": account})).await?.as_bool().unwrap_or(false))
}

#[tauri::command]
async fn tg_add_start(app: State<'_, App>) -> R<()> {
    tg(&app, "add_start", json!({})).await.map(|_| ())
}

#[tauri::command]
async fn tg_add_cancel(app: State<'_, App>) -> R<()> {
    tg(&app, "add_cancel", json!({})).await.map(|_| ())
}

#[tauri::command]
fn identity(app: State<App>, net: String) -> Value {
    json!(app.plugins.identities().get(&net))
}

// ------------------------------------------------------------------ Discord

/// Which Discord account: `net` ("dc", or "dc-2", … for one more account), the first without.
fn dc_net(app: &App, net: Option<String>) -> R<String> {
    let net = net.unwrap_or_else(|| plugins::DISCORD.to_string());
    if net == plugins::DISCORD || app.plugins.account_of(&net).as_deref() == Some(plugins::DISCORD) {
        Ok(net)
    } else {
        Err(format!("{net}: not a Discord account"))
    }
}

/// Discord (the plugin in plugins/discord): logs in (shows the window when there is no saved
/// login) or connects. One more account (`net` "dc-2") runs as a program of its own.
#[tauri::command]
async fn dc_start(app: State<'_, App>, net: Option<String>) -> R<()> {
    let net = dc_net(&app, net)?;
    if net == plugins::DISCORD {
        app.cfg.lock().unwrap().set_network(plugins::DISCORD, true);
    }
    app.plugins.switch_on(&net);
    if app.plugins.running(&net) {
        app.plugins.ask(&net, "start", json!({"login": true})).await.map(|_| ())
    } else {
        app.plugins.start_login(&net)
    }
}

#[tauri::command]
async fn dc_logout(app: State<'_, App>, net: Option<String>) -> R<()> {
    let net = dc_net(&app, net)?;
    if net == plugins::DISCORD {
        app.cfg.lock().unwrap().set_network(plugins::DISCORD, false);
    }
    app.plugins.ask(&net, "act", json!({"op": "logout"})).await.map(|_| ())
}

#[tauri::command]
async fn dc_show(app: State<'_, App>, net: Option<String>) -> R<()> {
    let net = dc_net(&app, net)?;
    app.plugins.ask(&net, "act", json!({"op": "show_window"})).await.map(|_| ())
}

/// A command of a feature plugin ("/weather Ghent" in `chat`). The answer: `{"say": text}`
/// to send in the chat, `{"info": text}` to show there for you only, or null.
#[tauri::command]
async fn plugin_command(app: State<'_, App>, id: String, name: String, args: String, chat: String) -> R<Value> {
    app.plugins.command(&id, &name, &args, &chat).await
}

/// From the page in a plugin's window (discord.com for Discord), for that plugin only: the
/// window's label says which, and only that window may call this (plugins.rs, allow_window).
#[tauri::command]
fn plugin_webview_event<RT: Runtime>(app: State<App>, webview: tauri::Webview<RT>, payload: String) {
    if let Some(id) = plugins::Plugins::of_window(webview.label()) {
        app.plugins.tell(id, "webview_message", json!({"payload": payload}));
    }
}

// ------------------------------------------------------------------ chats & messages

/// The plugin of a chat ("tg:…", "dc:…", "irc:…", …), or why there is none.
fn owner(app: &App, chat: &str) -> R<String> {
    app.plugins.owns(chat).ok_or_else(|| {
        let net = chat.split(':').next().unwrap_or(chat);
        if mz_core::is_tg(net) {
            format!("{net}: {}", tr!("Telegram is not installed (plugins\\telegram is missing)"))
        } else {
            format!("unknown chat {chat}")
        }
    })
}

#[tauri::command]
async fn open_chat(app: State<'_, App>, chat: String) -> R<Value> {
    owner(&app, &chat)?;
    let (msgs, more) = app.plugins.open_chat(&chat).await?;
    Ok(json!({"messages": msgs, "more": more}))
}

#[tauri::command]
async fn load_older(app: State<'_, App>, chat: String, before: String) -> R<Value> {
    owner(&app, &chat)?;
    let (msgs, more) = app.plugins.load_older(&chat, &before).await?;
    Ok(json!({"messages": msgs, "more": more}))
}

#[tauri::command]
async fn close_chat(app: State<'_, App>, chat: String) -> R<()> {
    owner(&app, &chat)?;
    app.plugins.notify(&chat, "close_chat");
    Ok(())
}

#[tauri::command]
async fn send_text(app: State<'_, App>, chat: String, text: String, reply_to: Option<String>, silent: Option<bool>) -> R<Message> {
    owner(&app, &chat)?;
    app.plugins.send_text(&chat, text, reply_to, silent.unwrap_or(false)).await
}

#[tauri::command]
async fn edit_text(app: State<'_, App>, chat: String, id: String, text: String) -> R<Message> {
    owner(&app, &chat)?;
    app.plugins.edit_text(&chat, id, text).await
}

#[tauri::command]
async fn delete_messages(app: State<'_, App>, chat: String, ids: Vec<String>, revoke: bool) -> R<()> {
    owner(&app, &chat)?;
    app.plugins.ask(&chat, "delete", json!({"ids": ids, "revoke": revoke})).await.map(|_| ())
}

#[tauri::command]
async fn react(app: State<'_, App>, chat: String, id: String, emoji: String, add: bool) -> R<()> {
    owner(&app, &chat)?;
    app.plugins.ask(&chat, "react", json!({"id": id, "emoji": emoji, "add": add})).await.map(|_| ())
}

#[tauri::command]
async fn mark_read(app: State<'_, App>, chat: String, ids: Vec<String>) -> R<()> {
    owner(&app, &chat)?;
    app.plugins.mark_read(&chat, &ids);
    Ok(())
}

#[tauri::command]
async fn typing(app: State<'_, App>, chat: String) -> R<()> {
    owner(&app, &chat)?;
    app.plugins.notify(&chat, "typing");
    Ok(())
}

#[tauri::command]
async fn set_pinned(app: State<'_, App>, chat: String, pinned: bool) -> R<()> {
    owner(&app, &chat)?;
    app.plugins.ask(&chat, "set_pinned", json!({"pinned": pinned})).await.map(|_| ())
}

#[tauri::command]
async fn set_muted(app: State<'_, App>, chat: String, seconds: i32) -> R<()> {
    owner(&app, &chat)?;
    app.plugins.ask(&chat, "set_muted", json!({"seconds": seconds})).await.map(|_| ())
}

#[tauri::command]
async fn pin_message(app: State<'_, App>, chat: String, id: String, pin: bool) -> R<()> {
    owner(&app, &chat)?;
    app.plugins.ask(&chat, "pin_message", json!({"id": id, "pin": pin})).await.map(|_| ())
}

/// A Telegram file (photo, attachment): its local path once downloaded. wait: until done.
/// A file of another plugin ("matrix:mxc://…"): that plugin downloads it, always waited for.
#[tauri::command]
async fn download(app: State<'_, App>, file: String, wait: Option<bool>) -> R<Option<String>> {
    if let Some(r) = app.plugins.download(&file).await {
        return r.map(Some);
    }
    let r =tg(&app, "download", json!({"file": file, "wait": wait.unwrap_or(false)})).await?;
    Ok(r.as_str().map(String::from))
}

/// Everything else the interface can ask a network: `op` with arguments (see
/// plugins/telegram/src/more.rs and plugins/discord/src/more.rs). `chat` is the tab's chat,
/// or `net` without one ("tg", "tg-2", "dc", a plugin); with neither, Telegram's first account.
#[tauri::command]
async fn act(app: State<'_, App>, op: String, chat: Option<String>, net: Option<String>, args: Option<Value>) -> R<Value> {
    let target = chat.or(net).unwrap_or_else(|| plugins::TELEGRAM.to_string());
    owner(&app, &target)?;
    app.plugins.ask(&target, "act", json!({"op": op, "args": args.unwrap_or(Value::Null), "chat": null})).await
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

/// The newest release on GitHub against this version (About, and once a day at the start).
#[tauri::command]
async fn check_update() -> R<Value> {
    update::check().await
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

/// A line of MultiZilla's own tab (or a notice above the input line) in multizilla.log
/// too, so the log holds everything the user was told.
#[tauri::command]
fn ui_log(error: bool, text: String) {
    if error {
        log::warn!(target: "ui", "{text}");
    } else {
        log::info!(target: "ui", "{text}");
    }
}

#[tauri::command]
fn log_path<RT: Runtime>(app: AppHandle<RT>) -> Option<String> {
    app.path().app_log_dir().ok().map(|d| d.join("multizilla.log").to_string_lossy().to_string())
}

/// Opens MultiZilla's own files with the program Windows (or the desktop) has for them: the
/// log, the settings file, the settings folder. From Rust, because the log folder is outside
/// the folders the interface may open (that gave "not allowed").
#[tauri::command]
async fn open_own<RT: Runtime>(app: AppHandle<RT>, what: String) -> R<()> {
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
    open_file(&app, &path.to_string_lossy())
}

/// A file (or, not on Android, a folder) in the program the system has for it.
#[cfg(not(target_os = "android"))]
fn open_file<RT: Runtime>(app: &AppHandle<RT>, path: &str) -> R<()> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().open_path(path, None::<&str>).map_err(|e| e.to_string())
}

/// Android: the opener plugin's open_path sends the bare path where its Kotlin side wants
/// `{url}` ("Cannot construct instance of OpenArgs"), and a file:// address of the app's own
/// storage may not go to another app anyway. MainActivity.openFile hands it over through the
/// FileProvider instead. Runs on Android's main thread: waits for its answer here.
#[cfg(target_os = "android")]
fn open_file<RT: Runtime>(app: &AppHandle<RT>, path: &str) -> R<()> {
    if std::path::Path::new(path).is_dir() {
        return Err(format!("Android can't open a folder: {path}"));
    }
    let w = app.get_webview_window("main").ok_or("no main window")?;
    let (tx, rx) = std::sync::mpsc::channel::<R<()>>();
    let path = path.to_string();
    w.with_webview(move |pw| {
        pw.jni_handle().exec(move |env, activity, _webview| {
            let r = (|| -> R<()> {
                let s = env.new_string(&path).map_err(|e| e.to_string())?;
                let ret = env
                    .call_method(activity, "openFile", "(Ljava/lang/String;)Ljava/lang/String;", &[(&s).into()])
                    .and_then(|v| v.l())
                    .map_err(|e| e.to_string())?;
                if ret.is_null() {
                    return Ok(());
                }
                let err: String = env.get_string(&ret.into()).map_err(|e| e.to_string())?.into();
                Err(format!("{path}: {err}"))
            })();
            // a Java exception left pending ends the whole app once this returns to Android
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_clear();
            }
            let _ = tx.send(r);
        });
    })
    .map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(10)).map_err(|_| "Android did not answer".to_string())?
}

/// For the interface: a downloaded file in the system's program. Only Android needs this
/// (see open_file); elsewhere the interface uses the opener plugin with its scopes.
#[tauri::command]
async fn open_file_android<RT: Runtime>(app: AppHandle<RT>, path: String) -> R<()> {
    #[cfg(target_os = "android")]
    return open_file(&app, &path);
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path);
        Err("only on Android".into())
    }
}

// ------------------------------------------------------------------ notifications

/// A notification (see notify.rs): the system's own, or MultiZilla's own window (`own`).
/// Async: MultiZilla's own creates a window, which deadlocks a synchronous command on Windows.
#[tauri::command]
async fn notify<RT: Runtime>(app: AppHandle<RT>, note: notify::Note, own: bool) -> R<()> {
    notify::show(&app, note, own).await
}

/// A chat was read: its notification is withdrawn (see notify::withdraw).
#[tauri::command]
async fn notify_withdraw<RT: Runtime>(app: AppHandle<RT>, chat: String) {
    notify::withdraw(&app, chat).await
}

/// From MultiZilla's own notification window: clicked (open `chat`) or done (closed, timed out).
#[tauri::command]
fn notify_done<RT: Runtime>(app: AppHandle<RT>, webview: tauri::Webview<RT>, chat: Option<String>) {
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
pub(crate) fn open_from_notification<RT: Runtime>(app: &AppHandle<RT>, chat: Option<&str>) {
    if let Some(w) = app.get_webview_window(notify::LABEL) {
        let _ = w.hide();
    }
    show_main(app);
    if let Some(chat) = chat {
        let _ = app.emit_to("main", "open-chat", json!({"chat": chat}));
    }
}

// ------------------------------------------------------------------ tray

#[cfg(desktop)]
struct Tray<RT: Runtime> {
    icon: TrayIcon<RT>,
    notify: CheckMenuItem<RT>,
    plain: tauri::image::Image<'static>,
    dotted: tauri::image::Image<'static>,
}

/// The app icon with a red dot top right: there are unread messages.
#[cfg(desktop)]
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
#[cfg(target_os = "windows")]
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
#[cfg_attr(mobile, allow(unused_variables))]
fn set_tray<RT: Runtime>(app: AppHandle<RT>, unread: i64, notify: bool, tooltip: String) {
    #[cfg(desktop)]
    if let Some(t) = app.try_state::<Tray<RT>>() {
        let _ = t.icon.set_icon(Some(if unread > 0 { t.dotted.clone() } else { t.plain.clone() }));
        let _ = t.icon.set_tooltip(Some(tooltip));
        let _ = t.notify.set_checked(notify);
    }
    if let Some(w) = app.get_webview_window("main") {
        #[cfg(target_os = "windows")]
        let _ = w.set_overlay_icon(if unread > 0 { Some(badge(unread)) } else { None });
        #[cfg(all(desktop, not(target_os = "windows")))]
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
fn quit<RT: Runtime>(app: AppHandle<RT>) {
    app.exit(0);
}

/// Starts MultiZilla again (another engine was chosen): through the guard, which starts it
/// again at once; without the guard Tauri starts a new copy itself.
#[tauri::command]
fn restart<RT: Runtime>(app: AppHandle<RT>) {
    if crash::supervised() {
        app.exit(crash::RESTART);
    } else {
        app.restart();
    }
}

/// Linux: a tray icon only works with (ayatana-)appindicator; without it Tauri would stop.
#[cfg(desktop)]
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

#[cfg(desktop)]
fn build_tray<RT: Runtime>(app: &tauri::App<RT>) -> tauri::Result<()> {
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
#[cfg(desktop)]
fn cursor_on_taskbar<RT: Runtime>(app: &AppHandle<RT>) -> bool {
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
#[cfg(desktop)]
fn on_minimized<RT: Runtime>(app: &AppHandle<RT>, w: &tauri::Window<RT>) {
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
fn clear_notifications<RT: Runtime>(app: &AppHandle<RT>) {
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

fn show_main<RT: Runtime>(app: &AppHandle<RT>) {
    if let Some(w) = app.get_webview_window("main") {
        #[cfg(desktop)]
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // the guard that starts MultiZilla again after a crash (returns in MultiZilla itself)
    crash::guard();
    crash::install_panic_hook();
    let servo = cfg!(windows) && Config::load().values.get("engine").and_then(Value::as_str) == Some("servo");
    let _ = SERVO.set(servo);
    #[cfg(windows)]
    if servo {
        return start(tauri::Builder::<Servo>::new());
    }
    start(tauri::Builder::<tauri::Wry>::new());
}

/// MultiZilla on the engine `RT` (see SERVO).
fn start<RT: Runtime>(builder: tauri::Builder<RT>) {
    // starting it again brings the window forward (desktops; Android has one app instance itself)
    // an irc:// link that started this one is opened once the interface asks for it
    links::keep_start_link();
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
        if let Some(link) = links::in_args(&args) {
            let _ = app.emit("open-link", link);
        }
    }));
    builder
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                // Servo's own crates log every request and stylesheet
                .level_for("net", log::LevelFilter::Warn)
                .level_for("script", log::LevelFilter::Warn)
                .level_for("script::dom::security::csp", log::LevelFilter::Error)
                .level_for("net::devtools", log::LevelFilter::Error)
                .level_for("webrender", log::LevelFilter::Warn)
                .level_for("paint", log::LevelFilter::Warn)
                .level_for("layout", log::LevelFilter::Warn)
                .level_for("style", log::LevelFilter::Warn)
                .level_for("fonts", log::LevelFilter::Warn)
                .level_for("surfman", log::LevelFilter::Error)
                .level_for("servo_base", log::LevelFilter::Error)
                .level_for("servo_constellation", log::LevelFilter::Warn)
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
        .setup(|app| {
            // Android: the settings, plugin data and temporary files in the app's own folders
            // (the desktop's folders don't exist there), the plugin programs from the APK
            #[cfg(mobile)]
            {
                let p = app.path();
                // the app's data folder and its cache (tauri.android.conf.json lets the asset
                // protocol read MultiZilla's folder in each)
                config::set_mobile_dirs(p.config_dir()?, p.app_cache_dir()?);
                plugins::install_mobile_plugins();
            }
            log::info!("MultiZilla {} (built {BUILD_TIME})", env!("CARGO_PKG_VERSION"));
            crash::take_report();
            let mut cfg = Config::load();
            cfg.save_if_moved();
            // Telegram's API key: environment variables only, never the settings
            tgkeys::load();
            if tgkeys::take_from_settings(&mut cfg.values) {
                if let Err(e) = cfg.save() {
                    log::warn!("settings not saved after removing the Telegram API key: {e}");
                }
            }
            // starting with Windows (on unless switched off): the Run key follows this copy
            // of MultiZilla; not for the demo
            if !demo() {
                if let Err(e) = autostart::set(autostart::wanted(&cfg.values)) {
                    log::warn!("starting with Windows: {e}");
                }
            }
            let cfg = Arc::new(Mutex::new(cfg));
            let handle = app.handle().clone();
            let plugins = plugins::Plugins::new(Arc::new(handle.clone()), cfg.clone());
            app.manage(App { plugins: plugins.clone(), cfg });
            #[cfg(desktop)]
            if let Err(e) = build_tray(app) {
                log::warn!("no tray icon: {e}");
            }
            // videos play while they download: the Telegram plugin fetches each part first
            // ("123" or "tg-2:123": the file of which account)
            let ensure: media::Ensure = Arc::new(move |file: String, offset, len| {
                let plugins = plugins.clone();
                Box::pin(async move {
                    let args = json!({"op": "ensure_range", "args": {"file": file, "offset": offset, "len": len}});
                    let r = plugins.ask(plugins::TELEGRAM, "act", args).await.ok()?;
                    Some((r.get("path")?.as_str()?.to_string(), r.get("size")?.as_u64()?))
                })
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
                #[cfg(desktop)]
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
            themes_list,
            themes_folder,
            check_update,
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
            identity,
            dc_start,
            dc_logout,
            dc_show,
            plugin_webview_event,
            plugin_command,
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
            ui_log,
            set_tray,
            open_own,
            open_file_android,
            irc_start,
            irc_stop,
            take_link,
            irc_links,
            set_irc_links,
            irc_remove_server,
            notify,
            notify_done,
            notify_withdraw,
            spell_languages,
            spell_check,
            spell_suggest,
            spell_learn,
            quit,
            restart,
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
