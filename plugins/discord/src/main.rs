//! MultiZilla's Discord plugin: a program of its own (docs/discord-plugin.md) that speaks the
//! plugin protocol of docs/plugins/README.md in JSON lines over stdin and stdout. MultiZilla opens
//! the discord.com window for it and passes on what the agent in that window reports.
//!
//! It may send MultiZilla's full model (chats and messages with HTML and media,
//! `"full_model": true` in plugin.json), because the installer puts it next to MultiZilla;
//! the same plugin in the settings folder would not get that.

#[macro_use]
extern crate mz_core;

mod discord;

use mz_core::{actions, format, model};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

#[tokio::main]
async fn main() {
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

    let dc = discord::Discord::new(out_tx);
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(q) = serde_json::from_str::<Value>(&line) else { continue };
        let method = q.get("method").and_then(Value::as_str).unwrap_or("").to_string();
        let params = q.get("params").cloned().unwrap_or(Value::Null);
        match method.as_str() {
            "stop" => break,
            // the agent's reports keep their order: handled here, one after the other
            "webview_message" => {
                if let Some(p) = params.get("payload").and_then(Value::as_str) {
                    dc.on_event(p);
                }
            }
            "webview_closed" => dc.window_closed(),
            _ => {
                // an answer may wait on Discord: one task each, so the reports keep flowing
                let dc = dc.clone();
                tokio::spawn(async move {
                    let r = dc.handle(&method, &params).await;
                    if let Some(n) = q.get("id") {
                        let answer = match r {
                            Ok(v) => json!({"id": n, "result": v}),
                            Err(e) => json!({"id": n, "error": e}),
                        };
                        dc.answer(answer);
                    }
                });
            }
        }
    }
    // stdin closed or "stop": MultiZilla closes the window itself
    drop(dc);
    let _ = writer.await;
}
