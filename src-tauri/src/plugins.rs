//! Plugins: more chat networks, each as a program of its own (any language) that talks to
//! MultiZilla in JSON lines over its stdin and stdout, a little like a language server in an
//! editor. A plugin that crashes takes nothing else down, and a 32-bit plugin (one that
//! loads libpurple with old Pidgin plugins, say) works next to 64-bit MultiZilla.
//!
//! A plugin is a folder with a `plugin.json`, in `plugins` under the settings folder
//! (%APPDATA%\MultiZilla\plugins) or next to multizilla.exe. MultiZilla's own networks
//! (Telegram, Discord, IRC, Matrix) are plugin programs too, next to multizilla.exe. The
//! protocol, with an example plugin: docs/plugins/README.md. Its chats are "<plugin id>:<chat id>"
//! and its network is the id (Telegram: one per account, "tg", "tg-2", …).
//!
//! MultiZilla keeps the messages of this session per chat (as for IRC), so a plugin only
//! has to report what happens; history, editing, reactions and `act` are optional.

use crate::config::{self, Config};
use crate::format;
use crate::model::{Chat, Identity, Media, Message, Poll, Reaction, ReplyTo};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Emitter, Manager, Runtime};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

type R<T> = Result<T, String>;

/// messages kept per chat
const KEEP: usize = 500;
/// how long MultiZilla waits for an answer
const WAIT: Duration = Duration::from_secs(20);
/// the same for a plugin with the full model (Discord): sending files and searching take longer
const WAIT_FULL: Duration = Duration::from_secs(90);
/// `act` operations of an own plugin that move whole files (Telegram: opening a big
/// attachment, sending a video) and may take as long as the connection needs, or wait for the
/// user (Matrix: confirming it's you before a session ends)
const LONG_OPS: &[&str] = &["download", "files", "photo", "video", "gif", "audio", "voice", "set_photo", "forward", "terminate"];
const WAIT_LONG: Duration = Duration::from_secs(3600);
/// a plugin that hasn't answered "start" by then is reported as not responding
const START_WAIT: Duration = Duration::from_secs(10);
/// network ids a plugin can't take
const RESERVED: &[&str] = &["tg", "dc", "irc", "all", "net", "home", "plugin", "plugins"];
/// the Telegram plugin (plugins/telegram): every Telegram account, started by its own rules
pub const TELEGRAM: &str = "tg";
/// Telegram's settings (saved in plugin-data/tg/config.json, config.rs): the plugin gets them
/// with "start" and sends them back changed ("config"); MultiZilla is the only one that writes them
pub const TG_KEYS: &[&str] = &["account", "accounts", "account_labels", "account_users", "tg_nets", "friend_days"];
/// what MultiZilla's own plugins may say to the interface as it is ("ui" events)
const UI_EVENTS: &[&str] = &[
    "chats", "chats-reset", "chat-gone", "message", "message-edit", "message-delete", "message-id", "reaction", "typing", "read",
    "read-out", "folders", "me", "net-state", "file", "file-progress", "tg-auth", "tg-added", "scheduled-changed",
];
/// an own plugin that crashed is started again, but not more often than this in ten minutes
const RESTARTS: usize = 3;
/// the Discord plugin (plugins/discord): started by its own rules (start_networks)
pub const DISCORD: &str = "dc";
/// the IRC plugin (plugins/irc): servers instead of accounts, started by its own rules
pub const IRC: &str = "irc";

/// Where a plugin comes from, which decides whether it may start without asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// next to multizilla.exe: placed by the installer, so chosen by installing
    Installed,
    /// in the settings folder: put there by the user (or by another program), so it only
    /// starts once the user has said yes
    User,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Installed => "installed",
            Origin::User => "user",
        }
    }
}

/// What a plugin adds (plugin.json "type").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// a chat network: chats, messages, an account (the default)
    Network,
    /// extra functionality on top of the networks: commands, a look at new messages (see
    /// docs/plugins/README.md, *Feature plugins*); no chats of its own
    Feature,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Network => "network",
            Kind::Feature => "feature",
        }
    }
}

/// A command a feature plugin adds to the input line ("/weather Ghent").
#[derive(Clone, Debug, serde::Serialize)]
pub struct PluginCommand {
    pub name: String,
    pub help: String,
}

/// What `plugin.json` says.
#[derive(Clone, Debug)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    /// program and arguments; a first word that is a file in the plugin's folder runs from there
    pub command: Vec<String>,
    /// fields for Preferences › Plugins: [{"key", "label", "type", "default"}]
    pub settings: Vec<Value>,
    /// how Add an account logs in (plugin.json "login", docs/plugins/README.md): what to show
    /// and which settings each way of logging in fills in; the interface reads it as it is
    pub login: Value,
    /// its groups and channels for Find channels and /join (plugin.json "rooms"): a
    /// directory, servers to look on, which names are its own; read by the interface as it is
    pub rooms: Value,
    /// what else it answers, for parts of the interface that ask every network
    /// (plugin.json "can"): "search" (all chats), "shared" (a chat's media), "away", "photo"
    pub can: Vec<String>,
    pub dir: PathBuf,
    /// one more account of another plugin ("matrix-2" of "matrix"): the same program,
    /// settings and data of its own
    pub account_of: Option<String>,
    pub origin: Origin,
    /// sends MultiZilla's own model (`Chat`, `Message`, `Identity` as model.rs has them,
    /// with HTML and media) and keeps its own history and unread counts (Discord). Only
    /// honoured for plugins next to multizilla.exe: one in the
    /// settings folder never puts HTML in the window (`trusted_model`).
    pub full_model: bool,
    /// addresses its window may show ("https://discord.com/*"); empty: no window
    pub webview: Vec<String>,
    /// one program for several accounts, each with a network of its own: "<id>",
    /// "<id>-2", … (Telegram). Its chat keys go to it whole. Only with the full model.
    pub multi_net: bool,
    pub kind: Kind,
    /// feature plugins: the commands it adds
    pub commands: Vec<PluginCommand>,
    /// feature plugins: every new message goes to it too (plugin.json "watch": ["messages"])
    pub watch_messages: bool,
}

impl Manifest {
    pub fn read(dir: &Path) -> R<Manifest> {
        let text = std::fs::read_to_string(dir.join("plugin.json")).map_err(|e| format!("{}: {e}", dir.display()))?;
        Self::parse(&text, dir)
    }

    pub fn parse(text: &str, dir: &Path) -> R<Manifest> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("{}: plugin.json: {e}", dir.display()))?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        let id = s("id");
        // a reserved id ("tg", "dc", "irc") is only refused in discover(): MultiZilla's own
        // plugins next to multizilla.exe have them. Telegram's other accounts ("tg-2") are
        // never a plugin's.
        if !id_syntax(&id) || (id != TELEGRAM && mz_core::is_tg(&id)) {
            return Err(format!("{}: plugin.json: id \"{id}\" must be lowercase letters, digits, - or _ (not {})", dir.display(), RESERVED.join(", ")));
        }
        let command: Vec<String> = match v.get("command") {
            Some(Value::String(c)) => vec![c.clone()],
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
            _ => vec![],
        };
        if command.is_empty() || command[0].trim().is_empty() {
            return Err(format!("{}: plugin.json: no \"command\"", dir.display()));
        }
        Ok(Manifest {
            name: Some(s("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
            id,
            version: s("version"),
            description: s("description"),
            command,
            settings: v.get("settings").and_then(Value::as_array).cloned().unwrap_or_default(),
            login: v.get("login").cloned().filter(Value::is_object).unwrap_or(Value::Null),
            rooms: v.get("rooms").cloned().filter(Value::is_object).unwrap_or(Value::Null),
            can: v.get("can").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default(),
            dir: dir.to_path_buf(),
            account_of: None,
            // discover() knows the folder; a plugin.json on its own counts as the user's
            origin: Origin::User,
            full_model: v.get("full_model").and_then(Value::as_bool).unwrap_or(false),
            webview: v.get("webview").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).filter(|u| u.starts_with("https://")).map(String::from).collect()).unwrap_or_default(),
            multi_net: v.get("multi_net").and_then(Value::as_bool).unwrap_or(false),
            kind: if s("type") == "feature" { Kind::Feature } else { Kind::Network },
            commands: v
                .get("commands")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|c| {
                            let name = c.get("name").and_then(Value::as_str)?.trim().trim_start_matches('/').to_lowercase();
                            let ok = !name.is_empty() && name.len() <= 32 && name.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-');
                            ok.then(|| PluginCommand { name, help: c.get("help").and_then(Value::as_str).unwrap_or("").to_string() })
                        })
                        .collect()
                })
                .unwrap_or_default(),
            watch_messages: v.get("watch").and_then(Value::as_array).is_some_and(|a| a.iter().any(|w| w.as_str() == Some("messages"))),
        })
    }

    /// Account `n` of this plugin, under the id `<plugin>-<n>`.
    fn account(&self, n: u32) -> Manifest {
        let mut m = self.clone();
        m.id = format!("{}-{n}", self.id);
        m.name = format!("{} {n}", self.name);
        m.account_of = Some(self.id.clone());
        m
    }

    fn program(&self) -> PathBuf {
        // Android: MultiZilla's own programs are in the APK as lib<name>.so (see
        // install_mobile_plugins)
        #[cfg(target_os = "android")]
        if self.origin == Origin::Installed {
            if let Some(p) = android_program(&self.command[0]) {
                return p;
            }
        }
        let local = self.dir.join(&self.command[0]);
        let exe = local.with_extension(std::env::consts::EXE_EXTENSION);
        if local.is_file() {
            local
        } else if cfg!(windows) && exe.is_file() {
            // "multizilla-discord" in plugin.json, multizilla-discord.exe on Windows
            exe
        } else {
            PathBuf::from(&self.command[0])
        }
    }

    /// Whether it may send the full model: only MultiZilla's own plugins.
    pub fn trusted_model(&self) -> bool {
        self.full_model && self.origin == Origin::Installed
    }

    /// One of MultiZilla's own plugins (Discord, IRC, Matrix, Signal, or one more account of
    /// one): whatever the installer put next to multizilla.exe, by no list of names.
    pub fn own(&self) -> bool {
        self.origin == Origin::Installed
    }
}

/// Whether a plugin may run when nobody decided about it yet: one that the installer put
/// there, unless it needs a login first (Matrix).
fn default_on(m: &Manifest) -> bool {
    m.origin == Origin::Installed && m.settings.is_empty()
}

/// The form of a plugin id: a lowercase letter, then lowercase letters, digits, - or _.
fn id_syntax(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some('a'..='z')) && id.len() <= 32 && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// An id a plugin from the settings folder may have.
pub fn valid_id(id: &str) -> bool {
    id_syntax(id)
        && !RESERVED.contains(&id)
        // "tg-2", "tg-3", …: Telegram's other accounts; "dc-2", …: Discord's
        && !mz_core::is_tg(id)
        && !mz_core::is_dc(id)
}

/// Where plugins live: the settings folder first, then MultiZilla's own (next to the
/// program on Windows and Linux builds, Contents/Resources in a macOS app, /usr/lib/… in a
/// Linux package).
pub fn folders() -> Vec<PathBuf> {
    let mut out = vec![config::app_dir().join("plugins")];
    #[cfg(mobile)]
    out.push(mobile_plugins_dir());
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        out.push(exe_dir.join("plugins"));
        out.push(exe_dir.join("../Resources/plugins"));
        out.push(exe_dir.join("../lib/MultiZilla/plugins"));
        out.push(exe_dir.join("../lib/multizilla/plugins"));
    }
    // `npm run tauri dev`: the plugin programs as tools/build-plugins.mjs left them
    #[cfg(debug_assertions)]
    out.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../build/plugins"));
    out
}

/// Android: where MultiZilla's own plugins get their folder (plugin.json and files); the
/// programs themselves stay where Android put them (android_program).
#[cfg(mobile)]
fn mobile_plugins_dir() -> PathBuf {
    config::app_dir().join("own-plugins")
}

/// Android: MultiZilla's own plugins, as tools/build-plugins.mjs gives the desktops a folder
/// per plugin. An APK is no folder, so their files are built in and written to the app's data
/// folder at every start (an update brings new ones).
#[cfg(mobile)]
pub fn install_mobile_plugins() {
    // every plugin folder of the repository with its files, listed by build.rs
    const OWN: &[(&str, &[(&str, &str)])] = include!(concat!(env!("OUT_DIR"), "/own_plugins.rs"));
    for (name, files) in OWN {
        let dir = mobile_plugins_dir().join(name);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn!("plugin {name}: {}: {e}", dir.display());
            continue;
        }
        for (file, text) in *files {
            let p = dir.join(file);
            if std::fs::read_to_string(&p).ok().as_deref() != Some(*text) {
                if let Err(e) = std::fs::write(&p, text) {
                    log::warn!("plugin {name}: {}: {e}", p.display());
                }
            }
        }
    }
}

/// Android: the program `name` ("multizilla-telegram") as the APK brings it:
/// lib<name>.so (dashes as underscores) in the app's native library folder, the one place an
/// app may run programs from. That folder is where MultiZilla's own library was loaded from.
#[cfg(target_os = "android")]
fn android_program(name: &str) -> Option<PathBuf> {
    static LIB_DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = LIB_DIR.get_or_init(|| {
        let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
        let lib = maps.lines().filter_map(|l| l.split_whitespace().nth(5)).find(|p| p.ends_with("/libmultizilla_lib.so"))?;
        let dir = Path::new(lib).parent()?.to_path_buf();
        log::info!("plugin programs in {}", dir.display());
        Some(dir)
    });
    let p = dir.as_ref()?.join(format!("lib{}.so", name.replace('-', "_")));
    if p.is_file() {
        Some(p)
    } else {
        log::warn!("plugin program {} is missing", p.display());
        None
    }
}

/// Every plugin found (the first one with an id wins), and what was wrong with the others.
pub fn discover() -> (Vec<Manifest>, Vec<String>) {
    let (mut read, mut bad) = (Vec::<Manifest>::new(), Vec::new());
    for (i, folder) in folders().into_iter().enumerate() {
        // folders(): the settings folder first, then MultiZilla's own
        let origin = if i == 0 { Origin::User } else { Origin::Installed };
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join("plugin.json").is_file()).collect();
        dirs.sort();
        for dir in dirs {
            match Manifest::read(&dir) {
                Ok(m) => read.push(Manifest { origin, ..m }),
                Err(e) => bad.push(e),
            }
        }
    }
    (pick(read, &mut bad), bad)
}

