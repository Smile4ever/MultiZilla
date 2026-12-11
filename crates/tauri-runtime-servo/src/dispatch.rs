//! The window and webview dispatchers Tauri holds: `Send`, they run their work on the main
//! thread through the handle.

use std::fmt;

use raw_window_handle::{HasWindowHandle, RawWindowHandle, WindowHandle};
use tauri_runtime::dpi::{PhysicalPosition, PhysicalSize, Position, Rect, Size};
use tauri_runtime::monitor::Monitor;
use tauri_runtime::webview::{DetachedWebview, PendingWebview};
use tauri_runtime::window::{
    CursorIcon, DetachedWindow, PendingWindow, RawWindow, WebviewEvent, WindowEvent, WindowSizeConstraints,
};
use tauri_runtime::{
    Cookie, Error, Icon, ProgressBarState, ResizeDirection, Result, UserAttentionType, UserEvent, WebviewDispatch,
    WebviewEventId, WindowDispatch, WindowEventId,
};
use tauri_utils::config::Color;
use tauri_utils::Theme;
use url::Url;
use winit::window::{Fullscreen, UserAttentionType as WinitAttention, WindowButtons, WindowLevel};

use crate::context::{Context, WindowState};
use crate::window_builder::{winit_theme, ServoWindowBuilder};
use crate::{input, monitor, Listeners, Message, ServoHandle, ServoRuntime, WebviewListener, WindowListener};

/// A window's raw handle, carried back from the main thread.
struct SendHandle(RawWindowHandle);
// SAFETY: only an address; it is used as a borrowed handle like wry's runtime does
unsafe impl Send for SendHandle {}

pub struct ServoWindowDispatcher<T: UserEvent> {
    pub(crate) id: u32,
    handle: ServoHandle<T>,
    listeners: Listeners<WindowListener>,
}

impl<T: UserEvent> Clone for ServoWindowDispatcher<T> {
    fn clone(&self) -> Self {
        Self { id: self.id, handle: self.handle.clone(), listeners: self.listeners.clone() }
    }
}

impl<T: UserEvent> fmt::Debug for ServoWindowDispatcher<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServoWindowDispatcher").field("id", &self.id).finish()
    }
}

impl<T: UserEvent> ServoWindowDispatcher<T> {
    pub(crate) fn new(id: u32, handle: ServoHandle<T>) -> Self {
        let listeners = handle.shared.window_listeners(id);
        Self { id, handle, listeners }
    }

    /// Ask something of the window.
    fn get<R: Send + 'static>(&self, f: impl FnOnce(&WindowState<T>) -> R + Send + 'static) -> Result<R> {
        let id = self.id;
        self.handle.ask(move |ctx, _| ctx.window(id).map(|w| f(&w)))?.ok_or(Error::WindowNotFound)
    }

    /// Change something of the window. On the main thread at once, unless the window isn't
    /// made yet (its creation still waits in the queue): then after it.
    fn set(&self, f: impl FnOnce(&WindowState<T>) + Send + 'static) -> Result<()> {
        let id = self.id;
        let task = move |ctx: &Context<T>, _: Option<&winit::event_loop::ActiveEventLoop>| {
            if let Some(w) = ctx.window(id) {
                f(&w);
            }
        };
        let exists = crate::on_main_thread()
            && crate::with_context::<T, _>(|ctx| ctx.window(id).is_some()).unwrap_or(false);
        if exists {
            self.handle.run(task)
        } else {
            self.handle.send(Message::Task(Box::new(task)))
        }
    }
}

fn winit_size(size: Size) -> winit::dpi::Size {
    match size {
        Size::Physical(s) => winit::dpi::Size::Physical(s),
        Size::Logical(s) => winit::dpi::Size::Logical(s),
    }
}

fn winit_position(position: Position) -> winit::dpi::Position {
    match position {
        Position::Physical(p) => winit::dpi::Position::Physical(p),
        Position::Logical(p) => winit::dpi::Position::Logical(p),
    }
}

fn set_button(w: &WindowState<impl UserEvent>, button: WindowButtons, on: bool) {
    let mut b = w.window.enabled_buttons();
    b.set(button, on);
    w.window.set_enabled_buttons(b);
}

impl<T: UserEvent> WindowDispatch<T> for ServoWindowDispatcher<T> {
    type Runtime = ServoRuntime<T>;
    type WindowBuilder = ServoWindowBuilder;

