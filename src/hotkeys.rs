//! Global hotkeys via a low-level keyboard hook on a dedicated thread.
//!
//! Why a hook instead of RegisterHotKey: the hook lets us react *only* while Path of Exile 2
//! (or our own window) is in the foreground, so F5 etc. keep working in other programs.
//! The hook callback does nothing but a few integer comparisons and a channel send,
//! so it adds no measurable input latency.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{OnceLock, RwLock};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    PriceCheck,
    RitualLoot,
    RevealMods,
    RuneRewards,
    Instilling,
    Dashboard,
    /// Esc pressed while an overlay is open (not swallowed; the game still gets it).
    CloseOverlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub vk: u32,
}

const KEY_NAMES: &[(&str, u32)] = &[
    ("CapsLock", 0x14),
    ("Tab", 0x09),
    ("Space", 0x20),
    ("Enter", 0x0D),
    ("Backspace", 0x08),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Up", 0x26),
    ("Down", 0x28),
    ("Left", 0x25),
    ("Right", 0x27),
    ("`", 0xC0),
    ("-", 0xBD),
    ("=", 0xBB),
    ("[", 0xDB),
    ("]", 0xDD),
    ("\\", 0xDC),
    (";", 0xBA),
    ("'", 0xDE),
    (",", 0xBC),
    (".", 0xBE),
    ("/", 0xBF),
    ("Pause", 0x13),
    ("ScrollLock", 0x91),
];

impl Hotkey {
    /// Parses strings like "Ctrl+Shift+F5", "F9", "Ctrl+E", "Ctrl+Shift+CapsLock".
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut hk = Hotkey { ctrl: false, shift: false, alt: false, vk: 0 };
        let parts: Vec<&str> = s.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return Err("leer".into());
        }
        for (i, part) in parts.iter().enumerate() {
            let last = i == parts.len() - 1;
            let lower = part.to_ascii_lowercase();
            match lower.as_str() {
                "ctrl" | "strg" | "control" if !last => hk.ctrl = true,
                "shift" | "umschalt" if !last => hk.shift = true,
                "alt" if !last => hk.alt = true,
                _ if last => hk.vk = key_from_name(part).ok_or_else(|| format!("Unbekannte Taste \"{part}\""))?,
                _ => return Err(format!("Unbekannter Modifier \"{part}\"")),
            }
        }
        if !hk.ctrl && !hk.alt && is_plain_typing_key(hk.vk) {
            return Err("Buchstaben/Zahlen brauchen Ctrl oder Alt".into());
        }
        if hk.ctrl && !hk.alt && !hk.shift && hk.vk == 0x43 {
            return Err("Ctrl+C wird vom Spiel zum Kopieren benötigt".into());
        }
        Ok(hk)
    }

    pub fn display(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        s.push_str(&key_name(self.vk));
        s
    }
}

fn is_plain_typing_key(vk: u32) -> bool {
    (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) || vk == 0x20 || vk == 0x0D
}

fn key_from_name(name: &str) -> Option<u32> {
    let upper = name.to_ascii_uppercase();
    if let Some(n) = upper.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    }
    if let Some(n) = upper.strip_prefix("NUM").and_then(|n| n.parse::<u32>().ok()) {
        if n <= 9 {
            return Some(0x60 + n);
        }
    }
    if upper.len() == 1 {
        let c = upper.as_bytes()[0];
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    KEY_NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, vk)| *vk)
}

pub fn key_name(vk: u32) -> String {
    match vk {
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        _ => KEY_NAMES
            .iter()
            .find(|(_, v)| *v == vk)
            .map(|(n, _)| n.to_string())
            .unwrap_or_else(|| format!("VK{vk:#x}")),
    }
}

// ---------------------------------------------------------------------------------------------