/// The plugins that may run, from everything read: the first one with an id wins, except
/// that an id of a plugin next to multizilla.exe is MultiZilla's own and never taken by one
/// in the settings folder, and that one there can't have a reserved id ("tg", "all", …).
fn pick(read: Vec<Manifest>, bad: &mut Vec<String>) -> Vec<Manifest> {
    let installed: HashSet<String> = read.iter().filter(|m| m.origin == Origin::Installed).map(|m| m.id.clone()).collect();
    let mut found = Vec::<Manifest>::new();
    for m in read {
        let dir = m.dir.display();
        if m.origin == Origin::User && installed.contains(&m.id) {
            bad.push(format!("{dir}: id \"{}\" is MultiZilla's own", m.id));
        } else if m.origin == Origin::User && !valid_id(&m.id) {
            bad.push(format!("{dir}: plugin.json: id \"{}\" is reserved ({})", m.id, RESERVED.join(", ")));
        } else if found.iter().any(|f| f.id == m.id) {
            bad.push(format!("{dir}: id \"{}\" is already taken", m.id));
        } else {
            found.push(m);
        }
    }
    found
}

#[derive(Default)]
struct Proc {
    tx: Option<mpsc::UnboundedSender<String>>,
    pending: HashMap<u64, oneshot::Sender<R<Value>>>,
    next: u64,
    /// one per start: the reader of an older process stops reporting
    generation: u64,
    running: bool,
    connected: bool,
    text: String,
    identity: Option<Identity>,
    /// the process, until it has ended (then None: its number may go to another program)
    pid: Option<u32>,
    exited: Arc<std::sync::atomic::AtomicBool>,
    /// when it crashed lately (an own plugin is started again, RESTARTS times at most)
    crashes: Vec<std::time::Instant>,
}

#[derive(Default)]
struct State {
    procs: HashMap<String, Proc>,
    chats: HashMap<String, Chat>,
    history: HashMap<String, VecDeque<Message>>,
    /// the history changed since it was last written to disk
    dirty: bool,
    seq: u64,
    /// who you are on each network of a plugin with several ("tg-2", …)
    identities: HashMap<String, Identity>,
    /// plugins started because you asked to log in ("login": true with "start"): only then
    /// does Discord open its login window by itself, not at every start of MultiZilla
    login: HashSet<String>,
}

/// IRC and plugin messages, kept between sessions (the last KEEP of each chat).
fn history_path() -> PathBuf {
    config::app_dir().join("history.json")
}

fn load_history() -> HashMap<String, VecDeque<Message>> {
    std::fs::read(history_path())
        .ok()
        .and_then(|b| serde_json::from_slice::<HashMap<String, VecDeque<Message>>>(&b).ok())
        .unwrap_or_default()
}

/// A plugin's own window, as open_window builds it.
pub struct WindowSpec {
    pub plugin: String,
    pub label: String,
    pub url: tauri::Url,
    pub title: String,
    pub width: f64,
    pub height: f64,
    pub visible: bool,
    /// run in every page before its own script
    pub script: String,
    /// the addresses the page may go to (plugin.json's "webview")
    pub patterns: Vec<String>,
    /// a browser profile of its own (cookies, local storage) for one more account of a
    /// plugin (dc-2), so its page doesn't log in as the first account; None: the app's own
    pub profile: Option<PathBuf>,
}

/// What the plugins need of Tauri: implemented for an AppHandle of either engine (the system
/// WebView or Servo, chosen at the start), so that Plugins itself needs no engine type.
pub trait Host: Send + Sync + 'static {
    fn emit(&self, ev: &str, payload: Value);
    /// MultiZilla's own Plugins (from the app's state)
    fn plugins(&self) -> Option<Arc<Plugins>>;
    fn open_url(&self, url: &str) -> R<()>;
    fn destroy_window(&self, label: &str);
    fn eval(&self, label: &str, js: &str);
    fn show_window(&self, label: &str);
    fn hide_window(&self, label: &str);
    fn open_window(&self, spec: WindowSpec) -> R<()>;
    /// A login window (login_open): a visible browser window that may go anywhere on the web,
    /// with no access to MultiZilla at all.
    fn open_login(&self, plugin: &str, label: &str, url: tauri::Url, title: &str) -> R<()>;
    fn add_capability(&self, cap: tauri::ipc::CapabilityBuilder) -> R<()>;
}

impl<RT: Runtime> Host for tauri::AppHandle<RT> {
    fn emit(&self, ev: &str, payload: Value) {
        let _ = Emitter::emit(self, ev, payload);
    }

    fn plugins(&self) -> Option<Arc<Plugins>> {
        self.try_state::<crate::App>().map(|a| a.plugins.clone())
    }

    fn open_url(&self, url: &str) -> R<()> {
        use tauri_plugin_opener::OpenerExt;
        self.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
    }

    fn destroy_window(&self, label: &str) {
        if let Some(w) = self.get_webview_window(label) {
            finish_activity(&w);
            let _ = w.destroy();
        }
    }

    fn eval(&self, label: &str, js: &str) {
        if let Some(w) = self.get_webview_window(label) {
            let _ = w.eval(js);
        }
    }

    fn show_window(&self, label: &str) {
        if let Some(w) = self.get_webview_window(label) {
            low_memory(&w, false);
            let _ = w.show();
            let _ = w.set_focus();
        }
    }

    fn hide_window(&self, label: &str) {
        if let Some(w) = self.get_webview_window(label) {
            // Android can't hide an activity: it closes (the plugin hears webview_closed)
            finish_activity(&w);
            let _ = w.hide();
            low_memory(&w, true);
        }
    }

    fn open_window(&self, spec: WindowSpec) -> R<()> {
        use tauri::{WebviewUrl, WebviewWindowBuilder};
        let patterns = spec.patterns;
        let b = WebviewWindowBuilder::new(self, &spec.label, WebviewUrl::External(spec.url));
        #[cfg(desktop)]
        let b = match spec.profile {
            Some(dir) => b.data_directory(dir),
            None => b,
        };
        // Android: every window is an activity of its own, declared in the app's manifest
        // (src-tauri/gen/android: PluginActivity)
        #[cfg(target_os = "android")]
        let b = b.activity_name("PluginActivity");
        let w = b
            .title(spec.title)
            .inner_size(spec.width, spec.height)
            .visible(spec.visible)
            .initialization_script(&spec.script)
            // the page stays on the plugin's addresses; links elsewhere go to the browser
            .on_navigation(move |u| {
                let ok = url_allowed(&patterns, u.as_str()) || u.scheme() == "about" || u.scheme() == "blob" || u.scheme() == "data";
                if !ok {
                    log::info!("plugin window: {u} refused");
                }
                ok
            })
            .build()
            .map_err(|e| e.to_string())?;
        if !w.is_visible().unwrap_or(true) {
            low_memory(&w, true);
        }
        // closing it only hides it: the connection stays
        let hide = w.clone();
        let app = self.clone();
        let id = spec.plugin;
        w.on_window_event(move |e| match e {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = hide.hide();
                low_memory(&hide, true);
            }
            tauri::WindowEvent::Destroyed => {
                if let Some(p) = Host::plugins(&app) {
                    p.tell(&id, "webview_closed", Value::Null);
                }
            }
            _ => {}
        });
        Ok(())
    }

    fn open_login(&self, plugin: &str, label: &str, url: tauri::Url, title: &str) -> R<()> {
        use tauri::{WebviewUrl, WebviewWindowBuilder};
        // already open (a second try): the new address in the same window
        if let Some(w) = self.get_webview_window(label) {
            w.navigate(url).map_err(|e| e.to_string())?;
            let _ = w.show();
            let _ = w.set_focus();
            return Ok(());
        }
        let b = WebviewWindowBuilder::new(self, label, WebviewUrl::External(url));
        #[cfg(target_os = "android")]
        let b = b.activity_name("PluginActivity");
        #[cfg(desktop)]
        let b = b.center();
        let w = b
            .title(title)
            .inner_size(560.0, 720.0)
            // the login may pass any identity provider, and ends at the plugin's own
            // http://127.0.0.1 address; nothing else (file:, programs)
            .on_navigation(|u| matches!(u.scheme(), "https" | "http" | "about" | "blob" | "data"))
            .build()
            .map_err(|e| e.to_string())?;
        let _ = w.set_focus();
        let app = self.clone();
        let id = plugin.to_string();
        w.on_window_event(move |e| {
            if let tauri::WindowEvent::Destroyed = e {
                if let Some(p) = Host::plugins(&app) {
                    p.tell(&id, "login_closed", Value::Null);
                }
            }
        });
        Ok(())
    }

    fn add_capability(&self, cap: tauri::ipc::CapabilityBuilder) -> R<()> {
        Manager::add_capability(self, cap).map_err(|e| e.to_string())
    }
}

pub struct Plugins {
    app: Arc<dyn Host>,
    cfg: Arc<Mutex<Config>>,
    /// never held while taking another lock
    list: Mutex<Vec<Manifest>>,
    problems: Vec<String>,
    st: Mutex<State>,
}

/// The part of a chat key after "<plugin>:".
/// A call's pictures come from the plugin's own WebSocket on this computer, and nowhere else:
/// the window connects to it (the CSP allows ws://127.0.0.1 only).
fn local_video_url(url: &str) -> bool {
    url.strip_prefix("ws://127.0.0.1:")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(port, path)| port.parse::<u16>().is_ok() && !path.is_empty() && path.chars().all(|c| c.is_ascii_alphanumeric() || c == '/'))
}

/// Who is in a group call: names only, a sensible number of them.
fn call_people(v: &Value) -> Vec<String> {
    v.get("participants").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(64).map(|n| n.chars().take(80).collect()).collect()
}

/// A group call's cameras: their device numbers (which the pictures carry) and names.
fn call_tiles(v: &Value) -> Vec<Value> {
    v.get("tiles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let demux = t.get("demux").and_then(Value::as_u64).filter(|d| *d <= u32::MAX as u64)?;
            let name: String = t.get("name").and_then(Value::as_str).unwrap_or("").chars().take(80).collect();
            Some(json!({"demux": demux, "name": name}))
        })
        .take(64)
        .collect()
}

