//! The event loop's side: winit windows, Servo and its webviews, and Tauri's events.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use euclid::Scale;
use servo::{
    CompositionEvent, CompositionState, ConsoleLogLevel, Cursor, EmbedderControl, EmbedderControlId, EventLoopWaker,
    ImeEvent, InputEvent, LoadStatus, NavigationRequest, PermissionRequest, RenderingContext, Servo, ServoBuilder,
    UserContentManager, UserScript, WebResourceLoad, WebView, WebViewBuilder, WebViewDelegate,
    WindowRenderingContext,
};
use tauri_runtime::dpi::{PhysicalPosition, PhysicalSize};
use tauri_runtime::webview::{DetachedWebview, PageLoadEvent, PendingWebview, WebviewIpcHandler};
use tauri_runtime::window::{DragDropEvent, PendingWindow, WebviewEvent, WindowEvent};
use tauri_runtime::{ExitRequestedEventAction, RunEvent, UserEvent};
use tauri_utils::Theme;
use url::Url;
use winit::application::ApplicationHandler;
use winit::event::{Ime, StartCause, WindowEvent as WinitEvent};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::monitor::MonitorHandle;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

use crate::protocols::{self, Protocols, WebviewEntry};
use crate::window_builder::winit_theme;
use crate::{
    input, popup, AfterWindowCreation, Listeners, Message, ServoHandle, ServoRuntime, ServoWebviewDispatcher, WindowListener,
};

const INIT_JS: &str = include_str!("init.js");
/// What init.js puts before an IPC message it sends through the console.
const IPC_CONSOLE_MARK: &str = "\u{0}tauri-servo-ipc:";

type Callback<T> = Box<dyn FnMut(RunEvent<T>)>;
type NavigationHandler = dyn Fn(&Url) -> bool + Send;

pub(crate) struct Context<T: UserEvent> {
    pub handle: ServoHandle<T>,
    servo: RefCell<Option<Rc<Servo>>>,
    windows: RefCell<HashMap<u32, Rc<WindowState<T>>>>,
    by_winit: RefCell<HashMap<winit::window::WindowId, u32>>,
    callback: RefCell<Option<Callback<T>>>,
    /// Events raised while the callback was running (it isn't re-entered).
    queued: RefCell<VecDeque<RunEvent<T>>>,
    /// The event loop, while one of its callbacks runs.
    event_loop: Cell<*const ActiveEventLoop>,
    /// Messages that need windows, before the first `resumed`.
    backlog: RefCell<Vec<Message<T>>>,
    resumed: Cell<bool>,
    exit_code: Cell<i32>,
    theme: Cell<Option<Theme>>,
    data_dir: RefCell<Option<PathBuf>>,
}

pub(crate) struct WindowState<T: UserEvent> {
    pub id: u32,
    pub label: String,
    pub window: Window,
    pub rendering: Rc<WindowRenderingContext>,
    pub webview: RefCell<Option<WebviewState<T>>>,
    pub listeners: Listeners<WindowListener>,
    pub cursor: Cell<Option<PhysicalPosition<f64>>>,
    pub modifiers: Cell<ModifiersState>,
    pub focused: Cell<bool>,
    pub enabled: Cell<bool>,
    pub always_on_top: Cell<bool>,
    composing: Cell<bool>,
    paints: Cell<u64>,
    hovered: RefCell<Vec<PathBuf>>,
    dropped: RefCell<Vec<PathBuf>>,
}

pub(crate) struct WebviewState<T: UserEvent> {
    pub id: u32,
    pub label: String,
    pub view: WebView,
    pub delegate: Rc<Delegate<T>>,
}

impl<T: UserEvent> WindowState<T> {
    pub fn view(&self) -> Option<WebView> {
        self.webview.borrow().as_ref().map(|w| w.view.clone())
    }
}

struct EnterGuard<'a> {
    cell: &'a Cell<*const ActiveEventLoop>,
    prev: *const ActiveEventLoop,
}

impl Drop for EnterGuard<'_> {
    fn drop(&mut self) {
        self.cell.set(self.prev);
    }
}

/// Servo wakes the event loop through its proxy.
struct Waker<T: UserEvent>(Arc<Mutex<EventLoopProxy<Message<T>>>>);

impl<T: UserEvent> EventLoopWaker for Waker<T> {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Waker(self.0.clone()))
    }

    fn wake(&self) {
        if let Ok(p) = self.0.lock() {
            let _ = p.send_event(Message::Wake);
        }
    }
}

