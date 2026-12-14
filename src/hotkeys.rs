//! Global hotkeys via a low-level keyboard hook on a dedicated thread.
//!
//! Why a hook instead of RegisterHotKey: the hook lets us react *only* while Path of Exile 2
//! (or our own window) is in the foreground, so F5 etc. keep working in other programs.
//! The hook callback does nothing but a few integer comparisons and a channel send,
//! so it adds no measurable input latency.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock, RwLock};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    PriceCheck,
    Upgrade,
    RitualLoot,
    RevealMods,
    RuneRewards,
    Essences,
    Instilling,
    Dashboard,
    /// The game's character panel key (plain C) was pressed (not swallowed).
    CharacterPanel,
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
    ("PrintScreen", 0x2C),
    ("NumMul", 0x6A),
    ("NumAdd", 0x6B),
    ("NumSub", 0x6D),
    ("NumDec", 0x6E),
    ("NumDiv", 0x6F),
    ("<", 0xE2),
];

impl Hotkey {
    /// Parses strings like "Ctrl+Shift+F5", "F9", "Ctrl+E", "Ctrl+Shift+CapsLock".
    pub fn parse(s: &str) -> Result<Self, String> {
        let hk = Self::parse_keys(s)?;
        hk.validate()?;
        Ok(hk)
    }

    /// Like `parse`, without the rules of `validate`.
    pub fn parse_keys(s: &str) -> Result<Self, String> {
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
        Ok(hk)
    }

    /// Rules for keys that would get in the way of normal typing / the game.
    pub fn validate(&self) -> Result<(), String> {
        let hk = self;
        if !hk.ctrl && !hk.alt && is_plain_typing_key(hk.vk) {
            return Err("Buchstaben/Zahlen brauchen Ctrl oder Alt".into());
        }
        if hk.ctrl && !hk.alt && !hk.shift && hk.vk == 0x43 {
            return Err("Ctrl+C wird vom Spiel zum Kopieren benötigt".into());
        }
        if hk.ctrl && hk.alt && !hk.shift && hk.vk == 0x43 {
            return Err("Ctrl+Alt+C wird für die erweiterte Item-Beschreibung benötigt".into());
        }
        Ok(())
    }

    /// Like `display`, but with the key caps of the user's keyboard layout (e.g. "Ö" instead of "`").
    pub fn label(&self) -> String {
        let full = self.display();
        match local_key_name(self.vk) {
            Some(local) => {
                let base = key_name(self.vk);
                format!("{}{}", &full[..full.len() - base.len()], local)
            }
            None => full,
        }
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
    if let Some(hex) = upper.strip_prefix("VK0X") {
        return u32::from_str_radix(hex, 16).ok().filter(|v| *v > 0 && *v < 256);
    }
    KEY_NAMES.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, vk)| *vk)
}

/// Name of punctuation keys as printed on the user's keyboard (layout dependent).
fn local_key_name(vk: u32) -> Option<String> {
    if !(0xBA..=0xE2).contains(&vk) {
        return None;
    }
    unsafe {
        let scan = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
        if scan == 0 {
            return None;
        }
        let mut buf = [0u16; 32];
        let n = GetKeyNameTextW((scan << 16) as i32, &mut buf);
        let s = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        (!s.trim().is_empty()).then(|| s.trim().to_uppercase())
    }
}

fn is_modifier(vk: u32) -> bool {
    matches!(vk, 0x10 | 0x11 | 0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
}

fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { (GetAsyncKeyState(k.0 as i32) as u16 & 0x8000) != 0 }
}

/// Currently held modifiers (ctrl, shift, alt), for the live preview while recording.
pub fn held_modifiers() -> (bool, bool, bool) {
    (held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU))
}

// ---- recording a new hotkey ("press the keys you want") ---------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    Key(Hotkey),
    Cancelled,
}

/// Starts listening: the next key press (with held modifiers) is captured and not passed on.
pub fn start_recording() {
    if let Some(st) = STATE.get() {
        *st.recorded.lock().unwrap() = None;
        st.record_until.store(now_ms() + RECORD_TIMEOUT_MS, Ordering::Relaxed);
        st.recording.store(true, Ordering::Relaxed);
    }
}

pub fn cancel_recording() {
    if let Some(st) = STATE.get() {
        st.recording.store(false, Ordering::Relaxed);
        *st.recorded.lock().unwrap() = None;
    }
}

pub const RECORD_TIMEOUT_MS: u64 = 15_000;

