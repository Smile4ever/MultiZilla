//! Telegram through TDLib, in MultiZilla's Telegram plugin (plugins/telegram).
//!
//! One thread receives everything TDLib sends and hands each update to the client it
//! belongs to: one per account, and while you add an account, a second client that logs in
//! next to them (your accounts stay connected). The interface gets events, which MultiZilla
//! passes on as they are (host.rs): "tg-auth" (login steps), "chats" (in batches),
//! "message", "message-edit", "message-delete", "message-id", "typing", "read", "file",
//! "net-state" and "me".

use crate::config::{self, Config};
use crate::format::{self, Entity};
use crate::media;
use crate::model::{Button, Chat, Identity, Media, Message, Poll, PollOption, Reaction, ReplyTo};
use base64::Engine;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use crate::host::Host;
use tdlib_rs::enums::{self, AuthorizationState, ChatList, MessageContent, MessageSender, Update};
use tdlib_rs::{functions as f, types as t};
use tokio::sync::mpsc;

#[path = "more.rs"]
mod more;

// calls (tgcalls' protocol, webrtc-rs and the sound devices): not on Android yet
#[cfg(not(target_os = "android"))]
#[path = "calls/mod.rs"]
mod calls;
#[cfg(target_os = "android")]
mod calls {
    use super::*;
    impl Telegram {
        pub(super) fn on_call(self: &Arc<Self>, _client: i32, _call: t::Call) {}
        pub(super) fn on_call_signaling(&self, _call_id: i32, _data: &str) {}
        pub(super) async fn call_act(self: &Arc<Self>, op: &str, _chat: Option<i64>, _a: &Value) -> Result<Value, String> {
            Err(crate::actions::not_possible("Telegram", op))
        }
    }
}

type Tx = mpsc::UnboundedSender<Update>;

/// A tab can show one topic of a forum group or the comments under a channel post:
/// the key is then "tg:<chat>~f<topic>" or "tg:<chat>~t<thread>".
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Topic {
    Forum(i32),
    Thread(i64),
}

impl Topic {
    fn suffix(self) -> String {
        match self {
            Topic::Forum(f) => format!("~f{f}"),
            Topic::Thread(t) => format!("~t{t}"),
        }
    }
    fn td(self) -> enums::MessageTopic {
        match self {
            Topic::Forum(f) => enums::MessageTopic::Forum(t::MessageTopicForum { forum_topic_id: f }),
            Topic::Thread(x) => enums::MessageTopic::Thread(t::MessageTopicThread { message_thread_id: x }),
        }
    }
}

/// "-100123~f5" -> (-100123, Forum(5))
pub fn parse_key_id(id: &str) -> Result<(i64, Option<Topic>), String> {
    match id.split_once('~') {
        None => Ok((parse_chat_id(id)?, None)),
        Some((c, rest)) => {
            let chat = parse_chat_id(c)?;
            let topic = if let Some(f) = rest.strip_prefix('f') {
                Topic::Forum(f.parse().map_err(|_| "bad topic")?)
            } else if let Some(x) = rest.strip_prefix('t') {
                Topic::Thread(x.parse().map_err(|_| "bad thread")?)
            } else {
                return Err("bad topic".into());
            };
            Ok((chat, Some(topic)))
        }
    }
}

/// client id -> where its updates go
/// You sent something in `chat` at `date`: the latest one counts.
pub(crate) fn sent_at(friends: &mut HashMap<i64, i64>, chat: i64, date: i64) {
    let at = friends.entry(chat).or_insert(0);
    *at = (*at).max(date);
}

fn routes() -> &'static Mutex<HashMap<i32, Tx>> {
    static R: OnceLock<Mutex<HashMap<i32, Tx>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(HashMap::new()))
}

// TDLib's synchronous entry point, which tdlib-rs doesn't wrap; it is in tdjson either way
// (linked in, or tdjson.dll)
extern "C" {
    fn td_execute(request: *const std::os::raw::c_char) -> *const std::os::raw::c_char;
}

/// TDLib logs everything to stderr until it is told otherwise, and this plugin's stderr goes
/// into MultiZilla's log: errors only, before the first client exists.
fn quiet_tdlib() {
    let request = std::ffi::CString::new(r#"{"@type":"setLogVerbosityLevel","new_verbosity_level":1}"#).expect("no NUL");
    // SAFETY: td_execute takes a NUL-terminated JSON request and returns a pointer into
    // TDLib's own buffer (or null), which we don't read
    let _ = unsafe { td_execute(request.as_ptr()) };
}

/// Starts the thread that receives TDLib's updates (once).
pub fn start_receiver() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        quiet_tdlib();
        std::thread::Builder::new()
            .name("tdlib-receive".into())
            .spawn(|| loop {
                if let Some((update, client)) = tdlib_rs::receive() {
                    let tx = routes().lock().unwrap().get(&client).cloned();
                    if let Some(tx) = tx {
                        let _ = tx.send(update);
                    }
                }
            })
            .expect("tdlib thread");
    });
}

fn new_client() -> (i32, mpsc::UnboundedReceiver<Update>) {
    start_receiver();
    let id = tdlib_rs::create_client();
    let (tx, rx) = mpsc::unbounded_channel();
    routes().lock().unwrap().insert(id, tx);
    (id, rx)
}

#[derive(Serialize, Clone)]
pub struct AuthEvent {
    /// "keys", "phone", "code", "password", "email", "ready", "closed", "error"
    pub step: String,
    /// for "code": "app", "sms", "call", …; for "password": the hint
    pub info: String,
    pub phone: String,
    pub error: String,
    /// true for the login of an extra account (the window "add account")
    pub adding: bool,
}

#[derive(Default)]
struct State {
    client: Option<i32>,
    me: Option<t::User>,
    users: HashMap<i64, t::User>,
    chats: HashMap<i64, t::Chat>,
    /// chats changed since the last batch to the interface
    dirty: HashSet<i64>,
    /// friends: private chats where you sent something lately, with the time of the last one
    friends: HashMap<i64, i64>,
    open: HashSet<i64>,
    /// file id -> wanted (downloads started by the interface or for avatars)
    files: HashSet<i32>,
    phone: String,
    ready: bool,
    supergroups: HashMap<i64, t::Supergroup>,
    basic_groups: HashMap<i64, t::BasicGroup>,
    /// groups and channels that are in one of your chat lists: when one drops out of all of
    /// them and you are no longer in it (deleted, left, removed), its tab closes
    listed: HashSet<i64>,
    /// chat -> (last story you saw, the active stories)
    stories: HashMap<i64, (i32, Vec<t::StoryInfo>)>,
    /// thread tabs that are open: chat -> topics
    threads: HashMap<i64, HashSet<String>>,
}