fn servo_theme(theme: Theme) -> servo::Theme {
    match theme {
        Theme::Dark => servo::Theme::Dark,
        _ => servo::Theme::Light,
    }
}

/// Servo's preferences: its "experimental" web features on (as servoshell's
/// `--enable-experimental-web-platform-features`). Web apps such as discord.com need
/// IndexedDB; input methods need composition events. (Service workers stay off: Servo's
/// Cache API behind them is a stub; `init.js` gives pages an empty one instead.)
fn preferences() -> servo::Preferences {
    servo::Preferences {
        dom_adoptedstylesheet_enabled: true,
        dom_composition_event_enabled: true,
        dom_exec_command_enabled: true,
        dom_fontface_enabled: true,
        dom_indexeddb_enabled: true,
        dom_intersection_observer_enabled: true,
        dom_offscreen_canvas_enabled: true,
        dom_permissions_enabled: true,
        dom_storage_manager_api_enabled: true,
        dom_web_animations_enabled: true,
        dom_webgl2_enabled: true,
        ..Default::default()
    }
}

/// A memory report in a few lines: the process totals (resident, vsize, …) and the 30
/// biggest explicit allocations, added up per path three levels deep.
fn summarize_memory(report: &servo::profile_traits::mem::MemoryReportResult) -> String {
    use servo::profile_traits::mem::ReportKind;
    const MB: f64 = 1024.0 * 1024.0;
    let mut out = String::from("servo memory report");
    for process in &report.results {
        let mut totals = Vec::new();
        let mut explicit: HashMap<String, usize> = HashMap::new();
        let mut explicit_sum = 0;
        for r in &process.reports {
            if matches!(r.kind, ReportKind::NonExplicitSize) {
                totals.push((r.path.join("/"), r.size));
            } else {
                explicit_sum += r.size;
                let key = r.path.iter().take(3).map(String::as_str).collect::<Vec<_>>().join("/");
                *explicit.entry(key).or_default() += r.size;
            }
        }
        out += &format!("\n  pid {}: explicit {:.1} MB", process.pid, explicit_sum as f64 / MB);
        totals.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, size) in totals {
            out += &format!("\n    {:>8.1} MB  {path}", size as f64 / MB);
        }
        let mut explicit: Vec<_> = explicit.into_iter().collect();
        explicit.sort_by_key(|e| std::cmp::Reverse(e.1));
        for (path, size) in explicit.into_iter().take(30) {
            out += &format!("\n    {:>8.1} MB  explicit/{path}", size as f64 / MB);
        }
    }
    out
}

pub(crate) fn monitor_at(monitors: Vec<MonitorHandle>, x: f64, y: f64) -> Option<MonitorHandle> {
    monitors.into_iter().find(|m| {
        let (p, s) = (m.position(), m.size());
        x >= p.x as f64 && y >= p.y as f64 && x < p.x as f64 + s.width as f64 && y < p.y as f64 + s.height as f64
    })
}

impl<T: UserEvent> Context<T> {
    pub fn new(handle: ServoHandle<T>) -> Self {
        Self {
            handle,
            servo: RefCell::default(),
            windows: RefCell::default(),
            by_winit: RefCell::default(),
            callback: RefCell::default(),
            queued: RefCell::default(),
            event_loop: Cell::new(std::ptr::null()),
            backlog: RefCell::default(),
            resumed: Cell::new(false),
            exit_code: Cell::new(0),
            theme: Cell::new(None),
            data_dir: RefCell::default(),
        }
    }

    pub fn event_loop(&self) -> Option<&ActiveEventLoop> {
        let p = self.event_loop.get();
        // SAFETY: set only while one of the event loop's callbacks runs (EnterGuard)
        (!p.is_null()).then(|| unsafe { &*p })
    }

