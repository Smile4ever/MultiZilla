fn main() {
    // The build's date and time (About, log): tools\build.bat passes MZ_BUILD_TIME, which
    // lib.rs reads itself (option_env!), so this script doesn't run again for every new
    // minute. Without it: the time this script last ran (UTC).
    println!("cargo:rustc-env=MZ_BUILD_STAMP={}", utc_now());

    // Windows gives the main thread only 1 MB of stack. Discord's start data (thousands of
    // chats and servers) is handled there, and in the quick build (less optimised, bigger
    // stack frames) that overflowed: MultiZilla vanished while "loading chats". 8 MB, as on Linux.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }

    // Our own commands get permissions, so a plugin's window (discord.com) can be allowed
    // exactly one (plugin_webview_event) and nothing else; the main window gets the others.
    // Every command is listed: one missing here would skip that check.
    const COMMANDS: &[&str] = &[
        "get_state", "plugins_list", "plugin_start", "plugin_decide", "plugin_stop",
        "plugin_add_account", "plugin_remove_account", "plugins_folder", "set_config",
        "start_networks", "tg_start", "tg_set_keys", "tg_phone", "tg_code", "tg_password",
        "tg_restart_login", "tg_login_with", "tg_remove_account", "tg_add_start", "tg_add_cancel",
        "identity", "dc_start", "dc_logout", "dc_show", "plugin_webview_event", "open_chat",
        "load_older", "close_chat", "send_text", "edit_text", "delete_messages", "react",
        "mark_read", "typing", "set_pinned", "set_muted", "pin_message", "download", "act",
        "save_temp", "save_file", "write_text", "read_text", "store_get", "store_set", "geocode",
        "is_risky", "log_path", "ui_log", "set_tray", "open_own", "irc_start", "irc_stop", "take_link", "irc_links", "set_irc_links",
        "irc_remove_server", "notify", "notify_done", "spell_languages", "spell_check",
        "spell_suggest", "spell_learn", "quit",
    ];
    own_plugins_for_mobile();

    // MultiZilla's own plugin programs come from build/plugins (tools/build-plugins.mjs, run
    // before every Tauri build; tauri-build watches the files itself); a plain `cargo test`
    // without them still finds the folder
    let _ = std::fs::create_dir_all("../build/plugins");

    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}

/// Android and iOS: an APK is no folder, so the files of MultiZilla's own plugins (plugin.json,
/// agent.js, …) are built into MultiZilla (plugins.rs, install_mobile_plugins). Which plugins
/// those are comes from the repository, as tools/own-plugins.mjs finds them for the desktop:
/// every folder in plugins/ with a plugin.json and a Cargo.toml. Desktop builds get an empty
/// list and watch nothing here, so a change in a plugin never reruns this script.
fn own_plugins_for_mobile() {
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("own_plugins.rs");
    let mobile = matches!(std::env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("android" | "ios"));
    let mut code = String::from("&[\n");
    if mobile {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins");
        println!("cargo:rerun-if-changed={}", base.display());
        let mut dirs: Vec<_> = std::fs::read_dir(&base).expect("plugins/").flatten().map(|e| e.path()).collect();
        dirs.sort();
        for dir in dirs.iter().filter(|d| d.join("plugin.json").is_file() && d.join("Cargo.toml").is_file()) {
            let name = dir.file_name().and_then(|n| n.to_str()).expect("plugin folder name");
            let mut files: Vec<_> = std::fs::read_dir(dir).expect("plugin folder").flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
            files.sort();
            code += &format!("    ({name:?}, &[\n");
            for f in files {
                let file = f.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let source = file.starts_with('.') || file.ends_with(".md") || ["Cargo.toml", "Cargo.lock", "build.rs"].contains(&file.as_str());
                if !source {
                    println!("cargo:rerun-if-changed={}", f.display());
                    code += &format!("        ({file:?}, include_str!({:?})),\n", f.display().to_string());
                }
            }
            code += "    ]),\n";
        }
    }
    code += "]\n";
    if std::fs::read_to_string(&out).ok().as_deref() != Some(code.as_str()) {
        std::fs::write(&out, code).expect("own_plugins.rs");
    }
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