pub struct Telegram {
    app: Arc<Host>,
    cfg: Arc<Mutex<Config>>,
    /// the network id of this account: "tg" for the first one, "tg-2", "tg-3", … for more
    /// (chat keys are "<net>:<chat id>"); each account is connected at the same time
    pub net: String,
    /// the account's name on this computer (its TDLib folder): fixed for "tg-2" and up; the
    /// first account's comes from the settings ("account") at every start
    account: Mutex<String>,
    st: Mutex<State>,
    /// the client of "add account", while it logs in
    adding: Mutex<Option<(i32, String)>>,
    /// per login ([0] the account in use, [1] "add account"): log in with phone number and
    /// code instead of the QR code (`PHONE_FIRST`: the default)
    phone_mode: [AtomicBool; 2],
    /// per login: the client is being closed to start the login again
    restarting: [AtomicBool; 2],
    /// "add account": why the login starts over (shown with its first step)
    adding_note: Mutex<Option<String>>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Telegram {
    pub fn new(app: Arc<Host>, cfg: Arc<Mutex<Config>>, net: &str, account: &str) -> Arc<Telegram> {
        Arc::new(Telegram {
            app,
            cfg,
            net: net.to_string(),
            account: Mutex::new(account.to_string()),
            st: Mutex::new(State::default()),
            adding: Mutex::new(None),
            phone_mode: [AtomicBool::new(PHONE_FIRST), AtomicBool::new(PHONE_FIRST)],
            restarting: [AtomicBool::new(false), AtomicBool::new(false)],
            adding_note: Mutex::new(None),
        })
    }

    fn emit<S: Serialize + Clone>(&self, ev: &str, payload: S) {
        let _ = self.app.emit(ev, payload);
    }

    fn state(&self, text: &str, connected: bool) {
        self.emit("net-state", json!({"net": self.net, "text": text, "connected": connected}));
    }

    /// The first account: it shows the login window and adds accounts.
    pub fn primary(&self) -> bool {
        self.net == "tg"
    }

    /// "<net>:<chat id>"
    pub fn key(&self, chat_id: impl std::fmt::Display) -> String {
        format!("{}:{chat_id}", self.net)
    }

    /// How the interface names a file of this account: its id, or "tg-2:<id>" for the
    /// other accounts (file ids are per account).
    pub fn file_ref(&self, file_id: impl std::fmt::Display) -> String {
        if self.primary() {
            file_id.to_string()
        } else {
            format!("{}:{file_id}", self.net)
        }
    }

    pub fn account(&self) -> String {
        self.account.lock().unwrap().clone()
    }

    fn auth(&self, step: &str, info: &str, error: &str, adding: bool) {
        if !self.primary() && !adding {
            // another account: no login window; it was logged in when it was added
            match step {
                "ready" | "closed" => {}
                "error" => self.state(error, false),
                _ => self.state(tr!("not logged in"), false),
            }
            return;
        }
        let note = if adding && error.is_empty() { self.adding_note.lock().unwrap().take() } else { None };
        let error = note.as_deref().unwrap_or(error);
        let phone = self.st.lock().unwrap().phone.clone();
        self.emit(
            "tg-auth",
            AuthEvent { step: step.into(), info: info.into(), phone, error: error.into(), adding },
        );
    }

    /// The API key, never from the settings: the one just entered in the login ("keys"
    /// step), else the environment variables MZ_TELEGRAM_API_ID and MZ_TELEGRAM_API_HASH
    /// (MultiZilla passes them on), else the key built in (see [`built_in_keys`]).
    fn keys(&self) -> Option<(i32, String)> {
        let entered = entered_keys().lock().unwrap().clone();
        entered
            .or_else(|| {
                let id = std::env::var("MZ_TELEGRAM_API_ID").ok();
                let hash = std::env::var("MZ_TELEGRAM_API_HASH").ok();
                built_in_keys(id.as_deref(), hash.as_deref())
            })
            .or_else(|| built_in_keys(option_env!("MZ_TELEGRAM_API_ID"), option_env!("MZ_TELEGRAM_API_HASH")))
    }

    pub fn client(&self) -> Option<i32> {
        self.st.lock().unwrap().client
    }

    // ------------------------------------------------------------ starting

    /// Connects the account you chose (cfg "account"). Without an API key the interface
    /// asks for one first ("keys").
    pub fn start(self: &Arc<Self>) {
        if self.client().is_some() {
            return;
        }
        if self.keys().is_none() {
            self.auth("keys", "", "", false);
            return;
        }
        if self.primary() {
            let account = self.cfg.lock().unwrap().get_str("account");
            *self.account.lock().unwrap() = account;
        }
        let account = self.account();
        let (id, rx) = new_client();
        {
            let mut st = self.st.lock().unwrap();
            *st = State { client: Some(id), ..Default::default() };
        }
        self.state(tr!("connecting…"), false);
        let me = self.clone();
        tokio::spawn(async move {
            let _ = f::set_log_verbosity_level(1, id).await;
            me.run(id, rx, account, false).await;
        });
        let me = self.clone();
        tokio::spawn(async move { me.flush_loop(id).await });
    }

    /// Stops the current client (switching account, logging out elsewhere).
    pub async fn stop(&self) {
        let id = self.st.lock().unwrap().client.take();
        if let Some(id) = id {
            let _ = f::close(id).await;
        }
        self.state(tr!("not connected"), false);
    }

    /// The updates of one client. `adding`: the client of "add account".
    async fn run(self: Arc<Self>, id: i32, mut rx: mpsc::UnboundedReceiver<Update>, account: String, adding: bool) {
        while let Some(update) = rx.recv().await {
            if let Update::AuthorizationState(a) = &update {
                self.on_auth(id, &a.authorization_state, &account, adding).await;
                if matches!(a.authorization_state, AuthorizationState::Closed) {
                    routes().lock().unwrap().remove(&id);
                    if self.restarting[adding as usize].swap(false, Ordering::SeqCst) {
                        if adding {
                            let _ = std::fs::remove_dir_all(config::tdlib_dir(&account));
                            if let Err(e) = self.start_adding() {
                                self.auth("error", "", &e, true);
                            }
                        } else {
                            self.start();
                        }
                    }
                    break;
                }
                continue;
            }
            if !adding {
                self.on_update(id, update);
            }
        }
    }

    async fn on_auth(self: &Arc<Self>, id: i32, state: &AuthorizationState, account: &str, adding: bool) {
        match state {
            AuthorizationState::WaitTdlibParameters => {
                let Some((api_id, api_hash)) = self.keys() else {
                    self.auth("keys", "", "", adding);
                    return;
                };
                if let Err(e) = tdlib_parameters(id, account, api_id, api_hash).await {
                    self.auth("error", "", &e, adding);
                }
            }
            AuthorizationState::WaitPhoneNumber if !self.primary() && !adding => self.auth("phone", "", "", false),
            AuthorizationState::WaitPhoneNumber => {
                if self.phone_mode[adding as usize].load(Ordering::SeqCst) {
                    self.auth("phone", "", "", adding);
                } else if let Err(e) = self.request_qr(id, adding).await {
                    // no QR code (TDLib refused): fall back to the phone number
                    self.phone_mode[adding as usize].store(true, Ordering::SeqCst);
                    self.auth("phone", "", &e, adding);
                }
            }
            AuthorizationState::WaitCode(c) => {
                let kind = match &c.code_info.r#type {
                    enums::AuthenticationCodeType::TelegramMessage(_) => "app",
                    enums::AuthenticationCodeType::Sms(_) => "sms",
                    enums::AuthenticationCodeType::Call(_) => "call",
                    _ => "other",
                };
                self.auth("code", kind, "", adding)
            }
            AuthorizationState::WaitPassword(p) => self.auth("password", &p.password_hint, "", adding),
            AuthorizationState::WaitEmailAddress(_) | AuthorizationState::WaitEmailCode(_) => {
                self.auth("email", "", "", adding)
            }
            AuthorizationState::WaitOtherDeviceConfirmation(x) => self.auth("qr", &x.link, "", adding),
            AuthorizationState::Ready => {
                // the next login (e.g. "add account") starts the usual way again
                self.phone_mode[adding as usize].store(PHONE_FIRST, Ordering::SeqCst);
                if adding {
                    self.added(id).await;
                } else {
                    self.ready(id).await;
                }
            }
            AuthorizationState::Closed => {
                if self.restarting[adding as usize].load(Ordering::SeqCst) {
                    // the login starts again (other way of logging in): no "closed" for the interface
                    if !adding {
                        let mut st = self.st.lock().unwrap();
                        if st.client == Some(id) {
                            st.client = None;
                            st.ready = false;
                        }
                    }
                    return;
                }
                if !adding {
                    let mut st = self.st.lock().unwrap();
                    if st.client == Some(id) {
                        st.client = None;
                        st.ready = false;
                    }
                }
                self.auth("closed", "", "", adding);
            }
            _ => {}
        }
    }

    /// The login of the client in use (or the one being added) — the steps of the window.
    fn auth_client(&self, adding: bool) -> Option<i32> {
        if adding {
            self.adding.lock().unwrap().as_ref().map(|(id, _)| *id)
        } else {
            self.client()
        }
    }

    pub async fn send_phone(&self, phone: String, adding: bool) -> Result<(), String> {
        let id = self.auth_client(adding).ok_or("no client")?;
        self.st.lock().unwrap().phone = phone.clone();
        f::set_authentication_phone_number(phone, None, id).await.map_err(|e| e.message)
    }

    pub async fn send_code(&self, code: String, adding: bool) -> Result<(), String> {
        let id = self.auth_client(adding).ok_or("no client")?;
        f::check_authentication_code(code, id).await.map_err(|e| e.message)
    }

    pub async fn send_password(&self, password: String, adding: bool) -> Result<(), String> {
        let id = self.auth_client(adding).ok_or("no client")?;
        f::check_authentication_password(password, id).await.map_err(|e| e.message)
    }

    /// QR login: Telegram shows the link as a QR code; the phone scans it ("qr" step, again
    /// with a new link whenever the old one expires). With "add account" the account in use
    /// is passed along, so Telegram doesn't offer to log in to that one.
    async fn request_qr(&self, id: i32, adding: bool) -> Result<(), String> {
        let others: Vec<i64> = if adding { self.st.lock().unwrap().me.as_ref().map(|m| m.id).into_iter().collect() } else { vec![] };
        f::request_qr_code_authentication(others, id).await.map_err(|e| e.message)
    }

    /// Switches the login between QR code (`phone` false) and phone number + code. To the QR
    /// code works from the phone, code and password steps; back to the phone number needs a
    /// fresh start of the login (TDLib allows no other way out of the QR step), which is also
    /// how "use another phone number" works.
    pub async fn login_with(self: &Arc<Self>, phone: bool, adding: bool) -> Result<(), String> {
        let id = self.auth_client(adding).ok_or("no client")?;
        self.phone_mode[adding as usize].store(phone, Ordering::SeqCst);
        if !phone && self.request_qr(id, adding).await.is_ok() {
            return Ok(());
        }
        self.restarting[adding as usize].store(true, Ordering::SeqCst);
        f::close(id).await.map_err(|e| e.message)
    }

    /// Back to the phone number (another number).
    pub async fn restart_login(self: &Arc<Self>, adding: bool) -> Result<(), String> {
        self.login_with(true, adding).await
    }

    async fn ready(self: &Arc<Self>, id: i32) {
        if let Ok(enums::User::User(me)) = f::get_me(id).await {
            self.remember_label(&me);
            self.st.lock().unwrap().me = Some(me.clone());
            self.emit("me", json!({"net": self.net, "identity": identity(&me)}));
        }
        self.st.lock().unwrap().ready = true;
        self.cfg.lock().unwrap().set_network("tg", true);
        self.state(tr!("connected"), true);
        self.auth("ready", "", "", false);
        // all chats, main list and archive; they arrive as updates
        for list in [ChatList::Main, ChatList::Archive] {
            for _ in 0..50 {
                if f::load_chats(Some(list.clone()), 200, id).await.is_err() {
                    break; // 404: everything is loaded
                }
            }
        }
        let me = self.clone();
        tokio::spawn(async move { me.find_friends(id).await });
    }

    /// "Name · +32…" of an account, for the account list.
    fn remember_label(&self, me: &t::User) {
        let who = identity(me);
        let label = [Some(who.name.clone()), who.phone.clone()].into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        let account = self.account();
        let mut cfg = self.cfg.lock().unwrap();
        remember_user(&mut cfg, &account, me.id);
        // logged in again after every account was removed: back in the list
        let mut accounts: Vec<Value> = cfg.values.get("accounts").and_then(Value::as_array).cloned().unwrap_or_else(|| vec![json!("")]);
        if !accounts.iter().any(|a| a.as_str() == Some(account.as_str())) {
            accounts.push(json!(account.clone()));
            cfg.values.insert("accounts".into(), json!(accounts));
            let _ = cfg.save();
        }
        let labels = cfg.values.entry("account_labels").or_insert_with(|| json!({}));
        if let Some(map) = labels.as_object_mut() {
            if map.get(&account).and_then(|v| v.as_str()) != Some(label.as_str()) {
                map.insert(account, json!(label));
                let _ = cfg.save();
            }
        }
    }

    pub fn identity(&self) -> Option<Identity> {
        self.st.lock().unwrap().me.as_ref().map(identity)
    }