    fn enter(&self, el: &ActiveEventLoop) -> EnterGuard<'_> {
        EnterGuard { cell: &self.event_loop, prev: self.event_loop.replace(el as *const _) }
    }

    pub fn set_callback(&self, callback: Callback<T>) {
        *self.callback.borrow_mut() = Some(callback);
    }

    pub fn exit_code(&self) -> i32 {
        self.exit_code.get()
    }

    pub fn window(&self, id: u32) -> Option<Rc<WindowState<T>>> {
        self.windows.borrow().get(&id).cloned()
    }

    fn any_window(&self) -> Option<Rc<WindowState<T>>> {
        self.windows.borrow().values().next().cloned()
    }

    pub fn emit(&self, event: RunEvent<T>) {
        let taken = self.callback.borrow_mut().take();
        let Some(mut callback) = taken else {
            self.queued.borrow_mut().push_back(event);
            return;
        };
        callback(event);
        loop {
            let next = self.queued.borrow_mut().pop_front();
            let Some(event) = next else { break };
            callback(event);
        }
        *self.callback.borrow_mut() = Some(callback);
    }

    fn window_event(&self, win: &WindowState<T>, event: WindowEvent) {
        if let Ok(listeners) = win.listeners.lock() {
            for l in listeners.values() {
                l(&event);
            }
        }
        self.emit(RunEvent::WindowEvent { label: win.label.clone(), event });
    }

    fn webview_event(&self, win: &WindowState<T>, event: WebviewEvent) {
        let Some((id, label)) = win.webview.borrow().as_ref().map(|w| (w.id, w.label.clone())) else { return };
        if let Ok(listeners) = self.handle.shared.webview_listeners(id).lock() {
            for l in listeners.values() {
                l(&event);
            }
        }
        self.emit(RunEvent::WebviewEvent { label, event });
    }

    // ---- monitors, cursor, theme ----

    pub fn primary_monitor(&self, el: Option<&ActiveEventLoop>) -> Option<MonitorHandle> {
        match el {
            Some(el) => el.primary_monitor(),
            None => self.any_window()?.window.primary_monitor(),
        }
    }

    pub fn monitors(&self, el: Option<&ActiveEventLoop>) -> Vec<MonitorHandle> {
        match el {
            Some(el) => el.available_monitors().collect(),
            None => self.any_window().map(|w| w.window.available_monitors().collect()).unwrap_or_default(),
        }
    }

    pub fn monitor_from_point(&self, el: Option<&ActiveEventLoop>, x: f64, y: f64) -> Option<MonitorHandle> {
        monitor_at(self.monitors(el), x, y)
    }

    /// On the screen: of the window the pointer is in.
    pub fn cursor_position(&self) -> Option<PhysicalPosition<f64>> {
        self.windows.borrow().values().find_map(|w| {
            let c = w.cursor.get()?;
            let origin = w.window.inner_position().ok()?;
            Some(PhysicalPosition::new(origin.x as f64 + c.x, origin.y as f64 + c.y))
        })
    }

    pub fn set_theme(&self, theme: Option<Theme>) {
        self.theme.set(theme);
        for w in self.windows.borrow().values() {
            w.window.set_theme(theme.map(winit_theme));
            if let (Some(view), Some(t)) = (w.view(), theme) {
                view.notify_theme_change(servo_theme(t));
            }
        }
    }

    // ---- servo ----

    fn servo(&self, schemes: impl IntoIterator<Item = String>) -> Rc<Servo> {
        if let Some(s) = self.servo.borrow().clone() {
            return s;
        }
        let registry = protocols::registry(schemes, self.handle.shared.clone(), self.handle.proxy.clone());
        let opts = servo::Opts { config_dir: self.data_dir.borrow().clone(), ..Default::default() };
        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(preferences())
            .protocol_registry(registry)
            .event_loop_waker(Box::new(Waker(Arc::new(Mutex::new(self.handle.proxy.clone())))))
            .build();
        let servo = Rc::new(servo);
        *self.servo.borrow_mut() = Some(servo.clone());
        self.schedule_memory_reports();
        servo
    }

    /// Servo's own account of its memory in the log: two minutes after it starts (once the
    /// pages have loaded), then every half hour.
    fn schedule_memory_reports(&self) {
        let handle = self.handle.clone();
        let spawned = std::thread::Builder::new().name("servo-memory-report".into()).spawn(move || {
            let mut wait = std::time::Duration::from_secs(120);
            loop {
                std::thread::sleep(wait);
                wait = std::time::Duration::from_secs(30 * 60);
                if handle.run(|ctx, _| ctx.memory_report()).is_err() {
                    break;
                }
            }
        });
        if let Err(e) = spawned {
            log::warn!("servo: no memory reports: {e}");
        }
    }

    fn memory_report(&self) {
        let Some(servo) = self.servo.borrow().clone() else { return };
        let callback = servo_base::generic_channel::GenericCallback::new(
            |result: Result<servo::profile_traits::mem::MemoryReportResult, _>| match result {
                Ok(report) => log::info!("{}", summarize_memory(&report)),
                Err(e) => log::warn!("servo: memory report failed: {e:?}"),
            },
        );
        match callback {
            Ok(callback) => servo.create_memory_report(callback),
            Err(e) => log::warn!("servo: memory report failed: {e:?}"),
        }
    }

    fn spin(&self) {
        let servo = self.servo.borrow().clone();
        if let Some(servo) = servo {
            servo.spin_event_loop();
        }
    }

    // ---- messages ----

    fn handle_message(&self, el: &ActiveEventLoop, message: Message<T>) {
        match message {
            Message::UserEvent(e) => self.emit(RunEvent::UserEvent(e)),
            Message::RequestExit(code) => self.request_exit(el, Some(code)),
            Message::Wake => self.spin(),
            m if !self.resumed.get() => self.backlog.borrow_mut().push(m),
            Message::Task(f) => f(self, Some(el)),
            Message::CreateWindow(id, pending, after) => self.create_window(el, id, *pending, after),
            Message::CreateWebview(window_id, webview_id, pending) => self.create_webview(window_id, webview_id, *pending),
            Message::Ipc(webview_id, body) => self.ipc(webview_id, body),
        }
    }

    fn request_exit(&self, el: &ActiveEventLoop, code: Option<i32>) {
        let (tx, rx) = channel();
        self.emit(RunEvent::ExitRequested { code, tx });
        if !matches!(rx.try_recv(), Ok(ExitRequestedEventAction::Prevent)) {
            self.exit_code.set(code.unwrap_or(0));
            el.exit();
        }
    }

    fn create_window(
        &self,
        el: &ActiveEventLoop,
        id: u32,
        pending: PendingWindow<T, ServoRuntime<T>>,
        after: Option<AfterWindowCreation>,
    ) {
        let builder = &pending.window_builder;
        let window = match el.create_window(builder.attributes()) {
            Ok(w) => w,
            Err(e) => {
                log::error!("tauri-runtime-servo: window {} not created: {e}", pending.label);
                return;
            }
        };
        if builder.center {
            if let Some(m) = window.current_monitor() {
                let (ms, ws, mp) = (m.size(), window.outer_size(), m.position());
                window.set_outer_position(PhysicalPosition::new(
                    mp.x + (ms.width as i32 - ws.width as i32) / 2,
                    mp.y + (ms.height as i32 - ws.height as i32) / 2,
                ));
            }
        }
        let rendering = match (el.display_handle(), window.window_handle()) {
            (Ok(d), Ok(w)) => WindowRenderingContext::new(d, w, window.inner_size()),
            _ => {
                log::error!("tauri-runtime-servo: window {} has no handle", pending.label);
                return;
            }
        };
        let rendering = match rendering {
            Ok(r) => Rc::new(r),
            Err(e) => {
                log::error!("tauri-runtime-servo: no OpenGL context for window {}: {e:?}", pending.label);
                return;
            }
        };
        let _ = rendering.make_current();
        if let Some(f) = after {
            #[cfg(windows)]
            if let Ok(h) = window.window_handle() {
                if let raw_window_handle::RawWindowHandle::Win32(h) = h.as_raw() {
                    f(tauri_runtime::window::RawWindow { hwnd: h.hwnd.get(), _marker: &std::marker::PhantomData });
                }
            }
            #[cfg(not(any(
                windows,
                target_os = "linux",
                target_os = "dragonfly",
                target_os = "freebsd",
                target_os = "netbsd",
                target_os = "openbsd"
            )))]
            f(tauri_runtime::window::RawWindow { _marker: &std::marker::PhantomData });
            // Linux: Tauri wants a GTK window here, which winit doesn't have
            #[cfg(any(
                target_os = "linux",
                target_os = "dragonfly",
                target_os = "freebsd",
                target_os = "netbsd",
                target_os = "openbsd"
            ))]
            let _ = f;
        }
        let state = Rc::new(WindowState {
            id,
            label: pending.label.clone(),
            listeners: self.handle.shared.window_listeners(id),
            rendering,
            webview: RefCell::new(None),
            cursor: Cell::new(None),
            modifiers: Cell::new(ModifiersState::empty()),
            focused: Cell::new(builder.focused),
            enabled: Cell::new(true),
            always_on_top: Cell::new(builder.always_on_top),
            composing: Cell::new(false),
            paints: Cell::new(0),
            hovered: RefCell::default(),
            dropped: RefCell::default(),
            window,
        });
        if let Some(theme) = self.theme.get() {
            state.window.set_theme(Some(winit_theme(theme)));
        }
        log::info!("servo: window {} created, {:?}", state.label, state.window.inner_size());
        self.by_winit.borrow_mut().insert(state.window.id(), id);
        self.windows.borrow_mut().insert(id, state);
    }

    fn create_webview(&self, window_id: u32, webview_id: u32, pending: PendingWebview<T, ServoRuntime<T>>) {
        let Some(win) = self.window(window_id) else {
            log::error!("tauri-runtime-servo: no window for webview {}", pending.label);
            return;
        };
        if win.webview.borrow().is_some() {
            log::error!("tauri-runtime-servo: one webview per window; {} refused", pending.label);
            return;
        }
        let url = match Url::parse(&pending.url) {
            Ok(u) => u,
            Err(e) => {
                log::error!("tauri-runtime-servo: webview {}: bad address {}: {e}", pending.label, pending.url);
                return;
            }
        };
        if self.data_dir.borrow().is_none() {
            *self.data_dir.borrow_mut() = pending.webview_attributes.data_directory.clone();
        }
        let servo = self.servo(pending.uri_scheme_protocols.keys().cloned());
        let manager = Rc::new(UserContentManager::new(&servo));
        manager.add_script(Rc::new(UserScript::new(INIT_JS.to_string(), None)));
        for s in &pending.webview_attributes.initialization_scripts {
            manager.add_script(Rc::new(UserScript::new(s.script.clone(), None)));
        }
        let protocols: Arc<Protocols> = Arc::new(pending.uri_scheme_protocols);
        let delegate = Rc::new(Delegate {
            window: Rc::downgrade(&win),
            label: pending.label.clone(),
            protocols: protocols.clone(),
            navigation: pending.navigation_handler,
            page_load: pending.on_page_load_handler,
            title: pending.document_title_changed_handler,
            ipc: pending.ipc_handler,
            ime: Cell::new(None),
            proxy: self.handle.proxy.clone(),
            webview_id,
            frames: Cell::new(0),
        });
        log::info!("servo: webview {} in window {} loads {url}, size {:?}", pending.label, win.label, win.window.inner_size());
        let view = WebViewBuilder::new(&servo, win.rendering.clone())
            .url(url)
            .hidpi_scale_factor(Scale::new(win.window.scale_factor() as f32))
            .user_content_manager(manager)
            .delegate(delegate.clone())
            .build();
        self.handle.shared.webviews.lock().unwrap().insert(
            view.id(),
            WebviewEntry { label: pending.label.clone(), webview_id, protocols },
        );
        if pending.webview_attributes.focus {
            view.set_focused(true);
        }
        if let Some(t) = self.theme.get().or_else(|| win.window.theme().map(|t| match t {
            winit::window::Theme::Dark => Theme::Dark,
            winit::window::Theme::Light => Theme::Light,
        })) {
            view.notify_theme_change(servo_theme(t));
        }
        *win.webview.borrow_mut() = Some(WebviewState { id: webview_id, label: pending.label, view, delegate });
    }

    /// A message from the page's `window.ipc.postMessage`.
    fn ipc(&self, webview_id: u32, body: String) {
        let win = self
            .windows
            .borrow()
            .values()
            .find(|w| w.webview.borrow().as_ref().is_some_and(|v| v.id == webview_id))
            .cloned();
        let Some(win) = win else { return };
        let Some((label, delegate, url)) =
            win.webview.borrow().as_ref().map(|w| (w.label.clone(), w.delegate.clone(), w.view.url()))
        else {
            return;
        };
        let Some(handler) = &delegate.ipc else {
            log::warn!("servo: [{label}] IPC message but no handler");
            return;
        };
        log::info!("servo: [{label}] IPC message, {} bytes", body.len());
        let uri = url.map(|u| u.to_string()).unwrap_or_default();
        let Ok(request) = http::Request::builder().uri(uri).body(body) else { return };
        handler(
            DetachedWebview { label, dispatcher: ServoWebviewDispatcher::new(win.id, webview_id, self.handle.clone()) },
            request,
        );
    }

    // ---- closing ----

    pub fn close_requested(&self, id: u32) {
        let Some(win) = self.window(id) else { return };
        let (tx, rx) = channel();
        if let Ok(listeners) = win.listeners.lock() {
            for l in listeners.values() {
                l(&WindowEvent::CloseRequested { signal_tx: tx.clone() });
            }
        }
        self.emit(RunEvent::WindowEvent { label: win.label.clone(), event: WindowEvent::CloseRequested { signal_tx: tx } });
        if !matches!(rx.try_recv(), Ok(true)) {
            self.destroy(id);
        }
    }

    pub fn destroy(&self, id: u32) {
        let Some(win) = self.windows.borrow_mut().remove(&id) else { return };
        self.by_winit.borrow_mut().remove(&win.window.id());
        let webview = win.webview.borrow_mut().take();
        if let Some(w) = &webview {
            self.handle.shared.webviews.lock().unwrap().remove(&w.view.id());
        }
        win.window.set_visible(false);
        self.window_event(&win, WindowEvent::Destroyed);
        self.handle.shared.forget(id, webview.as_ref().map(|w| w.id));
        drop(webview);
        drop(win);
        if self.windows.borrow().is_empty() {
            if let Some(el) = self.event_loop() {
                self.request_exit(el, None);
            }
        }
    }

    /// Only the webview of a window goes.
    pub fn close_webview(&self, window_id: u32) {
        let Some(win) = self.window(window_id) else { return };
        let webview = win.webview.borrow_mut().take();
        if let Some(w) = webview {
            self.handle.shared.webviews.lock().unwrap().remove(&w.view.id());
        }
    }

    // ---- the event loop's own events ----

    fn resume(&self, el: &ActiveEventLoop) {
        if !self.resumed.replace(true) {
            let backlog = std::mem::take(&mut *self.backlog.borrow_mut());
            for m in backlog {
                self.handle_message(el, m);
            }
            return;
        }
        // Android: the surface is back
        for w in self.windows.borrow().values() {
            if let Ok(h) = w.window.window_handle() {
                if let Err(e) = w.rendering.set_window(h, w.window.inner_size()) {
                    log::error!("tauri-runtime-servo: window {} has no surface again: {e:?}", w.label);
                }
            }
            w.window.request_redraw();
        }
    }

    fn suspend(&self) {
        // Android: the surface goes away while the app is in the background
        #[cfg(target_os = "android")]
        for w in self.windows.borrow().values() {
            let _ = w.rendering.take_window();
        }
    }

    fn on_window_event(&self, wid: winit::window::WindowId, event: WinitEvent) {
        let Some(id) = self.by_winit.borrow().get(&wid).copied() else { return };
        let Some(win) = self.window(id) else { return };
        let view = win.view();
        let send = |e: InputEvent| {
            if let Some(v) = &view {
                v.notify_input_event(e);
            }
        };
        let at = || win.cursor.get().unwrap_or_default();
        match event {
            WinitEvent::Resized(size) => {
                if let Some(v) = &view {
                    v.resize(size);
                }
                win.window.request_redraw();
                self.window_event(&win, WindowEvent::Resized(size));
            }
            WinitEvent::Moved(p) => self.window_event(&win, WindowEvent::Moved(p)),
            WinitEvent::CloseRequested => self.close_requested(id),
            WinitEvent::Focused(f) => {
                win.focused.set(f);
                if let Some(v) = &view {
                    v.set_focused(f);
                }
                self.window_event(&win, WindowEvent::Focused(f));
            }
            WinitEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(v) = &view {
                    v.set_hidpi_scale_factor(Scale::new(scale_factor as f32));
                }
                self.window_event(
                    &win,
                    WindowEvent::ScaleFactorChanged { scale_factor, new_inner_size: win.window.inner_size() },
                );
            }
            WinitEvent::ThemeChanged(t) => {
                let theme = match t {
                    winit::window::Theme::Dark => Theme::Dark,
                    winit::window::Theme::Light => Theme::Light,
                };
                if let Some(v) = &view {
                    v.notify_theme_change(servo_theme(theme));
                }
                self.window_event(&win, WindowEvent::ThemeChanged(theme));
            }
            WinitEvent::HoveredFile(p) => win.hovered.borrow_mut().push(p),
            WinitEvent::DroppedFile(p) => win.dropped.borrow_mut().push(p),
            WinitEvent::HoveredFileCancelled => {
                self.window_event(&win, WindowEvent::DragDrop(DragDropEvent::Leave));
                self.webview_event(&win, WebviewEvent::DragDrop(DragDropEvent::Leave));
            }
            WinitEvent::CursorMoved { position, .. } => {
                win.cursor.set(Some(position));
                send(input::mouse_move(position));
            }
            WinitEvent::CursorLeft { .. } => {
                win.cursor.set(None);
                send(InputEvent::MouseLeftViewport(Default::default()));
            }
            WinitEvent::MouseInput { state, button, .. } => send(input::mouse_button(state, button, at())),
            WinitEvent::MouseWheel { delta, .. } => send(input::wheel(delta, at(), win.modifiers.get())),
            WinitEvent::KeyboardInput { event, is_synthetic, .. } => {
                if !is_synthetic {
                    send(input::keyboard(&event, win.modifiers.get()));
                }
            }
            WinitEvent::ModifiersChanged(m) => win.modifiers.set(m.state()),
            WinitEvent::Ime(Ime::Preedit(text, _)) => {
                if !win.composing.replace(!text.is_empty()) && !text.is_empty() {
                    send(InputEvent::Ime(ImeEvent::Composition(CompositionEvent {
                        state: CompositionState::Start,
                        data: String::new(),
                    })));
                }
                if !text.is_empty() {
                    send(InputEvent::Ime(ImeEvent::Composition(CompositionEvent { state: CompositionState::Update, data: text })));
                }
            }
            WinitEvent::Ime(Ime::Commit(text)) => {
                win.composing.set(false);
                send(InputEvent::Ime(ImeEvent::Commit(text)));
            }
            WinitEvent::Touch(t) => send(input::touch(&t)),
            WinitEvent::RedrawRequested => {
                if let Some(v) = &view {
                    if let Err(e) = win.rendering.make_current() {
                        log::warn!("servo: window {}: make_current failed: {e:?}", win.label);
                    }
                    v.paint();
                    win.rendering.present();
                    let n = win.paints.get() + 1;
                    win.paints.set(n);
                    if n <= 3 || n % 500 == 0 {
                        log::info!("servo: window {} painted ({n})", win.label);
                    }
                }
            }
            _ => {}
        }
    }

    /// Files dragged over or dropped on windows (winit gives them one at a time).
    fn flush_drags(&self) {
        let windows: Vec<_> = self.windows.borrow().values().cloned().collect();
        for w in windows {
            let position = w.cursor.get().unwrap_or_default();
            let hovered = std::mem::take(&mut *w.hovered.borrow_mut());
            if !hovered.is_empty() {
                let e = DragDropEvent::Enter { paths: hovered, position };
                self.window_event(&w, WindowEvent::DragDrop(e.clone()));
                self.webview_event(&w, WebviewEvent::DragDrop(e));
            }
            let dropped = std::mem::take(&mut *w.dropped.borrow_mut());
            if !dropped.is_empty() {
                let e = DragDropEvent::Drop { paths: dropped, position };
                self.window_event(&w, WindowEvent::DragDrop(e.clone()));
                self.webview_event(&w, WebviewEvent::DragDrop(e));
            }
        }
    }
}

