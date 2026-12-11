//! winit's input and cursors to Servo's and back.

use std::str::FromStr;

use keyboard_types::{Code, Key, KeyState, Location, Modifiers, NamedKey};
use servo::{
    Cursor, DevicePoint, InputEvent, KeyboardEvent, MouseButton, MouseButtonAction, MouseButtonEvent, MouseMoveEvent,
    TouchEvent, TouchEventType, TouchId, TouchPointerType, WebViewPoint, WheelDelta, WheelEvent, WheelMode,
};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, KeyEvent, MouseScrollDelta, Touch, TouchPhase};
use winit::keyboard::{KeyLocation, ModifiersState, PhysicalKey};
use winit::window::CursorIcon;

/// Pixels per line of a wheel that scrolls by lines (as servoshell).
const LINE_HEIGHT: f32 = 76.0;

pub(crate) fn point(p: PhysicalPosition<f64>) -> WebViewPoint {
    WebViewPoint::Device(DevicePoint::new(p.x as f32, p.y as f32))
}

pub(crate) fn modifiers(m: ModifiersState) -> Modifiers {
    let mut out = Modifiers::empty();
    if m.shift_key() {
        out |= Modifiers::SHIFT;
    }
    if m.control_key() {
        out |= Modifiers::CONTROL;
    }
    if m.alt_key() {
        out |= Modifiers::ALT;
    }
    if m.super_key() {
        out |= Modifiers::META;
    }
    out
}

pub(crate) fn mouse_move(at: PhysicalPosition<f64>) -> InputEvent {
    InputEvent::MouseMove(MouseMoveEvent::new(point(at)))
}

pub(crate) fn mouse_button(state: ElementState, button: winit::event::MouseButton, at: PhysicalPosition<f64>) -> InputEvent {
    let button = match button {
        winit::event::MouseButton::Left => MouseButton::Primary,
        winit::event::MouseButton::Right => MouseButton::Secondary,
        winit::event::MouseButton::Middle => MouseButton::Auxiliary,
        winit::event::MouseButton::Back => MouseButton::Back,
        winit::event::MouseButton::Forward => MouseButton::Forward,
        winit::event::MouseButton::Other(n) => MouseButton::Other(n),
    };
    let action = match state {
        ElementState::Pressed => MouseButtonAction::Down,
        ElementState::Released => MouseButtonAction::Up,
    };
    InputEvent::MouseButton(MouseButtonEvent::new(action, button, point(at)))
}

pub(crate) fn wheel(delta: MouseScrollDelta, at: PhysicalPosition<f64>, mods: ModifiersState) -> InputEvent {
    // winit: positive is up/left; the DOM: positive is down/right
    let (x, y) = match delta {
        // winit's sign as it is: Servo turns a wheel delta around into a scroll delta itself
        MouseScrollDelta::LineDelta(dx, dy) => ((dx * LINE_HEIGHT) as f64, (dy * LINE_HEIGHT) as f64),
        MouseScrollDelta::PixelDelta(d) => (d.x, d.y),
    };
    InputEvent::Wheel(WheelEvent::new(WheelDelta { x, y, z: 0.0, mode: WheelMode::DeltaPixel }, point(at), modifiers(mods)))
}

pub(crate) fn touch(t: &Touch) -> InputEvent {
    let kind = match t.phase {
        TouchPhase::Started => TouchEventType::Down,
        TouchPhase::Moved => TouchEventType::Move,
        TouchPhase::Ended => TouchEventType::Up,
        TouchPhase::Cancelled => TouchEventType::Cancel,
    };
    InputEvent::Touch(TouchEvent::new(kind, TouchId(t.id as i32), point(t.location), TouchPointerType::Touch))
}

