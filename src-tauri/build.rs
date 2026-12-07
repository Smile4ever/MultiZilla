fn main() {
    // TDLib (tdjson): the prebuilt library for this platform (feature tdlib-download) or an
    // unpacked one in LOCAL_TDLIB_PATH (feature tdlib-local), linked statically.
    tdlib_rs::build::build(None);

    // Our own commands get permissions, so the Discord page can be allowed exactly one
    // (dc_event) and nothing else; the main window gets all of them.
    const COMMANDS: &[&str] = &[
        "get_state", "set_config", "start_networks", "tg_start", "tg_set_keys", "tg_phone", "tg_code",
        "tg_password", "tg_restart_login", "tg_logout", "tg_add_start", "tg_add_cancel", "tg_switch",
        "identity", "dc_start", "dc_logout", "dc_show", "dc_event", "open_chat", "load_older",
        "close_chat", "send_text", "edit_text", "delete_messages", "react", "mark_read", "typing",
        "set_pinned", "set_muted", "pin_message", "download", "act", "save_temp", "save_file",
        "write_text", "read_text", "store_get", "store_set", "geocode", "is_risky", "log_path",
        "set_tray", "quit",
    ];
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}