/// What Servo tells about one webview.
pub(crate) struct Delegate<T: UserEvent> {
    window: Weak<WindowState<T>>,
    label: String,
    protocols: Arc<Protocols>,
    navigation: Option<Box<NavigationHandler>>,
    page_load: Option<Box<dyn Fn(Url, PageLoadEvent) + Send>>,
    title: Option<Box<dyn Fn(String) + Send>>,
    ipc: Option<WebviewIpcHandler<T, ServoRuntime<T>>>,
    /// The input method control Servo showed last (the text field with focus).
    ime: Cell<Option<EmbedderControlId>>,
    proxy: EventLoopProxy<Message<T>>,
    webview_id: u32,
    frames: Cell<u64>,
}

impl<T: UserEvent> WebViewDelegate for Delegate<T> {
    fn notify_new_frame_ready(&self, _: WebView) {
        let n = self.frames.get() + 1;
        self.frames.set(n);
        if n <= 3 {
            log::info!("servo: [{}] new frame ({n})", self.label);
        }
        if let Some(w) = self.window.upgrade() {
            w.window.request_redraw();
        }
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        if let Some(f) = &self.title {
            f(title.unwrap_or_default());
        }
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        log::info!("servo: [{}] load {status:?} {:?}", self.label, webview.url().map(|u| u.to_string()));
        let (Some(f), Some(url)) = (&self.page_load, webview.url()) else { return };
        match status {
            LoadStatus::Started => f(url, PageLoadEvent::Started),
            LoadStatus::Complete => f(url, PageLoadEvent::Finished),
            _ => {}
        }
    }

