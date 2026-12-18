use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_MBUTTON, VK_MENU,
    VK_RBUTTON, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW,
    EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, HHOOK, KBDLLHOOKSTRUCT, MSLLHOOKSTRUCT,
    OBJID_WINDOW, PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_KEYDOWN, WM_KEYUP,
    WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

// Custom messages posted from hooks to the daemon's hidden window
pub const WM_APP_DRAG_START: u32 = WM_APP + 10;
pub const WM_APP_DRAG_END: u32 = WM_APP + 11;
pub const WM_APP_DRAG_MOVE: u32 = WM_APP + 12;
pub const WM_APP_MODIFIER_CHANGED: u32 = WM_APP + 13;
pub const WM_APP_MOUSE_TOGGLE: u32 = WM_APP + 14;
pub const WM_APP_WINDOW_SHOWN: u32 = WM_APP + 15;
pub const WM_APP_WINDOW_DESTROYED: u32 = WM_APP + 16;
pub const WM_APP_TRAY_ICON: u32 = WM_APP + 20;

// Lock-free shared hook state (read/written in <50µs inside LL hooks)
static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static IS_DRAGGING: AtomicBool = AtomicBool::new(false);
static SHIFT_DOWN: AtomicBool = AtomicBool::new(false);
static CTRL_DOWN: AtomicBool = AtomicBool::new(false);
static ALT_DOWN: AtomicBool = AtomicBool::new(false);
static CURSOR_X: AtomicI32 = AtomicI32::new(0);
static CURSOR_Y: AtomicI32 = AtomicI32::new(0);
static LAST_POSTED_X: AtomicI32 = AtomicI32::new(i32::MIN);
static LAST_POSTED_Y: AtomicI32 = AtomicI32::new(i32::MIN);

pub fn is_shift_down() -> bool {
    SHIFT_DOWN.load(Ordering::Relaxed)
        || unsafe { (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 }
}

pub fn is_ctrl_down() -> bool {
    CTRL_DOWN.load(Ordering::Relaxed)
        || unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 }
}

pub fn is_alt_down() -> bool {
    ALT_DOWN.load(Ordering::Relaxed)
        || unsafe { (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 }
}

pub fn set_dragging_active(active: bool) {
    IS_DRAGGING.store(active, Ordering::Relaxed);
    if !active {
        LAST_POSTED_X.store(i32::MIN, Ordering::Relaxed);
        LAST_POSTED_Y.store(i32::MIN, Ordering::Relaxed);
    }
}

pub fn last_cursor_pos() -> (i32, i32) {
    (
        CURSOR_X.load(Ordering::Relaxed),
        CURSOR_Y.load(Ordering::Relaxed),
    )
}

pub struct HookGuard {
    kb_hook: HHOOK,
    mouse_hook: HHOOK,
    move_event_hook: HWINEVENTHOOK,
    location_event_hook: HWINEVENTHOOK,
    show_event_hook: HWINEVENTHOOK,
    destroy_event_hook: HWINEVENTHOOK,
}

impl HookGuard {
    pub fn install(daemon_hwnd: HWND) -> Result<Self, String> {
        TARGET_HWND.store(daemon_hwnd.0 as isize, Ordering::SeqCst);

        SHIFT_DOWN.store(
            unsafe { (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 },
            Ordering::Relaxed,
        );
        CTRL_DOWN.store(
            unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 },
            Ordering::Relaxed,
        );
        ALT_DOWN.store(
            unsafe { (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 },
            Ordering::Relaxed,
        );

        let kb_hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_ll_proc), None, 0) }
            .map_err(|e| format!("SetWindowsHookExW(WH_KEYBOARD_LL) failed: {e}"))?;

        let mouse_hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_ll_proc), None, 0) }
            .map_err(|e| {
                unsafe {
                    let _ = UnhookWindowsHookEx(kb_hook);
                }
                format!("SetWindowsHookExW(WH_MOUSE_LL) failed: {e}")
            })?;

        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let move_event_hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MOVESIZESTART,
                EVENT_SYSTEM_MOVESIZEEND,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            )
        };
        let location_event_hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            )
        };
        let show_event_hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            )
        };
        let destroy_event_hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_DESTROY,
                EVENT_OBJECT_DESTROY,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            )
        };

        Ok(Self {
            kb_hook,
            mouse_hook,
            move_event_hook,
            location_event_hook,
            show_event_hook,
            destroy_event_hook,
        })
    }
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.kb_hook.is_invalid() {
                let _ = UnhookWindowsHookEx(self.kb_hook);
            }
            if !self.mouse_hook.is_invalid() {
                let _ = UnhookWindowsHookEx(self.mouse_hook);
            }
            if !self.move_event_hook.is_invalid() {
                let _ = UnhookWinEvent(self.move_event_hook);
            }
            if !self.location_event_hook.is_invalid() {
                let _ = UnhookWinEvent(self.location_event_hook);
            }
            if !self.show_event_hook.is_invalid() {
                let _ = UnhookWinEvent(self.show_event_hook);
            }
            if !self.destroy_event_hook.is_invalid() {
                let _ = UnhookWinEvent(self.destroy_event_hook);
            }
        }
        TARGET_HWND.store(0, Ordering::SeqCst);
    }
}

