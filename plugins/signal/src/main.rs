//! MultiZilla's Signal plugin: a program of its own that speaks the plugin protocol of
//! docs/plugins/README.md in JSON lines over stdin and stdout. It is linked to the Signal
//! app on the phone as one of its devices (a QR code in Add an account), through presage
//! and libsignal; the keys and messages stay in its data_dir.
//!
//! presage's message stream is not `Send`: everything runs on one thread, with a stack big
//! enough for libsignal's post-quantum handshakes (Windows gives a thread 1 MB otherwise).

#[macro_use]
extern crate mz_core;

mod groups;
mod history;
mod polls;
mod profile;
mod signal;
mod storage;

use mz_core::{actions, format};

fn main() {
    let worker = std::thread::Builder::new()
        .name("signal".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("tokio runtime");
            let local = tokio::task::LocalSet::new();
            local.block_on(&rt, mz_core::plugin::serve(signal::spawn));
        })
        .expect("thread");
    let _ = worker.join();
}