struct HookState {
    bindings: RwLock<Vec<(Action, Hotkey)>>,
    tx: Sender<Action>,
    /// keys whose key-down we swallowed (so we also swallow their key-up / auto-repeat)
    swallowed: [AtomicBool; 256],
    only_in_game: AtomicBool,
    overlay_open: AtomicBool,
}

static STATE: OnceLock<HookState> = OnceLock::new();

/// Installs the keyboard hook. Matching hotkeys are sent through `tx`.
pub fn start(tx: Sender<Action>) {
    let _ = STATE.set(HookState {
        bindings: RwLock::new(Vec::new()),
        tx,
        swallowed: std::array::from_fn(|_| AtomicBool::new(false)),
        only_in_game: AtomicBool::new(true),
        overlay_open: AtomicBool::new(false),
    });
    std::thread::Builder::new()
        .name("keyboard-hook".into())
        .spawn(|| unsafe {
            let module = GetModuleHandleW(None).ok();
            let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module.map(|m| HINSTANCE(m.0)), 0);
            if let Err(e) = &hook {
                log::error!("keyboard hook failed: {e}");
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .expect("spawn hook thread");
}

/// Replaces the active bindings; returns human readable errors for invalid ones.
pub fn set_bindings(list: &[(Action, &str)], only_in_game: bool) -> Vec<String> {
    let mut errors = Vec::new();
    let mut parsed: Vec<(Action, Hotkey)> = Vec::new();
    for (action, text) in list {
        if text.trim().is_empty() {
            continue;
        }
        match Hotkey::parse(text) {
            Ok(hk) => {
                if let Some((other, _)) = parsed.iter().find(|(_, h)| *h == hk) {
                    errors.push(format!("{} ist doppelt belegt ({:?} / {:?})", hk.display(), other, action));
                } else {
                    parsed.push((*action, hk));
                }
            }
            Err(e) => errors.push(format!("{action:?}: {e}")),
        }
    }
    if let Some(st) = STATE.get() {
        *st.bindings.write().unwrap() = parsed;
        st.only_in_game.store(only_in_game, Ordering::Relaxed);
    }
    errors
}

pub fn set_overlay_open(open: bool) {
    if let Some(st) = STATE.get() {
        st.overlay_open.store(open, Ordering::Relaxed);
    }
}

const VK_ESCAPE_U: u32 = 0x1B;

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        if let Some(st) = STATE.get() {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let injected = (kb.flags.0 & LLKHF_INJECTED.0) != 0;
            let vk = kb.vkCode;
            let msg = wparam.0 as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

            if !injected && vk < 256 {
                let slot = &st.swallowed[vk as usize];
                if is_up && slot.swap(false, Ordering::Relaxed) {
                    return LRESULT(1);
                }
                if is_down {
                    if slot.load(Ordering::Relaxed) {
                        return LRESULT(1); // auto-repeat of a swallowed hotkey
                    }
                    if vk == VK_ESCAPE_U && st.overlay_open.load(Ordering::Relaxed) {
                        let _ = st.tx.send(Action::CloseOverlay);
                    } else if let Some(action) = match_binding(st, vk) {
                        slot.store(true, Ordering::Relaxed);
                        let _ = st.tx.send(action);
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe fn match_binding(st: &HookState, vk: u32) -> Option<Action> {
    let bindings = st.bindings.try_read().ok()?;
    // fast path: most key presses match no binding at all
    if !bindings.iter().any(|(_, hk)| hk.vk == vk) {
        return None;
    }
    let held = |k: VIRTUAL_KEY| (GetAsyncKeyState(k.0 as i32) as u16 & 0x8000) != 0;
    let (ctrl, shift, alt) = (held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU));
    let found = bindings
        .iter()
        .find(|(_, hk)| hk.vk == vk && hk.ctrl == ctrl && hk.shift == shift && hk.alt == alt)?;
    if st.only_in_game.load(Ordering::Relaxed) && found.0 != Action::Dashboard && !crate::win::foreground_is_game_or_own() {
        return None;
    }
    Some(found.0)
}
