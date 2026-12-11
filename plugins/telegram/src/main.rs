//! MultiZilla's Telegram plugin: every Telegram account through TDLib, in a program of its
//! own (docs/plugins/telegram.md). It speaks the plugin protocol of docs/plugins/README.md in JSON
//! lines over stdin and stdout, with the full model (`"full_model": true`) and one network
//! id per account (`"multi_net": true`: "tg", "tg-2", …).
//!
//! A crash in TDLib now ends this program, not MultiZilla; MultiZilla starts it again.

#[macro_use]
extern crate mz_core;

mod host;
mod telegram;

use mz_core::{actions, format, model};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, OnceLock};
use telegram::{is_tg, parse_chat_id, parse_key_id, Telegram, Telegrams};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// What telegram.rs calls `crate::config` and `crate::media`, as when it lived in MultiZilla.
mod config {
    pub use crate::host::{tdlib_dir, Config};
}
mod media {
    pub use mz_core::voice::{pack_waveform, unpack_waveform, webm_to_ogg};
}

type R<T> = Result<T, String>;

static TELEGRAMS: OnceLock<Arc<Telegrams>> = OnceLock::new();

/// Every Telegram account, once "start" has come.
pub fn telegrams() -> Option<Arc<Telegrams>> {
    TELEGRAMS.get().cloned()
}

fn main() {
    // TDLib's updates are big: the main thread gets 8 MB of stack on Windows (build.rs), the
    // runtime's threads as much
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(8 * 1024 * 1024)
        .build()
        .expect("tokio runtime");
    rt.block_on(run());
}

async fn run() {
    mz_core::plugin::init_log();

    // everything we say: one line each, flushed at once
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(line) = out_rx.recv().await {
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.write_all(b"\n").await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });

    let host = host::Host::new(out_tx);
    let cfg = Arc::new(Mutex::new(config::Config::new(host.clone())));
    let tgs = TELEGRAMS.get_or_init(|| Telegrams::new(host.clone(), cfg.clone())).clone();

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(q) = serde_json::from_str::<Value>(&line) else { continue };
        let method = q.get("method").and_then(Value::as_str).unwrap_or("").to_string();
        let params = q.get("params").cloned().unwrap_or(Value::Null);
        let answer = |r: R<Value>| {
            if let Some(n) = q.get("id") {
                host.send(match r {
                    Ok(v) => json!({"id": n, "result": v}),
                    Err(e) => json!({"id": n, "error": e}),
                });
            }
        };
        match method.as_str() {
            "stop" => break,
            // in order, before anything else is read: where the data is, and the settings
            "start" => {
                if let Some(dir) = params["data_dir"].as_str() {
                    host::set_settings_dir(std::path::Path::new(dir));
                }
                cfg.lock().unwrap().update(&params["config"]);
                tgs.start_all();
                answer(Ok(Value::Null));
            }
            "config" => {
                cfg.lock().unwrap().update(&params["values"]);
                answer(Ok(Value::Null));
            }
            _ => {
                // an answer may wait on Telegram: one task each, so the updates keep flowing
                let tgs = tgs.clone();
                let host = host.clone();
                let id = q.get("id").cloned();
                tokio::spawn(async move {
                    let r = handle(&tgs, &method, &params).await;
                    if let Some(n) = id {
                        host.send(match r {
                            Ok(v) => json!({"id": n, "result": v}),
                            Err(e) => json!({"id": n, "error": e}),
                        });
                    }
                });
            }
        }
    }
    // stdin closed or "stop": TDLib gets a moment to close its databases cleanly
    for t in tgs.all() {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), t.stop()).await;
    }
    drop(host);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), writer).await;
}

/// The account of a chat key ("tg:…", "tg-2:…") and the part after the colon.
fn target(tgs: &Telegrams, chat: &str) -> R<(Arc<Telegram>, String)> {
    let (net, id) = chat.split_once(':').ok_or_else(|| format!("unknown chat {chat}"))?;
    let t = tgs.get(net).ok_or_else(|| format!("{net}: {}", tr!("not connected")))?;
    Ok((t, id.to_string()))
}

/// A file as the interface names it ("123", "tg-2:123"): its account and id.
fn file_of(tgs: &Telegrams, file: &str) -> R<(Arc<Telegram>, i32)> {
    let (net, id) = file.rsplit_once(':').unwrap_or(("tg", file));
    let t = tgs.get(net).ok_or_else(|| format!("{net}: {}", tr!("not connected")))?;
    Ok((t, id.parse().map_err(|_| format!("bad file id {file}"))?))
}

fn ids(p: &Value) -> R<Vec<i64>> {
    p["ids"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(parse_chat_id).collect()).unwrap_or_else(|| Ok(vec![]))
}

