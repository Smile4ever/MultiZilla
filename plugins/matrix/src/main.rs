//! MultiZilla's Matrix plugin: a program of its own that speaks the plugin protocol of
//! docs/plugins/README.md in JSON lines over stdin and stdout. Its login is on its page in
//! Preferences (the settings in plugin.json); the session stays in its data_dir.

#[macro_use]
extern crate mz_core;

mod matrix;
mod polls;

use mz_core::{actions, format};

#[tokio::main]
async fn main() {
    mz_core::plugin::serve(matrix::spawn).await;
}
