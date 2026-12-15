//! The notification-area icon and the "new guest link" hotkey, both alive only during a session.
//!
//! Plain Win32 on one hidden message-only window instead of a tray crate: the window's own
//! message loop (GPUI's) already runs on this thread and dispatches to it, and the two calls
//! needed (`Shell_NotifyIconW`, `RegisterHotKey`) do not justify a menu toolkit.

use std::cell::RefCell;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_MESSAGE, IDI_APPLICATION, IsIconic,
    LoadIconW, RegisterClassW, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    WM_APP, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

/// What the user asked for through the tray icon or the hotkey.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// The icon was clicked: bring the window back.
    Show,
    /// The hotkey was pressed: make a link for one more guest.
    NewLink,
}

/// The hotkey, as the window shows it.
pub const HOTKEY_LABEL: &str = "Ctrl+Alt+I";
const HOTKEY_VK: u32 = b'I' as u32;
const HOTKEY_ID: i32 = 1;
const ICON_ID: u32 = 1;
const CALLBACK: u32 = WM_APP + 1;

thread_local! {
    /// Filled by the window procedure, drained by [`Tray::events`]; both run on the UI thread.
    static EVENTS: RefCell<Vec<TrayEvent>> = const { RefCell::new(Vec::new()) };
}

/// Which event a message to the hidden window means.
fn event_for(msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<TrayEvent> {
    match msg {
        WM_HOTKEY if wparam == HOTKEY_ID as WPARAM => Some(TrayEvent::NewLink),
        CALLBACK => match (lparam & 0xffff) as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONUP => Some(TrayEvent::Show),
            _ => None,
        },
        _ => None,
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(event) = event_for(msg, wparam, lparam) {
        EVENTS.with(|e| e.borrow_mut().push(event));
        return 0;
    }
    // SAFETY: forwarding the arguments the system passed in.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn take_events() -> Vec<TrayEvent> {
    EVENTS.with(|e| std::mem::take(&mut *e.borrow_mut()))
}

/// A hidden message-only window on this thread whose messages land in [`EVENTS`].
fn message_window() -> Option<HWND> {
    let class: Vec<u16> = "RemotePlayForeverTray\0".encode_utf16().collect();
    // SAFETY: plain Win32 calls with valid, NUL-terminated strings; a second RegisterClassW
    // of the same class fails harmlessly.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    (!hwnd.is_null()).then_some(hwnd)
}

/// Copy `text` into a fixed UTF-16 field, cut to fit, always NUL-terminated.
fn fill(field: &mut [u16], text: &str) {
    let Some(room) = field.len().checked_sub(1) else {
        return;
    };
    let mut len = 0;
    for (slot, unit) in field.iter_mut().zip(text.encode_utf16().take(room)) {
        *slot = unit;
        len += 1;
    }
    // Do not leave half of a surrogate pair at the cut.
    if len > 0 && (0xd800..0xdc00).contains(&field[len - 1]) {
        len -= 1;
    }
    field[len] = 0;
}

/// The icon in the notification area plus the hotkey. Both go away on drop.
pub struct Tray {
    hwnd: HWND,
    hotkey: bool,
}

impl Tray {
    /// Show the icon with `tooltip` and register the hotkey. [`Tray::has_hotkey`] says
    /// whether the hotkey could be had: another program may own it.
    pub fn new(tooltip: &str) -> Option<Self> {
        let hwnd = message_window()?;
        // SAFETY: plain Win32 calls on the window just created.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            // The exe's own icon (resource 1), or the stock one in builds without resources.
            let mut icon = LoadIconW(instance, 1 as _);
            if icon.is_null() {
                icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
            }
            let mut data = Self::data(hwnd);
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            data.uCallbackMessage = CALLBACK;
            data.hIcon = icon;
            fill(&mut data.szTip, tooltip);
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                DestroyWindow(hwnd);
                return None;
            }
            let hotkey = RegisterHotKey(
                hwnd,
                HOTKEY_ID,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                HOTKEY_VK,
            ) != 0;
            Some(Self { hwnd, hotkey })
        }
    }

    fn data(hwnd: HWND) -> NOTIFYICONDATAW {
        // SAFETY: NOTIFYICONDATAW is plain data; zero is a valid starting value.
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = ICON_ID;
        data
    }

    /// Whether the hotkey is registered.
    pub fn has_hotkey(&self) -> bool {
        self.hotkey
    }

    /// Show a short notification next to the icon.
    pub fn notify(&self, title: &str, text: &str) {
        let mut data = Self::data(self.hwnd);
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        fill(&mut data.szInfoTitle, title);
        fill(&mut data.szInfo, text);
        // SAFETY: the icon was added in `new` with the same window and id.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    /// Clicks and hotkey presses since the last call.
    pub fn events(&self) -> Vec<TrayEvent> {
        take_events()
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let data = Self::data(self.hwnd);
        // SAFETY: undoing what `new` set up on the window it created.
        unsafe {
            if self.hotkey {
                UnregisterHotKey(self.hwnd, HOTKEY_ID);
            }
            Shell_NotifyIconW(NIM_DELETE, &data);
            DestroyWindow(self.hwnd);
        }
        EVENTS.with(|e| e.borrow_mut().clear());
    }
}