    fn run_on_main_thread<F: FnOnce() + Send + 'static>(&self, f: F) -> Result<()> {
        self.handle.run(move |_, _| f())
    }

    fn on_window_event<F: Fn(&WindowEvent) + Send + 'static>(&self, f: F) -> WindowEventId {
        let id = self.handle.shared.next_id();
        self.listeners.lock().unwrap().insert(id, Box::new(f));
        id
    }

    fn scale_factor(&self) -> Result<f64> {
        self.get(|w| w.window.scale_factor())
    }

    fn inner_position(&self) -> Result<PhysicalPosition<i32>> {
        self.get(|w| w.window.inner_position().unwrap_or_default())
    }

    fn outer_position(&self) -> Result<PhysicalPosition<i32>> {
        self.get(|w| w.window.outer_position().unwrap_or_default())
    }

    fn inner_size(&self) -> Result<PhysicalSize<u32>> {
        self.get(|w| w.window.inner_size())
    }

    fn outer_size(&self) -> Result<PhysicalSize<u32>> {
        self.get(|w| w.window.outer_size())
    }

    fn is_fullscreen(&self) -> Result<bool> {
        self.get(|w| w.window.fullscreen().is_some())
    }

    fn is_minimized(&self) -> Result<bool> {
        self.get(|w| w.window.is_minimized().unwrap_or(false))
    }

    fn is_maximized(&self) -> Result<bool> {
        self.get(|w| w.window.is_maximized())
    }

    fn is_focused(&self) -> Result<bool> {
        self.get(|w| w.focused.get())
    }

    fn is_decorated(&self) -> Result<bool> {
        self.get(|w| w.window.is_decorated())
    }

    fn is_resizable(&self) -> Result<bool> {
        self.get(|w| w.window.is_resizable())
    }

    fn is_maximizable(&self) -> Result<bool> {
        self.get(|w| w.window.enabled_buttons().contains(WindowButtons::MAXIMIZE))
    }

    fn is_minimizable(&self) -> Result<bool> {
        self.get(|w| w.window.enabled_buttons().contains(WindowButtons::MINIMIZE))
    }

    fn is_closable(&self) -> Result<bool> {
        self.get(|w| w.window.enabled_buttons().contains(WindowButtons::CLOSE))
    }

    fn is_visible(&self) -> Result<bool> {
        self.get(|w| w.window.is_visible().unwrap_or(true))
    }

    fn is_enabled(&self) -> Result<bool> {
        self.get(|w| w.enabled.get())
    }

    fn is_always_on_top(&self) -> Result<bool> {
        self.get(|w| w.always_on_top.get())
    }

    fn title(&self) -> Result<String> {
        self.get(|w| w.window.title())
    }

    fn current_monitor(&self) -> Result<Option<Monitor>> {
        self.get(|w| w.window.current_monitor().map(monitor))
    }

    fn primary_monitor(&self) -> Result<Option<Monitor>> {
        self.get(|w| w.window.primary_monitor().map(monitor))
    }

    fn monitor_from_point(&self, x: f64, y: f64) -> Result<Option<Monitor>> {
        self.get(move |w| crate::context::monitor_at(w.window.available_monitors().collect(), x, y).map(monitor))
    }

    fn available_monitors(&self) -> Result<Vec<Monitor>> {
        self.get(|w| w.window.available_monitors().map(monitor).collect())
    }

    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    fn gtk_window(&self) -> Result<gtk::ApplicationWindow> {
        Err(Error::WindowNotFound)
    }

    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    fn default_vbox(&self) -> Result<gtk::Box> {
        Err(Error::WindowNotFound)
    }

    #[cfg(target_os = "android")]
    fn activity_name(&self) -> Result<String> {
        Ok(String::new())
    }

    #[cfg(target_os = "ios")]
    fn scene_identifier(&self) -> Result<String> {
        Ok(String::new())
    }

    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, raw_window_handle::HandleError> {
        let raw = self
            .get(|w| w.window.window_handle().map(|h| SendHandle(h.as_raw())).ok())
            .ok()
            .flatten()
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        // SAFETY: the window lives as long as Tauri holds it (as in wry's runtime)
        Ok(unsafe { WindowHandle::borrow_raw(raw.0) })
    }

    fn theme(&self) -> Result<Theme> {
        self.get(|w| match w.window.theme() {
            Some(winit::window::Theme::Dark) => Theme::Dark,
            _ => Theme::Light,
        })
    }

    fn center(&self) -> Result<()> {
        self.set(|w| {
            if let Some(m) = w.window.current_monitor() {
                let (ms, ws, mp) = (m.size(), w.window.outer_size(), m.position());
                w.window.set_outer_position(PhysicalPosition::new(
                    mp.x + (ms.width as i32 - ws.width as i32) / 2,
                    mp.y + (ms.height as i32 - ws.height as i32) / 2,
                ));
            }
        })
    }

    fn request_user_attention(&self, request_type: Option<UserAttentionType>) -> Result<()> {
        self.set(move |w| {
            w.window.request_user_attention(request_type.map(|t| match t {
                UserAttentionType::Critical => WinitAttention::Critical,
                UserAttentionType::Informational => WinitAttention::Informational,
            }))
        })
    }

    fn create_window<F: Fn(RawWindow) + Send + 'static>(
        &mut self,
        pending: PendingWindow<T, ServoRuntime<T>>,
        after_window_creation: Option<F>,
    ) -> Result<DetachedWindow<T, ServoRuntime<T>>> {
        self.handle.create_window_inner(pending, after_window_creation)
    }

    fn create_webview(&mut self, pending: PendingWebview<T, ServoRuntime<T>>) -> Result<DetachedWebview<T, ServoRuntime<T>>> {
        self.handle.create_webview_inner(self.id, pending)
    }

    fn set_resizable(&self, resizable: bool) -> Result<()> {
        self.set(move |w| w.window.set_resizable(resizable))
    }

    fn set_enabled(&self, enabled: bool) -> Result<()> {
        self.set(move |w| {
            w.enabled.set(enabled);
            #[cfg(windows)]
            {
                use winit::platform::windows::WindowExtWindows;
                w.window.set_enable(enabled);
            }
        })
    }

    fn set_maximizable(&self, maximizable: bool) -> Result<()> {
        self.set(move |w| set_button(w, WindowButtons::MAXIMIZE, maximizable))
    }

    fn set_minimizable(&self, minimizable: bool) -> Result<()> {
        self.set(move |w| set_button(w, WindowButtons::MINIMIZE, minimizable))
    }

    fn set_closable(&self, closable: bool) -> Result<()> {
        self.set(move |w| set_button(w, WindowButtons::CLOSE, closable))
    }

    fn set_title<S: Into<String>>(&self, title: S) -> Result<()> {
        let title = title.into();
        self.set(move |w| w.window.set_title(&title))
    }

    fn maximize(&self) -> Result<()> {
        self.set(|w| w.window.set_maximized(true))
    }

    fn unmaximize(&self) -> Result<()> {
        self.set(|w| w.window.set_maximized(false))
    }

    fn minimize(&self) -> Result<()> {
        self.set(|w| w.window.set_minimized(true))
    }

    fn unminimize(&self) -> Result<()> {
        self.set(|w| w.window.set_minimized(false))
    }

    fn show(&self) -> Result<()> {
        self.set(|w| w.window.set_visible(true))
    }

    fn hide(&self) -> Result<()> {
        self.set(|w| w.window.set_visible(false))
    }

    fn close(&self) -> Result<()> {
        // always through the queue: closing raises events Tauri answers in its callback
        let id = self.id;
        self.handle.send(Message::Task(Box::new(move |ctx, _| ctx.close_requested(id))))
    }

    fn destroy(&self) -> Result<()> {
        let id = self.id;
        self.handle.send(Message::Task(Box::new(move |ctx, _| ctx.destroy(id))))
    }

    fn set_decorations(&self, decorations: bool) -> Result<()> {
        self.set(move |w| w.window.set_decorations(decorations))
    }

    fn set_shadow(&self, _enable: bool) -> Result<()> {
        Ok(())
    }

    fn set_always_on_bottom(&self, always_on_bottom: bool) -> Result<()> {
        self.set(move |w| {
            w.window.set_window_level(if always_on_bottom { WindowLevel::AlwaysOnBottom } else { WindowLevel::Normal })
        })
    }

    fn set_always_on_top(&self, always_on_top: bool) -> Result<()> {
        self.set(move |w| {
            w.always_on_top.set(always_on_top);
            w.window.set_window_level(if always_on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal })
        })
    }

    fn set_visible_on_all_workspaces(&self, _visible_on_all_workspaces: bool) -> Result<()> {
        Ok(())
    }

    fn set_background_color(&self, _color: Option<Color>) -> Result<()> {
        Ok(())
    }

    fn set_content_protected(&self, protected: bool) -> Result<()> {
        self.set(move |w| w.window.set_content_protected(protected))
    }

    fn set_size(&self, size: Size) -> Result<()> {
        self.set(move |w| {
            let _ = w.window.request_inner_size(winit_size(size));
        })
    }

    fn set_min_size(&self, size: Option<Size>) -> Result<()> {
        self.set(move |w| w.window.set_min_inner_size(size.map(winit_size)))
    }

    fn set_max_size(&self, size: Option<Size>) -> Result<()> {
        self.set(move |w| w.window.set_max_inner_size(size.map(winit_size)))
    }

    fn set_size_constraints(&self, constraints: WindowSizeConstraints) -> Result<()> {
        self.set(move |w| {
            let scale = w.window.scale_factor();
            let px = |p: Option<tauri_runtime::dpi::PixelUnit>| p.map(|p| p.to_physical::<u32>(scale).0);
            if let (Some(width), Some(height)) = (px(constraints.min_width), px(constraints.min_height)) {
                w.window.set_min_inner_size(Some(winit::dpi::PhysicalSize::new(width, height)));
            }
            if let (Some(width), Some(height)) = (px(constraints.max_width), px(constraints.max_height)) {
                w.window.set_max_inner_size(Some(winit::dpi::PhysicalSize::new(width, height)));
            }
        })
    }

    fn set_position(&self, position: Position) -> Result<()> {
        self.set(move |w| w.window.set_outer_position(winit_position(position)))
    }

    fn set_fullscreen(&self, fullscreen: bool) -> Result<()> {
        self.set(move |w| w.window.set_fullscreen(fullscreen.then_some(Fullscreen::Borderless(None))))
    }

    fn set_fullscreen_on_monitor(&self, position: PhysicalPosition<f64>) -> Result<()> {
        self.set(move |w| {
            let m = crate::context::monitor_at(w.window.available_monitors().collect(), position.x, position.y);
            w.window.set_fullscreen(Some(Fullscreen::Borderless(m)));
        })
    }

    #[cfg(target_os = "macos")]
    fn set_simple_fullscreen(&self, enable: bool) -> Result<()> {
        self.set_fullscreen(enable)
    }

    fn set_focus(&self) -> Result<()> {
        self.set(|w| w.window.focus_window())
    }

    fn set_focusable(&self, _focusable: bool) -> Result<()> {
        Ok(())
    }

    fn set_icon(&self, icon: Icon) -> Result<()> {
        let (rgba, width, height) = (icon.rgba.into_owned(), icon.width, icon.height);
        self.set(move |w| w.window.set_window_icon(winit::window::Icon::from_rgba(rgba, width, height).ok()))
    }

    fn set_skip_taskbar(&self, skip: bool) -> Result<()> {
        self.set(move |w| {
            #[cfg(windows)]
            {
                use winit::platform::windows::WindowExtWindows;
                w.window.set_skip_taskbar(skip);
            }
            #[cfg(not(windows))]
            let _ = (w, skip);
        })
    }

    fn set_cursor_grab(&self, grab: bool) -> Result<()> {
        self.set(move |w| {
            let mode = if grab { winit::window::CursorGrabMode::Confined } else { winit::window::CursorGrabMode::None };
            let _ = w.window.set_cursor_grab(mode);
        })
    }

    fn set_cursor_visible(&self, visible: bool) -> Result<()> {
        self.set(move |w| w.window.set_cursor_visible(visible))
    }

    fn set_cursor_icon(&self, icon: CursorIcon) -> Result<()> {
        self.set(move |w| w.window.set_cursor(input::tauri_cursor(icon)))
    }

    fn set_cursor_position<Pos: Into<Position>>(&self, position: Pos) -> Result<()> {
        let position = winit_position(position.into());
        self.set(move |w| {
            let _ = w.window.set_cursor_position(position);
        })
    }

    fn set_ignore_cursor_events(&self, ignore: bool) -> Result<()> {
        self.set(move |w| {
            let _ = w.window.set_cursor_hittest(!ignore);
        })
    }

    fn start_dragging(&self) -> Result<()> {
        self.set(|w| {
            let _ = w.window.drag_window();
        })
    }

    fn start_resize_dragging(&self, direction: ResizeDirection) -> Result<()> {
        use winit::window::ResizeDirection as D;
        let d = match direction {
            ResizeDirection::East => D::East,
            ResizeDirection::North => D::North,
            ResizeDirection::NorthEast => D::NorthEast,
            ResizeDirection::NorthWest => D::NorthWest,
            ResizeDirection::South => D::South,
            ResizeDirection::SouthEast => D::SouthEast,
            ResizeDirection::SouthWest => D::SouthWest,
            ResizeDirection::West => D::West,
        };
        self.set(move |w| {
            let _ = w.window.drag_resize_window(d);
        })
    }

    fn set_badge_count(&self, _count: Option<i64>, _desktop_filename: Option<String>) -> Result<()> {
        Ok(())
    }

    fn set_badge_label(&self, _label: Option<String>) -> Result<()> {
        Ok(())
    }

    fn set_overlay_icon(&self, _icon: Option<Icon>) -> Result<()> {
        Ok(())
    }

    fn set_progress_bar(&self, _progress_state: ProgressBarState) -> Result<()> {
        Ok(())
    }

    fn set_title_bar_style(&self, _style: tauri_utils::TitleBarStyle) -> Result<()> {
        Ok(())
    }

    fn set_traffic_light_position(&self, _position: Position) -> Result<()> {
        Ok(())
    }

    fn set_theme(&self, theme: Option<Theme>) -> Result<()> {
        self.set(move |w| {
            w.window.set_theme(theme.map(winit_theme));
        })
    }
}