/// A key, by the W3C names winit and keyboard-types share ("Enter", "ArrowLeft", "KeyA").
pub(crate) fn keyboard(event: &KeyEvent, mods: ModifiersState) -> InputEvent {
    let key = match &event.logical_key {
        winit::keyboard::Key::Character(s) => Key::Character(s.to_string()),
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Space) => Key::Character(" ".into()),
        winit::keyboard::Key::Named(n) => Key::from_str(&format!("{n:?}")).unwrap_or(Key::Named(NamedKey::Unidentified)),
        winit::keyboard::Key::Dead(_) => Key::Named(NamedKey::Dead),
        winit::keyboard::Key::Unidentified(_) => Key::Named(NamedKey::Unidentified),
    };
    let code = match event.physical_key {
        PhysicalKey::Code(c) => Code::from_str(&format!("{c:?}")).unwrap_or(Code::Unidentified),
        PhysicalKey::Unidentified(_) => Code::Unidentified,
    };
    let location = match event.location {
        KeyLocation::Standard => Location::Standard,
        KeyLocation::Left => Location::Left,
        KeyLocation::Right => Location::Right,
        KeyLocation::Numpad => Location::Numpad,
    };
    let state = match event.state {
        ElementState::Pressed => KeyState::Down,
        ElementState::Released => KeyState::Up,
    };
    InputEvent::Keyboard(KeyboardEvent::new(keyboard_types::KeyboardEvent {
        state,
        key,
        code,
        location,
        modifiers: modifiers(mods),
        repeat: event.repeat,
        is_composing: false,
    }))
}

pub(crate) fn cursor(c: Cursor) -> Option<CursorIcon> {
    Some(match c {
        Cursor::None => return None,
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Move => CursorIcon::Move,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::EResize => CursorIcon::EResize,
        Cursor::NResize => CursorIcon::NResize,
        Cursor::NeResize => CursorIcon::NeResize,
        Cursor::NwResize => CursorIcon::NwResize,
        Cursor::SResize => CursorIcon::SResize,
        Cursor::SeResize => CursorIcon::SeResize,
        Cursor::SwResize => CursorIcon::SwResize,
        Cursor::WResize => CursorIcon::WResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
    })
}

/// Tauri's cursor names to winit's.
pub(crate) fn tauri_cursor(c: tauri_runtime::window::CursorIcon) -> CursorIcon {
    use tauri_runtime::window::CursorIcon as C;
    match c {
        C::Crosshair => CursorIcon::Crosshair,
        C::Hand => CursorIcon::Pointer,
        C::Move => CursorIcon::Move,
        C::Text => CursorIcon::Text,
        C::Wait => CursorIcon::Wait,
        C::Help => CursorIcon::Help,
        C::Progress => CursorIcon::Progress,
        C::NotAllowed => CursorIcon::NotAllowed,
        C::ContextMenu => CursorIcon::ContextMenu,
        C::Cell => CursorIcon::Cell,
        C::VerticalText => CursorIcon::VerticalText,
        C::Alias => CursorIcon::Alias,
        C::Copy => CursorIcon::Copy,
        C::NoDrop => CursorIcon::NoDrop,
        C::Grab => CursorIcon::Grab,
        C::Grabbing => CursorIcon::Grabbing,
        C::AllScroll => CursorIcon::AllScroll,
        C::ZoomIn => CursorIcon::ZoomIn,
        C::ZoomOut => CursorIcon::ZoomOut,
        C::EResize => CursorIcon::EResize,
        C::NResize => CursorIcon::NResize,
        C::NeResize => CursorIcon::NeResize,
        C::NwResize => CursorIcon::NwResize,
        C::SResize => CursorIcon::SResize,
        C::SeResize => CursorIcon::SeResize,
        C::SwResize => CursorIcon::SwResize,
        C::WResize => CursorIcon::WResize,
        C::EwResize => CursorIcon::EwResize,
        C::NsResize => CursorIcon::NsResize,
        C::NeswResize => CursorIcon::NeswResize,
        C::NwseResize => CursorIcon::NwseResize,
        C::ColResize => CursorIcon::ColResize,
        C::RowResize => CursorIcon::RowResize,
        _ => CursorIcon::Default,
    }
}