/// Hide the top-level window `hwnd`, or show it restored and in front.
pub fn set_window_visible(hwnd: isize, visible: bool) {
    let hwnd = hwnd as HWND;
    // SAFETY: ShowWindow and friends accept any handle and fail on a stale one.
    unsafe {
        if !visible {
            ShowWindow(hwnd, SW_HIDE);
            return;
        }
        ShowWindow(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_on_the_icon_and_our_hotkey_become_events() {
        assert_eq!(
            event_for(CALLBACK, 0, WM_LBUTTONUP as LPARAM),
            Some(TrayEvent::Show)
        );
        assert_eq!(
            event_for(CALLBACK, 0, WM_RBUTTONUP as LPARAM),
            Some(TrayEvent::Show)
        );
        // NOTIFYICON_VERSION_4 puts the icon id in the high word.
        assert_eq!(
            event_for(CALLBACK, 0, (1 << 16 | WM_LBUTTONDBLCLK) as LPARAM),
            Some(TrayEvent::Show)
        );
        assert_eq!(event_for(CALLBACK, 0, 0x0200 /* WM_MOUSEMOVE */), None);
        assert_eq!(
            event_for(WM_HOTKEY, HOTKEY_ID as WPARAM, 0),
            Some(TrayEvent::NewLink)
        );
        assert_eq!(event_for(WM_HOTKEY, 7, 0), None);
    }

    #[test]
    fn messages_to_the_hidden_window_queue_events_in_order() {
        use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;
        let hwnd = message_window().expect("message-only window");
        // SAFETY: SendMessageW runs the window procedure on this thread before returning.
        unsafe {
            SendMessageW(hwnd, CALLBACK, 0, WM_LBUTTONUP as LPARAM);
            SendMessageW(hwnd, 0x0200, 0, 0); // WM_MOUSEMOVE: not ours
            SendMessageW(hwnd, WM_HOTKEY, HOTKEY_ID as WPARAM, 0);
            SendMessageW(hwnd, CALLBACK, 0, 0x0200); // hovering the icon
        }
        assert_eq!(take_events(), [TrayEvent::Show, TrayEvent::NewLink]);
        assert!(take_events().is_empty());
        // SAFETY: the window was created above on this thread.
        unsafe { DestroyWindow(hwnd) };
    }

    #[test]
    #[ignore = "needs a desktop with a notification area; run by hand"]
    fn the_icon_and_hotkey_can_be_set_up_and_removed() {
        let tray = Tray::new("RemotePlayForever test").expect("tray icon");
        assert!(tray.has_hotkey(), "Ctrl+Alt+I is taken by another program");
        tray.notify("RemotePlayForever", "test");
        assert!(tray.events().is_empty());
        drop(tray);
    }

    #[test]
    fn text_is_cut_to_the_field_and_terminated() {
        let mut field = [0xffffu16; 5];
        fill(&mut field, "abcdefgh");
        assert_eq!(field, [97, 98, 99, 100, 0]);
        fill(&mut field, "ab");
        assert_eq!(&field[..3], [97, 98, 0]);
        // A surrogate pair that does not fit whole is dropped, not split.
        fill(&mut field, "abc\u{1F3AE}");
        assert_eq!(&field[..4], [97, 98, 99, 0]);
        fill(&mut [], "x");
    }
}