#[inline]
fn post_to_daemon(msg: u32, wparam: usize, lparam: isize) {
    let raw = TARGET_HWND.load(Ordering::Relaxed);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut c_void)), msg, WPARAM(wparam), LPARAM(lparam));
        }
    }
}

unsafe extern "system" fn keyboard_ll_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && lparam.0 != 0 {
        let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

        if is_down || is_up {
            let vk = kb.vkCode as u16;
            let mut changed = false;
            if vk == VK_SHIFT.0 || vk == VK_LSHIFT.0 || vk == VK_RSHIFT.0 {
                let prev = SHIFT_DOWN.swap(is_down, Ordering::Relaxed);
                changed = prev != is_down;
            } else if vk == VK_CONTROL.0 || vk == VK_LCONTROL.0 || vk == VK_RCONTROL.0 {
                let prev = CTRL_DOWN.swap(is_down, Ordering::Relaxed);
                changed = prev != is_down;
            } else if vk == VK_MENU.0 || vk == VK_LMENU.0 || vk == VK_RMENU.0 {
                let prev = ALT_DOWN.swap(is_down, Ordering::Relaxed);
                changed = prev != is_down;
            }

            if changed && IS_DRAGGING.load(Ordering::Relaxed) {
                post_to_daemon(WM_APP_MODIFIER_CHANGED, vk as usize, is_down as isize);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn mouse_ll_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam.0 != 0 {
        let ms = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let x = ms.pt.x;
        let y = ms.pt.y;
        CURSOR_X.store(x, Ordering::Relaxed);
        CURSOR_Y.store(y, Ordering::Relaxed);

        if IS_DRAGGING.load(Ordering::Relaxed) {
            let msg = wparam.0 as u32;
            match msg {
                WM_MOUSEMOVE => {
                    let lx = LAST_POSTED_X.load(Ordering::Relaxed);
                    let ly = LAST_POSTED_Y.load(Ordering::Relaxed);
                    if (x - lx).abs() >= 3 || (y - ly).abs() >= 3 {
                        LAST_POSTED_X.store(x, Ordering::Relaxed);
                        LAST_POSTED_Y.store(y, Ordering::Relaxed);
                        post_to_daemon(WM_APP_DRAG_MOVE, x as u32 as usize, y as isize);
                    }
                }
                WM_RBUTTONDOWN => {
                    post_to_daemon(WM_APP_MOUSE_TOGGLE, VK_RBUTTON.0 as usize, 1);
                }
                WM_MBUTTONDOWN => {
                    post_to_daemon(WM_APP_MOUSE_TOGGLE, VK_MBUTTON.0 as usize, 1);
                }
                _ => {}
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if id_object != OBJID_WINDOW.0 || id_child != 0 || hwnd.0.is_null() {
        return;
    }
    let raw_hwnd = hwnd.0 as isize;
    match event {
        EVENT_SYSTEM_MOVESIZESTART => {
            post_to_daemon(WM_APP_DRAG_START, 0, raw_hwnd);
        }
        EVENT_SYSTEM_MOVESIZEEND => {
            post_to_daemon(WM_APP_DRAG_END, 0, raw_hwnd);
        }
        EVENT_OBJECT_LOCATIONCHANGE => {
            if IS_DRAGGING.load(Ordering::Relaxed) {
                let x = CURSOR_X.load(Ordering::Relaxed);
                let y = CURSOR_Y.load(Ordering::Relaxed);
                post_to_daemon(WM_APP_DRAG_MOVE, x as u32 as usize, y as isize);
            }
        }
        EVENT_OBJECT_SHOW => {
            post_to_daemon(WM_APP_WINDOW_SHOWN, 0, raw_hwnd);
        }
        EVENT_OBJECT_DESTROY => {
            post_to_daemon(WM_APP_WINDOW_DESTROYED, 0, raw_hwnd);
        }
        _ => {}
    }
}