fn now_ms() -> u64 {
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    EPOCH.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// A key press seen by the app window itself (fallback if the hook did not get it).
pub fn offer_recorded(hk: Hotkey) {
    if let Some(st) = STATE.get() {
        if st.recording.swap(false, Ordering::Relaxed) {
            *st.recorded.lock().unwrap() = Some(Recorded::Key(hk));
        }
    }
}

/// The captured key, once (afterwards recording is over).
pub fn take_recorded() -> Option<Recorded> {
    STATE.get().and_then(|st| st.recorded.lock().unwrap().take())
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
    recording: AtomicBool,
    /// now_ms() after which recording silently ends (e.g. window closed meanwhile)
    record_until: AtomicU64,
    recorded: Mutex<Option<Recorded>>,
}

static STATE: OnceLock<HookState> = OnceLock::new();

/// How often the keyboard hook is re-installed.
const REHOOK_MS: u32 = 15_000;

/// Installs the keyboard hook. Matching hotkeys are sent through `tx`.
pub fn start(tx: Sender<Action>) {
    let _ = STATE.set(HookState {
        bindings: RwLock::new(Vec::new()),
        tx,
        swallowed: std::array::from_fn(|_| AtomicBool::new(false)),
        only_in_game: AtomicBool::new(true),
        overlay_open: AtomicBool::new(false),
        recording: AtomicBool::new(false),
        record_until: AtomicU64::new(0),
        recorded: Mutex::new(None),
    });
    std::thread::Builder::new()
        .name("keyboard-hook".into())
        .spawn(|| unsafe {
            let module = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
            let install = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module, 0);
            let mut hook = match install() {
                Ok(h) => h,
                Err(e) => {
                    log::error!("keyboard hook failed: {e}");
                    return;
                }
            };
            // Windows silently removes a low-level hook that once answered too slowly (e.g. while the
            // PC is busy loading the game), and tools installed later (Discord, overlays) get the keys
            // first. Re-installing it regularly fixes both; it takes a few microseconds.
            let _ = SetTimer(None, 0, REHOOK_MS, None);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_TIMER {
                    let _ = UnhookWindowsHookEx(hook);
                    match install() {
                        Ok(h) => hook = h,
                        Err(e) => log::error!("keyboard hook re-install failed: {e}"),
                    }
                    continue;
                }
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
const VK_C_U: u32 = 0x43;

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
                // recording a new hotkey: capture the first non-modifier key, swallow it
                if is_down
                    && st.recording.load(Ordering::Relaxed)
                    && now_ms() > st.record_until.load(Ordering::Relaxed)
                {
                    st.recording.store(false, Ordering::Relaxed);
                }
                if is_down && st.recording.load(Ordering::Relaxed) && !is_modifier(vk) {
                    let rec = if vk == VK_ESCAPE_U {
                        Recorded::Cancelled
                    } else {
                        let (ctrl, shift, alt) = held_modifiers();
                        Recorded::Key(Hotkey { ctrl, shift, alt, vk })
                    };
                    log::info!("hotkey recorded via keyboard hook: {rec:?}");
                    *st.recorded.lock().unwrap() = Some(rec);
                    st.recording.store(false, Ordering::Relaxed);
                    slot.store(true, Ordering::Relaxed);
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
                    } else if vk == VK_C_U && held_modifiers() == (false, false, false) && crate::win::foreground_is_game() {
                        let _ = st.tx.send(Action::CharacterPanel);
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
    let (ctrl, shift, alt) = held_modifiers();
    let found = bindings
        .iter()
        .find(|(_, hk)| hk.vk == vk && hk.ctrl == ctrl && hk.shift == shift && hk.alt == alt)?;
    if st.only_in_game.load(Ordering::Relaxed) && found.0 != Action::Dashboard && !crate::win::foreground_is_game_or_own() {
        return None;
    }
    Some(found.0)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_roundtrip() {
        for s in ["Ctrl+E", "F5", "Ctrl+Shift+CapsLock", "Alt+Q", "Ctrl+NumAdd", "Shift+F12", "Ctrl+<", "Ctrl+VK0xe5"] {
            let hk = Hotkey::parse(s).unwrap_or_else(|e| panic!("{s}: {e}"));
            assert_eq!(Hotkey::parse(&hk.display()).unwrap(), hk, "{s}");
        }
        assert!(Hotkey::parse("E").is_err());
        assert!(Hotkey::parse("Ctrl+C").is_err());
    }
}