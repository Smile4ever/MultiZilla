//! MultiZilla's IRC plugin: a program of its own that speaks the plugin protocol of
//! docs/plugins/README.md in JSON lines over stdin and stdout. The servers come with "start", from
//! MultiZilla's settings (`config.irc_servers`).

#[macro_use]
extern crate mz_core;

mod irc;

use mz_core::{actions, format, model};

#[tokio::main]
async fn main() {
    mz_core::plugin::serve(irc::spawn).await;
}