    /// Takes an account out of MultiZilla: logged out at Telegram (so it leaves the list of
    /// devices there), its data on this computer deleted, and gone from the account list.
    /// `self` is the instance that runs it (an account that runs nowhere is logged out with a
    /// client of its own). The answer: whether the logout at Telegram worked (offline, say,
    /// it didn't; the account is gone here anyway), and for the first account the one that
    /// takes its place (Telegrams starts it).
    pub async fn remove_account(self: &Arc<Self>, account: String) -> Result<(bool, Option<String>), String> {
        let active = self.account() == account && self.client().is_some();
        let running = if active { self.client().filter(|_| self.st.lock().unwrap().ready) } else { None };
        let logged_out = match running {
            Some(id) => {
                let ok = f::log_out(id).await.is_ok();
                // its Closed ends the client (on_auth clears st.client)
                for _ in 0..40 {
                    if self.client() != Some(id) {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                }
                if self.client() == Some(id) {
                    self.stop().await;
                }
                ok
            }
            None => {
                if active && self.client().is_some() {
                    self.stop().await;
                    // the closed client lets go of the database a moment later
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                log_out_session(&account, self.keys()).await
            }
        };
        if active {
            self.st.lock().unwrap().me = None;
            self.state(tr!("not connected"), false);
            self.emit("chats-reset", json!({"net": self.net}));
            self.emit("me", json!({"net": self.net, "identity": null}));
        }
        // TDLib lets go of its database a moment after closing
        let dir = config::tdlib_dir(&account);
        for _ in 0..20 {
            if !dir.exists() || std::fs::remove_dir_all(&dir).is_ok() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        if dir.exists() {
            log::warn!("telegram: {} not deleted", dir.display());
        }
        let next = {
            let mut cfg = self.cfg.lock().unwrap();
            let mut accounts: Vec<String> = cfg
                .values
                .get("accounts")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_else(|| vec![String::new()]);
            accounts.retain(|a| *a != account);
            cfg.values.insert("accounts".into(), json!(accounts));
            for k in ["account_labels", "account_users"] {
                if let Some(map) = cfg.values.get_mut(k).and_then(Value::as_object_mut) {
                    map.remove(&account);
                }
            }
            if let Some(map) = cfg.values.get_mut("tg_nets").and_then(Value::as_object_mut) {
                map.remove(&account);
            }
            let first = cfg.get_str("account") == account;
            let next = if first { accounts.first().cloned() } else { None };
            if first {
                cfg.values.insert("account".into(), json!(next.clone().unwrap_or_default()));
            }
            if accounts.is_empty() {
                cfg.set_network("tg", false);
            }
            cfg.save().map_err(|e| e.to_string())?;
            next
        };
        Ok((logged_out, next))
    }

    // ------------------------------------------------------------ adding an account

    /// A second client that logs in next to the account in use ("add account").
    pub fn start_adding(self: &Arc<Self>) -> Result<(), String> {
        if self.keys().is_none() {
            return Err("no API key".into());
        }
        let slug = format!("new-{}", now());
        let (id, rx) = new_client();
        *self.adding.lock().unwrap() = Some((id, slug.clone()));
        let me = self.clone();
        tokio::spawn(async move {
            let _ = f::set_log_verbosity_level(1, id).await;
            me.run(id, rx, slug, true).await;
        });
        Ok(())
    }

    pub async fn cancel_adding(&self) {
        let taken = self.adding.lock().unwrap().take();
        if let Some((id, slug)) = taken {
            let _ = f::close(id).await;
            let _ = std::fs::remove_dir_all(config::tdlib_dir(&slug));
        }
    }

    /// Logged in: give the account a name of its own, put it in the list.
    async fn added(self: &Arc<Self>, id: i32) {
        let Ok(enums::User::User(me)) = f::get_me(id).await else { return };
        // the same account a second time is no use: log this session out again (so it doesn't
        // linger in Telegram's list of devices) and start the login over, saying why
        if self.known_account(&me) {
            *self.adding_note.lock().unwrap() =
                Some(tr!("That Telegram account is already in MultiZilla. Log in with another one.").to_string());
            self.restarting[1].store(true, Ordering::SeqCst);
            if f::log_out(id).await.is_err() {
                let _ = f::close(id).await;
            }
            return;
        }
        let taken = self.adding.lock().unwrap().take();
        let Some((_, tmp)) = taken else { return };
        let _ = f::close(id).await;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let base: String = me
            .usernames
            .as_ref()
            .and_then(|u| u.active_usernames.first().cloned())
            .unwrap_or_else(|| me.phone_number.chars().rev().take(6).collect::<String>().chars().rev().collect())
            .to_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let base = if base.is_empty() { "account".to_string() } else { base };
        let mut cfg = self.cfg.lock().unwrap();
        let mut accounts: Vec<String> = cfg
            .values
            .get("accounts")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_else(|| vec![String::new()]);
        let mut slug = base.clone();
        let mut n = 2;
        while accounts.contains(&slug) {
            slug = format!("{base}{n}");
            n += 1;
        }
        let _ = std::fs::rename(config::tdlib_dir(&tmp), config::tdlib_dir(&slug));
        remember_user(&mut cfg, &slug, me.id);
        accounts.push(slug.clone());
        cfg.values.insert("accounts".into(), json!(accounts));
        let who = identity(&me);
        let label = [Some(who.name.clone()), who.phone.clone()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        if let Some(map) = cfg.values.entry("account_labels").or_insert_with(|| json!({})).as_object_mut() {
            map.insert(slug.clone(), json!(label));
        }
        let _ = cfg.save();
        drop(cfg);
        // connected at once, next to the accounts already there
        let net = crate::telegrams().and_then(|tgs| {
            tgs.start_all();
            tgs.net_of(&slug)
        });
        self.emit("tg-added", json!({"account": slug, "label": label, "net": net}));
    }

    /// Is this Telegram user already one of MultiZilla's accounts? By user id; for accounts
    /// added before the ids were kept, by the phone number in their label.
    fn known_account(&self, me: &t::User) -> bool {
        if self.st.lock().unwrap().me.as_ref().is_some_and(|u| u.id == me.id) {
            return true;
        }
        let cfg = self.cfg.lock().unwrap();
        let accounts: Vec<String> = cfg.values.get("accounts").and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let users = cfg.values.get("account_users");
        let phone = (!me.phone_number.is_empty()).then(|| format!("+{}", me.phone_number));
        accounts.iter().any(|a| {
            users.and_then(|u| u.get(a)).and_then(Value::as_i64) == Some(me.id)
                || phone.as_ref().is_some_and(|p| {
                    cfg.values.get("account_labels").and_then(|l| l.get(a)).and_then(Value::as_str).is_some_and(|l| l.ends_with(p.as_str()))
                })
        })
    }

    // ------------------------------------------------------------ updates

    fn on_update(self: &Arc<Self>, id: i32, update: Update) {
        if self.client() != Some(id) {
            return;
        }
        match update {
            Update::NewChat(u) => {
                let mut st = self.st.lock().unwrap();
                st.dirty.insert(u.chat.id);
                let small = u.chat.photo.as_ref().map(|p| p.small.clone());
                st.chats.insert(u.chat.id, u.chat);
                drop(st);
                if let Some(file) = small {
                    self.want_file(id, &file, 1);
                }
            }
            Update::ChatTitle(u) => self.edit_chat(u.chat_id, |c| c.title = u.title),
            Update::ChatPhoto(u) => {
                let small = u.photo.as_ref().map(|p| p.small.clone());
                self.edit_chat(u.chat_id, |c| c.photo = u.photo);
                if let Some(file) = small {
                    self.want_file(id, &file, 1);
                }
            }
            Update::ChatLastMessage(u) => self.edit_chat(u.chat_id, |c| {
                c.last_message = u.last_message;
                for p in u.positions {
                    set_position(c, p);
                }
            }),
            Update::ChatPosition(u) => self.edit_chat(u.chat_id, |c| set_position(c, u.position)),
            Update::ChatReadInbox(u) => {
                self.edit_chat(u.chat_id, |c| {
                    c.unread_count = u.unread_count;
                    c.last_read_inbox_message_id = u.last_read_inbox_message_id;
                });
                self.emit(
                    "read",
                    json!({"chat": self.key(u.chat_id), "unread": u.unread_count, "upto": u.last_read_inbox_message_id.to_string()}),
                );
            }
            Update::ChatReadOutbox(u) => {
                self.edit_chat(u.chat_id, |c| c.last_read_outbox_message_id = u.last_read_outbox_message_id);
                self.emit(
                    "read-out",
                    json!({"chat": self.key(u.chat_id), "upto": u.last_read_outbox_message_id.to_string()}),
                );
            }
            Update::ChatUnreadMentionCount(u) => {
                self.edit_chat(u.chat_id, |c| c.unread_mention_count = u.unread_mention_count)
            }
            Update::ChatNotificationSettings(u) => {
                self.edit_chat(u.chat_id, |c| c.notification_settings = u.notification_settings)
            }
            Update::User(u) => {
                let mut st = self.st.lock().unwrap();
                let uid = u.user.id;
                st.users.insert(uid, u.user);
                if st.chats.contains_key(&uid) {
                    st.dirty.insert(uid);
                }
            }
            Update::UserStatus(u) => {
                let mut st = self.st.lock().unwrap();
                if let Some(user) = st.users.get_mut(&u.user_id) {
                    user.status = u.status;
                }
                if st.chats.contains_key(&u.user_id) {
                    st.dirty.insert(u.user_id);
                }
            }
            Update::NewMessage(u) => {
                if u.message.scheduling_state.is_some() {
                    self.emit("scheduled-changed", json!({"chat": self.key(u.message.chat_id)}));
                    return;
                }
                let msg = self.convert(&u.message);
                if u.message.is_outgoing {
                    sent_at(&mut self.st.lock().unwrap().friends, u.message.chat_id, u.message.date as i64);
                }
                self.auto_download(id, &u.message);
                self.emit("message", json!({"msg": msg}));
            }
            Update::MessageSendSucceeded(u) => {
                // the sent photo now has server files: fetch the size the conversation shows
                self.auto_download(id, &u.message);
                let msg = self.convert(&u.message);
                self.emit(
                    "message-id",
                    json!({"chat": msg.chat, "old": u.old_message_id.to_string(), "msg": msg}),
                );
            }
            Update::MessageContent(u) => self.refetch(id, u.chat_id, u.message_id),
            Update::MessageEdited(u) => self.refetch(id, u.chat_id, u.message_id),
            Update::MessageInteractionInfo(u) => self.refetch(id, u.chat_id, u.message_id),
            Update::MessageIsPinned(u) => self.refetch(id, u.chat_id, u.message_id),
            Update::DeleteMessages(u) => {
                if u.is_permanent {
                    let ids: Vec<String> = u.message_ids.iter().map(|i| i.to_string()).collect();
                    self.emit("message-delete", json!({"chat": self.key(u.chat_id), "ids": ids}));
                }
            }
            Update::ChatAction(u) => {
                if let MessageSender::User(s) = &u.sender_id {
                    let typing = !matches!(u.action, enums::ChatAction::Cancel);
                    let name = self.user_name(s.user_id);
                    self.emit("typing", json!({"chat": self.key(u.chat_id), "name": name, "typing": typing}));
                }
            }
            Update::File(u) => {
                let file = u.file;
                let wanted = self.st.lock().unwrap().files.contains(&file.id);
                if wanted && file.local.is_downloading_completed {
                    self.emit("file", json!({"id": self.file_ref(file.id), "path": file.local.path}));
                    // avatars: the chats that use it get the path
                    let mut st = self.st.lock().unwrap();
                    let ids: Vec<i64> = st
                        .chats
                        .values()
                        .filter(|c| c.photo.as_ref().map(|p| p.small.id) == Some(file.id))
                        .map(|c| c.id)
                        .collect();
                    for cid in ids {
                        if let Some(c) = st.chats.get_mut(&cid) {
                            if let Some(p) = c.photo.as_mut() {
                                p.small.local = file.local.clone();
                            }
                        }
                        st.dirty.insert(cid);
                    }
                } else if wanted && file.local.is_downloading_active {
                    let size = file.size.max(file.expected_size).max(1);
                    self.emit(
                        "file-progress",
                        json!({"id": self.file_ref(file.id), "done": file.local.downloaded_size, "size": size}),
                    );
                }
            }
            Update::Supergroup(u) => {
                let mut st = self.st.lock().unwrap();
                let sid = u.supergroup.id;
                st.supergroups.insert(sid, u.supergroup);
                let ids: Vec<i64> = st
                    .chats
                    .values()
                    .filter(|c| matches!(&c.r#type, enums::ChatType::Supergroup(x) if x.supergroup_id == sid))
                    .map(|c| c.id)
                    .collect();
                st.dirty.extend(ids);
            }
            Update::BasicGroup(u) => {
                let mut st = self.st.lock().unwrap();
                let bid = u.basic_group.id;
                st.basic_groups.insert(bid, u.basic_group);
                let ids: Vec<i64> = st
                    .chats
                    .values()
                    .filter(|c| matches!(&c.r#type, enums::ChatType::BasicGroup(x) if x.basic_group_id == bid))
                    .map(|c| c.id)
                    .collect();
                st.dirty.extend(ids);
            }
            Update::ChatFolders(u) => {
                let list: Vec<serde_json::Value> = u
                    .chat_folders
                    .iter()
                    .map(|f| {
                        let v = serde_json::to_value(f).unwrap_or_default();
                        let name = v["name"]["text"]["text"].as_str().or(v["name"]["text"].as_str()).unwrap_or("").to_string();
                        json!({"id": f.id, "title": name})
                    })
                    .collect();
                self.emit("folders", json!({"net": self.net, "folders": list}));
            }
            Update::ChatDraftMessage(u) => self.edit_chat(u.chat_id, |c| {
                c.draft_message = u.draft_message;
                for p in u.positions {
                    set_position(c, p);
                }
            }),
            Update::ChatActiveStories(u) => {
                let a = u.active_stories;
                let mut st = self.st.lock().unwrap();
                if a.stories.is_empty() {
                    st.stories.remove(&a.chat_id);
                } else {
                    st.stories.insert(a.chat_id, (a.max_read_story_id, a.stories));
                }
                if st.chats.contains_key(&a.chat_id) {
                    st.dirty.insert(a.chat_id);
                }
            }
            Update::Call(u) => self.on_call(id, u.call),
            Update::NewCallSignalingData(u) => self.on_call_signaling(u.call_id, &u.data),
            Update::ConnectionState(u) => {
                let ready = self.st.lock().unwrap().ready;
                let (text, on) = match u.state {
                    enums::ConnectionState::WaitingForNetwork => (tr!("waiting for network…"), false),
                    enums::ConnectionState::ConnectingToProxy | enums::ConnectionState::Connecting => {
                        (tr!("connecting…"), false)
                    }
                    enums::ConnectionState::Updating => (tr!("updating…"), ready),
                    enums::ConnectionState::Ready => (tr!("connected"), ready),
                };
                if ready || !on {
                    self.state(text, on);
                }
            }
            _ => {}
        }
    }

    fn edit_chat(&self, chat_id: i64, change: impl FnOnce(&mut t::Chat)) {
        let mut st = self.st.lock().unwrap();
        if let Some(c) = st.chats.get_mut(&chat_id) {
            change(c);
            st.dirty.insert(chat_id);
        }
    }

    /// A message changed (text, reactions, pin): fetch it again and send it as an edit.
    fn refetch(self: &Arc<Self>, id: i32, chat_id: i64, message_id: i64) {
        if !self.st.lock().unwrap().open.contains(&chat_id) {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            if let Ok(enums::Message::Message(m)) = f::get_message(chat_id, message_id, id).await {
                let msg = me.convert(&m);
                me.emit("message-edit", json!({"msg": msg}));
            }
        });
    }

    /// The chat list goes to the interface in batches, not with every update.
    async fn flush_loop(self: Arc<Self>, id: i32) {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if self.client() != Some(id) {
                break;
            }
            let (chats, gone, purge): (Vec<Chat>, Vec<String>, Vec<i64>) = {
                let mut st = self.st.lock().unwrap();
                if st.dirty.is_empty() {
                    continue;
                }
                let ids: Vec<i64> = st.dirty.drain().collect();
                let mut gone = Vec::new();
                let mut skip = HashSet::new();
                let mut purge = Vec::new();
                for i in &ids {
                    let Some(c) = st.chats.get(i) else { continue };
                    if matches!(c.r#type, enums::ChatType::Private(_) | enums::ChatType::Secret(_)) {
                        continue;
                    }
                    // deleted, left, removed from, or upgraded to a supergroup: not shown,
                    // and out of TDLib's own chat list too (as the Telegram apps do)
                    if not_member(&st, c) {
                        skip.insert(*i);
                        if !c.positions.is_empty() {
                            purge.push(*i);
                        }
                        if st.listed.remove(i) {
                            gone.push(self.key(*i));
                        }
                    } else {
                        st.listed.insert(*i);
                    }
                }
                let chats = ids.iter().filter(|i| !skip.contains(*i)).filter_map(|i| st.chats.get(i).map(|c| self.chat_model(&st, c))).collect();
                (chats, gone, purge)
            };
            if !chats.is_empty() {
                self.emit("chats", json!({"net": self.net, "chats": chats}));
            }
            for key in gone {
                self.emit("chat-gone", json!({"chat": key}));
            }
            for chat in purge {
                let _ = f::delete_chat_history(chat, true, false, id).await;
            }
        }
    }

    pub fn all_chats(&self) -> Vec<Chat> {
        let mut st = self.st.lock().unwrap();
        let shown: Vec<i64> = st.chats.values().filter(|c| !not_member(&st, c)).map(|c| c.id).collect();
        st.listed.extend(shown.iter().copied());
        shown.iter().filter_map(|i| st.chats.get(i)).map(|c| self.chat_model(&st, c)).collect()
    }

    /// A chat Telegram no longer gives access to: out of the list here and in TDLib.
    pub async fn drop_chat(&self, chat_id: i64) {
        self.st.lock().unwrap().listed.remove(&chat_id);
        self.emit("chat-gone", json!({"chat": self.key(chat_id)}));
        if let Some(id) = self.client() {
            let _ = f::delete_chat_history(chat_id, true, false, id).await;
        }
    }

    fn chat_model(&self, st: &State, c: &t::Chat) -> Chat {
        let (kind, user_id, username, online, contact) = match &c.r#type {
            enums::ChatType::Private(p) => {
                let u = st.users.get(&p.user_id);
                let bot = u.map(|u| matches!(u.r#type, enums::UserType::Bot(_))).unwrap_or(false);
                let uname = u.and_then(|u| u.usernames.as_ref()).and_then(|n| n.active_usernames.first().cloned());
                let online = u.map(|u| matches!(u.status, enums::UserStatus::Online(_))).unwrap_or(false);
                let contact = u.map(|u| u.is_contact).unwrap_or(false);
                (if bot { "bot" } else { "private" }, Some(p.user_id.to_string()), uname, online, contact)
            }
            enums::ChatType::Secret(s) => ("private", Some(s.user_id.to_string()), None, false, false),
            enums::ChatType::BasicGroup(_) => ("group", None, None, false, false),
            enums::ChatType::Supergroup(s) => (if s.is_channel { "channel" } else { "group" }, None, None, false, false),
        };
        let main = c.positions.iter().find(|p| matches!(p.list, ChatList::Main));
        let archived = main.is_none() && c.positions.iter().any(|p| matches!(p.list, ChatList::Archive));
        let pinned = main.map(|p| p.is_pinned).unwrap_or(false);
        let last = c.last_message.as_ref();
        let photo = c
            .photo
            .as_ref()
            .and_then(|p| p.small.local.is_downloading_completed.then(|| p.small.local.path.clone()))
            .or_else(|| c.photo.as_ref().and_then(|p| p.minithumbnail.as_ref()).map(mini_url));
        let days = self.cfg.lock().unwrap().values.get("friend_days").and_then(|v| v.as_i64()).unwrap_or(14);
        let mine = last.filter(|m| m.is_outgoing).map(|m| m.date as i64).unwrap_or(0);
        let sent = st.friends.get(&c.id).copied().unwrap_or(0).max(mine);
        let friend = st.friends.contains_key(&c.id)
            || (kind == "private" && last.map(|m| m.is_outgoing && now() - m.date as i64 <= days * 86400).unwrap_or(false));
        Chat {
            key: self.key(c.id),
            net: self.net.clone(),
            id: c.id.to_string(),
            title: c.title.clone(),
            kind: kind.into(),
            username,
            user_id,
            unread: c.unread_count as i64,
            mentions: c.unread_mention_count as i64,
            muted: c.notification_settings.mute_for > 0,
            pinned,
            pin_order: main.map(|p| -(p.order % 1_000_000_000)).unwrap_or(0),
            archived,
            rank: last.map(|m| m.date as i64).unwrap_or(0),
            sent,
            last_text: last.map(|m| self.convert_in(st, m).snippet(80)).unwrap_or_default(),
            photo,
            contact,
            friend,
            online,
            server: None,
            folders: c
                .positions
                .iter()
                .filter_map(|p| match &p.list {
                    ChatList::Folder(f) => Some(f.chat_folder_id),
                    _ => None,
                })
                .collect(),
            can_send: c.permissions.can_send_basic_messages || kind == "private" || kind == "bot",
            draft: c
                .draft_message
                .as_ref()
                .and_then(|d| match &d.input_message_text {
                    enums::InputMessageContent::InputMessageText(x) => Some(x.text.text.clone()),
                    _ => None,
                })
                .unwrap_or_default(),
            forum: match &c.r#type {
                enums::ChatType::Supergroup(x) => st.supergroups.get(&x.supergroup_id).map(|g| g.is_forum).unwrap_or(false),
                _ => false,
            },
            stories: st.stories.get(&c.id).map(|(read, list)| list.iter().any(|s| s.story_id > *read)).unwrap_or(false),
            guild: None,
        }
    }

    /// Friends: private chats where you sent something in the last `friend_days` days.
    async fn find_friends(self: Arc<Self>, id: i32) {
        let days = self.cfg.lock().unwrap().values.get("friend_days").and_then(|v| v.as_i64()).unwrap_or(14);
        let (me, candidates): (i64, Vec<i64>) = {
            let st = self.st.lock().unwrap();
            let me = st.me.as_ref().map(|u| u.id).unwrap_or(0);
            let c = st
                .chats
                .values()
                .filter(|c| matches!(c.r#type, enums::ChatType::Private(_)))
                .filter(|c| c.last_message.as_ref().map(|m| now() - m.date as i64 <= days * 86400).unwrap_or(false))
                .map(|c| c.id)
                .collect();
            (me, c)
        };
        for chat in candidates {
            if self.client() != Some(id) {
                return;
            }
            let sender = Some(MessageSender::User(t::MessageSenderUser { user_id: me }));
            if let Ok(enums::FoundChatMessages::FoundChatMessages(found)) =
                f::search_chat_messages(chat, None, String::new(), sender, 0, 0, 1, None, id).await
            {
                if let Some(date) = found.messages.first().map(|m| m.date as i64).filter(|d| now() - d <= days * 86400) {
                    let mut st = self.st.lock().unwrap();
                    sent_at(&mut st.friends, chat, date);
                    st.dirty.insert(chat);
                }
            }
        }
    }

    // ------------------------------------------------------------ messages

    fn user_name(&self, uid: i64) -> String {
        let st = self.st.lock().unwrap();
        st.users.get(&uid).map(user_title).unwrap_or_else(|| uid.to_string())
    }

    fn convert(&self, m: &t::Message) -> Message {
        let st = self.st.lock().unwrap();
        self.convert_in(&st, m)
    }

    fn convert_in(&self, st: &State, m: &t::Message) -> Message {
        let (sender_id, sender) = match &m.sender_id {
            MessageSender::User(u) => (
                Some(u.user_id.to_string()),
                st.users.get(&u.user_id).map(user_title).unwrap_or_else(|| u.user_id.to_string()),
            ),
            MessageSender::Chat(c) => {
                (Some(c.chat_id.to_string()), st.chats.get(&c.chat_id).map(|c| c.title.clone()).unwrap_or_default())
            }
        };
        let mut msg = Message {
            chat: self.key(m.chat_id),
            id: m.id.to_string(),
            date: m.date as i64,
            sender_id,
            sender,
            out: m.is_outgoing,
            kind: "msg".into(),
            edited: m.edit_date > 0,
            pinned: m.is_pinned,
            mentioned: m.contains_unread_mention,
            ..Default::default()
        };
        let caption = |ft: &t::FormattedText, msg: &mut Message| {
            msg.text = ft.text.clone();
            msg.html = format::tg_html(&ft.text, &entities(ft));
        };
        match &m.content {
            MessageContent::MessageText(x) => caption(&x.text, &mut msg),
            MessageContent::MessagePhoto(x) => {
                caption(&x.caption, &mut msg);
                let best = x.photo.sizes.iter().filter(|s| s.width <= 1280).max_by_key(|s| s.width).or(x.photo.sizes.last());
                msg.media.push(Media {
                    kind: "photo".into(),
                    width: best.map(|s| s.width).unwrap_or(0),
                    height: best.map(|s| s.height).unwrap_or(0),
                    preview: x.photo.minithumbnail.as_ref().map(mini_url),
                    // that size once downloaded; until then any size that is here already (the
                    // photo you just sent), so it never shows as the tiny blurry preview
                    path: best.and_then(|s| done_path(&s.photo)).or_else(|| x.photo.sizes.iter().rev().find_map(|s| done_path(&s.photo))),
                    file: best.map(|s| s.photo.id.to_string()),
                    size: best.map(|s| s.photo.size).unwrap_or(0),
                    ..Default::default()
                });
            }
            MessageContent::MessageVideo(x) => {
                caption(&x.caption, &mut msg);
                let v = &x.video;
                msg.media.push(with_thumb(file_media("video", &v.file_name, &v.video, v.minithumbnail.as_ref(), v.width, v.height, v.duration, &v.mime_type), v.thumbnail.as_ref()));
            }
            MessageContent::MessageAnimation(x) => {
                caption(&x.caption, &mut msg);
                let a = &x.animation;
                msg.media.push(with_thumb(file_media("gif", &a.file_name, &a.animation, a.minithumbnail.as_ref(), a.width, a.height, a.duration, &a.mime_type), a.thumbnail.as_ref()));
            }
            MessageContent::MessageDocument(x) => {
                caption(&x.caption, &mut msg);
                let d = &x.document;
                msg.media.push(with_thumb(file_media("file", &d.file_name, &d.document, d.minithumbnail.as_ref(), 0, 0, 0, &d.mime_type), d.thumbnail.as_ref()));
            }
            MessageContent::MessageAudio(x) => {
                caption(&x.caption, &mut msg);
                let a = &x.audio;
                let name = if a.title.is_empty() { a.file_name.clone() } else { format!("{} – {}", a.performer, a.title) };
                let mut md = with_thumb(file_media("audio", &name, &a.audio, a.album_cover_minithumbnail.as_ref(), 0, 0, a.duration, &a.mime_type), a.album_cover_thumbnail.as_ref());
                md.artist = (!a.performer.is_empty()).then(|| a.performer.clone());
                md.track = (!a.title.is_empty()).then(|| a.title.clone());
                msg.media.push(md);
            }
            MessageContent::MessageVoiceNote(x) => {
                caption(&x.caption, &mut msg);
                let v = &x.voice_note;
                let mut md = file_media("voice", "", &v.voice, None, 0, 0, v.duration, &v.mime_type);
                md.waveform = base64::engine::general_purpose::STANDARD.decode(&v.waveform).ok().map(|b| media::unpack_waveform(&b));
                msg.media.push(md);
            }
            MessageContent::MessageVideoNote(x) => {
                let v = &x.video_note;
                msg.media.push(with_thumb(file_media("video", "", &v.video, v.minithumbnail.as_ref(), v.length, v.length, v.duration, "video/mp4"), v.thumbnail.as_ref()));
            }
            MessageContent::MessageSticker(x) => {
                let s = &x.sticker;
                let mut md = file_media("sticker", &s.emoji, &s.sticker, None, s.width, s.height, 0, "image/webp");
                md.name = s.emoji.clone();
                msg.media.push(md);
            }
            // a message of one emoji arrives as its own type: show the emoji itself (the message
            // list draws emoji-only text large), not the type's name
            MessageContent::MessageAnimatedEmoji(x) => {
                msg.text = x.emoji.clone();
                msg.html = format::escape(&x.emoji);
            }
            MessageContent::MessageDice(x) => {
                msg.text = if x.value > 0 { format!("{} {}", x.emoji, x.value) } else { x.emoji.clone() };
                msg.html = format::escape(&msg.text);
            }
            MessageContent::MessageLocation(x) => {
                let l = &x.location;
                msg.text = format!("{:.5}, {:.5}", l.latitude, l.longitude);
                let url = format!("https://www.openstreetmap.org/?mlat={0}&mlon={1}#map=16/{0}/{1}", l.latitude, l.longitude);
                msg.html = format!(r#"📍 <a href="{}">{}</a>"#, format::escape(&url), format::escape(&msg.text));
                msg.media.push(Media { kind: "location".into(), ..Default::default() });
            }
            MessageContent::MessageContact(x) => {
                let c = &x.contact;
                msg.text = format!("{} {} {}", c.first_name, c.last_name, c.phone_number).trim().to_string();
                msg.html = format!("👤 {}", format::escape(&msg.text));
            }
            MessageContent::MessagePoll(x) => {
                let p = &x.poll;
                let (multiple, quiz, correct) = match &p.r#type {
                    enums::PollType::Regular(r) => (r.allow_multiple_answers, false, -1),
                    enums::PollType::Quiz(q) => (false, true, q.correct_option_id),
                };
                msg.text = format!("📊 {}", p.question.text);
                msg.poll = Some(Poll {
                    question: p.question.text.clone(),
                    options: p
                        .options
                        .iter()
                        .enumerate()
                        .map(|(i, o)| PollOption {
                            id: i.to_string(),
                            text: o.text.text.clone(),
                            votes: o.voter_count as i64,
                            percent: o.vote_percentage as i64,
                            chosen: o.is_chosen,
                            correct: i as i32 == correct,
                        })
                        .collect(),
                    total: p.total_voter_count as i64,
                    multiple,
                    anonymous: p.is_anonymous,
                    quiz,
                    closed: p.is_closed,
                });
            }
            MessageContent::MessageChatAddMembers(x) => {
                msg.kind = "join".into();
                let names: Vec<String> = x.member_user_ids.iter().map(|u| st.users.get(u).map(user_title).unwrap_or_default()).collect();
                msg.text = names.join(", ");
                msg.html = format::escape(&msg.text);
            }
            MessageContent::MessageChatJoinByLink | MessageContent::MessageChatJoinByRequest => {
                msg.kind = "join".into();
            }
            MessageContent::MessageChatDeleteMember(x) => {
                msg.kind = "part".into();
                msg.text = st.users.get(&x.user_id).map(user_title).unwrap_or_default();
                msg.html = format::escape(&msg.text);
            }
            // service messages read as in Telegram's own clients: "Geoffrey created the group «Test»"
            MessageContent::MessagePinMessage(_) => {
                msg.kind = "service".into();
                msg.text = format!("{} pinned a message", msg.sender);
                msg.html = format::escape(&msg.text);
            }
            MessageContent::MessageChatChangeTitle(x) => {
                msg.kind = "service".into();
                msg.text = format!("{} changed the group name to «{}»", msg.sender, x.title);
                msg.html = format::escape(&msg.text);
            }
            MessageContent::MessageBasicGroupChatCreate(x) => {
                msg.kind = "service".into();
                msg.text = format!("{} created the group «{}»", msg.sender, x.title);
                msg.html = format::escape(&msg.text);
            }
            MessageContent::MessageSupergroupChatCreate(x) => {
                msg.kind = "service".into();
                let channel = st
                    .chats
                    .get(&m.chat_id)
                    .is_some_and(|c| matches!(&c.r#type, enums::ChatType::Supergroup(s) if s.is_channel));
                msg.text = if channel {
                    format!("Channel «{}» created", x.title)
                } else {
                    format!("{} created the group «{}»", msg.sender, x.title)
                };
                msg.html = format::escape(&msg.text);
            }
            other => {
                msg.kind = "service".into();
                msg.text = content_name(other);
                msg.html = format!("<i>{}</i>", format::escape(&msg.text));
            }
        }
        if let Some(enums::MessageReplyTo::Message(r)) = &m.reply_to {
            let snippet = r
                .quote
                .as_ref()
                .map(|q| q.text.text.clone())
                .unwrap_or_default();
            msg.reply = Some(ReplyTo { id: r.message_id.to_string(), sender: String::new(), snippet });
        }
        if let Some(rx) = m.interaction_info.as_ref().and_then(|i| i.reactions.as_ref()) {
            msg.reactions = rx
                .reactions
                .iter()
                .map(|r| Reaction {
                    emoji: match &r.r#type {
                        enums::ReactionType::Emoji(e) => e.emoji.clone(),
                        enums::ReactionType::CustomEmoji(_) => "★".into(),
                        enums::ReactionType::Paid => "⭐".into(),
                    },
                    count: r.total_count as i64,
                    mine: r.is_chosen,
                    who: r.recent_sender_ids.iter().map(|s| sender_title(st, s)).collect(),
                })
                .collect();
        }
        if let Some(fi) = &m.forward_info {
            msg.forwarded = Some(match &fi.origin {
                enums::MessageOrigin::User(u) => st.users.get(&u.sender_user_id).map(user_title).unwrap_or_default(),
                enums::MessageOrigin::HiddenUser(h) => h.sender_name.clone(),
                enums::MessageOrigin::Chat(c) => st.chats.get(&c.sender_chat_id).map(|c| c.title.clone()).unwrap_or_default(),
                enums::MessageOrigin::Channel(c) => st.chats.get(&c.chat_id).map(|c| c.title.clone()).unwrap_or_default(),
            });
        }
        // own: read by the other side; someone else's: already read by you (on another device),
        // so it needs no notification
        msg.read = st
            .chats
            .get(&m.chat_id)
            .map(|c| if m.is_outgoing { c.last_read_outbox_message_id } else { c.last_read_inbox_message_id } >= m.id)
            .unwrap_or(false);
        // the tab of its topic / comment thread, if that is open
        let topic = match &m.topic_id {
            Some(enums::MessageTopic::Forum(f)) if f.forum_topic_id != 0 => Some(Topic::Forum(f.forum_topic_id)),
            Some(enums::MessageTopic::Thread(x)) => Some(Topic::Thread(x.message_thread_id)),
            _ => None,
        };
        if let Some(tp) = topic {
            let key = format!("{}{}", self.key(m.chat_id), tp.suffix());
            if st.threads.get(&m.chat_id).map(|s| s.contains(&key)).unwrap_or(false) {
                msg.thread = Some(key);
            }
        }
        if m.media_album_id != 0 {
            msg.album = Some(m.media_album_id.to_string());
        }
        if let Some(enums::MessageSchedulingState::SendAtDate(d)) = &m.scheduling_state {
            msg.scheduled = Some(d.send_date as i64);
        }
        if let Some(enums::ReplyMarkup::InlineKeyboard(k)) = &m.reply_markup {
            msg.buttons = k
                .rows
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|b| {
                            let (kind, data) = match &b.r#type {
                                enums::InlineKeyboardButtonType::Callback(c) => ("callback", c.data.clone()),
                                enums::InlineKeyboardButtonType::Url(u) => ("url", u.url.clone()),
                                enums::InlineKeyboardButtonType::LoginUrl(u) => ("url", u.url.clone()),
                                enums::InlineKeyboardButtonType::CopyText(c) => ("copy", c.text.clone()),
                                _ => ("other", String::new()),
                            };
                            Button { text: b.text.clone(), kind: kind.into(), data }
                        })
                        .collect()
                })
                .collect();
        }
        if m.is_channel_post {
            if let Some(r) = m.interaction_info.as_ref().and_then(|i| i.reply_info.as_ref()) {
                msg.comments = Some(r.reply_count as i64);
            }
        }
        if !self.primary() {
            for md in &mut msg.media {
                md.file = md.file.take().map(|f| self.file_ref(f));
            }
        }
        msg
    }

    /// Photos, stickers and small media of messages you see download by themselves.
    fn auto_download(&self, id: i32, m: &t::Message) {
        if self.st.lock().unwrap().open.contains(&m.chat_id) {
            self.download_media(id, m);
        }
    }

    /// What a message shows by itself: the photo (the size `convert` uses), the sticker, and
    /// the sharp thumbnail of a video, GIF or file. Videos themselves only when you open them.
    pub(crate) fn download_media(&self, id: i32, m: &t::Message) {
        let thumb = |th: Option<&t::Thumbnail>| {
            if let Some(th) = th.filter(|th| is_picture(th)) {
                self.want_file(id, &th.file, 6);
            }
        };
        match &m.content {
            MessageContent::MessagePhoto(x) => {
                let best = x.photo.sizes.iter().filter(|s| s.width <= 1280).max_by_key(|s| s.width).or(x.photo.sizes.last());
                if let Some(s) = best {
                    self.want_file(id, &s.photo, 8);
                }
            }
            MessageContent::MessageSticker(x) => self.want_file(id, &x.sticker.sticker, 8),
            MessageContent::MessageVideo(x) => thumb(x.video.thumbnail.as_ref()),
            MessageContent::MessageAnimation(x) => thumb(x.animation.thumbnail.as_ref()),
            MessageContent::MessageDocument(x) => thumb(x.document.thumbnail.as_ref()),
            MessageContent::MessageVideoNote(x) => thumb(x.video_note.thumbnail.as_ref()),
            _ => {}
        }
    }

    fn want_file(&self, id: i32, file: &t::File, priority: i32) {
        if file.local.is_downloading_completed {
            return;
        }
        self.st.lock().unwrap().files.insert(file.id);
        let fid = file.id;
        tokio::spawn(async move {
            let _ = f::download_file(fid, priority, 0, 0, false, id).await;
        });
    }

    /// The interface asks for a file (a photo it shows, an attachment you open).
    pub async fn download(&self, file_id: i32, wait: bool) -> Result<Option<String>, String> {
        let id = self.client().ok_or("not connected")?;
        self.st.lock().unwrap().files.insert(file_id);
        match f::download_file(file_id, 16, 0, 0, wait, id).await {
            Ok(enums::File::File(file)) => Ok(file.local.is_downloading_completed.then_some(file.local.path)),
            Err(e) => Err(e.message),
        }
    }

    /// Opening a chat: the last `limit` messages, oldest first.
    pub async fn open_chat(&self, chat_id: i64, topic: Option<Topic>, limit: i32) -> Result<(Vec<Message>, bool), String> {
        let id = self.client().ok_or("not connected")?;
        {
            let mut st = self.st.lock().unwrap();
            st.open.insert(chat_id);
            if let Some(tp) = topic {
                st.threads.entry(chat_id).or_default().insert(format!("{}{}", self.key(chat_id), tp.suffix()));
            }
        }
        let _ = f::open_chat(chat_id, id).await;
        let r = self.history(chat_id, topic, 0, limit).await;
        if let Err(e) = &r {
            if no_access(e) {
                self.drop_chat(chat_id).await;
            }
        }
        r
    }

    pub async fn close_chat(&self, chat_id: i64, topic: Option<Topic>) {
        if let Some(id) = self.client() {
            {
                let mut st = self.st.lock().unwrap();
                if let Some(tp) = topic {
                    if let Some(set) = st.threads.get_mut(&chat_id) {
                        set.remove(&format!("{}{}", self.key(chat_id), tp.suffix()));
                    }
                    return;
                }
                st.open.remove(&chat_id);
            }
            let _ = f::close_chat(chat_id, id).await;
        }
    }

    /// Messages before `from` (0 = the newest), oldest first; and whether there are more.
    pub async fn history(&self, chat_id: i64, topic: Option<Topic>, from: i64, limit: i32) -> Result<(Vec<Message>, bool), String> {
        let id = self.client().ok_or("not connected")?;
        let mut raw: Vec<t::Message> = Vec::new();
        let mut from_id = from;
        // TDLib returns what it has at hand first; ask again until there are enough
        for _ in 0..6 {
            let n = (limit - raw.len() as i32).max(1);
            let got = match topic {
                None => f::get_chat_history(chat_id, from_id, 0, n, false, id).await,
                Some(Topic::Forum(ft)) => f::get_forum_topic_history(chat_id, ft, from_id, 0, n, id).await,
                Some(Topic::Thread(th)) => f::get_message_thread_history(chat_id, th, from_id, 0, n, id).await,
            }
            .map_err(|e| e.message)?;
            let enums::Messages::Messages(ms) = got;
            let batch: Vec<t::Message> = ms.messages.into_iter().flatten().collect();
            if batch.is_empty() {
                break;
            }
            from_id = batch.last().map(|m| m.id).unwrap_or(0);
            raw.extend(batch);
            if raw.len() as i32 >= limit {
                break;
            }
        }
        let more = raw.len() as i32 >= limit;
        raw.reverse();
        for m in &raw {
            self.auto_download(id, m);
        }
        let mut msgs: Vec<Message> = raw.iter().map(|m| self.convert(m)).collect();
        if let Some(tp) = topic {
            let key = format!("{}{}", self.key(chat_id), tp.suffix());
            for m in &mut msgs {
                m.chat = key.clone();
                m.thread = None;
            }
        }
        fill_replies(&mut msgs);
        Ok((msgs, more))
    }

    pub async fn send_text(&self, chat_id: i64, topic: Option<Topic>, text: String, reply_to: Option<i64>, silent: bool) -> Result<Message, String> {
        let id = self.client().ok_or("not connected")?;
        let content = enums::InputMessageContent::InputMessageText(t::InputMessageText {
            text: more::formatted(&text),
            link_preview_options: None,
            clear_draft: true,
        });
        let reply = reply_to.map(|m| {
            enums::InputMessageReplyTo::Message(t::InputMessageReplyToMessage { message_id: m, quote: None, checklist_task_id: 0 })
        });
        let options = silent.then(|| t::MessageSendOptions { disable_notification: true, ..Default::default() });
        match f::send_message(chat_id, topic.map(Topic::td), reply, options, content, id).await {
            Ok(enums::Message::Message(m)) => {
                sent_at(&mut self.st.lock().unwrap().friends, chat_id, m.date as i64);
                let mut msg = self.convert(&m);
                if let Some(tp) = topic {
                    msg.chat = format!("{}{}", self.key(chat_id), tp.suffix());
                }
                Ok(msg)
            }
            Err(e) => Err(e.message),
        }
    }

    pub async fn edit_text(&self, chat_id: i64, message_id: i64, text: String) -> Result<Message, String> {
        let id = self.client().ok_or("not connected")?;
        let content = enums::InputMessageContent::InputMessageText(t::InputMessageText {
            text: more::formatted(&text),
            link_preview_options: None,
            clear_draft: false,
        });
        match f::edit_message_text(chat_id, message_id, content, id).await {
            Ok(enums::Message::Message(m)) => Ok(self.convert(&m)),
            Err(e) => Err(e.message),
        }
    }

    pub async fn delete(&self, chat_id: i64, ids: Vec<i64>, revoke: bool) -> Result<(), String> {
        let id = self.client().ok_or("not connected")?;
        f::delete_messages(chat_id, ids, revoke, id).await.map_err(|e| e.message)
    }

    /// Your reaction on or off (as Telegram: tapping the same emoji again removes it).
    pub async fn react(&self, chat_id: i64, message_id: i64, emoji: String, add: bool) -> Result<(), String> {
        let id = self.client().ok_or("not connected")?;
        // Telegram's reactions have no variation selector: "❤", not "❤️" (that one gave
        // "the reaction isn't available for the message")
        let mut emoji = emoji.replace('\u{FE0F}', "");
        if add {
            emoji = self.available_reaction(chat_id, message_id, emoji, id).await;
        }
        let r = enums::ReactionType::Emoji(t::ReactionTypeEmoji { emoji });
        if add {
            f::add_message_reaction(chat_id, message_id, r, false, true, id).await
        } else {
            f::remove_message_reaction(chat_id, message_id, r, id).await
        }
        .map_err(|e| e.message)
    }

    /// The quick reactions are the usual ones of every chat app, but Telegram has a fixed set
    /// of emoji reactions (a group can allow fewer): 😂 and 😮 are not among them, so they
    /// gave "the reaction isn't available for the message". Such an emoji becomes the
    /// nearest one the message accepts; the rest goes through as it is.
    async fn available_reaction(&self, chat_id: i64, message_id: i64, emoji: String, id: i32) -> String {
        let Ok(enums::AvailableReactions::AvailableReactions(av)) =
            f::get_message_available_reactions(chat_id, message_id, 8, id).await
        else {
            return emoji;
        };
        let ok: HashSet<String> = [&av.top_reactions, &av.recent_reactions, &av.popular_reactions]
            .into_iter()
            .flatten()
            .filter_map(|a| match &a.r#type {
                enums::ReactionType::Emoji(e) => Some(e.emoji.replace('\u{FE0F}', "")),
                _ => None,
            })
            .collect();
        if ok.is_empty() || ok.contains(&emoji) {
            return emoji;
        }
        let near: &[&str] = match emoji.as_str() {
            "😂" | "😆" | "😅" => &["🤣", "😁"],
            "😮" | "😯" | "😲" => &["😱", "🤯", "😨"],
            "😀" | "😃" | "😄" | "🙂" | "😊" => &["😁", "🤣"],
            "😥" | "😞" | "☹" => &["😢", "😭"],
            _ => &[],
        };
        near.iter().find(|n| ok.contains(**n)).map(|n| n.to_string()).unwrap_or(emoji)
    }

    /// No ids: read up to the chat's newest message (marking many chats read at once).
    pub async fn mark_read(&self, chat_id: i64, ids: Vec<i64>) -> Result<(), String> {
        let id = self.client().ok_or("not connected")?;
        let ids = if ids.is_empty() {
            let last = self.st.lock().unwrap().chats.get(&chat_id).and_then(|c| c.last_message.as_ref().map(|m| m.id));
            last.into_iter().collect()
        } else {
            ids
        };
        if ids.is_empty() {
            return Ok(());
        }
        f::view_messages(chat_id, ids, None, true, id).await.map_err(|e| e.message)
    }

    pub async fn typing(&self, chat_id: i64) {
        if let Some(id) = self.client() {
            let _ = f::send_chat_action(chat_id, None, Some(enums::ChatAction::Typing), id).await;
        }
    }

    pub async fn set_pinned(&self, chat_id: i64, pinned: bool) -> Result<(), String> {
        let id = self.client().ok_or("not connected")?;
        f::toggle_chat_is_pinned(ChatList::Main, chat_id, pinned, id).await.map_err(|e| e.message)
    }

    pub async fn set_muted(&self, chat_id: i64, seconds: i32) -> Result<(), String> {
        let id = self.client().ok_or("not connected")?;
        let current = self.st.lock().unwrap().chats.get(&chat_id).map(|c| c.notification_settings.clone());
        let mut s = current.ok_or("unknown chat")?;
        s.use_default_mute_for = false;
        s.mute_for = seconds;
        f::set_chat_notification_settings(chat_id, s, id).await.map_err(|e| e.message)
    }

    pub async fn pin_message(&self, chat_id: i64, message_id: i64, pin: bool) -> Result<(), String> {
        let id = self.client().ok_or("not connected")?;
        if pin {
            f::pin_chat_message(chat_id, message_id, true, false, id).await
        } else {
            f::unpin_chat_message(chat_id, message_id, id).await
        }
        .map_err(|e| e.message)
    }
}

// ------------------------------------------------------------------ helpers


// ------------------------------------------------------------------ all accounts

/// Every Telegram account, each connected at the same time with a network id of its own:
/// the first account ("account" in the settings) is "tg", the others "tg-2", "tg-3", … as
/// kept in "tg_nets" (account -> id), so their chat keys stay the same between starts.
pub struct Telegrams {
    app: Arc<Host>,
    cfg: Arc<Mutex<Config>>,
    list: Mutex<Vec<Arc<Telegram>>>,
}

/// Is this a Telegram network id ("tg", "tg-2", …)?
pub use mz_core::is_tg;

impl Telegrams {
    pub fn new(app: Arc<Host>, cfg: Arc<Mutex<Config>>) -> Arc<Self> {
        let first = Telegram::new(app.clone(), cfg.clone(), "tg", "");
        Arc::new(Telegrams { app, cfg, list: Mutex::new(vec![first]) })
    }

    /// The first account: logs in, adds accounts, and does what needs no particular account.
    pub fn primary(&self) -> Arc<Telegram> {
        self.list.lock().unwrap()[0].clone()
    }

    pub fn get(&self, net: &str) -> Option<Arc<Telegram>> {
        self.list.lock().unwrap().iter().find(|t| t.net == net).cloned()
    }

    pub fn all(&self) -> Vec<Arc<Telegram>> {
        self.list.lock().unwrap().clone()
    }

    /// The network id of an account (None: not one of the accounts).
    pub fn net_of(&self, account: &str) -> Option<String> {
        nets(&mut self.cfg.lock().unwrap()).into_iter().find(|(_, a)| a == account).map(|(n, _)| n)
    }

    /// Connects every account that isn't connected yet (the first one too).
    pub fn start_all(&self) {
        let wanted = nets(&mut self.cfg.lock().unwrap());
        for (net, account) in wanted {
            let t = self.get(&net).unwrap_or_else(|| {
                let t = Telegram::new(self.app.clone(), self.cfg.clone(), &net, &account);
                self.list.lock().unwrap().push(t.clone());
                t
            });
            t.start();
        }
        // with no account yet, the first one starts its login
        if self.primary().client().is_none() {
            self.primary().start();
        }
    }

    pub fn all_chats(&self) -> Vec<Chat> {
        self.all().iter().flat_map(|t| t.all_chats()).collect()
    }

    /// An account out of MultiZilla, wherever it runs. When the first account goes, the next
    /// one becomes the first: it moves from its own id ("tg-2") to "tg".
    pub async fn remove_account(&self, account: String) -> Result<bool, String> {
        let owner = self.all().into_iter().find(|t| t.account() == account && t.client().is_some()).unwrap_or_else(|| self.primary());
        let (logged_out, next) = owner.remove_account(account).await?;
        if !owner.primary() {
            self.list.lock().unwrap().retain(|t| t.net != owner.net);
        }
        if let Some(next) = next {
            let moving = self.all().into_iter().find(|t| !t.primary() && t.account() == next);
            if let Some(t) = moving {
                t.stop().await;
                let _ = self.app.emit("chats-reset", json!({"net": t.net}));
                let _ = self.app.emit("me", json!({"net": t.net, "identity": null}));
                self.list.lock().unwrap().retain(|x| x.net != t.net);
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
            if let Some(map) = self.cfg.lock().unwrap().values.get_mut("tg_nets").and_then(Value::as_object_mut) {
                map.remove(&next);
            }
            self.primary().start();
        }
        Ok(logged_out)
    }

}

/// (network id, account) of every account in the settings; new ones get the next free id.
pub(crate) fn nets(cfg: &mut Config) -> Vec<(String, String)> {
    let first = cfg.get_str("account");
    let accounts: Vec<String> = cfg
        .values
        .get("accounts")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let mut map: serde_json::Map<String, Value> = cfg.values.get("tg_nets").and_then(Value::as_object).cloned().unwrap_or_default();
    let before = map.clone();
    // only accounts that are still there, never the first one
    map.retain(|a, _| accounts.contains(a) && *a != first);
    let mut out = Vec::new();
    if accounts.contains(&first) {
        out.push(("tg".to_string(), first.clone()));
    }
    for a in accounts.iter().filter(|a| **a != first) {
        let net = match map.get(a).and_then(Value::as_str) {
            Some(n) => n.to_string(),
            None => {
                let used: HashSet<String> = map.values().filter_map(|v| v.as_str().map(String::from)).collect();
                let n = (2..).map(|i| format!("tg-{i}")).find(|n| !used.contains(n)).unwrap_or_default();
                map.insert(a.clone(), json!(n));
                n
            }
        };
        out.push((net, a.clone()));
    }
    if map != before {
        cfg.values.insert("tg_nets".into(), Value::Object(map));
        let _ = cfg.save();
    }
    out
}

/// Telegram's answer for a chat that is gone or closed to you.
fn no_access(error: &str) -> bool {
    ["Chat not found", "CHANNEL_PRIVATE", "CHANNEL_INVALID", "CHAT_INVALID", "PEER_ID_INVALID", "Can't access the chat", "Have no access"]
        .iter()
        .any(|m| error.contains(m))
}

/// A group or channel you are no longer in: deleted, left, or removed from.
fn not_member(st: &State, c: &t::Chat) -> bool {
    let gone = |s: &enums::ChatMemberStatus| matches!(s, enums::ChatMemberStatus::Left | enums::ChatMemberStatus::Banned(_));
    match &c.r#type {
        enums::ChatType::Supergroup(x) => st.supergroups.get(&x.supergroup_id).map(|g| gone(&g.status)).unwrap_or(false),
        enums::ChatType::BasicGroup(x) => st.basic_groups.get(&x.basic_group_id).map(|g| gone(&g.status) || !g.is_active).unwrap_or(false),
        _ => false,
    }
}

fn set_position(c: &mut t::Chat, p: t::ChatPosition) {
    let same = |a: &ChatList, b: &ChatList| match (a, b) {
        (ChatList::Main, ChatList::Main) | (ChatList::Archive, ChatList::Archive) => true,
        (ChatList::Folder(x), ChatList::Folder(y)) => x.chat_folder_id == y.chat_folder_id,
        _ => false,
    };
    c.positions.retain(|q| !same(&q.list, &p.list));
    if p.order != 0 {
        c.positions.push(p);
    }
}

/// The name of whoever sent or reacted: a person or a chat (channel, group).
fn sender_title(st: &State, s: &MessageSender) -> String {
    match s {
        MessageSender::User(u) => st.users.get(&u.user_id).map(user_title).unwrap_or_else(|| u.user_id.to_string()),
        MessageSender::Chat(c) => st.chats.get(&c.chat_id).map(|c| c.title.clone()).unwrap_or_default(),
    }
}

fn user_title(u: &t::User) -> String {
    let n = format!("{} {}", u.first_name, u.last_name).trim().to_string();
    if n.is_empty() {
        u.usernames.as_ref().and_then(|x| x.active_usernames.first().cloned()).unwrap_or_else(|| u.id.to_string())
    } else {
        n
    }
}

/// The key entered in the login while the plugin runs (MultiZilla saved it as environment
/// variables; this process started before that). Kept in memory only.
fn entered_keys() -> &'static Mutex<Option<(i32, String)>> {
    static KEYS: OnceLock<Mutex<Option<(i32, String)>>> = OnceLock::new();
    KEYS.get_or_init(|| Mutex::new(None))
}

/// The "set_keys" operation: the key from the login, for every account. Connecting follows
/// ("start_all").
pub fn set_keys(api_id: i64, api_hash: &str) -> Result<(), String> {
    let keys = built_in_keys(Some(&api_id.to_string()), Some(api_hash)).ok_or("api_id is a number and api_hash has 32 characters.")?;
    *entered_keys().lock().unwrap() = Some(keys);
    Ok(())
}

/// How a login starts: on a phone with the phone number and a code (the QR code would have
/// to be scanned with that same phone), elsewhere with the QR code.
const PHONE_FIRST: bool = cfg!(target_os = "android");

/// MultiZilla's own API key, built in when MZ_TELEGRAM_API_ID and MZ_TELEGRAM_API_HASH are
/// set at build time (a Windows user variable on the developer's PC, repository secrets in
/// CI). Without it, or when it is malformed, the user enters a key of their own.
fn built_in_keys(id: Option<&str>, hash: Option<&str>) -> Option<(i32, String)> {
    let id = id?.trim().parse::<i32>().ok().filter(|id| *id > 0)?;
    let hash = hash?.trim();
    (hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| (id, hash.to_string()))
}

#[cfg(test)]
mod key_tests {
    use super::built_in_keys;

    #[test]
    fn built_in_keys_only_when_both_are_valid() {
        let hash = "0123456789abcdef0123456789abcdef";
        assert_eq!(built_in_keys(Some(" 12345 "), Some(hash)), Some((12345, hash.to_string())));
        assert_eq!(built_in_keys(None, Some(hash)), None);
        assert_eq!(built_in_keys(Some("12345"), None), None);
        assert_eq!(built_in_keys(Some(""), Some("")), None);
        assert_eq!(built_in_keys(Some("abc"), Some(hash)), None);
        assert_eq!(built_in_keys(Some("12345"), Some("too short")), None);
    }
}

/// Where an account keeps its data, and the app's key: the first thing every client is told.
async fn tdlib_parameters(id: i32, account: &str, api_id: i32, api_hash: String) -> Result<(), String> {
    let dir = config::tdlib_dir(account);
    f::set_tdlib_parameters(
        false,
        dir.join("db").to_string_lossy().into(),
        dir.join("files").to_string_lossy().into(),
        String::new(),
        true,
        true,
        true,
        false,
        api_id,
        api_hash,
        "en".into(),
        "MultiZilla".into(),
        std::env::consts::OS.into(),
        env!("CARGO_PKG_VERSION").into(),
        id,
    )
    .await
    .map_err(|e| e.message)
}

/// Logs out an account that is not in use, with a client of its own that only does that, so
/// the session doesn't stay behind in Telegram's list of devices. True when it is logged out
/// (or wasn't logged in); false without an API key, offline, or after 20 seconds.
async fn log_out_session(account: &str, keys: Option<(i32, String)>) -> bool {
    let Some((api_id, api_hash)) = keys else { return false };
    if !config::tdlib_dir(account).join("db").exists() {
        return true;
    }
    let (id, mut rx) = new_client();
    let _ = f::set_log_verbosity_level(1, id).await;
    let work = async {
        let mut done = false;
        while let Some(update) = rx.recv().await {
            let Update::AuthorizationState(a) = update else { continue };
            match a.authorization_state {
                AuthorizationState::WaitTdlibParameters => {
                    if tdlib_parameters(id, account, api_id, api_hash.clone()).await.is_err() {
                        let _ = f::close(id).await;
                    }
                }
                AuthorizationState::Ready => done = f::log_out(id).await.is_ok(),
                AuthorizationState::LoggingOut | AuthorizationState::Closing => {}
                AuthorizationState::Closed => break,
                // asks for a login: not logged in (anymore), nothing to log out
                _ => {
                    done = true;
                    let _ = f::close(id).await;
                }
            }
        }
        done
    };
    let r = tokio::time::timeout(std::time::Duration::from_secs(20), work).await;
    routes().lock().unwrap().remove(&id);
    match r {
        Ok(done) => done,
        Err(_) => {
            let _ = f::close(id).await;
            false
        }
    }
}

fn remember_user(cfg: &mut Config, account: &str, user: i64) {
    let changed = match cfg.values.entry("account_users").or_insert_with(|| json!({})).as_object_mut() {
        Some(map) if map.get(account).and_then(Value::as_i64) != Some(user) => {
            map.insert(account.to_string(), json!(user));
            true
        }
        _ => false,
    };
    if changed {
        let _ = cfg.save();
    }
}

fn identity(u: &t::User) -> Identity {
    Identity {
        name: user_title(u),
        username: u.usernames.as_ref().and_then(|x| x.active_usernames.first().cloned()),
        phone: (!u.phone_number.is_empty()).then(|| format!("+{}", u.phone_number)),
        email: None,
        id: u.id.to_string(),
    }
}

fn mini_url(m: &t::Minithumbnail) -> String {
    // TDLib gives the JPEG base64 encoded already
    let data = if base64::engine::general_purpose::STANDARD.decode(&m.data).is_ok() {
        m.data.clone()
    } else {
        base64::engine::general_purpose::STANDARD.encode(m.data.as_bytes())
    };
    format!("data:image/jpeg;base64,{data}")
}

fn done_path(f: &t::File) -> Option<String> {
    f.local.is_downloading_completed.then(|| f.local.path.clone())
}

#[allow(clippy::too_many_arguments)]
fn file_media(kind: &str, name: &str, file: &t::File, mini: Option<&t::Minithumbnail>, w: i32, h: i32, dur: i32, mime: &str) -> Media {
    Media {
        kind: kind.into(),
        name: name.into(),
        size: file.size.max(file.expected_size),
        width: w,
        height: h,
        duration: dur,
        preview: mini.map(mini_url),
        path: done_path(file),
        file: Some(file.id.to_string()),
        mime: (!mime.is_empty()).then(|| mime.to_string()),
        waveform: None,
        thumb: None,
        artist: None,
        track: None,
    }
}

/// A sharp thumbnail (JPEG/PNG/WebP picture) instead of the blurry minithumbnail: its path
/// if TDLib has it, otherwise its file id to download.
fn with_thumb(mut md: Media, thumb: Option<&t::Thumbnail>) -> Media {
    if let Some(th) = thumb.filter(|th| is_picture(th)) {
        match done_path(&th.file) {
            Some(path) => md.preview = Some(path),
            None => md.thumb = Some(th.file.id.to_string()),
        }
    }
    md
}

fn is_picture(th: &t::Thumbnail) -> bool {
    matches!(th.format, enums::ThumbnailFormat::Jpeg | enums::ThumbnailFormat::Png | enums::ThumbnailFormat::Webp)
}

fn entities(ft: &t::FormattedText) -> Vec<Entity> {
    ft.entities
        .iter()
        .filter_map(|e| {
            let (kind, url) = match &e.r#type {
                enums::TextEntityType::Bold => ("bold", None),
                enums::TextEntityType::Italic => ("italic", None),
                enums::TextEntityType::Underline => ("underline", None),
                enums::TextEntityType::Strikethrough => ("strike", None),
                enums::TextEntityType::Code => ("code", None),
                enums::TextEntityType::Pre | enums::TextEntityType::PreCode(_) => ("pre", None),
                enums::TextEntityType::Spoiler => ("spoiler", None),
                enums::TextEntityType::BlockQuote | enums::TextEntityType::ExpandableBlockQuote => ("quote", None),
                enums::TextEntityType::Url => ("url", None),
                enums::TextEntityType::TextUrl(u) => ("text_url", Some(u.url.clone())),
                enums::TextEntityType::Mention | enums::TextEntityType::Hashtag => ("mention", None),
                enums::TextEntityType::MentionName(_) => ("mention_name", None),
                enums::TextEntityType::EmailAddress => ("email", None),
                _ => return None,
            };
            Some(Entity { offset: e.offset as usize, length: e.length as usize, kind: kind.into(), url })
        })
        .collect()
}

/// Replies to messages in the same batch get the name and text of what they answer.
fn fill_replies(msgs: &mut [Message]) {
    let index: HashMap<String, (String, String)> =
        msgs.iter().map(|m| (m.id.clone(), (m.sender.clone(), m.snippet(60)))).collect();
    for m in msgs.iter_mut() {
        if let Some(r) = m.reply.as_mut() {
            if let Some((s, t)) = index.get(&r.id) {
                r.sender = s.clone();
                if r.snippet.is_empty() {
                    r.snippet = t.clone();
                }
            }
        }
    }
}

fn content_name(c: &MessageContent) -> String {
    let dbg = format!("{c:?}");
    let name = dbg.split('(').next().unwrap_or("Message").trim_start_matches("Message");
    // "VideoChatStarted" -> "video chat started"
    let mut out = String::new();
    for (i, ch) in name.chars().enumerate() {
        if ch.is_uppercase() && i > 0 {
            out.push(' ');
        }
        out.extend(ch.to_lowercase());
    }
    out
}

pub fn parse_chat_id(id: &str) -> Result<i64, String> {
    id.parse::<i64>().map_err(|_| format!("bad chat id {id}"))
}