pub struct ServoWebviewDispatcher<T: UserEvent> {
    pub(crate) window_id: u32,
    pub(crate) webview_id: u32,
    handle: ServoHandle<T>,
    listeners: Listeners<WebviewListener>,
}

impl<T: UserEvent> Clone for ServoWebviewDispatcher<T> {
    fn clone(&self) -> Self {
        Self {
            window_id: self.window_id,
            webview_id: self.webview_id,
            handle: self.handle.clone(),
            listeners: self.listeners.clone(),
        }
    }
}

impl<T: UserEvent> fmt::Debug for ServoWebviewDispatcher<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServoWebviewDispatcher").field("window_id", &self.window_id).field("webview_id", &self.webview_id).finish()
    }
}

impl<T: UserEvent> ServoWebviewDispatcher<T> {
    pub(crate) fn new(window_id: u32, webview_id: u32, handle: ServoHandle<T>) -> Self {
        let listeners = handle.shared.webview_listeners(webview_id);
        Self { window_id, webview_id, handle, listeners }
    }

    fn get<R: Send + 'static>(&self, f: impl FnOnce(&WindowState<T>, &servo::WebView) -> R + Send + 'static) -> Result<R> {
        let id = self.window_id;
        self.handle
            .ask(move |ctx, _| {
                let w = ctx.window(id)?;
                let view = w.view()?;
                Some(f(&w, &view))
            })?
            .ok_or(Error::WindowNotFound)
    }

    /// As the window's `set`: after the webview's creation when that still waits.
    fn set(&self, f: impl FnOnce(&WindowState<T>, &servo::WebView) + Send + 'static) -> Result<()> {
        let id = self.window_id;
        let task = move |ctx: &Context<T>, _: Option<&winit::event_loop::ActiveEventLoop>| {
            if let Some(w) = ctx.window(id) {
                if let Some(view) = w.view() {
                    f(&w, &view);
                }
            }
        };
        let exists = crate::on_main_thread()
            && crate::with_context::<T, _>(|ctx| ctx.window(id).is_some_and(|w| w.view().is_some())).unwrap_or(false);
        if exists {
            self.handle.run(task)
        } else {
            self.handle.send(Message::Task(Box::new(task)))
        }
    }
}