fn local(key: &str) -> &str {
    key.split_once(':').map(|(_, id)| id).unwrap_or(key)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A chat as a plugin reports it.
pub fn chat_from(net: &str, v: &Value) -> Option<Chat> {
    let id = id_of(v.get("id")?)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
    let i = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
    let b = |k: &str| v.get(k).and_then(Value::as_bool);
    let kind = s("kind").filter(|k| ["private", "group", "channel", "bot"].contains(&k.as_str())).unwrap_or_else(|| "private".into());
    Some(Chat {
        key: format!("{net}:{id}"),
        net: net.to_string(),
        title: s("title").filter(|t| !t.is_empty()).unwrap_or_else(|| id.clone()),
        username: s("username"),
        user_id: s("user_id"),
        unread: i("unread"),
        mentions: i("mentions"),
        muted: b("muted").unwrap_or(false),
        pinned: b("pinned").unwrap_or(false),
        archived: b("archived").unwrap_or(false),
        rank: i("rank"),
        last_text: s("last_text").unwrap_or_default(),
        // only a web address: a plugin has no business pointing at files on this computer
        photo: s("photo").filter(|p| p.starts_with("https://")),
        contact: b("contact").unwrap_or(false),
        friend: b("friend").unwrap_or(false),
        online: b("online").unwrap_or(false),
        server: s("server"),
        can_send: b("can_send").unwrap_or(true),
        id,
        kind,
        ..Default::default()
    })
}

/// What the user typed (`text`, with **bold** and the like) also as `plain` text with
/// `entities`, for `send` and `edit`: a plugin uses whichever its network understands.
fn with_formatting(params: &mut Value) {
    if let Some(text) = params.get("text").and_then(Value::as_str) {
        let (plain, ents) = format::md_entities(text);
        params["plain"] = json!(plain);
        params["entities"] = format::entities_to_json(&ents);
    }
}

/// A hidden plugin window (Discord's web app) keeps running, but asks WebView2 to use less
/// memory: it drops caches and may swap rarely used memory out ("best effort", see
/// ICoreWebView2_19::MemoryUsageTargetLevel). Normal again as soon as it is shown. Older
/// WebView2 runtimes without the setting: nothing happens.
/// (WebView2 only: Servo has no such setting.)
#[cfg(windows)]
fn low_memory<RT: Runtime>(w: &tauri::WebviewWindow<RT>, low: bool) {
    if std::any::TypeId::of::<RT>() != std::any::TypeId::of::<tauri::Wry>() {
        return;
    }
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;
    let label = w.label().to_string();
    let _ = w.with_webview(move |pw| {
        let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        // SAFETY: COM calls on the webview's own thread (with_webview runs there)
        let res = unsafe { pw.controller().CoreWebView2().and_then(|wv| wv.cast::<ICoreWebView2_19>()).and_then(|wv| wv.SetMemoryUsageTargetLevel(level)) };
        match res {
            Ok(()) => log::info!("plugin window {label}: memory target {}", if low { "low" } else { "normal" }),
            Err(e) => log::info!("plugin window {label}: memory target not set: {e}"),
        }
    });
}

#[cfg(not(windows))]
fn low_memory<RT: Runtime>(_w: &tauri::WebviewWindow<RT>, _low: bool) {}

/// Android: a plugin's window is an activity of its own (PluginActivity), and destroying the
/// window leaves that activity on screen, empty, in front of MultiZilla (Discord after its
/// login). Finishing it brings MultiZilla back.
#[cfg(target_os = "android")]
fn finish_activity<RT: Runtime>(w: &tauri::WebviewWindow<RT>) {
    let done = w.with_webview(|pw| {
        pw.jni_handle().exec(|env, activity, _webview| {
            if let Err(e) = env.call_method(activity, "finish", "()V", &[]) {
                log::warn!("plugin window: finishing its activity: {e}");
            }
        });
    });
    if let Err(e) = done {
        log::warn!("plugin window: {e}");
    }
}

#[cfg(not(target_os = "android"))]
fn finish_activity<RT: Runtime>(_w: &tauri::WebviewWindow<RT>) {}

/// Whether an address matches one of plugin.json's "webview" patterns: the same, or what a
/// pattern ending in "*" starts with ("https://discord.com/*"). Only https.
pub fn url_allowed(patterns: &[String], url: &str) -> bool {
    url.starts_with("https://")
        && patterns.iter().any(|p| match p.strip_suffix('*') {
            Some(prefix) => url.starts_with(prefix),
            None => url == p,
        })
}

/// Ids may come as text or as a number.
fn id_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A message as a plugin reports it. Formatting comes as `entities` (ranges of the text) or
/// as `"format": "markdown"`; MultiZilla makes the HTML itself, so a plugin can't put markup
/// or scripts in the window.
pub fn message_from(net: &str, chat_id: &str, v: &Value, seq: u64) -> Message {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
    let text = s("text").unwrap_or_default();
    let (text, entities) = match v.get("entities") {
        Some(e) => (text, format::entities_from_json(e)),
        None if s("format").as_deref() == Some("markdown") => format::md_entities(&text),
        None => (text, vec![]),
    };
    let kind = s("kind").filter(|k| ["msg", "join", "part", "service"].contains(&k.as_str())).unwrap_or_else(|| "msg".into());
    Message {
        chat: format!("{net}:{chat_id}"),
        id: v.get("id").and_then(id_of).unwrap_or_else(|| format!("local-{seq}")),
        date: v.get("date").and_then(Value::as_i64).filter(|d| *d > 0).unwrap_or_else(now),
        sender_id: v.get("sender_id").and_then(id_of),
        sender: s("sender").unwrap_or_default(),
        out: v.get("out").and_then(Value::as_bool).unwrap_or(false),
        html: format::tg_html(&text, &entities),
        text,
        kind,
        edited: v.get("edited").and_then(Value::as_bool).unwrap_or(false),
        mentioned: v.get("mentioned").and_then(Value::as_bool).unwrap_or(false),
        reply: v.get("reply_to").and_then(id_of).map(|id| ReplyTo { id, sender: String::new(), snippet: String::new() }),
        media: v.get("media").and_then(Value::as_array).map(|a| a.iter().filter_map(|m| media_from(net, m)).collect()).unwrap_or_default(),
        // the reactions so far ([{"emoji", "count", "mine"}]; later ones come as events)
        reactions: v
            .get("reactions")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|r| {
                        let emoji = r.get("emoji").and_then(Value::as_str).filter(|e| !e.is_empty())?;
                        let count = r.get("count").and_then(Value::as_i64).filter(|n| *n > 0)?;
                        Some(Reaction { emoji: emoji.to_string(), count, mine: r.get("mine").and_then(Value::as_bool).unwrap_or(false), ..Default::default() })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        pinned: v.get("pinned").and_then(Value::as_bool).unwrap_or(false),
        // a poll: its question and options are text, shown as such
        poll: v.get("poll").filter(|p| p.is_object()).and_then(|p| serde_json::from_value::<Poll>(p.clone()).ok()),
        read: true,
        ..Default::default()
    }
}

/// A picture or file of a message, as a plugin reports it. `file` (and `thumb`) are the
/// plugin's own ids, which come back with `download`; MultiZilla puts "<plugin id>:" in
/// front, so it knows where to ask. `path` and `preview` count only as an https address or
/// a file in the plugin's own data folder.
fn media_from(net: &str, v: &Value) -> Option<Media> {
    const KINDS: &[&str] = &["photo", "video", "gif", "sticker", "voice", "audio", "file"];
    let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let n = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
    let kind = s("kind").filter(|k| KINDS.contains(&k.as_str()))?;
    Some(Media {
        kind,
        name: s("name").unwrap_or_default(),
        size: n("size"),
        width: n("width") as i32,
        height: n("height") as i32,
        duration: n("duration") as i32,
        path: s("path").and_then(|p| plugin_path(net, &p)),
        preview: s("preview").and_then(|p| plugin_path(net, &p)),
        file: s("file").map(|f| format!("{net}:{f}")),
        thumb: s("thumb").map(|f| format!("{net}:{f}")),
        mime: s("mime"),
        ..Default::default()
    })
}

/// A file a plugin names for the interface: an https address, or a file in the plugin's own
/// data folder (only there may it point, and the interface can show files from it).
pub fn plugin_path(net: &str, p: &str) -> Option<String> {
    if p.starts_with("https://") {
        return Some(p.to_string());
    }
    let path = Path::new(p);
    let dir = config::app_dir().join("plugin-data").join(net).canonicalize().ok()?;
    (path.is_absolute() && path.canonicalize().ok()?.starts_with(&dir)).then(|| p.to_string())
}

impl Plugins {
    pub fn new(app: Arc<dyn Host>, cfg: Arc<Mutex<Config>>) -> Arc<Self> {
        let (found, problems) = discover();
        let mut list = found;
        // more accounts of a plugin, as config.json lists them: [{"id": "matrix-2", "of": "matrix"}]
        let accounts = cfg.lock().unwrap().values.get("plugin_accounts").and_then(Value::as_array).cloned().unwrap_or_default();
        for a in accounts {
            let (Some(id), Some(of)) = (a["id"].as_str(), a["of"].as_str()) else { continue };
            let n = id.strip_prefix(of).and_then(|r| r.strip_prefix('-')).and_then(|n| n.parse::<u32>().ok());
            let base = list.iter().find(|m| m.id == of && m.account_of.is_none()).cloned();
            match (n, base) {
                (Some(n), Some(b)) if !list.iter().any(|m| m.id == id) => list.push(b.account(n)),
                _ => log::warn!("plugin account {id} of {of}: skipped"),
            }
        }
        for p in &problems {
            log::warn!("plugin: {p}");
        }
        for m in &list {
            log::info!("plugin {} ({}) in {}", m.id, m.name, m.dir.display());
        }
        // what was said before: back from disk (unless switched off in Preferences); ids that
        // MultiZilla makes up itself start from the clock, so they don't meet the old ones
        let keep = cfg.lock().unwrap().values.get("keep_history").and_then(Value::as_bool).unwrap_or(true);
        let st = State { history: if keep { load_history() } else { HashMap::new() }, seq: now() as u64 * 1000, ..Default::default() };
        let me = Arc::new(Plugins { app, cfg, list: Mutex::new(list), problems, st: Mutex::new(st) });
        let saver = Arc::downgrade(&me);
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                match saver.upgrade() {
                    Some(p) => p.save_history(),
                    None => break,
                }
            }
        });
        me
    }

    /// Writes the history when it changed; switched off, the file goes away.
    pub fn save_history(&self) {
        let keep = self.cfg.lock().unwrap().values.get("keep_history").and_then(Value::as_bool).unwrap_or(true);
        if !keep {
            let _ = std::fs::remove_file(history_path());
            return;
        }
        let data = {
            let mut st = self.st.lock().unwrap();
            if !st.dirty {
                return;
            }
            st.dirty = false;
            serde_json::to_vec(&st.history)
        };
        match data {
            Ok(d) => {
                if let Err(e) = config::write_atomic(&history_path(), &d) {
                    log::warn!("history: {e}");
                }
            }
            Err(e) => log::warn!("history: {e}"),
        }
    }

    fn all(&self) -> Vec<Manifest> {
        self.list.lock().unwrap().clone()
    }

    fn emit(&self, ev: &str, payload: Value) {
        if ev == "message" {
            self.to_watchers(&payload);
        }
        self.app.emit(ev, payload);
    }

    /// A new message, on any network, also to the feature plugins that watch messages
    /// (never while holding a lock: tell takes the state lock).
    fn to_watchers(&self, payload: &Value) {
        let watchers: Vec<String> = self.all().into_iter().filter(|m| m.kind == Kind::Feature && m.watch_messages).map(|m| m.id).collect();
        if watchers.is_empty() {
            return;
        }
        let msg = &payload["msg"];
        let chat = msg["chat"].as_str().unwrap_or("");
        let title = self.st.lock().unwrap().chats.get(chat).map(|c| c.title.clone()).unwrap_or_default();
        let net = chat.split(':').next().unwrap_or("");
        let params = json!({
            "chat": chat, "network": net, "chat_title": title,
            "message": {
                "id": msg["id"], "sender": msg["sender"], "sender_id": msg["sender_id"], "text": msg["text"],
                "out": msg["out"], "date": msg["date"], "kind": msg["kind"], "mentioned": msg["mentioned"],
            },
        });
        for id in watchers {
            self.tell(&id, "message", params.clone());
        }
    }

    /// A command of a feature plugin, typed in `chat`: its answer says what to do with it.
    pub async fn command(&self, id: &str, name: &str, args: &str, chat: &str) -> R<Value> {
        let m = self.manifest(id).filter(|m| m.kind == Kind::Feature && m.commands.iter().any(|c| c.name == name));
        if m.is_none() {
            return Err(format!("/{name}: no such command of {id}"));
        }
        let title = self.st.lock().unwrap().chats.get(chat).map(|c| c.title.clone()).unwrap_or_default();
        let net = chat.split(':').next().unwrap_or("");
        self.call(id, "command", json!({"name": name, "args": args, "chat": chat, "network": net, "chat_title": title})).await
    }

    fn manifest(&self, id: &str) -> Option<Manifest> {
        self.list.lock().unwrap().iter().find(|m| m.id == id).cloned()
    }

    /// The plugin that `id` is one more account of ("dc-2" -> "dc"), if it is one.
    pub fn account_of(&self, id: &str) -> Option<String> {
        self.manifest(id).and_then(|m| m.account_of)
    }

    /// One more account of a plugin (Matrix, …): its new id, switched off until it has
    /// settings.
    pub fn add_account(&self, of: &str) -> R<String> {
        // a plugin with a login form, or Discord (its login is its own window)
        let base = self.manifest(of).filter(|m| m.account_of.is_none() && m.id != IRC && (!m.settings.is_empty() || m.id == DISCORD));
        let base = base.ok_or_else(|| format!("{of}: {}", tr!("no more than one account")))?;
        let m = {
            let mut list = self.list.lock().unwrap();
            let n = (2..).find(|n| !list.iter().any(|m| m.id == format!("{of}-{n}"))).unwrap_or(2);
            let m = base.account(n);
            list.push(m.clone());
            m
        };
        let mut cfg = self.cfg.lock().unwrap();
        let mut accounts = cfg.values.get("plugin_accounts").and_then(Value::as_array).cloned().unwrap_or_default();
        accounts.push(json!({"id": m.id, "of": of}));
        cfg.values.insert("plugin_accounts".into(), json!(accounts));
        let mut all = cfg.values.get("plugins").cloned().filter(Value::is_object).unwrap_or(json!({}));
        all[&m.id] = json!({"enabled": false, "settings": {}});
        cfg.values.insert("plugins".into(), all);
        cfg.save().map_err(|e| e.to_string())?;
        Ok(m.id)
    }

    /// An account away: logged out (if the plugin knows "logout"), stopped, its session
    /// and chats gone. One more account disappears entirely; the plugin's first account
    /// is left empty and switched off, ready to start over.
    pub async fn remove_account(self: &Arc<Self>, id: &str) -> R<()> {
        let m = self.manifest(id).ok_or_else(|| format!("no plugin {id}"))?;
        if id == IRC {
            return Err("IRC has servers, not accounts".into());
        }
        let _ = tokio::time::timeout(Duration::from_secs(5), self.call(id, "act", json!({"op": "logout", "chat": null, "args": {}}))).await;
        self.stop(id);
        let _ = std::fs::remove_dir_all(config::app_dir().join("plugin-data").join(id));
        {
            let mut st = self.st.lock().unwrap();
            let prefix = format!("{id}:");
            st.chats.retain(|k, _| !k.starts_with(&prefix));
            st.history.retain(|k, _| !k.starts_with(&prefix));
            st.dirty = true;
            if let Some(p) = st.procs.get_mut(id) {
                p.identity = None;
            }
        }
        self.emit("chats-reset", json!({"net": id}));
        {
            let mut cfg = self.cfg.lock().unwrap();
            let mut all = cfg.values.get("plugins").cloned().filter(Value::is_object).unwrap_or(json!({}));
            if m.account_of.is_some() {
                if let Some(o) = all.as_object_mut() {
                    o.remove(id);
                }
                let accounts: Vec<Value> = cfg
                    .values
                    .get("plugin_accounts")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter(|x| x["id"] != id).cloned().collect())
                    .unwrap_or_default();
                cfg.values.insert("plugin_accounts".into(), json!(accounts));
            } else {
                all[id] = json!({"enabled": false, "settings": {}});
            }
            cfg.values.insert("plugins".into(), all);
            cfg.save().map_err(|e| e.to_string())?;
        }
        if m.account_of.is_some() {
            self.list.lock().unwrap().retain(|x| x.id != id);
            self.st.lock().unwrap().procs.remove(id);
        }
        Ok(())
    }

    /// Forgets the chats and kept messages whose keys start with `prefix` (an IRC server
    /// that was removed: "irc:libera/"); the interface drops them too.
    pub fn forget(&self, prefix: &str) {
        {
            let mut st = self.st.lock().unwrap();
            st.chats.retain(|k, _| !k.starts_with(prefix));
            st.history.retain(|k, _| !k.starts_with(prefix));
            st.dirty = true;
        }
        let net = prefix.split(':').next().unwrap_or("");
        self.emit("chats-reset", json!({"net": net, "prefix": prefix}));
    }

    /// Forgets these chats and their kept messages; the interface has dropped them itself.
    pub fn forget_chats(&self, keys: &[String]) {
        let mut st = self.st.lock().unwrap();
        for k in keys {
            st.chats.remove(k);
            st.history.remove(k);
        }
        st.dirty = true;
    }

    /// The plugin a chat key ("<id>:…") or network id belongs to; "tg-2" belongs to
    /// Telegram, which has a network per account (`multi_net`).
    pub fn owns(&self, key_or_net: &str) -> Option<String> {
        owner_in(&self.list.lock().unwrap(), key_or_net)
    }

    /// How a chat goes to its plugin: the part after "<id>:", or the whole key for a plugin
    /// with a network per account (it needs to know which account).
    fn chat_arg(&self, id: &str, key: &str) -> String {
        if self.manifest(id).is_some_and(|m| m.multi_net) {
            key.to_string()
        } else {
            local(key).to_string()
        }
    }

    /// This plugin's block in the settings ("plugins", saved in plugin-data/<id>/config.json):
    /// {"enabled": bool, "settings": {…}}
    fn conf(&self, id: &str) -> Value {
        self.cfg.lock().unwrap().values.get("plugins").and_then(|p| p.get(id)).cloned().unwrap_or(Value::Null)
    }

    /// Someone said on or off for this plugin (the question, Preferences, the wizard).
    fn decided(&self, id: &str) -> bool {
        self.conf(id).get("enabled").is_some_and(Value::is_boolean)
    }

    /// On as decided; without a decision only what the installer placed. A built-in one
    /// (Matrix) waits until you switch it on, and one in the settings folder until the user
    /// said yes to it.
    fn enabled(&self, id: &str) -> bool {
        let on = self.manifest(id).is_some_and(|m| default_on(&m));
        self.conf(id).get("enabled").and_then(Value::as_bool).unwrap_or(on)
    }

    /// Whether it may start by itself: switched on, and for one more account (matrix-2)
    /// its plugin too. Built-in ones (Telegram, Discord, IRC) can be switched off as well.
    pub fn is_on(&self, id: &str) -> bool {
        let base = self.manifest(id).and_then(|m| m.account_of);
        self.enabled(id) && base.map_or(true, |b| self.enabled(&b))
    }

    /// Switched on again by something the user did for it (logging in to Telegram or
    /// Discord, connecting to IRC): stored, nothing started here.
    pub fn switch_on(&self, id: &str) {
        if self.enabled(id) {
            return;
        }
        let mut cfg = self.cfg.lock().unwrap();
        let mut all = cfg.values.get("plugins").cloned().filter(Value::is_object).unwrap_or(json!({}));
        if !all[id].is_object() {
            all[id] = json!({});
        }
        all[id]["enabled"] = json!(true);
        cfg.values.insert("plugins".into(), all);
        if let Err(e) = cfg.save() {
            log::warn!("plugin {id}: switched on, not saved: {e}");
        }
    }

    /// The user's answer to "activate this new plugin?", or its switch in Preferences ›
    /// Plugins: stored, then started or stopped (with its other accounts when it goes off).
    /// Telegram, Discord and IRC start only when there is something to start: an account,
    /// a Discord login, an IRC server.
    pub fn decide(self: &Arc<Self>, id: &str, enable: bool) -> R<()> {
        let m = self.manifest(id).ok_or_else(|| format!("no plugin {id}"))?;
        {
            let mut cfg = self.cfg.lock().unwrap();
            let mut all = cfg.values.get("plugins").cloned().filter(Value::is_object).unwrap_or(json!({}));
            if !all[id].is_object() {
                all[id] = json!({});
            }
            all[id]["enabled"] = json!(enable);
            cfg.values.insert("plugins".into(), all);
            let mut seen = cfg.values.get("plugin_versions").cloned().filter(Value::is_object).unwrap_or(json!({}));
            seen[id] = json!(m.version);
            cfg.values.insert("plugin_versions".into(), seen);
            cfg.save().map_err(|e| e.to_string())?;
        }
        if !enable {
            self.stop(id);
            for acc in self.all().into_iter().filter(|a| a.account_of.as_deref() == Some(id)) {
                self.stop(&acc.id);
            }
            return Ok(());
        }
        let nothing_yet = match id {
            IRC => !self.cfg.lock().unwrap().has_irc_servers(),
            DISCORD => !config::discord_logged_in(),
            TELEGRAM => !self.cfg.lock().unwrap().networks().iter().any(|n| n == TELEGRAM),
            _ => false,
        };
        if nothing_yet {
            return Ok(());
        }
        self.start(id)?;
        for acc in self.all().into_iter().filter(|a| a.account_of.as_deref() == Some(id)) {
            if self.enabled(&acc.id) && (id != DISCORD || config::discord_account_logged_in(&acc.id)) {
                self.start(&acc.id)?;
            }
        }
        Ok(())
    }

    /// A plugin program that has a newer (or older) version than last time: said once in
    /// MultiZilla's tab, then remembered.
    fn note_version(&self, m: &Manifest) {
        if m.own() || m.account_of.is_some() || m.version.is_empty() {
            return;
        }
        let before = {
            let mut cfg = self.cfg.lock().unwrap();
            let mut seen = cfg.values.get("plugin_versions").cloned().filter(Value::is_object).unwrap_or(json!({}));
            let before = seen.get(&m.id).and_then(Value::as_str).map(String::from);
            if before.as_deref() == Some(m.version.as_str()) {
                return;
            }
            seen[&m.id] = json!(m.version);
            cfg.values.insert("plugin_versions".into(), seen);
            if let Err(e) = cfg.save() {
                log::warn!("plugin {}: version not saved: {e}", m.id);
            }
            before
        };
        if let Some(old) = before {
            self.info_vars(&m.id, tr!("updated: {old} → {new}"), json!({"old": old, "new": m.version}));
        }
    }

    /// For Preferences › Plugins and the start of the interface.
    pub fn describe(&self) -> Value {
        // settings before state: never hold one lock while taking the other one
        let all = self.all();
        let conf: HashMap<String, (bool, Value, bool)> = all
            .iter()
            .map(|m| (m.id.clone(), (self.enabled(&m.id), self.conf(&m.id).get("settings").cloned().unwrap_or(json!({})), self.decided(&m.id))))
            .collect();
        let st = self.st.lock().unwrap();
        let list: Vec<Value> = all
            .iter()
            .map(|m| {
                let p = st.procs.get(&m.id);
                json!({
                    "id": m.id, "name": m.name, "version": m.version, "description": m.description, "builtin": m.own(),
                    "origin": m.origin.as_str(), "decided": conf[&m.id].2,
                    // nobody said yes or no yet to a plugin the user (or another program) put there
                    "new": m.origin == Origin::User && m.account_of.is_none() && !conf[&m.id].2,
                    "account_of": m.account_of,
                    "type": m.kind.as_str(), "commands": m.commands, "watch_messages": m.watch_messages,
                    "dir": m.dir, "settings": m.settings, "login": m.login, "rooms": m.rooms, "can": m.can, "multi_net": m.multi_net, "enabled": conf[&m.id].0,
                    "values": conf[&m.id].1,
                    "running": p.is_some_and(|p| p.running),
                    "connected": p.is_some_and(|p| p.connected),
                    "text": p.map(|p| p.text.clone()).unwrap_or_default(),
                })
            })
            .collect();
        json!({"plugins": list, "problems": self.problems, "folder": folders()[0]})
    }

    pub fn identities(&self) -> serde_json::Map<String, Value> {
        let all = self.all();
        let st = self.st.lock().unwrap();
        let mut out: serde_json::Map<String, Value> = all.iter().map(|m| (m.id.clone(), json!(st.procs.get(&m.id).and_then(|p| p.identity.clone())))).collect();
        for (net, who) in &st.identities {
            out.insert(net.clone(), json!(who));
        }
        out
    }

    pub fn all_chats(&self) -> Vec<Chat> {
        self.st.lock().unwrap().chats.values().cloned().collect()
    }

    /// Starts every plugin that is switched on (IRC, Discord and Telegram have their own
    /// rules: start_networks). One more Discord account only once it has logged in: without
    /// a login its window would open at every start.
    pub fn start_all(self: &Arc<Self>) {
        for m in self.all() {
            let dc_waits = m.account_of.as_deref() == Some(DISCORD) && !config::discord_account_logged_in(&m.id);
            if m.id != IRC && m.id != DISCORD && m.id != TELEGRAM && !dc_waits && self.is_on(&m.id) {
                if let Err(e) = self.start(&m.id) {
                    self.info(&m.id, &e);
                }
            }
        }
    }

    fn status(&self, id: &str, text: &str, connected: bool) {
        self.status_vars(id, text, Value::Null, connected);
    }

    /// As status, with values for the {placeholders} of the text.
    fn status_vars(&self, id: &str, text: &str, vars: Value, connected: bool) {
        if let Some(p) = self.st.lock().unwrap().procs.get_mut(id) {
            p.text = text.to_string();
            p.connected = connected;
        }
        self.emit("net-state", json!({"net": id, "text": text, "vars": vars, "connected": connected}));
    }

    fn info(&self, id: &str, text: &str) {
        self.info_vars(id, text, Value::Null);
    }

    /// As info, with values for the {placeholders} of a text that the interface translates.
    fn info_vars(&self, id: &str, text: &str, vars: Value) {
        let (name, version) = self.manifest(id).map(|m| (m.name.clone(), m.version.clone())).unwrap_or_else(|| (id.to_string(), String::new()));
        // the interface translates the text (built-in plugins send English from tr!); id and
        // version label the line in MultiZilla's tab
        self.emit("irc-info", json!({"id": id, "name": name, "version": version, "text": text, "vars": vars}));
    }

    /// (Re)starts one plugin.
    /// Starts a plugin because you asked to log in: its "start" says so ("login": true).
    pub fn start_login(self: &Arc<Self>, id: &str) -> R<()> {
        self.st.lock().unwrap().login.insert(id.to_string());
        self.start(id)
    }

    pub fn start(self: &Arc<Self>, id: &str) -> R<()> {
        let Some(m) = self.manifest(id) else {
            log::warn!("plugin {id}: not started: no such plugin");
            return Err(format!("no plugin {id}"));
        };
        self.stop(id);
        self.note_version(&m);
        log::info!("plugin {id}: starting {}", m.program().display());
        if let Err(e) = self.start_process(&m) {
            log::warn!("plugin {id}: not started: {e}");
            return Err(e);
        }
        let os_pid = self.st.lock().unwrap().procs.get(id).and_then(|p| p.pid);
        log::info!("plugin {id}: process {} runs", os_pid.map(|p| p.to_string()).unwrap_or_else(|| "?".into()));
        self.status(id, tr!("starting…"), false);

        let settings = self.conf(id).get("settings").cloned().unwrap_or(json!({}));
        let login = self.st.lock().unwrap().login.remove(id);
        let data = config::app_dir().join("plugin-data").join(id);
        let _ = std::fs::create_dir_all(&data);
        let language = self.cfg.lock().unwrap().values.get("language").cloned().unwrap_or(json!("en"));
        // MultiZilla's settings a plugin needs; IRC's servers (with passwords) only for our own IRC
        let config = {
            let cfg = self.cfg.lock().unwrap();
            let mut c = json!({"friend_days": cfg.values.get("friend_days").and_then(Value::as_i64).unwrap_or(14)});
            if id == IRC && m.own() {
                c["irc_servers"] = cfg.values.get("irc_servers").cloned().unwrap_or(json!([]));
                c["irc_joins"] = cfg.values.get("irc_joins").cloned().unwrap_or(json!(false));
                c["irc_notify"] = irc_notify(&cfg.values);
            }
            // Telegram's API key and accounts only for our own Telegram
            if id == TELEGRAM && m.own() {
                for k in TG_KEYS {
                    if let Some(v) = cfg.values.get(*k) {
                        c[*k] = v.clone();
                    }
                }
            }
            c
        };
        let generation = self.st.lock().unwrap().procs.get(id).map(|p| p.generation).unwrap_or(0);
        let answered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let me = self.clone();
        let pid = id.to_string();
        let done = answered.clone();
        tauri::async_runtime::spawn(async move {
            let params = json!({"settings": settings, "data_dir": data, "net": pid, "language": language, "version": env!("CARGO_PKG_VERSION"),
                "config": config, "login": login});
            let r = me.call(&pid, "start", params).await;
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            match r {
                Ok(_) => log::info!("plugin {pid}: started"),
                Err(e) => {
                    log::warn!("plugin {pid}: start failed: {e}");
                    me.info(&pid, &e);
                }
            }
        });
        // the watchdog: a plugin that hangs while starting is named, not just slow
        let me = self.clone();
        let pid = id.to_string();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(START_WAIT).await;
            if !answered.load(std::sync::atomic::Ordering::SeqCst) && me.current(&pid, generation) {
                me.hangs(&pid, "start");
            }
        });
        Ok(())
    }

    /// A plugin doesn't answer: say which one, in the status bar and MultiZilla's tab.
    fn hangs(&self, id: &str, method: &str) {
        log::warn!("plugin {id}: no answer to \"{method}\"");
        self.status(id, tr!("not responding"), false);
        let wait = if self.full_model(id) { WAIT_FULL } else { WAIT };
        self.info(id, &format!("does not answer (\"{method}\", {} s). Stop or restart it in Preferences › Networks & accounts.", if method == "start" { START_WAIT.as_secs() } else { wait.as_secs() }));
    }

    /// The bookkeeping of a new start: its generation.
    fn register(&self, id: &str, tx: mpsc::UnboundedSender<String>, pid: Option<u32>, exited: Arc<std::sync::atomic::AtomicBool>) -> u64 {
        let mut st = self.st.lock().unwrap();
        let p = st.procs.entry(id.to_string()).or_default();
        p.generation += 1;
        p.tx = Some(tx);
        p.running = true;
        p.pid = pid;
        p.exited = exited;
        p.generation
    }

    /// A plugin program: JSON lines over its stdin and stdout.
    fn start_process(self: &Arc<Self>, m: &Manifest) -> R<()> {
        // tokio's child process needs the runtime: synchronous commands (plugin_start) run
        // outside it, on Android on the WebView's IPC thread, where the panic ended the app
        let rt = tauri::async_runtime::handle();
        let _rt = rt.inner().enter();
        let id = m.id.as_str();
        let mut cmd = tokio::process::Command::new(m.program());
        cmd.args(&m.command[1..])
            .current_dir(&m.dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console window for the plugin
        let mut child = cmd.spawn().map_err(|e| format!("{}: {e}", m.command.join(" ")))?;
        let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let exited = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let generation = self.register(id, tx, child.id(), exited.clone());

        // writer: one JSON object per line
        let mut stdin = stdin.ok_or("no stdin")?;
        tauri::async_runtime::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
        });
        // what the plugin writes on stderr goes to MultiZilla's log
        if let Some(err) = stderr {
            let pid = id.to_string();
            tauri::async_runtime::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    log::info!("plugin {pid}: {l}");
                }
            });
        }
        // reader: answers and events, until the plugin ends
        let me = self.clone();
        let pid = id.to_string();
        let stdout = stdout.ok_or("no stdout")?;
        tauri::async_runtime::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                if !me.current(&pid, generation) {
                    break;
                }
                match serde_json::from_str::<Value>(&l) {
                    Ok(v) => me.on_line(&pid, v),
                    Err(_) if l.trim().is_empty() => {}
                    Err(e) => log::warn!("plugin {pid}: not JSON ({e}): {l}"),
                }
            }
            let code = child.wait().await.ok().and_then(|s| s.code());
            exited.store(true, std::sync::atomic::Ordering::SeqCst);
            if me.current(&pid, generation) {
                me.ended(&pid);
                log::warn!("plugin {pid} ended (exit code {code:?})");
                let code = code.map(|c| c.to_string()).unwrap_or_else(|| "?".into());
                me.crashed(&pid, &code).await;
            }
        });
        Ok(())
    }

    /// A plugin ended without being asked to. One of MultiZilla's own (a crash in TDLib,
    /// say) starts again by itself, at most RESTARTS times in ten minutes; any other is
    /// only reported.
    async fn crashed(self: &Arc<Self>, id: &str, code: &str) {
        // Windows shuts down and ended the plugin itself: starting it again would only show
        // an error window (0xc0000142)
        if crate::process::session_ending() {
            log::info!("plugin {id}: Windows is shutting down, not started again");
            return;
        }
        let own = self.manifest(id).is_some_and(|m| m.own());
        let again = own && {
            let mut st = self.st.lock().unwrap();
            let p = st.procs.entry(id.to_string()).or_default();
            let now = std::time::Instant::now();
            p.crashes.retain(|t| now.duration_since(*t) < Duration::from_secs(600));
            p.crashes.push(now);
            p.crashes.len() <= RESTARTS
        };
        let vars = json!({"code": code, "n": RESTARTS});
        if !again {
            let text = if own {
                tr!("stopped (exit code {code}), {n} times in ten minutes: it stays off. Start it again in Preferences › Networks & accounts.")
            } else {
                tr!("stopped (exit code {code})")
            };
            self.info_vars(id, text, vars);
            return;
        }
        self.info_vars(id, tr!("stopped (exit code {code}); starting it again…"), vars);
        let generation = self.st.lock().unwrap().procs.get(id).map(|p| p.generation).unwrap_or(0);
        tokio::time::sleep(Duration::from_secs(2)).await;
        // nobody started or stopped it in the meantime, and Windows isn't shutting down
        if !crate::process::session_ending() && self.st.lock().unwrap().procs.get(id).is_some_and(|p| p.generation == generation && !p.running) {
            if let Err(e) = self.start(id) {
                self.info(id, &e);
            }
        }
    }

    /// Whether the plugin runs now (started, not stopped or ended).
    pub fn running(&self, id: &str) -> bool {
        self.st.lock().unwrap().procs.get(id).is_some_and(|p| p.running)
    }

    fn current(&self, id: &str, generation: u64) -> bool {
        self.st.lock().unwrap().procs.get(id).is_some_and(|p| p.generation == generation)
    }

    /// The process is gone: open questions fail, its chats stay (greyed in the status bar).
    fn ended(&self, id: &str) {
        self.close_window(id);
        self.app.destroy_window(&Self::login_label(id));
        let pending: Vec<_> = {
            let mut st = self.st.lock().unwrap();
            let Some(p) = st.procs.get_mut(id) else { return };
            p.tx = None;
            p.running = false;
            p.drain_pending()
        };
        for w in pending {
            let _ = w.send(Err(tr!("The plugin stopped.").into()));
        }
        self.status(id, tr!("not connected"), false);
    }

    /// Asks the plugin to stop, and ends it after `grace` if it is still there.
    pub fn stop(&self, id: &str) {
        if let Some(end) = self.ask_stop(id) {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(3));
                end();
            });
        }
    }

    /// MultiZilla quits: every plugin gets half a second, then it is ended.
    pub fn stop_all(&self) {
        let ends: Vec<_> = self.all().iter().filter_map(|m| self.ask_stop(&m.id)).collect();
        if !ends.is_empty() {
            std::thread::sleep(Duration::from_millis(500));
        }
        for end in ends {
            end();
        }
    }

    /// Sends "stop" and closes its stdin; what ends the process if it doesn't go by itself.
    fn ask_stop(&self, id: &str) -> Option<impl FnOnce()> {
        let (pid, exited) = {
            let mut st = self.st.lock().unwrap();
            let p = st.procs.get_mut(id).filter(|p| p.running)?;
            if let Some(tx) = &p.tx {
                let _ = tx.send(json!({"method": "stop"}).to_string());
            }
            p.generation += 1; // its reader stops reporting
            (p.pid.take(), p.exited.clone())
        };
        self.ended(id); // drops tx: the writer ends and the plugin's stdin closes
        let pid = pid?;
        Some(move || {
            if !exited.load(std::sync::atomic::Ordering::SeqCst) {
                crate::process::kill_tree(pid);
            }
        })
    }

    /// A question to the plugin; its answer (`result`) or its `error`.
    pub async fn call(&self, id: &str, method: &str, params: Value) -> R<Value> {
        let op = params.get("op").and_then(Value::as_str).unwrap_or("");
        let wait = if (self.own(id) && method == "act" && LONG_OPS.contains(&op)) || method == "download" {
            WAIT_LONG
        } else if self.full_model(id) {
            WAIT_FULL
        } else {
            WAIT
        };
        let rx = {
            let mut st = self.st.lock().unwrap();
            let p = st.procs.get_mut(id).filter(|p| p.running).ok_or(tr!("The plugin is not running."))?;
            p.next += 1;
            let n = p.next;
            let (tx, rx) = oneshot::channel();
            p.pending.insert(n, tx);
            p.tx.as_ref().ok_or(tr!("The plugin is not running."))?.send(json!({"id": n, "method": method, "params": params}).to_string()).map_err(|e| e.to_string())?;
            rx
        };
        match tokio::time::timeout(wait, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(tr!("The plugin stopped.").into()),
            Err(_) => {
                if method != "start" {
                    self.hangs(id, method); // "start" has its own, earlier watchdog
                }
                let name = self.manifest(id).map(|m| m.name.clone()).unwrap_or_else(|| id.to_string());
                Err(format!("{name}: {method}: {}", tr!("the plugin did not answer")))
            }
        }
    }

    /// Something to tell the plugin; no answer expected.
    pub fn tell(&self, id: &str, method: &str, params: Value) {
        if let Some(tx) = self.st.lock().unwrap().procs.get(id).and_then(|p| p.tx.as_ref()) {
            let _ = tx.send(json!({"method": method, "params": params}).to_string());
        }
    }

    /// What a feature plugin may report: no chats or messages (it has no network), but its
    /// status, a line in a chat that only you see, a notification, the log, a web page.
    fn on_feature_line(&self, id: &str, ev: &str, v: &Value) {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let name = self.manifest(id).map(|m| m.name).unwrap_or_else(|| id.to_string());
        match ev {
            "status" => self.status_vars(id, &s("text"), v.get("vars").cloned().unwrap_or(Value::Null), v.get("connected").and_then(Value::as_bool).unwrap_or(false)),
            // in a chat: a line there, for you only; without one: in MultiZilla's tab
            "info" if !s("chat").is_empty() => self.emit("plugin-info", json!({"chat": s("chat"), "name": name, "text": s("text")})),
            "info" => self.info_vars(id, &s("text"), v.get("vars").cloned().unwrap_or(Value::Null)),
            "notify" => self.emit("plugin-notify", json!({"name": name, "title": s("title"), "body": s("body"), "chat": v.get("chat")})),
            "log" => log::info!("plugin {id}: {}", s("text")),
            "open_url" => {
                let url = s("url");
                if url.starts_with("https://") || url.starts_with("http://") {
                    if let Err(e) = self.app.open_url(&url) {
                        self.info(id, &format!("{url}: {e}"));
                    }
                } else {
                    log::warn!("plugin {id}: open_url refused for \"{url}\"");
                }
            }
            other => log::warn!("plugin {id}: \"{other}\" ignored: a feature plugin has no chats of its own"),
        }
    }

    /// Another account of the same plugin that is this same person (by their id): then the
    /// one to remove, always an extra account (Matrix 2, …), never the plugin's first.
    fn same_account(&self, id: &str, who: &str) -> Option<String> {
        let list = self.all();
        let family = |m: &Manifest| m.account_of.clone().unwrap_or_else(|| m.id.clone());
        let me = list.iter().find(|m| m.id == id)?;
        let st = self.st.lock().unwrap();
        let other = list.iter().find(|m| {
            m.id != id && family(m) == family(me) && st.procs.get(&m.id).and_then(|p| p.identity.as_ref()).is_some_and(|i| i.id == who)
        })?;
        Some(if me.account_of.is_some() { id.to_string() } else { other.id.clone() })
    }

    fn on_line(&self, id: &str, v: Value) {
        // an answer
        if let Some(n) = v.get("id").and_then(Value::as_u64).filter(|_| v.get("event").is_none()) {
            let waiter = self.st.lock().unwrap().procs.get_mut(id).and_then(|p| p.pending.remove(&n));
            if let Some(w) = waiter {
                let r = match v.get("error") {
                    Some(e) if !e.is_null() => Err(e.as_str().map(String::from).unwrap_or_else(|| e.to_string())),
                    _ => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                };
                let _ = w.send(r);
            }
            return;
        }
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        if self.manifest(id).is_some_and(|m| m.kind == Kind::Feature) {
            self.on_feature_line(id, &s("event"), &v);
            return;
        }
        if self.own(id) && self.on_own_line(id, &s("event"), &v) {
            return;
        }
        if self.full_model(id) && self.on_model_line(id, &s("event"), &v) {
            return;
        }
        match s("event").as_str() {
            ev @ ("webview_open" | "webview_eval" | "webview_show" | "webview_hide" | "webview_close") => self.webview(id, ev, &v),
            "login_open" => self.open_login(id, &s("url"), &s("title")),
            "login_close" => self.app.destroy_window(&Self::login_label(id)),
            // a step of a login the plugin leads (Signal: the QR code to scan), shown in Add
            // an account and on its page in Preferences; "done" ends it. The QR code is only
            // text to draw, never a link that is opened.
            "login" => self.emit(
                "plugin-login",
                json!({
                    "net": id, "text": s("text"), "vars": v.get("vars").cloned().unwrap_or(Value::Null),
                    "qr": Some(s("qr")).filter(|q| !q.is_empty() && q.len() <= 2000),
                    "done": v.get("done").and_then(Value::as_bool).unwrap_or(false),
                    "error": v.get("error").and_then(Value::as_bool).unwrap_or(false),
                }),
            ),
            "typing" | "read" => {
                // "chat" with or without "<plugin>:" in front
                let chat = v.get("chat").and_then(id_of).unwrap_or_default();
                let key = if chat.starts_with(&format!("{id}:")) { chat } else { format!("{id}:{chat}") };
                let ev = s("event");
                let payload = if ev == "typing" {
                    json!({"chat": key, "name": s("name"), "typing": v.get("typing").and_then(Value::as_bool).unwrap_or(true)})
                } else {
                    json!({"chat": key, "unread": v.get("unread").and_then(Value::as_i64).unwrap_or(0)})
                };
                self.emit(&ev, payload);
            }
            // a call: ringing in or out, connected, ended (the call bar follows it)
            "call" => {
                let chat = v.get("chat").and_then(id_of).unwrap_or_default();
                let key = if chat.starts_with(&format!("{id}:")) { chat } else { format!("{id}:{chat}") };
                self.emit(
                    "call",
                    json!({
                        "net": id, "chat": key, "call": v.get("call").and_then(id_of).unwrap_or_default(), "state": s("state"),
                        "name": s("name"), "text": s("text"), "vars": v.get("vars").cloned().unwrap_or(Value::Null),
                        "video": v.get("video").and_then(Value::as_bool).unwrap_or(false),
                        "camera": v.get("camera").and_then(Value::as_bool).unwrap_or(false),
                        "remote_video": v.get("remote_video").and_then(Value::as_bool).unwrap_or(false),
                        "video_url": v.get("video_url").and_then(Value::as_str).filter(|u| local_video_url(u)),
                        "group": v.get("group").and_then(Value::as_bool).unwrap_or(false),
                        "participants": call_people(&v),
                        "tiles": call_tiles(&v),
                    }),
                );
            }
            "status" => self.status_vars(id, &s("text"), v.get("vars").cloned().unwrap_or(Value::Null), v.get("connected").and_then(Value::as_bool).unwrap_or(false)),
            "identity" => {
                let name = s("name");
                let me = Identity {
                    id: Some(s("id")).filter(|i| !i.is_empty()).unwrap_or_else(|| name.clone()),
                    username: Some(s("username")).filter(|u| !u.is_empty()),
                    name,
                    ..Default::default()
                };
                if let Some(p) = self.st.lock().unwrap().procs.get_mut(id) {
                    p.identity = Some(me.clone());
                }
                // the same account twice (Matrix and Matrix 2 as one person) is no use: the
                // extra one goes again, logged out, and MultiZilla says why
                if let Some(extra) = self.same_account(id, &me.id) {
                    self.info(&extra, tr!("That account is already in MultiZilla; the second one is removed again."));
                    let app = self.app.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Some(p) = app.plugins() {
                            if let Err(e) = p.remove_account(&extra).await {
                                log::warn!("removing {extra}: {e}");
                            }
                        }
                    });
                    return;
                }
                self.emit("me", json!({"net": id, "identity": me}));
            }
            "chat" => {
                let Some(c) = v.get("chat").and_then(|c| chat_from(id, c)) else {
                    log::warn!("plugin {id}: chat without id");
                    return;
                };
                let c = {
                    let mut st = self.st.lock().unwrap();
                    // what the plugin leaves out, MultiZilla keeps from before
                    let old = st.chats.get(&c.key).cloned();
                    let mut c = c;
                    if let Some(o) = old {
                        let has = |k: &str| v["chat"].get(k).is_some();
                        if !has("rank") { c.rank = o.rank; }
                        c.sent = c.sent.max(o.sent);
                        if !has("last_text") { c.last_text = o.last_text; }
                        if !has("unread") { c.unread = o.unread; }
                        if !has("mentions") { c.mentions = o.mentions; }
                    }
                    st.chats.insert(c.key.clone(), c.clone());
                    c
                };
                self.emit("chats", json!({"net": id, "chats": [c]}));
            }
            "chat_gone" => {
                let key = format!("{id}:{}", v.get("chat").and_then(id_of).unwrap_or_default());
                let mut st = self.st.lock().unwrap();
                st.chats.remove(&key);
                st.history.remove(&key);
                st.dirty = true;
                drop(st);
                self.emit("chat-gone", json!({"chat": key}));
            }
            "message" => {
                let m = v.get("message").cloned().unwrap_or(Value::Null);
                if let Some(chat) = m.get("chat").and_then(id_of) {
                    self.add_message(id, &chat, &m, true);
                } else {
                    log::warn!("plugin {id}: message without chat");
                }
            }
            "message_edit" => {
                let m = v.get("message").cloned().unwrap_or(Value::Null);
                let Some(chat) = m.get("chat").and_then(id_of) else { return };
                let msg = message_from(id, &chat, &m, 0);
                {
                    let mut st = self.st.lock().unwrap();
                    if let Some(old) = st.history.get_mut(&msg.chat).and_then(|h| h.iter_mut().find(|o| o.id == msg.id)) {
                        *old = msg.clone();
                        st.dirty = true;
                    }
                }
                self.emit("message-edit", json!({"msg": msg}));
            }
            "message_delete" => {
                let chat = format!("{id}:{}", v.get("chat").and_then(id_of).unwrap_or_default());
                let ids: Vec<String> = v.get("ids").and_then(Value::as_array).map(|a| a.iter().filter_map(id_of).collect()).unwrap_or_default();
                {
                    let mut st = self.st.lock().unwrap();
                    if let Some(h) = st.history.get_mut(&chat) {
                        h.retain(|m| !ids.contains(&m.id));
                        st.dirty = true;
                    }
                }
                self.emit("message-delete", json!({"chat": chat, "ids": ids}));
            }
            // someone reacted (delta 1) or took a reaction back (delta -1): kept with the message
            "reaction" => {
                let chat = format!("{id}:{}", v.get("chat").and_then(id_of).unwrap_or_default());
                let msg = v.get("id").and_then(id_of).unwrap_or_default();
                let emoji = s("emoji");
                let delta = v.get("delta").and_then(Value::as_i64).unwrap_or(1).signum();
                let mine = v.get("mine").and_then(Value::as_bool).unwrap_or(false);
                if emoji.is_empty() || delta == 0 {
                    return;
                }
                {
                    let mut st = self.st.lock().unwrap();
                    if let Some(m) = st.history.get_mut(&chat).and_then(|h| h.iter_mut().find(|m| m.id == msg)) {
                        add_reaction(&mut m.reactions, &emoji, delta, mine);
                        st.dirty = true;
                    }
                }
                self.emit("reaction", json!({"chat": chat, "id": msg, "emoji": emoji, "delta": delta, "mine": mine}));
            }
            "info" => self.info_vars(id, &s("text"), v.get("vars").cloned().unwrap_or(Value::Null)),
            // a file the plugin downloaded by itself (a picture in a message)
            "file" => {
                let Some(path) = plugin_path(id, &s("path")) else {
                    log::warn!("plugin {id}: file outside its data folder refused: {}", s("path"));
                    return;
                };
                let file = format!("{id}:{}", s("file"));
                {
                    let mut st = self.st.lock().unwrap();
                    let prefix = format!("{id}:");
                    for (_, h) in st.history.iter_mut().filter(|(k, _)| k.starts_with(&prefix)) {
                        for md in h.iter_mut().flat_map(|m| m.media.iter_mut()) {
                            if md.file.as_deref() == Some(&file) {
                                md.path = Some(path.clone());
                            }
                            if md.thumb.as_deref() == Some(&file) {
                                md.preview = Some(path.clone());
                            }
                        }
                    }
                    st.dirty = true;
                }
                self.emit("file", json!({"id": file, "path": path}));
            }
            "open_url" => {
                // only web pages: a plugin must not start programs or open files this way
                let url = s("url");
                if url.starts_with("https://") || url.starts_with("http://") {
                    if let Err(e) = self.app.open_url(&url) {
                        self.info(id, &format!("{url}: {e}"));
                    }
                } else {
                    log::warn!("plugin {id}: open_url refused for \"{url}\"");
                }
            }
            "log" => log::info!("plugin {id}: {}", s("text")),
            other => log::warn!("plugin {id}: unknown event \"{other}\""),
        }
    }

    // ------------------------------------------------------------ a plugin's window

    /// The label of a plugin's window.
    pub fn window_label(id: &str) -> String {
        format!("plugin-{id}")
    }

    /// The plugin of a window label ("plugin-dc" -> "dc").
    pub fn of_window(label: &str) -> Option<&str> {
        label.strip_prefix("plugin-")
    }

    fn close_window(&self, id: &str) {
        self.app.destroy_window(&Self::window_label(id));
    }

    /// The label of a plugin's login window: not "plugin-...", so its pages can't reach
    /// plugin_webview_event.
    fn login_label(id: &str) -> String {
        format!("login-{id}")
    }

    /// A web login (Matrix's single sign-on) in a window of MultiZilla's own instead of the
    /// browser. The plugin hears login_closed when it is gone, and closes it itself
    /// (login_close) once the login came back. When the window fails to open: the browser,
    /// as open_url.
    fn open_login(&self, id: &str, url: &str, title: &str) {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            log::warn!("plugin {id}: login_open refused for \"{url}\"");
            self.tell(id, "login_closed", Value::Null);
            return;
        }
        let label = Self::login_label(id);
        let name = self.manifest(id).map(|m| m.name).unwrap_or_else(|| id.to_string());
        let title = if title.is_empty() { name } else { title.to_string() };
        let opened = url.parse().map_err(|e| format!("{url}: {e}")).and_then(|u| self.app.open_login(id, &label, u, &title));
        if let Err(e) = opened {
            log::warn!("plugin {id}: login window: {e}");
            if let Err(e) = self.app.open_url(url) {
                self.info(id, &format!("{url}: {e}"));
            }
        }
    }

    /// A plugin's own window (Discord's discord.com): opened, shown, hidden, closed, and
    /// script run in it, only for addresses its plugin.json names. The page may only report
    /// to its plugin (plugin_webview_event), nothing else.
    fn webview(&self, id: &str, ev: &str, v: &Value) {
        let Some(m) = self.manifest(id).filter(|m| !m.webview.is_empty()) else {
            log::warn!("plugin {id}: {ev} refused: no \"webview\" in plugin.json");
            return;
        };
        let label = Self::window_label(id);
        match ev {
            "webview_open" => {
                if let Err(e) = self.open_window(&m, &label, v) {
                    log::warn!("plugin {id}: window: {e}");
                    self.info(id, &format!("window: {e}"));
                    self.tell(id, "webview_closed", Value::Null);
                }
            }
            "webview_eval" => {
                if let Some(js) = v.get("js").and_then(Value::as_str) {
                    self.app.eval(&label, js);
                }
            }
            "webview_show" => self.app.show_window(&label),
            "webview_hide" => self.app.hide_window(&label),
            _ => self.close_window(id),
        }
    }

    fn open_window(&self, m: &Manifest, label: &str, v: &Value) -> R<()> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let url = s("url");
        if !url_allowed(&m.webview, &url) {
            return Err(format!("{url} is not in plugin.json's \"webview\""));
        }
        // the page's script: a file in the plugin's own folder, nowhere else
        let mut script = s("init");
        if !s("script").is_empty() {
            let dir = m.dir.canonicalize().map_err(|e| e.to_string())?;
            let file = dir.join(s("script")).canonicalize().map_err(|e| format!("{}: {e}", s("script")))?;
            if !file.starts_with(&dir) {
                return Err(format!("{}: not in the plugin's folder", s("script")));
            }
            script.push('\n');
            script.push_str(&std::fs::read_to_string(&file).map_err(|e| e.to_string())?);
        }
        // the one thing the page may do: report to its plugin
        self.allow_window(m, label)?;
        self.app.destroy_window(label);
        let size = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).unwrap_or(d);
        self.app.open_window(WindowSpec {
            plugin: m.id.clone(),
            label: label.to_string(),
            url: url.parse().map_err(|e| format!("{url}: {e}"))?,
            title: Some(s("title")).filter(|t| !t.is_empty()).unwrap_or_else(|| m.name.clone()),
            width: size("width", 1000.0),
            height: size("height", 760.0),
            visible: v.get("visible").and_then(Value::as_bool).unwrap_or(false),
            script,
            patterns: m.webview.clone(),
            profile: m.account_of.as_ref().map(|_| config::app_dir().join("plugin-data").join(&m.id).join("webview")),
        })
    }

    /// The window's page may call plugin_webview_event, from the plugin's addresses only.
    /// Once per plugin and run of MultiZilla.
    fn allow_window(&self, m: &Manifest, label: &str) -> R<()> {
        use tauri::ipc::CapabilityBuilder;
        static DONE: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut done = DONE.lock().unwrap();
        if done.iter().any(|l| l == label) {
            return Ok(());
        }
        let mut cap = CapabilityBuilder::new(label).window(label).local(false).permission("allow-plugin-webview-event");
        for u in &m.webview {
            cap = cap.remote(u.clone());
        }
        self.app.add_capability(cap)?;
        done.push(label.to_string());
        Ok(())
    }

    fn full_model(&self, id: &str) -> bool {
        self.manifest(id).is_some_and(|m| m.trusted_model())
    }

    /// One of MultiZilla's own plugins with the full model, as the installer placed it.
    fn own(&self, id: &str) -> bool {
        self.manifest(id).is_some_and(|m| m.own() && m.trusted_model())
    }

    /// A chat key of this plugin: "<id>:…", or "<id>-2:…" for one with a network per
    /// account (anything else is refused).
    fn mine(&self, id: &str, key: &str) -> bool {
        key_of(&self.list.lock().unwrap(), id, key)
    }

    /// One of this plugin's networks: its id, or "<id>-2", … for one with several.
    fn mine_net(&self, id: &str, net: &str) -> bool {
        net == id || self.owns(net).as_deref() == Some(id)
    }

    /// What only MultiZilla's own plugins may say (Telegram): events for the interface as
    /// they are ("ui"), its settings in config.json ("config", "network"), and the type of
    /// a file for the video stream ("stream_mime"). False: not one of these.
    fn on_own_line(&self, id: &str, ev: &str, v: &Value) -> bool {
        match ev {
            "ui" => {
                let name = v.get("name").and_then(Value::as_str).unwrap_or("");
                let payload = v.get("payload").cloned().unwrap_or(Value::Null);
                if !UI_EVENTS.contains(&name) {
                    log::warn!("plugin {id}: ui event \"{name}\" refused");
                    return true;
                }
                // the network or chat it is about must be this plugin's
                let net = payload.get("net").and_then(Value::as_str);
                let chat = payload.get("chat").or_else(|| payload.pointer("/msg/chat")).and_then(Value::as_str);
                if net.is_some_and(|n| !self.mine_net(id, n)) || chat.is_some_and(|c| !self.mine(id, c)) {
                    log::warn!("plugin {id}: {name} about {} refused", net.or(chat).unwrap_or(""));
                    return true;
                }
                self.keep_ui(id, name, &payload);
                self.emit(name, payload);
            }
            "config" => {
                let Some(values) = v.get("values").and_then(Value::as_object) else { return true };
                let mut cfg = self.cfg.lock().unwrap();
                for (k, x) in values {
                    if id == TELEGRAM && TG_KEYS.contains(&k.as_str()) {
                        cfg.values.insert(k.clone(), x.clone());
                    } else {
                        log::warn!("plugin {id}: setting {k} refused");
                    }
                }
                if let Err(e) = cfg.save() {
                    log::warn!("plugin {id}: settings not saved: {e}");
                }
            }
            "network" => {
                if v.get("net").and_then(Value::as_str) == Some(id) {
                    self.cfg.lock().unwrap().set_network(id, v.get("on").and_then(Value::as_bool).unwrap_or(true));
                }
            }
            "stream_mime" => {
                let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                if let Some(stream) = crate::stream() {
                    stream.mimes.lock().unwrap().insert(s("file"), s("mime"));
                }
            }
            _ => return false,
        }
        true
    }

    /// What MultiZilla keeps of an own plugin's events for the next start of the interface
    /// (get_state): its chats, who you are, its state.
    fn keep_ui(&self, id: &str, name: &str, p: &Value) {
        let net = p.get("net").and_then(Value::as_str).unwrap_or("").to_string();
        let mut st = self.st.lock().unwrap();
        match name {
            "chats" => {
                for c in p.get("chats").and_then(Value::as_array).into_iter().flatten() {
                    match serde_json::from_value::<Chat>(c.clone()) {
                        Ok(c) if self.mine(id, &c.key) => {
                            st.chats.insert(c.key.clone(), c);
                        }
                        _ => {}
                    }
                }
            }
            "chats-reset" => st.chats.retain(|_, c| c.net != net),
            "chat-gone" => {
                if let Some(k) = p.get("chat").and_then(Value::as_str) {
                    st.chats.remove(k);
                }
            }
            "me" => {
                let who = p.get("identity").filter(|i| i.is_object()).and_then(|i| serde_json::from_value::<Identity>(i.clone()).ok());
                match who {
                    Some(w) => st.identities.insert(net.clone(), w),
                    None => st.identities.remove(&net),
                };
            }
            "net-state" if net == id => {
                if let Some(proc) = st.procs.get_mut(id) {
                    proc.text = p.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                    proc.connected = p.get("connected").and_then(Value::as_bool).unwrap_or(false);
                }
            }
            _ => {}
        }
    }

    /// Events of a plugin with the full model (Discord): chats and messages as model.rs has
    /// them, passed on as they are; MultiZilla keeps no history for it. False: not one of
    /// these, handled as for every plugin.
    fn on_model_line(&self, id: &str, ev: &str, v: &Value) -> bool {
        let model = |k: &str| v.get(k).cloned().unwrap_or(Value::Null);
        match ev {
            "chat" | "chats" => {
                let raw: Vec<Value> = if ev == "chat" { vec![model("chat")] } else { v.get("chats").and_then(Value::as_array).cloned().unwrap_or_default() };
                let chats: Vec<Chat> = raw
                    .into_iter()
                    .filter_map(|c| serde_json::from_value::<Chat>(c).ok())
                    .filter(|c| self.mine_net(id, &c.net) && self.mine(id, &c.key))
                    .collect();
                {
                    let mut st = self.st.lock().unwrap();
                    for c in &chats {
                        st.chats.insert(c.key.clone(), c.clone());
                    }
                }
                self.emit("chats", json!({"net": id, "chats": chats}));
            }
            "chats_reset" => {
                self.st.lock().unwrap().chats.retain(|_, c| c.net != id);
                self.emit("chats-reset", json!({"net": id}));
            }
            "chat_gone" => {
                let key = v.get("chat").and_then(id_of).unwrap_or_default();
                if self.mine(id, &key) {
                    self.st.lock().unwrap().chats.remove(&key);
                    self.emit("chat-gone", json!({"chat": key}));
                }
            }
            "message" | "message_edit" => {
                let Ok(msg) = serde_json::from_value::<Message>(model("message")) else {
                    log::warn!("plugin {id}: {ev} that is not a message");
                    return true;
                };
                if self.mine(id, &msg.chat) {
                    self.emit(if ev == "message" { "message" } else { "message-edit" }, json!({"msg": msg}));
                }
            }
            "message_delete" => {
                let chat = v.get("chat").and_then(id_of).unwrap_or_default();
                if self.mine(id, &chat) {
                    self.emit("message-delete", json!({"chat": chat, "ids": model("ids")}));
                }
            }
            "reaction" => {
                let chat = v.get("chat").and_then(id_of).unwrap_or_default();
                if self.mine(id, &chat) {
                    self.emit("reaction", json!({"chat": chat, "id": model("id"), "emoji": model("emoji"), "delta": model("delta"), "mine": model("mine")}));
                }
            }
            "identity" if v.get("identity").is_some_and(Value::is_object) => {
                let me = serde_json::from_value::<Identity>(model("identity")).unwrap_or_default();
                if let Some(p) = self.st.lock().unwrap().procs.get_mut(id) {
                    p.identity = Some(me.clone());
                }
                self.emit("me", json!({"net": id, "identity": me}));
            }
            _ => return false,
        }
        true
    }

    /// Messages of a plugin with the full model, as they are (only those of its own chats).
    fn model_messages(&self, id: &str, v: &Value) -> Vec<Message> {
        model_messages(&self.all(), id, v)
    }

    /// A message into the kept history and to the interface; a chat it doesn't know yet
    /// appears with the chat id as its title.
    fn add_message(&self, id: &str, chat: &str, v: &Value, count_unread: bool) -> Message {
        let (msg, c) = {
            let mut st = self.st.lock().unwrap();
            st.seq += 1;
            let msg = message_from(id, chat, v, st.seq);
            let c = st.chats.entry(msg.chat.clone()).or_insert_with(|| {
                chat_from(id, &json!({"id": chat})).unwrap_or_default()
            });
            c.rank = c.rank.max(msg.date);
            if msg.out {
                c.sent = c.sent.max(msg.date);
            }
            c.last_text = msg.snippet(80);
            if count_unread && !msg.out && msg.kind == "msg" {
                c.unread += 1;
                if msg.mentioned || c.kind == "private" || c.kind == "bot" {
                    c.mentions += 1;
                }
            }
            let c = c.clone();
            st.dirty = true;
            let h = st.history.entry(msg.chat.clone()).or_default();
            if let Some(old) = h.iter_mut().find(|o| o.id == msg.id) {
                *old = msg.clone();
            } else {
                h.push_back(msg.clone());
                while h.len() > KEEP {
                    h.pop_front();
                }
            }
            (msg, c)
        };
        self.emit("chats", json!({"net": id, "chats": [c]}));
        self.emit("message", json!({"msg": msg}));
        msg
    }

    fn messages(&self, id: &str, chat: &str, v: &Value) -> Vec<Message> {
        let mut st = self.st.lock().unwrap();
        v.as_array()
            .map(|a| {
                a.iter()
                    .map(|m| {
                        st.seq += 1;
                        message_from(id, chat, m, st.seq)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    // ------------------------------------------------------------ what the interface asks

    pub async fn open_chat(&self, key: &str) -> R<(Vec<Message>, bool)> {
        let id = self.owns(key).ok_or("no plugin")?;
        let chat = self.chat_arg(&id, key);
        if self.full_model(&id) {
            let r = self.call(&id, "open_chat", json!({"chat": chat})).await?;
            return Ok((self.model_messages(&id, &r["messages"]), r["more"].as_bool().unwrap_or(false)));
        }
        if let Some(c) = self.st.lock().unwrap().chats.get_mut(key) {
            c.unread = 0;
            c.mentions = 0;
        }
        // the plugin's own history if it has one; otherwise what came in this session
        match self.call(&id, "open_chat", json!({"chat": chat})).await {
            Ok(r) if r.get("messages").is_some_and(Value::is_array) => {
                let msgs = self.messages(&id, &chat, &r["messages"]);
                let more = r.get("more").and_then(Value::as_bool).unwrap_or(false);
                let mut st = self.st.lock().unwrap();
                st.dirty = true;
                let h = st.history.entry(key.to_string()).or_default();
                merge_kept(h, &msgs);
                h.make_contiguous().sort_by_key(|m| m.date);
                while h.len() > KEEP {
                    h.pop_front();
                }
                let list: Vec<Message> = h.iter().cloned().collect();
                // the newest message tells how recent the chat is, when the chat list didn't
                // know (Matrix: the first sync may end on an event that is not a message)
                let newest = list.last().map(|m| m.date).unwrap_or(0);
                let bumped = st.chats.get_mut(key).filter(|c| c.rank < newest).map(|c| {
                    c.rank = newest;
                    c.clone()
                });
                drop(st);
                if let Some(c) = bumped {
                    self.emit("chats", json!({"net": id, "chats": [c]}));
                }
                Ok((list, more))
            }
            r => {
                // a plugin without history of its own answers without "messages"; an error is
                // said (and logged) when there is nothing kept to show instead
                let kept: Vec<Message> = self.st.lock().unwrap().history.get(key).map(|h| h.iter().cloned().collect()).unwrap_or_default();
                if let Err(e) = r {
                    log::warn!("plugin {id}: open_chat {chat}: {e}");
                    if kept.is_empty() {
                        return Err(e);
                    }
                }
                Ok((kept, false))
            }
        }
    }

    pub async fn load_older(&self, key: &str, before: &str) -> R<(Vec<Message>, bool)> {
        let id = self.owns(key).ok_or("no plugin")?;
        let chat = self.chat_arg(&id, key);
        if self.full_model(&id) {
            let r = self.call(&id, "load_older", json!({"chat": chat, "before": before})).await?;
            return Ok((self.model_messages(&id, &r["messages"]), r["more"].as_bool().unwrap_or(false)));
        }
        match self.call(&id, "load_older", json!({"chat": chat, "before": before})).await {
            Ok(r) => Ok((self.messages(&id, &chat, r.get("messages").unwrap_or(&Value::Null)), r.get("more").and_then(Value::as_bool).unwrap_or(false))),
            Err(_) => Ok((vec![], false)),
        }
    }

    /// Sends; the plugin answers with the message as sent (or null: MultiZilla shows it as is).
    /// `silent`: without a notification for the others (Telegram).
    pub async fn send_text(&self, key: &str, text: String, reply_to: Option<String>, silent: bool) -> R<Message> {
        let id = self.owns(key).ok_or("no plugin")?;
        let chat = self.chat_arg(&id, key);
        let mut params = json!({"chat": chat, "text": text, "reply_to": reply_to});
        if silent {
            params["silent"] = json!(true);
        }
        with_formatting(&mut params);
        let r = self.call(&id, "send", params).await?;
        if self.full_model(&id) {
            return serde_json::from_value::<Message>(r).map_err(|e| format!("send: {e}"));
        }
        let v = if r.is_object() {
            r
        } else {
            let me = self.st.lock().unwrap().procs.get(&id).and_then(|p| p.identity.clone());
            json!({"text": text, "format": "markdown", "out": true, "sender": me.as_ref().map(|i| i.name.clone()).unwrap_or_default(),
                   "sender_id": me.map(|i| i.id), "reply_to": reply_to})
        };
        let mut v = v;
        v["out"] = json!(true);
        Ok(self.add_message(&id, &chat, &v, false))
    }

    /// Edit, delete, react, pin… : passed on as they are; a plugin that can't answers with an error.
    pub async fn ask(&self, key: &str, method: &str, mut params: Value) -> R<Value> {
        let id = self.owns(key).ok_or("no plugin")?;
        if key.contains(':') {
            params["chat"] = json!(self.chat_arg(&id, key));
        }
        // a plugin with a network per account: which one, also without a chat
        let multi = self.manifest(&id).is_some_and(|m| m.multi_net);
        if multi {
            params["net"] = json!(key.split(':').next().unwrap_or(&id));
        }
        if method == "edit" {
            with_formatting(&mut params);
        }
        let op = params.get("op").and_then(Value::as_str).unwrap_or("");
        // "unsupported": MultiZilla says what isn't possible, and where
        let r = self.call(&id, method, params.clone()).await.map_err(|e| {
            if e.trim().eq_ignore_ascii_case("unsupported") {
                let name = self.manifest(&id).map(|m| m.name).unwrap_or_else(|| id.clone());
                crate::actions::not_possible(&name, if method == "act" { op } else { method })
            } else {
                e
            }
        })?;
        // found messages ("search", "shared") in the plugin's shape: as MultiZilla's, each in
        // its own chat (a search in all chats names it per message)
        if method == "act" && (op == "search" || op == "shared") && !self.full_model(&id) {
            let here = params.get("chat").and_then(id_of).unwrap_or_default();
            let msgs: Vec<Message> = r
                .get("messages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|m| {
                    let chat = m.get("chat").and_then(id_of).unwrap_or_else(|| here.clone());
                    message_from(&id, &chat, m, 0)
                })
                .collect();
            return Ok(json!({"messages": msgs, "next": r.get("next").cloned().unwrap_or(Value::Null), "total": r.get("total").cloned().unwrap_or(json!(msgs.len()))}));
        }
        // the pinned message of "info" in the plugin's shape: as MultiZilla's, for the header
        if method == "act" && op == "info" && !self.full_model(&id) {
            if let Some(p) = r.get("pinned").filter(|p| p.is_object()) {
                let chat = params.get("chat").and_then(id_of).unwrap_or_default();
                let msg = message_from(&id, &chat, p, 0);
                let mut r = r.clone();
                r["pinned"] = serde_json::to_value(msg).unwrap_or(Value::Null);
                return Ok(r);
            }
        }
        // "join", "query", "open_user", "find", "new_group" answer with a chat: the interface
        // wants its whole key
        if method == "act" && !multi && ["join", "query", "open_user", "find", "new_group"].contains(&op) {
            if let Some(c) = r.as_str().filter(|c| !c.starts_with(&format!("{id}:"))) {
                return Ok(json!(format!("{id}:{c}")));
            }
        }
        Ok(r)
    }

    /// A file of a plugin's message ("matrix:mxc://…", see `media_from`) on disk: the plugin
    /// downloads it and names where. None: not a file of such a plugin (Telegram's).
    pub async fn download(&self, file: &str) -> Option<R<String>> {
        let (id, own) = file.split_once(':')?;
        if mz_core::is_tg(id) || self.full_model(id) || self.manifest(id).is_none() {
            return None;
        }
        let r = self.call(id, "download", json!({"file": own})).await;
        Some(r.and_then(|v| {
            let p = v.as_str().unwrap_or("");
            plugin_path(id, p).ok_or_else(|| format!("{id}: {}", tr!("the file is not in the plugin's own folder")))
        }))
    }

    /// Edits a message; the message as it is now (as MultiZilla shows it when the plugin
    /// doesn't send it back).
    pub async fn edit_text(&self, key: &str, msg_id: String, text: String) -> R<Message> {
        let id = self.owns(key).ok_or("no plugin")?;
        let r = self.ask(key, "edit", json!({"id": msg_id, "text": text})).await?;
        if self.full_model(&id) {
            return serde_json::from_value::<Message>(r).map_err(|e| format!("edit: {e}"));
        }
        let (plain, ents) = format::md_entities(&text);
        Ok(Message {
            chat: key.to_string(),
            id: msg_id,
            html: format::tg_html(&plain, &ents),
            text: plain,
            out: true,
            edited: true,
            kind: "msg".into(),
            date: now(),
            ..Default::default()
        })
    }

    pub fn mark_read(&self, key: &str, ids: &[String]) {
        let Some(id) = self.owns(key) else { return };
        if let Some(c) = self.st.lock().unwrap().chats.get_mut(key) {
            c.unread = 0;
            c.mentions = 0;
        }
        self.tell(&id, "mark_read", json!({"chat": self.chat_arg(&id, key), "ids": ids}));
    }

    pub fn notify(&self, key: &str, method: &str) {
        if let Some(id) = self.owns(key) {
            self.tell(&id, method, json!({"chat": self.chat_arg(&id, key)}));
        }
    }
}

/// The plugin among `list` that a chat key ("<id>:…") or network id belongs to; "tg-2"
/// belongs to Telegram, which has a network per account (`multi_net`).
fn owner_in(list: &[Manifest], key_or_net: &str) -> Option<String> {
    let net = key_or_net.split(':').next().unwrap_or("");
    if let Some(m) = list.iter().find(|m| m.id == net && m.kind == Kind::Network) {
        return Some(m.id.clone());
    }
    let (base, n) = net.rsplit_once('-')?;
    let m = list.iter().find(|m| m.id == base && m.multi_net && m.trusted_model())?;
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then(|| m.id.clone())
}

/// Whether a chat key belongs to plugin `id`: "<id>:…", or "<id>-2:…" for one with a
/// network per account.
fn key_of(list: &[Manifest], id: &str, key: &str) -> bool {
    key.split_once(':').is_some_and(|(net, _)| net == id || owner_in(list, net).as_deref() == Some(id))
}

/// Messages of a plugin with the full model, as they are (only those of its own chats).
fn model_messages(list: &[Manifest], id: &str, v: &Value) -> Vec<Message> {
    v.as_array()
        .map(|a| a.iter().filter_map(|m| serde_json::from_value::<Message>(m.clone()).ok()).filter(|m| key_of(list, id, &m.chat)).collect())
        .unwrap_or_default()
}

impl Proc {
    fn drain_pending(&mut self) -> Vec<oneshot::Sender<R<Value>>> {
        self.pending.drain().map(|(_, w)| w).collect()
    }
}

/// The IRC chats of `notify_online` (Preferences › Notifications, /notify): the IRC plugin
/// watches those nicks (MONITOR or ISON) and reports when they come online.
pub fn irc_notify(values: &serde_json::Map<String, Value>) -> Value {
    let list = values.get("notify_online").and_then(Value::as_array).cloned().unwrap_or_default();
    Value::Array(list.into_iter().filter(|k| k.as_str().is_some_and(|k| k.starts_with("irc:"))).collect())
}

/// One reaction more (`delta` 1) or less (-1) on a message, as the interface counts them
/// (store.svelte.ts): the same emoji with or without its variation selector is one.
/// How far apart (seconds) a kept message and the server's copy of it may be: a message kept
/// with the time it arrived here, the server's with its own (server-time, clocks, the send queue).
const SAME_WITHIN: i64 = 30;

/// The plugin's history merged into the kept one. A message the plugin now gives another id
/// (IRC: the server's msgid instead of our own number, since IRCv3 chathistory) replaces the
/// kept copy of it, so it doesn't show twice: same sender, kind and text, at most
/// `SAME_WITHIN` apart, and its old id not among the plugin's. Its reactions and reply stay
/// when the new copy has none, and replies to it point to the new id.
fn merge_kept(h: &mut VecDeque<Message>, msgs: &[Message]) {
    let ids: HashSet<&str> = msgs.iter().map(|m| m.id.as_str()).collect();
    let mut renamed: HashMap<String, String> = HashMap::new();
    for m in msgs {
        if h.iter().any(|o| o.id == m.id) {
            continue;
        }
        let old = h.iter_mut().find(|o| {
            !ids.contains(o.id.as_str()) && o.kind == m.kind && o.sender_id == m.sender_id && o.text == m.text && (o.date - m.date).abs() <= SAME_WITHIN
        });
        match old {
            Some(o) => {
                let mut new = m.clone();
                if new.reactions.is_empty() {
                    new.reactions = std::mem::take(&mut o.reactions);
                }
                if new.reply.is_none() {
                    new.reply = o.reply.take();
                }
                renamed.insert(std::mem::take(&mut o.id), new.id.clone());
                *o = new;
            }
            None => h.push_back(m.clone()),
        }
    }
    if !renamed.is_empty() {
        for o in h.iter_mut() {
            if let Some(r) = o.reply.as_mut() {
                if let Some(new) = renamed.get(&r.id) {
                    r.id = new.clone();
                }
            }
        }
    }
}

fn add_reaction(list: &mut Vec<Reaction>, emoji: &str, delta: i64, mine: bool) {
    let bare = |e: &str| e.replace('\u{fe0f}', "");
    if let Some(i) = list.iter().position(|r| bare(&r.emoji) == bare(emoji)) {
        let r = &mut list[i];
        r.count += delta;
        if mine {
            r.mine = delta > 0;
        }
        if r.count <= 0 {
            list.remove(i);
        }
    } else if delta > 0 {
        list.push(Reaction { emoji: emoji.to_string(), count: 1, mine, who: Vec::new() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_reactions() {
        let mut list = Vec::new();
        add_reaction(&mut list, "👍", 1, false);
        add_reaction(&mut list, "👍", 1, true);
        add_reaction(&mut list, "❤️", -1, true);
        assert_eq!((list.len(), list[0].count, list[0].mine), (1, 2, true));
        add_reaction(&mut list, "❤\u{fe0f}", 1, false);
        add_reaction(&mut list, "❤", 1, false);
        assert_eq!(list[1].count, 2);
        add_reaction(&mut list, "👍", -1, true);
        add_reaction(&mut list, "👍", -1, false);
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn kept_messages_take_the_servers_id() {
        let m = |id: &str, date: i64, sender: &str, text: &str| Message {
            id: id.into(),
            date,
            sender_id: Some(sender.into()),
            kind: "msg".into(),
            text: text.into(),
            ..Default::default()
        };
        // kept from before chathistory: our own numbers; "ok" twice, a reaction, a reply
        let mut first = m("1797069600001", 100, "me", "ok");
        first.reactions = vec![Reaction { emoji: "👍".into(), count: 1, mine: false, ..Default::default() }];
        let mut reply = m("1797069600003", 103, "bob", "fine");
        reply.reply = Some(ReplyTo { id: "1797069600001".into(), sender: "me".into(), snippet: "ok".into() });
        let mut h: VecDeque<Message> = vec![first, m("1797069600002", 101, "me", "ok"), reply, m("1797069600004", 104, "me", "kept only")].into();
        // the server's copies, a second or two off, and one new message
        let server = [m("a1", 98, "me", "ok"), m("a2", 99, "me", "ok"), m("a3", 102, "bob", "fine"), m("a4", 200, "bob", "new")];
        merge_kept(&mut h, &server);
        h.make_contiguous().sort_by_key(|m| m.date);
        let ids: Vec<&str> = h.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["a1", "a2", "a3", "1797069600004", "a4"]);
        assert_eq!(h[0].reactions.len(), 1);
        assert_eq!(h[2].reply.as_ref().map(|r| r.id.as_str()), Some("a1"));
        // again: nothing changes
        merge_kept(&mut h, &server);
        assert_eq!(h.len(), 5);
    }

    #[test]
    fn history_round_trip() {
        // what history.json holds comes back the same; fields it lacks get their defaults
        let m = message_from("irc", "libera/#rust", &json!({"id": "17", "text": "hi **there**", "sender": "ann", "out": true, "date": 1_700_000_000}), 1);
        let mut h: HashMap<String, VecDeque<Message>> = HashMap::new();
        h.entry(m.chat.clone()).or_default().push_back(m.clone());
        let back: HashMap<String, VecDeque<Message>> = serde_json::from_slice(&serde_json::to_vec(&h).unwrap()).unwrap();
        let b = &back[&m.chat][0];
        assert_eq!((b.id.as_str(), b.text.as_str(), b.sender.as_str(), b.out, b.date), ("17", "hi **there**", "ann", true, 1_700_000_000));
        let old: Message = serde_json::from_str(r#"{"id": "1", "text": "from an older version"}"#).unwrap();
        assert_eq!(old.text, "from an older version");
        assert!(old.media.is_empty());
    }

    #[test]
    fn ids() {
        assert!(valid_id("echo"));
        assert!(valid_id("my-net_2"));
        assert!(!valid_id("tg"));
        // the other accounts of Telegram and Discord
        assert!(!valid_id("tg-2") && !valid_id("dc-2") && valid_id("dc-x"));
        assert!(!valid_id("Echo"));
        assert!(!valid_id("2fast"));
        assert!(!valid_id("a:b"));
        assert!(!valid_id(""));
    }

    #[test]
    fn only_installed_plugins_start_unasked() {
        // a plugin.json read on its own is the user's until discover() says otherwise
        let m = Manifest::parse(r#"{"id": "echo", "command": "x"}"#, Path::new("x")).unwrap();
        assert_eq!(m.origin, Origin::User);
        assert!(!default_on(&m));
        assert!(default_on(&Manifest { origin: Origin::Installed, ..m.clone() }));
        // one with a login (Matrix) waits for it
        let mx = Manifest::parse(r#"{"id": "matrix", "command": "x", "settings": [{"key": "user"}]}"#, Path::new("x")).unwrap();
        assert!(!default_on(&Manifest { origin: Origin::Installed, ..mx.clone() }));
        assert!(Manifest { origin: Origin::Installed, ..mx.clone() }.own());
        assert!(!mx.own());
        // any plugin next to multizilla.exe is MultiZilla's own, by no list of names
        let sig = Manifest::parse(r#"{"id": "signal", "command": "x"}"#, Path::new("x")).unwrap();
        assert!(Manifest { origin: Origin::Installed, ..sig }.own());
        // more accounts of a plugin come from the same place
        assert_eq!(Manifest { origin: Origin::Installed, ..m }.account(2).origin, Origin::Installed);
    }

    #[test]
    fn own_ids_win() {
        let at = |id: &str, origin: Origin, dir: &str| Manifest { origin, ..Manifest::parse(&format!(r#"{{"id": "{id}", "command": "x"}}"#), Path::new(dir)).unwrap() };
        let mut bad = vec![];
        // the settings folder comes first, but can't take an installed plugin's id or a reserved one
        let found = pick(
            vec![at("signal", Origin::User, "u/signal"), at("irc", Origin::User, "u/irc"), at("echo", Origin::User, "u/echo"), at("signal", Origin::Installed, "i/signal"), at("irc", Origin::Installed, "i/irc")],
            &mut bad,
        );
        let ids: Vec<_> = found.iter().map(|m| (m.id.as_str(), m.origin)).collect();
        assert_eq!(ids, vec![("echo", Origin::User), ("signal", Origin::Installed), ("irc", Origin::Installed)]);
        assert_eq!(bad.len(), 2);
        assert!(Manifest::parse(r#"{"id": "Bad", "command": "x"}"#, Path::new("x")).is_err());
    }

    #[test]
    fn one_more_account() {
        let m = Manifest::parse(r#"{"id": "matrix", "name": "Matrix", "command": "x"}"#, Path::new("x")).unwrap().account(2);
        assert_eq!((m.id.as_str(), m.name.as_str(), m.account_of.as_deref()), ("matrix-2", "Matrix 2", Some("matrix")));
        assert!(valid_id(&m.id));
    }

    #[test]
    fn manifest() {
        let m = Manifest::parse(r#"{"id": "echo", "name": "Echo", "command": ["python", "echo.py"]}"#, Path::new("x")).unwrap();
        assert_eq!(m.command, vec!["python", "echo.py"]);
        assert_eq!(m.name, "Echo");
        let m = Manifest::parse(r#"{"id": "solo", "command": "solo.exe"}"#, Path::new("x")).unwrap();
        assert_eq!(m.name, "solo");
        // "tg", "dc" and "irc" only for MultiZilla's own plugins (discover() refuses them in
        // the settings folder); Telegram's other accounts ("tg-2") are never a plugin's id
        assert!(Manifest::parse(r#"{"id": "tg", "command": "x"}"#, Path::new("x")).is_ok());
        assert!(Manifest::parse(r#"{"id": "dc", "command": "x"}"#, Path::new("x")).is_ok());
        assert!(Manifest::parse(r#"{"id": "irc", "command": "x"}"#, Path::new("x")).is_ok());
        assert!(Manifest::parse(r#"{"id": "tg-2", "command": "x"}"#, Path::new("x")).is_err());
        assert!(Manifest::parse(r#"{"id": "nocmd"}"#, Path::new("x")).is_err());
    }

    #[test]
    fn chats_and_messages() {
        let c = chat_from("echo", &json!({"id": 42, "title": "Bot", "kind": "bot", "photo": "C:/secret.png"})).unwrap();
        assert_eq!(c.key, "echo:42");
        assert_eq!(c.kind, "bot");
        assert!(c.photo.is_none());
        assert!(c.can_send);
        assert!(chat_from("echo", &json!({"title": "no id"})).is_none());

        let m = message_from("echo", "42", &json!({"text": "<b>hi</b> https://x.org", "sender": "Bot", "kind": "weird"}), 7);
        assert_eq!(m.chat, "echo:42");
        assert_eq!(m.id, "local-7");
        assert_eq!(m.kind, "msg");
        assert!(!m.html.contains("<b>"));
        assert!(m.html.contains("href"));

        // formatting: as ranges, or as markdown; never as HTML from the plugin
        let m = message_from("echo", "42", &json!({"text": "hi there", "entities": [{"type": "bold", "offset": 3, "length": 5}]}), 8);
        assert_eq!(m.html, "hi <b>there</b>");
        let m = message_from("echo", "42", &json!({"text": "**hi** <i>", "format": "markdown"}), 9);
        assert_eq!((m.text.as_str(), m.html.as_str()), ("hi <i>", "<b>hi</b> &lt;i&gt;"));
        let mut p = json!({"text": "**hi**"});
        with_formatting(&mut p);
        assert_eq!(p["plain"], "hi");
        assert_eq!(p["entities"][0]["type"], "bold");
    }

    #[test]
    fn a_network_per_account() {
        let parse = |s: &str| Manifest { origin: Origin::Installed, ..Manifest::parse(s, Path::new("x")).unwrap() };
        let tg = parse(r#"{"id": "tg", "command": "multizilla-telegram", "full_model": true, "multi_net": true}"#);
        let mx = parse(r#"{"id": "matrix", "command": "multizilla-matrix"}"#);
        let list = [tg.clone(), mx];
        assert_eq!(owner_in(&list, "tg-2:5").as_deref(), Some("tg"));
        assert_eq!(owner_in(&list, "tg").as_deref(), Some("tg"));
        assert_eq!(owner_in(&list, "tg-x:5"), None);
        // only Telegram has them: "matrix-2" is an account of its own, or nothing
        assert_eq!(owner_in(&list, "matrix-2:!a"), None);
        assert!(key_of(&list, "tg", "tg-3:-100~f5") && !key_of(&list, "tg", "matrix:x"));
        // a plugin from the settings folder can't claim other networks
        let user = Manifest { origin: Origin::User, ..tg };
        assert_eq!(owner_in(&[user], "tg-2:5"), None);
    }

    #[test]
    fn media_of_a_plugin() {
        let m = message_from("matrix", "!r", &json!({"text": "", "media": [
            {"kind": "photo", "name": "a.png", "file": "mxc://x.org/AbC", "width": 640, "height": 480, "path": "C:/Windows/win.ini"},
            {"kind": "script", "file": "x"},
            {"kind": "video", "file": "mxc://x.org/v", "thumb": "mxc://x.org/t", "path": "https://x.org/v.mp4"},
        ]}), 1);
        assert_eq!(m.media.len(), 2);
        assert_eq!(m.media[0].file.as_deref(), Some("matrix:mxc://x.org/AbC"));
        assert_eq!((m.media[0].width, m.media[0].height), (640, 480));
        // only files in the plugin's own folder
        assert_eq!(m.media[0].path, None);
        assert_eq!(m.media[1].thumb.as_deref(), Some("matrix:mxc://x.org/t"));
        assert_eq!(m.media[1].path.as_deref(), Some("https://x.org/v.mp4"));
        assert_eq!(m.snippet(80), "a.png");
        assert_eq!(plugin_path("matrix", "relative/file.png"), None);
    }

    #[test]
    fn group_calls_name_their_people() {
        let v = json!({"participants": ["Ann", 3, "Bob"], "tiles": [{"demux": 7, "name": "Ann"}, {"demux": -1}, {"demux": 99999999999u64}]});
        assert_eq!(call_people(&v), vec!["Ann", "Bob"]);
        assert_eq!(call_tiles(&v), vec![json!({"demux": 7, "name": "Ann"})]);
        assert!(call_tiles(&json!({})).is_empty());
    }

    #[test]
    fn call_pictures_stay_on_this_computer() {
        assert!(local_video_url("ws://127.0.0.1:50123/0123abcd"));
        assert!(!local_video_url("ws://example.com:80/x"));
        assert!(!local_video_url("ws://127.0.0.1.evil.com:80/x"));
        assert!(!local_video_url("ws://127.0.0.1:99999/x"));
        assert!(!local_video_url("ws://127.0.0.1:5000/"));
        assert!(!local_video_url("ws://127.0.0.1:5000/a?b"));
    }

    #[test]
    fn poll_of_a_plugin() {
        let m = message_from("signal", "g1", &json!({"text": "", "poll": {"question": "Lunch?", "multiple": true, "total": 2,
            "options": [{"id": "0", "text": "pizza", "votes": 2, "percent": 100, "chosen": true}, {"id": "1", "text": "soup"}]}}), 1);
        let p = m.poll.expect("a poll");
        assert_eq!((p.question.as_str(), p.options.len(), p.multiple, p.total), ("Lunch?", 2, true, 2));
        assert!(p.options[0].chosen && !p.options[1].chosen);
        assert!(message_from("signal", "g1", &json!({"text": "x", "poll": "no"}), 2).poll.is_none());
    }

    #[test]
    fn feature_plugins() {
        let m = Manifest::parse(
            r#"{"id": "weather", "command": "w", "type": "feature", "commands": [{"name": "/Weather", "help": "h"}, {"name": "bad name"}], "watch": ["messages"]}"#,
            Path::new("x"),
        )
        .unwrap();
        assert_eq!(m.kind, Kind::Feature);
        assert_eq!(m.commands.len(), 1);
        assert_eq!(m.commands[0].name, "weather");
        assert!(m.watch_messages);
        let n = Manifest::parse(r#"{"id": "echo", "command": "e"}"#, Path::new("x")).unwrap();
        assert_eq!(n.kind, Kind::Network);
        assert!(!n.watch_messages);
        // a feature plugin has no chats of its own
        assert_eq!(owner_in(&[m, n.clone()], "weather:1"), None);
        assert_eq!(owner_in(&[n], "echo:1").as_deref(), Some("echo"));
    }

    #[test]
    fn full_model() {
        // only messages of its own chats pass, as model.rs has them
        let v = json!([
            {"chat": "dc:1", "id": "9", "text": "hi", "html": "<b>hi</b>", "media": [{"kind": "photo", "url": "https://cdn.discordapp.com/x.png"}]},
            {"chat": "tg:1", "id": "8", "text": "not mine"},
            {"chat": "dcx:1", "id": "7", "text": "nor this"}
        ]);
        let dc = Manifest { origin: Origin::Installed, ..Manifest::parse(r#"{"id": "dc", "command": "x", "full_model": true}"#, Path::new("x")).unwrap() };
        let list = [dc];
        let msgs = model_messages(&list, "dc", &v);
        assert_eq!(msgs.len(), 1);
        assert_eq!((msgs[0].html.as_str(), msgs[0].media.len()), ("<b>hi</b>", 1));
        assert!(key_of(&list, "dc", "dc:123") && !key_of(&list, "dc", "dcx:1") && !key_of(&list, "dc", "dc"));
        // the full model only for MultiZilla's own plugins, never one in the settings folder
        let m = Manifest::parse(r#"{"id": "dc", "command": "multizilla-discord", "full_model": true, "webview": ["https://discord.com/*", "http://x"]}"#, Path::new("x")).unwrap();
        assert!(m.full_model && !m.trusted_model()); // parse alone: the settings folder
        assert!(Manifest { origin: Origin::Installed, ..m.clone() }.trusted_model());
        assert_eq!(m.webview, vec!["https://discord.com/*"]);
        // its window stays on its own addresses
        assert!(url_allowed(&m.webview, "https://discord.com/app"));
        assert!(!url_allowed(&m.webview, "https://discord.com.evil.org/"));
        assert!(!url_allowed(&m.webview, "https://evil.org/?https://discord.com/"));
        assert!(!url_allowed(&["https://x.org/*".into()], "http://x.org/"));
        // a chat comes as the model too, with what the interface needs
        let c: Chat = serde_json::from_value(json!({"key": "dc:5", "net": "dc", "id": "5", "title": "General", "guild": "77"})).unwrap();
        assert_eq!((c.guild.as_deref(), c.can_send), (Some("77"), false));
    }
}
