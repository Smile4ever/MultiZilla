//! An experimental Tauri 2 runtime that renders with the Servo web engine (the `servo`
//! crate) instead of the system WebView (WebView2, WebKitGTK, WKWebView, Android's WebView).
//!
//! Windows come from winit, which also runs on Android; Servo paints into each window through
//! its own OpenGL context. Everything Servo owns lives on the event loop's thread ("main
//! thread"); the dispatchers Tauri hands out are `Send` and talk to it through the event
//! loop proxy (see [`Message`]).
//!
//! What it does:
//! - one webview per window (Tauri's `WebviewWindow`); several webviews in one window are refused;
//! - Tauri's own schemes (`tauri:`, `ipc:`, `asset:` and those of plugins), both in their
//!   `scheme://localhost` form and as `http://scheme.localhost` (Windows, Android);
//! - IPC through `fetch` to `ipc://localhost` and through `window.ipc.postMessage` (Android);
//! - initialization scripts, `eval`, page load and title events, navigation checks;
//! - mouse, wheel, keyboard, IME and touch input; cursors; resizing and scale factors;
//! - Android: the window's surface goes away when the app is in the background and comes back.
//!
//! Not (yet): several webviews per window, cookies, printing, devtools, drag and drop of
//! files into the page, `<select>` popups (the selection can still change with the keyboard).

mod context;
mod dispatch;
mod fetcher;
mod input;
mod popup;
mod protocols;
mod window_builder;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};

use raw_window_handle::{DisplayHandle, HasDisplayHandle};
use tauri_runtime::dpi::PhysicalPosition;
use tauri_runtime::monitor::Monitor;
use tauri_runtime::webview::{DetachedWebview, PendingWebview};
use tauri_runtime::window::{
    DetachedWindow, DetachedWindowWebview, PendingWindow, RawWindow, WebviewEvent, WindowEvent, WindowId,
};
use tauri_runtime::{
    DeviceEventFilter, Error, Result, RunEvent, Runtime, RuntimeHandle,
    RuntimeInitArgs, UserEvent,
};
use tauri_utils::Theme;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};

pub use dispatch::{ServoWebviewDispatcher, ServoWindowDispatcher};
pub use window_builder::ServoWindowBuilder;

use context::Context;

/// The runtime, for `tauri::Builder::<ServoRuntime<tauri::EventLoopMessage>>::new()`.
pub struct ServoRuntime<T: UserEvent> {
    event_loop: EventLoop<Message<T>>,
    handle: ServoHandle<T>,
    context: Rc<Context<T>>,
}

impl<T: UserEvent> fmt::Debug for ServoRuntime<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServoRuntime").finish_non_exhaustive()
    }
}

/// What every thread may hold: the way to the event loop and the state that isn't Servo's.
pub struct ServoHandle<T: UserEvent> {
    pub(crate) proxy: EventLoopProxy<Message<T>>,
    pub(crate) shared: Arc<Shared>,
}

impl<T: UserEvent> Clone for ServoHandle<T> {
    fn clone(&self) -> Self {
        Self { proxy: self.proxy.clone(), shared: self.shared.clone() }
    }
}

impl<T: UserEvent> fmt::Debug for ServoHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServoHandle").finish_non_exhaustive()
    }
}

pub(crate) type WindowListener = Box<dyn Fn(&WindowEvent) + Send>;
pub(crate) type WebviewListener = Box<dyn Fn(&WebviewEvent) + Send>;
pub(crate) type Listeners<L> = Arc<Mutex<HashMap<u32, L>>>;

/// State shared between threads (Servo's own state stays on the main thread).
#[derive(Default)]
pub(crate) struct Shared {
    next_id: AtomicU32,
    /// Servo's webviews, for the protocol handlers that run on Servo's network threads.
    pub webviews: Mutex<HashMap<servo::WebViewId, protocols::WebviewEntry>>,
    /// `on_window_event` and `on_webview_event` listeners, by window or webview id.
    window_listeners: Mutex<HashMap<u32, Listeners<WindowListener>>>,
    webview_listeners: Mutex<HashMap<u32, Listeners<WebviewListener>>>,
}

