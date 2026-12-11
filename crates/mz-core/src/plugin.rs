//! The plumbing every plugin program of MultiZilla's own shares (plugins/irc, plugins/matrix):
//! JSON lines over stdin and stdout (docs/plugins/README.md), and log lines on stderr, which
//! MultiZilla writes into its own log.

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// Log lines go to stderr.
struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{} {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

static LOGGER: Stderr = Stderr;

/// `log::info!` and the like to stderr.
pub fn init_log() {
    let _ = log::set_logger(&LOGGER).map(|_| log::set_max_level(log::LevelFilter::Info));
}

/// Runs a plugin: `spawn` gets where its answers and events go (one JSON object per string)
/// and gives back where MultiZilla's questions go. Lines from stdin are passed on; when
/// stdin closes (MultiZilla stopped or gone) the plugin gets "stop" and a moment to say
/// goodbye (IRC's QUIT) before the program ends.
pub async fn serve(spawn: impl FnOnce(mpsc::UnboundedSender<String>) -> mpsc::UnboundedSender<String>) {
    init_log();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(line) = out_rx.recv().await {
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.write_all(b"\n").await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });
    let tx = spawn(out_tx);
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let stop = serde_json::from_str::<serde_json::Value>(&line).ok().is_some_and(|q| q["method"] == "stop");
        if tx.send(line).is_err() || stop {
            break;
        }
    }
    let _ = tx.send(r#"{"method":"stop"}"#.to_string());
    drop(tx);
    // the writer ends once the plugin lets go of its sender; don't wait for ever
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), writer).await;
}