    fn notify_cursor_changed(&self, _: WebView, cursor: Cursor) {
        let Some(w) = self.window.upgrade() else { return };
        match input::cursor(cursor) {
            Some(icon) => {
                w.window.set_cursor_visible(true);
                w.window.set_cursor(icon);
            }
            None => w.window.set_cursor_visible(false),
        }
    }

    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        match &self.navigation {
            Some(allowed) if !allowed(&request.url) => {
                log::info!("servo: [{}] navigation to {} refused", self.label, request.url);
                request.deny()
            }
            _ => {
                log::info!("servo: [{}] navigation to {}", self.label, request.url);
                request.allow()
            }
        }
    }

    fn notify_url_changed(&self, _: WebView, url: Url) {
        log::info!("servo: [{}] url {url}", self.label);
    }

    fn request_permission(&self, _: WebView, request: PermissionRequest) {
        request.deny();
    }

    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        // a load given back (not ours) goes to the network when dropped
        let _ = protocols::intercept(load, &self.label, &self.protocols, &self.proxy);
    }

    fn show_embedder_control(&self, _: WebView, control: EmbedderControl) {
        let Some(w) = self.window.upgrade() else { return };
        match control {
            EmbedderControl::InputMethod(im) => {
                self.ime.set(Some(im.id()));
                let r = im.position();
                w.window.set_ime_allowed(true);
                w.window.set_ime_cursor_area(
                    PhysicalPosition::new(r.min.x, r.min.y),
                    PhysicalSize::new(r.width().max(1) as u32, r.height().max(1) as u32),
                );
            }
            EmbedderControl::SelectElement(select) => {
                popup::select(&w.window, select);
                // The picker opened on the button press, and the menu took its release: without
                // one, Servo would go on as if the button were held (a drag selecting text).
                if let Some(v) = w.view() {
                    let at = w.cursor.get().unwrap_or_default();
                    v.notify_input_event(input::mouse_button(
                        winit::event::ElementState::Released,
                        winit::event::MouseButton::Left,
                        at,
                    ));
                }
            }
            // other controls (dialogs, context menus) answer for themselves when dropped
            _ => {}
        }
    }

    fn hide_embedder_control(&self, _: WebView, id: EmbedderControlId) {
        if self.ime.get() == Some(id) {
            self.ime.set(None);
            if let Some(w) = self.window.upgrade() {
                w.window.set_ime_allowed(false);
            }
        }
    }

    fn show_console_message(&self, _: WebView, level: ConsoleLogLevel, message: String) {
        // window.ipc.postMessage when fetch was blocked (init.js)
        if let Some(body) = message.strip_prefix(IPC_CONSOLE_MARK) {
            let _ = self.proxy.send_event(Message::Ipc(self.webview_id, body.to_string()));
            return;
        }
        match level {
            ConsoleLogLevel::Error => log::error!("[{}] {message}", self.label),
            ConsoleLogLevel::Warn => log::warn!("[{}] {message}", self.label),
            _ => log::info!("[{}] {message}", self.label),
        }
    }

    fn notify_crashed(&self, _: WebView, reason: String, _backtrace: Option<String>) {
        log::error!("tauri-runtime-servo: webview {} crashed: {reason}", self.label);
    }
}

