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
mod model;
mod telegram;

use config::Config;
use discord::Discord;
use model::{split_key, Chat, Message, Net};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex};
use tauri::{Manager, State};
use telegram::{parse_chat_id, Telegram};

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
#[tauri::command]
fn start_networks(app: State<App>, networks: Option<Vec<String>>) -> R<()> {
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
fn dc_start(app: State<App>) -> R<()> {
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
        Net::Tg => app.tg.open_chat(parse_chat_id(&id)?, 50).await?,
        Net::Dc => app.dc.open_chat(&id, None).await?,
    };
    Ok(json!({"messages": msgs, "more": more}))
}

#[tauri::command]
async fn load_older(app: State<'_, App>, chat: String, before: String) -> R<Value> {
    let (net, id) = key(&chat)?;
    let (msgs, more) = match net {
        Net::Tg => app.tg.history(parse_chat_id(&id)?, parse_chat_id(&before)?, 50).await?,
        Net::Dc => app.dc.open_chat(&id, Some(before)).await?,
    };
    Ok(json!({"messages": msgs, "more": more}))
}

#[tauri::command]
async fn close_chat(app: State<'_, App>, chat: String) -> R<()> {
    let (net, id) = key(&chat)?;
    match net {
        Net::Tg => app.tg.close_chat(parse_chat_id(&id)?).await,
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
            app.tg.send_text(parse_chat_id(&id)?, text, reply, silent.unwrap_or(false)).await
        }
        Net::Dc => app.dc.send_text(&id, text, reply_to).await,
    }
}

#[tauri::command]
async fn edit_text(app: State<'_, App>, chat: String, id: String, text: String) -> R<Message> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.edit_text(parse_chat_id(&cid)?, parse_chat_id(&id)?, text).await,
        Net::Dc => app.dc.edit_text(&cid, &id, text).await,
    }
}

#[tauri::command]
async fn delete_messages(app: State<'_, App>, chat: String, ids: Vec<String>, revoke: bool) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => {
            let ids = ids.iter().map(|i| parse_chat_id(i)).collect::<R<Vec<i64>>>()?;
            app.tg.delete(parse_chat_id(&cid)?, ids, revoke).await
        }
        Net::Dc => app.dc.delete(&cid, ids).await,
    }
}

#[tauri::command]
async fn react(app: State<'_, App>, chat: String, id: String, emoji: String, add: bool) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.react(parse_chat_id(&cid)?, parse_chat_id(&id)?, emoji, add).await,
        Net::Dc => app.dc.react(&cid, &id, &emoji, add).await,
    }
}

#[tauri::command]
async fn mark_read(app: State<'_, App>, chat: String, ids: Vec<String>) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => {
            let ids = ids.iter().map(|i| parse_chat_id(i)).collect::<R<Vec<i64>>>()?;
            app.tg.mark_read(parse_chat_id(&cid)?, ids).await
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
        Net::Tg => app.tg.typing(parse_chat_id(&cid)?).await,
        Net::Dc => app.dc.typing(&cid),
    }
    Ok(())
}

#[tauri::command]
async fn set_pinned(app: State<'_, App>, chat: String, pinned: bool) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.set_pinned(parse_chat_id(&cid)?, pinned).await,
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
        Net::Tg => app.tg.set_muted(parse_chat_id(&cid)?, seconds).await,
        Net::Dc => Err("Muting works through Discord's own settings.".into()),
    }
}

#[tauri::command]
async fn pin_message(app: State<'_, App>, chat: String, id: String, pin: bool) -> R<()> {
    let (net, cid) = key(&chat)?;
    match net {
        Net::Tg => app.tg.pin_message(parse_chat_id(&cid)?, parse_chat_id(&id)?, pin).await,
        Net::Dc => app.dc.pin_message(&cid, &id, pin).await,
    }
}

/// A Telegram file (photo, attachment): its local path once downloaded. wait: until done.
#[tauri::command]
async fn download(app: State<'_, App>, file: String, wait: Option<bool>) -> R<Option<String>> {
    let id: i32 = file.parse().map_err(|_| "bad file id".to_string())?;
    app.tg.download(id, wait.unwrap_or(false)).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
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
            app.manage(App {
                tg: Telegram::new(handle.clone(), cfg.clone()),
                dc: Discord::new(handle, cfg.clone()),
                cfg,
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running MultiZilla");
}