/// A JavaScript value as JSON text (what wry's callback gets).
fn json(value: &servo::JSValue) -> String {
    use servo::JSValue as J;
    match value {
        J::Undefined | J::Null => "null".into(),
        J::Boolean(b) => b.to_string(),
        J::Number(n) if n.is_finite() => n.to_string(),
        J::Number(_) => "null".into(),
        J::String(s) | J::Element(s) | J::ShadowRoot(s) | J::Frame(s) | J::Window(s) => {
            let mut out = String::from('"');
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('"');
            out
        }
        J::Array(items) => format!("[{}]", items.iter().map(json).collect::<Vec<_>>().join(",")),
        J::Object(map) => format!(
            "{{{}}}",
            map.iter().map(|(k, v)| format!("{}:{}", json(&J::String(k.clone())), json(v))).collect::<Vec<_>>().join(",")
        ),
    }
}

impl<T: UserEvent> WebviewDispatch<T> for ServoWebviewDispatcher<T> {
    type Runtime = ServoRuntime<T>;

    fn run_on_main_thread<F: FnOnce() + Send + 'static>(&self, f: F) -> Result<()> {
        self.handle.run(move |_, _| f())
    }

    fn on_webview_event<F: Fn(&WebviewEvent) + Send + 'static>(&self, f: F) -> WebviewEventId {
        let id = self.handle.shared.next_id();
        self.listeners.lock().unwrap().insert(id, Box::new(f));
        id
    }

    /// Gives the `servo::WebView` (on the main thread).
    fn with_webview<F: FnOnce(Box<dyn std::any::Any>) + Send + 'static>(&self, f: F) -> Result<()> {
        self.set(move |_, view| f(Box::new(view.clone())))
    }

    #[cfg(any(debug_assertions, feature = "devtools"))]
    fn open_devtools(&self) {}

    #[cfg(any(debug_assertions, feature = "devtools"))]
    fn close_devtools(&self) {}

    #[cfg(any(debug_assertions, feature = "devtools"))]
    fn is_devtools_open(&self) -> Result<bool> {
        Ok(false)
    }

    fn url(&self) -> Result<String> {
        self.get(|_, view| view.url().map(|u| u.to_string()).unwrap_or_default())
    }

    fn bounds(&self) -> Result<Rect> {
        self.get(|w, _| Rect { position: PhysicalPosition::new(0, 0).into(), size: w.window.inner_size().into() })
    }

    fn position(&self) -> Result<PhysicalPosition<i32>> {
        Ok(PhysicalPosition::new(0, 0))
    }

    fn size(&self) -> Result<PhysicalSize<u32>> {
        self.get(|w, _| w.window.inner_size())
    }

    fn navigate(&self, url: Url) -> Result<()> {
        self.set(move |_, view| view.load(url))
    }

    fn reload(&self) -> Result<()> {
        self.set(|_, view| view.reload())
    }

    fn print(&self) -> Result<()> {
        Ok(())
    }

    fn close(&self) -> Result<()> {
        let id = self.window_id;
        self.handle.send(Message::Task(Box::new(move |ctx, _| ctx.close_webview(id))))
    }

    // The webview fills its window: bounds follow the window
    fn set_bounds(&self, _bounds: Rect) -> Result<()> {
        Ok(())
    }

    fn set_size(&self, _size: Size) -> Result<()> {
        Ok(())
    }

    fn set_position(&self, _position: Position) -> Result<()> {
        Ok(())
    }

    fn set_focus(&self) -> Result<()> {
        self.set(|w, view| {
            w.window.focus_window();
            view.set_focused(true);
        })
    }

    fn hide(&self) -> Result<()> {
        self.set(|_, view| view.hide())
    }

    fn show(&self) -> Result<()> {
        self.set(|_, view| view.show())
    }

    fn eval_script<S: Into<String>>(&self, script: S) -> Result<()> {
        let script = script.into();
        self.set(move |_, view| {
            view.evaluate_javascript(script, |r| {
                if let Err(e) = r {
                    log::warn!("tauri-runtime-servo: script failed: {e:?}");
                }
            })
        })
    }

    fn eval_script_with_callback<S: Into<String>>(&self, script: S, callback: impl Fn(String) + Send + 'static) -> Result<()> {
        let script = script.into();
        self.set(move |_, view| {
            view.evaluate_javascript(script, move |r| match r {
                Ok(v) => callback(json(&v)),
                Err(e) => {
                    log::warn!("tauri-runtime-servo: script failed: {e:?}");
                    callback("null".into());
                }
            })
        })
    }

    fn reparent(&self, _window_id: tauri_runtime::window::WindowId) -> Result<()> {
        Err(Error::FailedToSendMessage)
    }

    fn cookies_for_url(&self, _url: Url) -> Result<Vec<Cookie<'static>>> {
        Ok(Vec::new())
    }

    fn cookies(&self) -> Result<Vec<Cookie<'static>>> {
        Ok(Vec::new())
    }

    fn set_cookie(&self, _cookie: Cookie<'_>) -> Result<()> {
        Ok(())
    }

    fn delete_cookie(&self, _cookie: Cookie<'_>) -> Result<()> {
        Ok(())
    }

    fn set_auto_resize(&self, _auto_resize: bool) -> Result<()> {
        Ok(())
    }

    fn set_zoom(&self, scale_factor: f64) -> Result<()> {
        self.set(move |_, view| view.set_page_zoom(scale_factor as f32))
    }

    fn set_background_color(&self, _color: Option<Color>) -> Result<()> {
        Ok(())
    }

    fn clear_all_browsing_data(&self) -> Result<()> {
        Ok(())
    }
}