/// winit's application, driving the context.
pub(crate) struct App<T: UserEvent> {
    ctx: Rc<Context<T>>,
}

impl<T: UserEvent> App<T> {
    pub fn new(ctx: Rc<Context<T>>) -> Self {
        Self { ctx }
    }

    /// Webviews before Servo, Servo before the windows' GL contexts.
    pub fn shut_down(self) {
        for w in self.ctx.windows.borrow().values() {
            w.webview.borrow_mut().take();
        }
        self.ctx.servo.borrow_mut().take();
        self.ctx.windows.borrow_mut().clear();
    }
}

impl<T: UserEvent> ApplicationHandler<Message<T>> for App<T> {
    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        let _g = self.ctx.enter(el);
        if let StartCause::Init = cause {
            self.ctx.emit(RunEvent::Ready);
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        let _g = self.ctx.enter(el);
        self.ctx.resume(el);
        self.ctx.emit(RunEvent::Resumed);
    }

    fn suspended(&mut self, el: &ActiveEventLoop) {
        let _g = self.ctx.enter(el);
        self.ctx.suspend();
    }

    fn user_event(&mut self, el: &ActiveEventLoop, message: Message<T>) {
        let _g = self.ctx.enter(el);
        self.ctx.handle_message(el, message);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: winit::window::WindowId, event: WinitEvent) {
        let _g = self.ctx.enter(el);
        self.ctx.on_window_event(id, event);
        self.ctx.spin();
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let _g = self.ctx.enter(el);
        self.ctx.flush_drags();
        self.ctx.emit(RunEvent::MainEventsCleared);
    }

    fn exiting(&mut self, el: &ActiveEventLoop) {
        let _g = self.ctx.enter(el);
        self.ctx.emit(RunEvent::Exit);
    }
}