impl Shared {
    pub fn next_id(&self) -> u32 {
        self.next_id.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn window_listeners(&self, id: u32) -> Listeners<WindowListener> {
        self.window_listeners.lock().unwrap().entry(id).or_default().clone()
    }

    pub fn webview_listeners(&self, id: u32) -> Listeners<WebviewListener> {
        self.webview_listeners.lock().unwrap().entry(id).or_default().clone()
    }

    pub fn forget(&self, window_id: u32, webview_id: Option<u32>) {
        self.window_listeners.lock().unwrap().remove(&window_id);
        if let Some(id) = webview_id {
            self.webview_listeners.lock().unwrap().remove(&id);
        }
    }
}

type MainTask<T> = Box<dyn FnOnce(&Context<T>, Option<&ActiveEventLoop>) + Send>;
pub(crate) type AfterWindowCreation = Box<dyn Fn(RawWindow) + Send>;

/// What other threads ask of the event loop.
pub(crate) enum Message<T: UserEvent> {
    /// Run this on the main thread.
    Task(MainTask<T>),
    CreateWindow(u32, Box<PendingWindow<T, ServoRuntime<T>>>, Option<AfterWindowCreation>),
    CreateWebview(u32, u32, Box<PendingWebview<T, ServoRuntime<T>>>),
    /// A message from `window.ipc.postMessage` of a webview (its id).
    Ipc(u32, String),
    RequestExit(i32),
    UserEvent(T),
    /// Servo has work to do.
    Wake,
}

thread_local! {
    /// The context, on the event loop's thread only (type-erased: thread locals can't be generic).
    static CONTEXT: RefCell<Option<Rc<dyn std::any::Any>>> = const { RefCell::new(None) };
    static MAIN: Cell<bool> = const { Cell::new(false) };
}

fn on_main_thread() -> bool {
    MAIN.with(Cell::get)
}

fn with_context<T: UserEvent, R>(f: impl FnOnce(&Context<T>) -> R) -> Option<R> {
    let ctx = CONTEXT.with(|c| c.borrow().clone())?;
    let ctx = ctx.downcast::<Context<T>>().ok()?;
    Some(f(&ctx))
}

impl<T: UserEvent> ServoHandle<T> {
    pub(crate) fn send(&self, message: Message<T>) -> Result<()> {
        self.proxy.send_event(message).map_err(|_| Error::EventLoopClosed)
    }

    /// Run `f` on the main thread without waiting: at once when this is the main thread.
    pub(crate) fn run(&self, f: impl FnOnce(&Context<T>, Option<&ActiveEventLoop>) + Send + 'static) -> Result<()> {
        if on_main_thread() {
            with_context::<T, _>(|ctx| f(ctx, ctx.event_loop())).ok_or(Error::FailedToSendMessage)
        } else {
            self.send(Message::Task(Box::new(f)))
        }
    }

    /// Run `f` on the main thread and wait for its answer.
    pub(crate) fn ask<R: Send + 'static>(
        &self,
        f: impl FnOnce(&Context<T>, Option<&ActiveEventLoop>) -> R + Send + 'static,
    ) -> Result<R> {
        if on_main_thread() {
            return with_context::<T, _>(|ctx| f(ctx, ctx.event_loop())).ok_or(Error::FailedToReceiveMessage);
        }
        let (tx, rx) = sync_channel(1);
        self.send(Message::Task(Box::new(move |ctx, el| {
            let _ = tx.send(f(ctx, el));
        })))?;
        rx.recv().map_err(|_| Error::FailedToReceiveMessage)
    }

    fn create_window_inner<F: Fn(RawWindow) + Send + 'static>(
        &self,
        pending: PendingWindow<T, ServoRuntime<T>>,
        after_window_creation: Option<F>,
    ) -> Result<DetachedWindow<T, ServoRuntime<T>>> {
        let id = self.shared.next_id();
        let label = pending.label.clone();
        let dispatcher = ServoWindowDispatcher::new(id, self.clone());
        let webview = pending.webview.as_ref().map(|w| {
            let webview_id = self.shared.next_id();
            DetachedWindowWebview {
                webview: DetachedWebview {
                    label: w.label.clone(),
                    dispatcher: ServoWebviewDispatcher::new(id, webview_id, self.clone()),
                },
                use_https_scheme: w.webview_attributes.use_https_scheme,
            }
        });
        let webview_id = webview.as_ref().map(|w: &DetachedWindowWebview<T, ServoRuntime<T>>| w.webview.dispatcher.webview_id);
        let mut pending = pending;
        let pending_webview = pending.webview.take();
        self.send(Message::CreateWindow(
            id,
            Box::new(pending),
            after_window_creation.map(|f| Box::new(f) as AfterWindowCreation),
        ))?;
        if let (Some(webview_id), Some(pending_webview)) = (webview_id, pending_webview) {
            self.send(Message::CreateWebview(id, webview_id, Box::new(pending_webview)))?;
        }
        Ok(DetachedWindow { id: WindowId::from(id), label, dispatcher, webview })
    }

    fn create_webview_inner(
        &self,
        window_id: u32,
        pending: PendingWebview<T, ServoRuntime<T>>,
    ) -> Result<DetachedWebview<T, ServoRuntime<T>>> {
        let webview_id = self.shared.next_id();
        let label = pending.label.clone();
        self.send(Message::CreateWebview(window_id, webview_id, Box::new(pending)))?;
        Ok(DetachedWebview { label, dispatcher: ServoWebviewDispatcher::new(window_id, webview_id, self.clone()) })
    }
}

