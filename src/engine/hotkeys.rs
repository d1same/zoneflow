use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
    VK_DOWN, VK_LEFT, VK_OEM_3, VK_RIGHT, VK_UP,
};

use crate::model::geometry::Direction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    OpenEditor,
    ArrangeWorkspace,
    RestoreZones,
    MoveZone(Direction),
    SpanZone(Direction),
    JumpToZone(usize), // 0..8 -> Zones 1..9
}

const ID_OPEN_EDITOR: i32 = 100;
const ID_ARRANGE: i32 = 101;
const ID_RESTORE: i32 = 102;
const ID_MOVE_LEFT: i32 = 110;
const ID_MOVE_RIGHT: i32 = 111;
const ID_MOVE_UP: i32 = 112;
const ID_MOVE_DOWN: i32 = 113;
const ID_SPAN_LEFT: i32 = 120;
const ID_SPAN_RIGHT: i32 = 121;
const ID_SPAN_UP: i32 = 122;
const ID_SPAN_DOWN: i32 = 123;
const ID_JUMP_BASE: i32 = 200; // 200..208 -> digits 1..9

pub struct HotkeyManager {
    hwnd: HWND,
    registered_ids: Vec<i32>,
}

impl HotkeyManager {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            registered_ids: Vec::new(),
        }
    }

    pub fn sync(&mut self, enabled: bool) {
        self.unregister_all();
        // Always register Open Editor shortcut (Win+Shift+~)
        self.try_register(ID_OPEN_EDITOR, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, VK_OEM_3.0 as u32);

        if !enabled {
            return;
        }

        let win_alt = MOD_WIN | MOD_ALT | MOD_NOREPEAT;
        let win_alt_shift = MOD_WIN | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;

        self.try_register(ID_ARRANGE, win_alt, b'A' as u32);
        self.try_register(ID_RESTORE, win_alt, b'R' as u32);

        self.try_register(ID_MOVE_LEFT, win_alt, VK_LEFT.0 as u32);
        self.try_register(ID_MOVE_RIGHT, win_alt, VK_RIGHT.0 as u32);
        self.try_register(ID_MOVE_UP, win_alt, VK_UP.0 as u32);
        self.try_register(ID_MOVE_DOWN, win_alt, VK_DOWN.0 as u32);

        self.try_register(ID_SPAN_LEFT, win_alt_shift, VK_LEFT.0 as u32);
        self.try_register(ID_SPAN_RIGHT, win_alt_shift, VK_RIGHT.0 as u32);
        self.try_register(ID_SPAN_UP, win_alt_shift, VK_UP.0 as u32);
        self.try_register(ID_SPAN_DOWN, win_alt_shift, VK_DOWN.0 as u32);

        for digit in 0..9 {
            let vk = (b'1' + digit as u8) as u32;
            self.try_register(ID_JUMP_BASE + digit, win_alt, vk);
        }
    }

    fn try_register(&mut self, id: i32, mods: HOT_KEY_MODIFIERS, vk: u32) {
        if unsafe { RegisterHotKey(Some(self.hwnd), id, mods, vk) }.is_ok() {
            self.registered_ids.push(id);
        }
    }

    pub fn unregister_all(&mut self) {
        for id in self.registered_ids.drain(..) {
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), id);
            }
        }
    }

    pub fn decode(id: i32) -> Option<HotkeyAction> {
        match id {
            ID_OPEN_EDITOR => Some(HotkeyAction::OpenEditor),
            ID_ARRANGE => Some(HotkeyAction::ArrangeWorkspace),
            ID_RESTORE => Some(HotkeyAction::RestoreZones),
            ID_MOVE_LEFT => Some(HotkeyAction::MoveZone(Direction::Left)),
            ID_MOVE_RIGHT => Some(HotkeyAction::MoveZone(Direction::Right)),
            ID_MOVE_UP => Some(HotkeyAction::MoveZone(Direction::Up)),
            ID_MOVE_DOWN => Some(HotkeyAction::MoveZone(Direction::Down)),
            ID_SPAN_LEFT => Some(HotkeyAction::SpanZone(Direction::Left)),
            ID_SPAN_RIGHT => Some(HotkeyAction::SpanZone(Direction::Right)),
            ID_SPAN_UP => Some(HotkeyAction::SpanZone(Direction::Up)),
            ID_SPAN_DOWN => Some(HotkeyAction::SpanZone(Direction::Down)),
            n if (ID_JUMP_BASE..ID_JUMP_BASE + 9).contains(&n) => {
                Some(HotkeyAction::JumpToZone((n - ID_JUMP_BASE) as usize))
            }
            _ => None,
        }
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        self.unregister_all();
    }
}
