//! Tauri's window builder, kept as plain values (winit's own attributes aren't `Send`
//! everywhere) and turned into winit attributes on the main thread.

use tauri_runtime::dpi;
use tauri_runtime::window::{WindowBuilder, WindowBuilderBase, WindowSizeConstraints};
use tauri_runtime::Icon;
use tauri_utils::config::{Color, WindowConfig};
use tauri_utils::Theme;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::window::{WindowAttributes, WindowButtons, WindowLevel};

#[derive(Debug, Clone)]
pub struct ServoWindowBuilder {
    pub(crate) title: String,
    pub(crate) size: Option<(f64, f64)>,
    pub(crate) min_size: Option<(f64, f64)>,
    pub(crate) max_size: Option<(f64, f64)>,
    pub(crate) position: Option<(f64, f64)>,
    pub(crate) center: bool,
    pub(crate) resizable: bool,
    pub(crate) maximizable: bool,
    pub(crate) minimizable: bool,
    pub(crate) closable: bool,
    pub(crate) fullscreen: bool,
    pub(crate) focused: bool,
    pub(crate) maximized: bool,
    pub(crate) visible: bool,
    pub(crate) transparent: bool,
    pub(crate) decorations: bool,
    pub(crate) always_on_top: bool,
    pub(crate) always_on_bottom: bool,
    pub(crate) content_protected: bool,
    pub(crate) skip_taskbar: bool,
    pub(crate) theme: Option<Theme>,
    pub(crate) icon: Option<(Vec<u8>, u32, u32)>,
}

impl Default for ServoWindowBuilder {
    fn default() -> Self {
        Self {
            title: String::new(),
            size: None,
            min_size: None,
            max_size: None,
            position: None,
            center: false,
            resizable: true,
            maximizable: true,
            minimizable: true,
            closable: true,
            fullscreen: false,
            focused: true,
            maximized: false,
            visible: true,
            transparent: false,
            decorations: true,
            always_on_top: false,
            always_on_bottom: false,
            content_protected: false,
            skip_taskbar: false,
            theme: None,
            icon: None,
        }
    }
}

impl ServoWindowBuilder {
    /// The winit attributes (on the main thread).
    pub(crate) fn attributes(&self) -> WindowAttributes {
        let mut buttons = WindowButtons::empty();
        if self.maximizable {
            buttons |= WindowButtons::MAXIMIZE;
        }
        if self.minimizable {
            buttons |= WindowButtons::MINIMIZE;
        }
        if self.closable {
            buttons |= WindowButtons::CLOSE;
        }
        let mut a = WindowAttributes::default()
            .with_title(self.title.clone())
            .with_resizable(self.resizable)
            .with_enabled_buttons(buttons)
            .with_maximized(self.maximized)
            .with_visible(self.visible)
            .with_transparent(self.transparent)
            .with_decorations(self.decorations)
            .with_active(self.focused)
            .with_content_protected(self.content_protected)
            .with_theme(self.theme.map(winit_theme))
            .with_window_level(if self.always_on_top {
                WindowLevel::AlwaysOnTop
            } else if self.always_on_bottom {
                WindowLevel::AlwaysOnBottom
            } else {
                WindowLevel::Normal
            });
        if let Some((w, h)) = self.size {
            a = a.with_inner_size(LogicalSize::new(w, h));
        }
        if let Some((w, h)) = self.min_size {
            a = a.with_min_inner_size(LogicalSize::new(w, h));
        }
        if let Some((w, h)) = self.max_size {
            a = a.with_max_inner_size(LogicalSize::new(w, h));
        }
        if let Some((x, y)) = self.position {
            a = a.with_position(LogicalPosition::new(x, y));
        }
        if self.fullscreen {
            a = a.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        }
        if let Some((rgba, w, h)) = &self.icon {
            if let Ok(icon) = winit::window::Icon::from_rgba(rgba.clone(), *w, *h) {
                a = a.with_window_icon(Some(icon));
            }
        }
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            a = a.with_skip_taskbar(self.skip_taskbar);
        }
        a
    }
}

pub(crate) fn winit_theme(theme: Theme) -> winit::window::Theme {
    match theme {
        Theme::Dark => winit::window::Theme::Dark,
        _ => winit::window::Theme::Light,
    }
}

impl WindowBuilderBase for ServoWindowBuilder {}

impl WindowBuilder for ServoWindowBuilder {
    fn new() -> Self {
        Self::default()
    }

    fn with_config(config: &WindowConfig) -> Self {
        let mut b = Self {
            title: config.title.clone(),
            size: Some((config.width, config.height)),
            center: config.center,
            resizable: config.resizable,
            maximizable: config.maximizable,
            minimizable: config.minimizable,
            closable: config.closable,
            fullscreen: config.fullscreen,
            focused: config.focus,
            maximized: config.maximized,
            visible: config.visible,
            transparent: config.transparent,
            decorations: config.decorations,
            always_on_top: config.always_on_top,
            always_on_bottom: config.always_on_bottom,
            content_protected: config.content_protected,
            skip_taskbar: config.skip_taskbar,
            theme: config.theme,
            ..Self::default()
        };
        if let (Some(w), Some(h)) = (config.min_width, config.min_height) {
            b.min_size = Some((w, h));
        }
        if let (Some(w), Some(h)) = (config.max_width, config.max_height) {
            b.max_size = Some((w, h));
        }
        if let (Some(x), Some(y)) = (config.x, config.y) {
            b.position = Some((x, y));
        }
        b
    }