pub(crate) fn window_id_u32(id: WindowId) -> u32 {
    // WindowId only converts from u32; its Debug form is "WindowId(n)"
    format!("{id:?}").trim_start_matches("WindowId(").trim_end_matches(')').parse().unwrap_or(0)
}

/// The event loop proxy Tauri sends its own events through.
pub struct ServoEventLoopProxy<T: UserEvent>(EventLoopProxy<Message<T>>);

impl<T: UserEvent> Clone for ServoEventLoopProxy<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: UserEvent> fmt::Debug for ServoEventLoopProxy<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ServoEventLoopProxy")
    }
}

impl<T: UserEvent> tauri_runtime::EventLoopProxy<T> for ServoEventLoopProxy<T> {
    fn send_event(&self, event: T) -> Result<()> {
        self.0.send_event(Message::UserEvent(event)).map_err(|_| Error::EventLoopClosed)
    }
}

fn monitor(m: winit::monitor::MonitorHandle) -> Monitor {
    let size = m.size();
    let position = m.position();
    Monitor {
        name: m.name(),
        size,
        position,
        work_area: tauri_runtime::dpi::PhysicalRect { size, position },
        scale_factor: m.scale_factor(),
    }
}

impl<T: UserEvent> RuntimeHandle<T> for ServoHandle<T> {
    type Runtime = ServoRuntime<T>;

    fn create_proxy(&self) -> ServoEventLoopProxy<T> {
        ServoEventLoopProxy(self.proxy.clone())
    }

    #[cfg(target_os = "macos")]
    fn set_activation_policy(&self, _activation_policy: tauri_runtime::ActivationPolicy) -> Result<()> {
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn set_dock_visibility(&self, _visible: bool) -> Result<()> {
        Ok(())
    }

    fn request_exit(&self, code: i32) -> Result<()> {
        self.send(Message::RequestExit(code))
    }

    fn create_window<F: Fn(RawWindow) + Send + 'static>(
        &self,
        pending: PendingWindow<T, ServoRuntime<T>>,
        after_window_creation: Option<F>,
    ) -> Result<DetachedWindow<T, ServoRuntime<T>>> {
        self.create_window_inner(pending, after_window_creation)
    }

    fn create_webview(
        &self,
        window_id: WindowId,
        pending: PendingWebview<T, ServoRuntime<T>>,
    ) -> Result<DetachedWebview<T, ServoRuntime<T>>> {
        self.create_webview_inner(window_id_u32(window_id), pending)
    }