/// What MultiZilla asks (docs/plugins/README.md). Chat keys come whole ("tg-2:123"): the plugin
/// has a network per account.
async fn handle(tgs: &Arc<Telegrams>, method: &str, p: &Value) -> R<Value> {
    let st = |k: &str| p[k].as_str().unwrap_or("").to_string();
    let chat = st("chat");
    match method {
        "open_chat" => {
            let (tg, id) = target(tgs, &chat)?;
            let (cid, topic) = parse_key_id(&id)?;
            let (msgs, more) = tg.open_chat(cid, topic, 50).await?;
            Ok(json!({"messages": msgs, "more": more}))
        }
        "load_older" => {
            let (tg, id) = target(tgs, &chat)?;
            let (cid, topic) = parse_key_id(&id)?;
            let (msgs, more) = tg.history(cid, topic, parse_chat_id(&st("before"))?, 50).await?;
            Ok(json!({"messages": msgs, "more": more}))
        }
        "close_chat" => {
            let (tg, id) = target(tgs, &chat)?;
            let (cid, topic) = parse_key_id(&id)?;
            tg.close_chat(cid, topic).await;
            Ok(Value::Null)
        }
        "send" => {
            let (tg, id) = target(tgs, &chat)?;
            let (cid, topic) = parse_key_id(&id)?;
            let reply = p["reply_to"].as_str().map(parse_chat_id).transpose()?;
            Ok(json!(tg.send_text(cid, topic, st("text"), reply, p["silent"].as_bool().unwrap_or(false)).await?))
        }
        "edit" => {
            let (tg, id) = target(tgs, &chat)?;
            Ok(json!(tg.edit_text(parse_key_id(&id)?.0, parse_chat_id(&st("id"))?, st("text")).await?))
        }
        "delete" => {
            let (tg, id) = target(tgs, &chat)?;
            tg.delete(parse_key_id(&id)?.0, ids(p)?, p["revoke"].as_bool().unwrap_or(true)).await.map(|_| Value::Null)
        }
        "react" => {
            let (tg, id) = target(tgs, &chat)?;
            tg.react(parse_key_id(&id)?.0, parse_chat_id(&st("id"))?, st("emoji"), p["add"].as_bool().unwrap_or(true)).await.map(|_| Value::Null)
        }
        "mark_read" => {
            let (tg, id) = target(tgs, &chat)?;
            tg.mark_read(parse_key_id(&id)?.0, ids(p)?).await.map(|_| Value::Null)
        }
        "typing" => {
            let (tg, id) = target(tgs, &chat)?;
            tg.typing(parse_key_id(&id)?.0).await;
            Ok(Value::Null)
        }
        "set_pinned" => {
            let (tg, id) = target(tgs, &chat)?;
            tg.set_pinned(parse_key_id(&id)?.0, p["pinned"].as_bool().unwrap_or(false)).await.map(|_| Value::Null)
        }
        "set_muted" => {
            let (tg, id) = target(tgs, &chat)?;
            tg.set_muted(parse_key_id(&id)?.0, p["seconds"].as_i64().unwrap_or(0) as i32).await.map(|_| Value::Null)
        }
        "pin_message" => {
            let (tg, id) = target(tgs, &chat)?;
            tg.pin_message(parse_key_id(&id)?.0, parse_chat_id(&st("id"))?, p["pin"].as_bool().unwrap_or(true)).await.map(|_| Value::Null)
        }
        "act" => act(tgs, &st("op"), Some(chat).filter(|c| !c.is_empty()), Some(st("net")).filter(|n| is_tg(n)), &p["args"]).await,
        other => Err(actions::not_possible("Telegram", other)),
    }
}

/// The login, the accounts, files, and Telegram's own operations (more.rs).
async fn act(tgs: &Arc<Telegrams>, op: &str, chat: Option<String>, net: Option<String>, a: &Value) -> R<Value> {
    let st = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let adding = a["adding"].as_bool().unwrap_or(false);
    match op {
        "start_all" => {
            tgs.start_all();
            Ok(Value::Null)
        }
        // the login happens on the first account (and on the client of "add account")
        "login_phone" => tgs.primary().send_phone(st("phone"), adding).await.map(|_| Value::Null),
        "login_code" => tgs.primary().send_code(st("code"), adding).await.map(|_| Value::Null),
        "login_password" => tgs.primary().send_password(st("password"), adding).await.map(|_| Value::Null),
        "login_with" => tgs.primary().login_with(a["phone"].as_bool().unwrap_or(false), adding).await.map(|_| Value::Null),
        "restart_login" => tgs.primary().restart_login(adding).await.map(|_| Value::Null),
        "set_keys" => telegram::set_keys(a["api_id"].as_i64().unwrap_or(0), &st("api_hash")).map(|_| Value::Null),
        "add_start" => tgs.primary().start_adding().map(|_| Value::Null),
        "add_cancel" => {
            tgs.primary().cancel_adding().await;
            Ok(Value::Null)
        }
        "remove_account" => Ok(json!(tgs.remove_account(st("account")).await?)),
        // a file the interface shows or opens: its local path once downloaded
        "download" => {
            let (tg, id) = file_of(tgs, &st("file"))?;
            Ok(json!(tg.download(id, a["wait"].as_bool().unwrap_or(false)).await?))
        }
        // MultiZilla's video stream: these bytes of the file, now
        "ensure_range" => {
            let (tg, id) = file_of(tgs, &st("file"))?;
            let r = tg.ensure_range(id, a["offset"].as_u64().unwrap_or(0), a["len"].as_u64().unwrap_or(1)).await;
            Ok(r.map(|(path, size)| json!({"path": path, "size": size})).unwrap_or(Value::Null))
        }
        _ => {
            let (tg, c) = match &chat {
                Some(c) => {
                    let (tg, id) = target(tgs, c)?;
                    (tg, Some(parse_key_id(&id)?))
                }
                // a file of another account names that account
                None => {
                    let n = net.unwrap_or_else(|| "tg".into());
                    let n = a.get("file").and_then(Value::as_str).and_then(|f| f.rsplit_once(':')).map(|(n, _)| n.to_string()).unwrap_or(n);
                    (tgs.get(&n).ok_or_else(|| format!("{n}: {}", tr!("not connected")))?, None)
                }
            };
            tg.act(op, c, a).await
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ids_as_text() {
        assert_eq!(super::ids(&serde_json::json!({"ids": ["1", "-100"]})).unwrap(), vec![1, -100]);
        assert!(super::ids(&serde_json::json!({"ids": ["x"]})).is_err());
    }
}
