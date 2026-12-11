//! The picker of a `<select>`: Servo leaves drawing it to the embedder. On Windows a native
//! popup menu under the element; elsewhere the request is dropped, which keeps the old choice.

#[cfg(windows)]
pub(crate) fn select(window: &winit::window::Window, mut select: servo::SelectElement) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use servo::SelectElementOptionOrOptgroup as Item;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, TrackPopupMenuEx, HMENU, MENU_ITEM_FLAGS, MF_CHECKED, MF_GRAYED,
        MF_SEPARATOR, MF_STRING, TPMPARAMS, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN, TPM_VERTICAL,
    };

    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
    let hwnd = HWND(h.hwnd.get() as *mut _);

    // '&' marks a mnemonic in a menu: double it to show it
    let text = |s: &str| -> Vec<u16> { s.replace('&', "&&").encode_utf16().chain(Some(0)).collect() };
    let mut selected = select.selected_options();
    let add = |menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, label: &str| {
        let label = text(label);
        // SAFETY: label lives until the call returns; the menu copies it
        let _ = unsafe { AppendMenuW(menu, flags, id, PCWSTR(label.as_ptr())) };
    };

    // SAFETY: plain Win32 menu calls on our own window, on its thread
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        // command ids are the option index + 1: 0 means nothing was chosen
        let option = |o: &servo::SelectElementOption, indent: bool| {
            let mut flags = MF_STRING;
            if selected.contains(&o.id) {
                flags |= MF_CHECKED;
            }
            if o.is_disabled {
                flags |= MF_GRAYED;
            }
            let label = if indent { format!("    {}", o.label) } else { o.label.clone() };
            add(menu, flags, o.id + 1, &label);
        };
        for (n, item) in select.options().iter().enumerate() {
            match item {
                Item::Option(o) => option(o, false),
                Item::Optgroup { label, options } => {
                    if n > 0 {
                        add(menu, MF_SEPARATOR, 0, "");
                    }
                    if !label.is_empty() {
                        add(menu, MF_STRING | MF_GRAYED, usize::MAX, label);
                    }
                    for o in options {
                        option(o, !label.is_empty());
                    }
                }
            }
        }

        // under the element, or above it when there is no room below
        let r = select.position();
        let mut top_left = POINT { x: r.min.x, y: r.min.y };
        let mut bottom_right = POINT { x: r.max.x, y: r.max.y };
        let _ = ClientToScreen(hwnd, &mut top_left);
        let _ = ClientToScreen(hwnd, &mut bottom_right);
        let params = TPMPARAMS {
            cbSize: std::mem::size_of::<TPMPARAMS>() as u32,
            rcExclude: RECT { left: top_left.x, top: top_left.y, right: bottom_right.x, bottom: bottom_right.y },
        };
        let flags = TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_VERTICAL;
        let cmd = TrackPopupMenuEx(menu, flags.0, top_left.x, bottom_right.y, hwnd, Some(&params));
        let _ = DestroyMenu(menu);
        cmd.0 as usize
    };

    if chosen > 0 && chosen != usize::MAX {
        let index = chosen - 1;
        if select.allow_select_multiple() {
            match selected.iter().position(|&i| i == index) {
                Some(at) => {
                    selected.remove(at);
                }
                None => selected.push(index),
            }
        } else {
            selected = vec![index];
        }
        select.select(selected);
    }
    select.submit();
}

#[cfg(not(windows))]
pub(crate) fn select(_window: &winit::window::Window, _select: servo::SelectElement) {}