    fn center(mut self) -> Self {
        self.center = true;
        self
    }

    fn position(mut self, x: f64, y: f64) -> Self {
        self.position = Some((x, y));
        self
    }

    fn inner_size(mut self, width: f64, height: f64) -> Self {
        self.size = Some((width, height));
        self
    }

    fn min_inner_size(mut self, min_width: f64, min_height: f64) -> Self {
        self.min_size = Some((min_width, min_height));
        self
    }

    fn max_inner_size(mut self, max_width: f64, max_height: f64) -> Self {
        self.max_size = Some((max_width, max_height));
        self
    }

    fn inner_size_constraints(mut self, constraints: WindowSizeConstraints) -> Self {
        let px = |p: Option<dpi::PixelUnit>| p.map(|p| p.to_logical::<f64>(1.0).0);
        if let (Some(w), Some(h)) = (px(constraints.min_width), px(constraints.min_height)) {
            self.min_size = Some((w, h));
        }
        if let (Some(w), Some(h)) = (px(constraints.max_width), px(constraints.max_height)) {
            self.max_size = Some((w, h));
        }
        self
    }

    fn prevent_overflow(self) -> Self {
        self
    }

    fn prevent_overflow_with_margin(self, _margin: dpi::Size) -> Self {
        self
    }

    fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    fn maximizable(mut self, maximizable: bool) -> Self {
        self.maximizable = maximizable;
        self
    }

    fn minimizable(mut self, minimizable: bool) -> Self {
        self.minimizable = minimizable;
        self
    }

    fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    fn title<S: Into<String>>(mut self, title: S) -> Self {
        self.title = title.into();
        self
    }

    fn fullscreen(mut self, fullscreen: bool) -> Self {
        self.fullscreen = fullscreen;
        self
    }

    fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    fn focusable(self, _focusable: bool) -> Self {
        self
    }

    fn maximized(mut self, maximized: bool) -> Self {
        self.maximized = maximized;
        self
    }

    fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }

    fn decorations(mut self, decorations: bool) -> Self {
        self.decorations = decorations;
        self
    }

    fn always_on_bottom(mut self, always_on_bottom: bool) -> Self {
        self.always_on_bottom = always_on_bottom;
        self
    }

    fn always_on_top(mut self, always_on_top: bool) -> Self {
        self.always_on_top = always_on_top;
        self
    }

    fn visible_on_all_workspaces(self, _visible_on_all_workspaces: bool) -> Self {
        self
    }

    fn content_protected(mut self, protected: bool) -> Self {
        self.content_protected = protected;
        self
    }

    fn icon(mut self, icon: Icon) -> tauri_runtime::Result<Self> {
        self.icon = Some((icon.rgba.into_owned(), icon.width, icon.height));
        Ok(self)
    }

    fn skip_taskbar(mut self, skip: bool) -> Self {
        self.skip_taskbar = skip;
        self
    }

    fn background_color(self, _color: Color) -> Self {
        self
    }

    fn shadow(self, _enable: bool) -> Self {
        self
    }

    #[cfg(windows)]
    fn owner(self, _owner: windows_hwnd::HWND) -> Self {
        self
    }

    #[cfg(windows)]
    fn parent(self, _parent: windows_hwnd::HWND) -> Self {
        self
    }

    #[cfg(target_os = "macos")]
    fn parent(self, _parent: *mut std::ffi::c_void) -> Self {
        self
    }

    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    fn transient_for(self, _parent: &impl gtk::prelude::IsA<gtk::Window>) -> Self {
        self
    }

    #[cfg(windows)]
    fn drag_and_drop(self, _enabled: bool) -> Self {
        self
    }

    #[cfg(target_os = "macos")]
    fn title_bar_style(self, _style: tauri_utils::TitleBarStyle) -> Self {
        self
    }

    #[cfg(target_os = "macos")]
    fn traffic_light_position<P: Into<dpi::Position>>(self, _position: P) -> Self {
        self
    }

    #[cfg(target_os = "macos")]
    fn hidden_title(self, _hidden: bool) -> Self {
        self
    }

    #[cfg(target_os = "macos")]
    fn tabbing_identifier(self, _identifier: &str) -> Self {
        self
    }

    fn theme(mut self, theme: Option<Theme>) -> Self {
        self.theme = theme;
        self
    }

    fn has_icon(&self) -> bool {
        self.icon.is_some()
    }

    fn get_theme(&self) -> Option<Theme> {
        self.theme
    }

    fn window_classname<S: Into<String>>(self, _window_classname: S) -> Self {
        self
    }

    fn no_redirection_bitmap(self, _enable: bool) -> Self {
        self
    }

    #[cfg(target_os = "android")]
    fn activity_name<S: Into<String>>(self, _class_name: S) -> Self {
        self
    }

    #[cfg(target_os = "android")]
    fn created_by_activity_name<S: Into<String>>(self, _class_name: S) -> Self {
        self
    }

    #[cfg(target_os = "android")]
    fn activity_id(self, _activity_id: i32) -> Self {
        self
    }

    #[cfg(target_os = "ios")]
    fn requested_by_scene_identifier<S: Into<String>>(self, _identifier: S) -> Self {
        self
    }
}

#[cfg(windows)]
mod windows_hwnd {
    pub use windows::Win32::Foundation::HWND;
}