    fn run_on_main_thread<F: FnOnce() + Send + 'static>(&self, f: F) -> Result<()> {
        self.run(move |_, _| f())
    }

    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, raw_window_handle::HandleError> {
        // The display of the platform: on Windows and Android there is only one
        #[cfg(windows)]
        return Ok(DisplayHandle::windows());
        #[cfg(target_os = "android")]
        return Ok(DisplayHandle::android());
        #[cfg(target_os = "macos")]
        return Ok(DisplayHandle::appkit());
        #[cfg(not(any(windows, target_os = "android", target_os = "macos")))]
        Err(raw_window_handle::HandleError::NotSupported)
    }

    fn primary_monitor(&self) -> Result<Option<Monitor>> {
        self.ask(|ctx, el| ctx.primary_monitor(el).map(monitor))
    }

    fn monitor_from_point(&self, x: f64, y: f64) -> Result<Option<Monitor>> {
        self.ask(move |ctx, el| ctx.monitor_from_point(el, x, y).map(monitor))
    }

    fn available_monitors(&self) -> Result<Vec<Monitor>> {
        self.ask(|ctx, el| ctx.monitors(el).into_iter().map(monitor).collect())
    }

    fn cursor_position(&self) -> Result<PhysicalPosition<f64>> {
        self.ask(|ctx, _| ctx.cursor_position())?.ok_or(Error::FailedToGetCursorPosition)
    }

    fn set_theme(&self, theme: Option<Theme>) {
        let _ = self.run(move |ctx, _| ctx.set_theme(theme));
    }

    #[cfg(target_os = "macos")]
    fn show(&self) -> Result<()> {
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn hide(&self) -> Result<()> {
        Ok(())
    }

    fn set_device_event_filter(&self, _filter: DeviceEventFilter) {}

    #[cfg(target_os = "android")]
    fn find_class<'a>(
        &self,
        env: &mut jni::JNIEnv<'a>,
        _activity: &jni::objects::JObject<'_>,
        name: impl Into<String>,
    ) -> std::result::Result<jni::objects::JClass<'a>, jni::errors::Error> {
        env.find_class(name.into().replace('.', "/"))
    }

    #[cfg(target_os = "android")]
    fn run_on_android_context<F>(&self, _f: F)
    where
        F: FnOnce(&mut jni::JNIEnv, &jni::objects::JObject, &jni::objects::JObject) + Send + 'static,
    {
        // Tauri's Android plugins live in its own Kotlin activity (WryActivity), which this
        // runtime doesn't use: they are not available.
        log::warn!("tauri-runtime-servo: Android plugins (run_on_android_context) are not supported");
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    fn fetch_data_store_identifiers<F: FnOnce(Vec<[u8; 16]>) + Send + 'static>(&self, cb: F) -> Result<()> {
        cb(Vec::new());
        Ok(())
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    fn remove_data_store<F: FnOnce(Result<()>) + Send + 'static>(&self, _uuid: [u8; 16], cb: F) -> Result<()> {
        cb(Ok(()));
        Ok(())
    }

    #[cfg(any(target_os = "macos", target_os = "ios", windows))]
    fn fetch_profile_identifiers<F: FnOnce(Vec<[u8; 16]>) + Send + 'static>(
        &self,
        _data_directories: Vec<std::path::PathBuf>,
        cb: F,
    ) -> Result<()> {
        cb(Vec::new());
        Ok(())
    }

    #[cfg(any(target_os = "macos", target_os = "ios", windows))]
    fn remove_profile<F: FnOnce(Result<()>) + Send + 'static>(
        &self,
        _data_directories: Vec<std::path::PathBuf>,
        _profile_identifier: [u8; 16],
        cb: F,
    ) -> Result<()> {
        cb(Ok(()));
        Ok(())
    }
}

impl<T: UserEvent> ServoRuntime<T> {
    fn init(args: RuntimeInitArgs, any_thread: bool) -> Result<Self> {
        // Servo's network stack (rustls) needs a crypto provider; another part of the program
        // may have installed one already
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let mut builder = EventLoop::<Message<T>>::with_user_event();
        #[cfg(windows)]
        {
            use winit::platform::windows::EventLoopBuilderExtWindows;
            builder.with_any_thread(any_thread);
            if let Some(hook) = args.msg_hook {
                builder.with_msg_hook(hook);
            }
        }
        #[cfg(target_os = "android")]
        {
            use winit::platform::android::EventLoopBuilderExtAndroid;
            let app = android_app().ok_or(Error::CreateWindow)?;
            builder.with_android_app(app);
        }
        #[cfg(not(any(windows, target_os = "android")))]
        let _ = (args, any_thread);
        let event_loop = builder.build().map_err(|e| {
            log::error!("tauri-runtime-servo: no event loop: {e}");
            Error::CreateWindow
        })?;
        let handle = ServoHandle { proxy: event_loop.create_proxy(), shared: Arc::default() };
        let context = Rc::new(Context::new(handle.clone()));
        MAIN.with(|m| m.set(true));
        CONTEXT.with(|c| *c.borrow_mut() = Some(context.clone() as Rc<dyn std::any::Any>));
        Ok(Self { event_loop, handle, context })
    }
}

#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::OnceLock<winit::platform::android::activity::AndroidApp> = std::sync::OnceLock::new();

