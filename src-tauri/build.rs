fn main() {
    // TDLib (tdjson): the prebuilt library for this platform (feature tdlib-download) or an
    // unpacked one in LOCAL_TDLIB_PATH (feature tdlib-local), linked statically.
    tdlib_rs::build::build(None);

    // The build's date and time (About, log): tools\build.bat passes it in MZ_BUILD_TIME, so
    // every build gets its own; otherwise the time this script runs (UTC).
    println!("cargo:rerun-if-env-changed=MZ_BUILD_TIME");
    let stamp = std::env::var("MZ_BUILD_TIME").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(utc_now);
    println!("cargo:rustc-env=MZ_BUILD_TIME={}", stamp.trim());

    // Windows gives the main thread only 1 MB of stack. Discord's start data (thousands of
    // chats and servers) is handled there, and in the quick build (less optimised, bigger
    // stack frames) that overflowed: MultiZilla vanished while "loading chats". 8 MB, as on Linux.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }

    // Our own commands get permissions, so the Discord page can be allowed exactly one
    // (dc_event) and nothing else; the main window gets all of them.
    const COMMANDS: &[&str] = &[
        "get_state", "set_config", "start_networks", "tg_start", "tg_set_keys", "tg_phone", "tg_code",
        "tg_password", "tg_restart_login", "tg_login_with", "tg_logout", "tg_add_start", "tg_add_cancel", "tg_switch",
        "identity", "dc_start", "dc_logout", "dc_show", "dc_event", "open_chat", "load_older",
        "close_chat", "send_text", "edit_text", "delete_messages", "react", "mark_read", "typing",
        "set_pinned", "set_muted", "pin_message", "download", "act", "save_temp", "save_file",
        "write_text", "read_text", "store_get", "store_set", "geocode", "is_risky", "log_path",
        "set_tray", "open_own", "irc_start", "irc_stop", "notify", "notify_done", "spell_languages", "spell_check", "spell_suggest", "spell_learn", "quit",
    ];
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}

/// Now, as "2026-12-07 23:15 UTC" (no date crate in the build script).
fn utc_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // civil date from days since 1970-01-01 (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rest / 3600, rest / 60 % 60)
}