/// Android: hand over the activity from `android_main` before building the Tauri app.
#[cfg(target_os = "android")]
pub fn set_android_app(app: winit::platform::android::activity::AndroidApp) {
    let _ = ANDROID_APP.set(app);
}

#[cfg(target_os = "android")]
fn android_app() -> Option<winit::platform::android::activity::AndroidApp> {
    ANDROID_APP.get().cloned()
}

impl<T: UserEvent> Runtime<T> for ServoRuntime<T> {
    type WindowDispatcher = ServoWindowDispatcher<T>;
    type WebviewDispatcher = ServoWebviewDispatcher<T>;
    type Handle = ServoHandle<T>;
    type EventLoopProxy = ServoEventLoopProxy<T>;

    fn new(args: RuntimeInitArgs) -> Result<Self> {
        Self::init(args, false)
    }

    #[cfg(any(
        windows,
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    fn new_any_thread(args: RuntimeInitArgs) -> Result<Self> {
        Self::init(args, true)
    }

    fn create_proxy(&self) -> ServoEventLoopProxy<T> {
        ServoEventLoopProxy(self.handle.proxy.clone())
    }

    fn handle(&self) -> ServoHandle<T> {
        self.handle.clone()
    }

    fn create_window<F: Fn(RawWindow) + Send + 'static>(
        &self,
        pending: PendingWindow<T, Self>,
        after_window_creation: Option<F>,
    ) -> Result<DetachedWindow<T, Self>> {
        self.handle.create_window_inner(pending, after_window_creation)
    }

    fn create_webview(&self, window_id: WindowId, pending: PendingWebview<T, Self>) -> Result<DetachedWebview<T, Self>> {
        self.handle.create_webview_inner(window_id_u32(window_id), pending)
    }

    // winit only knows monitors while its loop runs, or through a window
    fn primary_monitor(&self) -> Option<Monitor> {
        self.context.primary_monitor(self.context.event_loop()).map(monitor)
    }

    fn monitor_from_point(&self, x: f64, y: f64) -> Option<Monitor> {
        self.context.monitor_from_point(self.context.event_loop(), x, y).map(monitor)
    }

    fn available_monitors(&self) -> Vec<Monitor> {
        self.context.monitors(self.context.event_loop()).into_iter().map(monitor).collect()
    }

    fn cursor_position(&self) -> Result<PhysicalPosition<f64>> {
        self.context.cursor_position().ok_or(Error::FailedToGetCursorPosition)
    }

    fn set_theme(&self, theme: Option<Theme>) {
        self.context.set_theme(theme);
    }

    #[cfg(target_os = "macos")]
    fn set_activation_policy(&mut self, _activation_policy: tauri_runtime::ActivationPolicy) {}

    #[cfg(target_os = "macos")]
    fn set_activate_ignoring_other_apps(&mut self, _ignore: bool) {}

    #[cfg(target_os = "macos")]
    fn set_dock_visibility(&mut self, _visible: bool) {}

    #[cfg(target_os = "macos")]
    fn show(&self) {}

    #[cfg(target_os = "macos")]
    fn hide(&self) {}

    fn set_device_event_filter(&mut self, _filter: DeviceEventFilter) {}

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn run_iteration<F: FnMut(RunEvent<T>) + 'static>(&mut self, callback: F) {
        use winit::platform::pump_events::EventLoopExtPumpEvents;
        self.context.set_callback(Box::new(callback));
        let mut app = context::App::new(self.context.clone());
        let _ = self.event_loop.pump_app_events(Some(std::time::Duration::ZERO), &mut app);
    }

    fn run_return<F: FnMut(RunEvent<T>) + 'static>(self, callback: F) -> i32 {
        self.context.set_callback(Box::new(callback));
        let mut app = context::App::new(self.context.clone());
        if let Err(e) = self.event_loop.run_app(&mut app) {
            log::error!("tauri-runtime-servo: event loop failed: {e}");
            return 1;
        }
        let code = self.context.exit_code();
        app.shut_down();
        code
    }

    fn run<F: FnMut(RunEvent<T>) + 'static>(self, callback: F) {
        let code = self.run_return(callback);
        std::process::exit(code);
    }
}

// So the handle can be used where raw-window-handle wants a display
impl<T: UserEvent> HasDisplayHandle for ServoHandle<T> {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, raw_window_handle::HandleError> {
        RuntimeHandle::display_handle(self)
    }
}
