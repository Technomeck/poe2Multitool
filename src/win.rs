//! Thin Win32 helpers: game window detection, overlay window placement,
//! clipboard, synthetic key input, single-instance handling.

use std::sync::atomic::{AtomicIsize, Ordering};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A window handle that can be sent between threads (Win32 handles are plain integers).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Hwnd(pub isize);

impl Hwnd {
    pub fn raw(self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

/// Our own top-level window (set once at startup).
static OWN_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn set_own_hwnd(h: Hwnd) {
    OWN_HWND.store(h.0, Ordering::Relaxed);
}

pub fn own_hwnd() -> Hwnd {
    Hwnd(OWN_HWND.load(Ordering::Relaxed))
}

fn wide_buf_to_string(buf: &[u16], len: i32) -> String {
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

fn class_and_title(h: HWND) -> (String, String) {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    let class = wide_buf_to_string(&buf, n);
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    let title = wide_buf_to_string(&buf, n);
    (class, title)
}

fn is_game(h: HWND) -> bool {
    if h.0.is_null() {
        return false;
    }
    let (class, title) = class_and_title(h);
    class == "POEWindowClass" || title.starts_with("Path of Exile 2")
}

/// The Path of Exile 2 main window, if running.
pub fn game_window() -> Option<Hwnd> {
    let fg = unsafe { GetForegroundWindow() };
    if is_game(fg) {
        return Some(Hwnd(fg.0 as isize));
    }
    unsafe {
        if let Ok(h) = FindWindowW(w!("POEWindowClass"), PCWSTR::null()) {
            if !h.0.is_null() {
                return Some(Hwnd(h.0 as isize));
            }
        }
        if let Ok(h) = FindWindowW(PCWSTR::null(), w!("Path of Exile 2")) {
            if !h.0.is_null() {
                return Some(Hwnd(h.0 as isize));
            }
        }
    }
    None
}

/// Cached foreground check used by the keyboard hook (called on every key press,
/// so it avoids the string work when the foreground window did not change).
pub fn foreground_is_game_or_own() -> bool {
    static LAST_FG: AtomicIsize = AtomicIsize::new(0);
    static LAST_RES: AtomicIsize = AtomicIsize::new(0);
    let fg = unsafe { GetForegroundWindow() };
    let fg_i = fg.0 as isize;
    if fg_i == own_hwnd().0 && fg_i != 0 {
        return true;
    }
    if LAST_FG.load(Ordering::Relaxed) == fg_i {
        return LAST_RES.load(Ordering::Relaxed) == 1;
    }
    let res = is_game(fg);
    LAST_FG.store(fg_i, Ordering::Relaxed);
    LAST_RES.store(res as isize, Ordering::Relaxed);
    res
}

/// Client area of a window in screen coordinates (physical pixels).
pub fn client_rect(h: Hwnd) -> Option<Rect> {
    unsafe {
        let mut rc = RECT::default();
        GetClientRect(h.raw(), &mut rc).ok()?;
        let mut pt = POINT { x: 0, y: 0 };
        let _ = ClientToScreen(h.raw(), &mut pt);
        Some(Rect { x: pt.x, y: pt.y, w: rc.right - rc.left, h: rc.bottom - rc.top })
    }
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

/// Work area + DPI scale of the monitor containing the point.
pub fn monitor_at(x: i32, y: i32) -> (Rect, f32) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let r = mi.rcWork;
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (
            Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top },
            dx as f32 / 96.0,
        )
    }
}

// ---------------------------------------------------------------------------------------------
// Our window: switch between "dashboard" (normal app window) and "overlay" (topmost, no focus)
// ---------------------------------------------------------------------------------------------

pub fn set_overlay_style(h: Hwnd, overlay: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(h.raw(), GWL_EXSTYLE);
        let overlay_bits = (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0) as isize;
        let new_ex = if overlay {
            (ex | overlay_bits) & !(WS_EX_APPWINDOW.0 as isize)
        } else {
            (ex & !overlay_bits) | WS_EX_APPWINDOW.0 as isize
        };
        if new_ex != ex {
            SetWindowLongPtrW(h.raw(), GWL_EXSTYLE, new_ex);
        }
    }
}

/// Lets mouse clicks pass through the overlay to the game below.
pub fn set_click_through(h: Hwnd, on: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(h.raw(), GWL_EXSTYLE);
        let bits = (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) as isize;
        let new_ex = if on { ex | bits } else { ex & !bits };
        if new_ex != ex {
            SetWindowLongPtrW(h.raw(), GWL_EXSTYLE, new_ex);
        }
        if on {
            // a layered window can stay invisible until its opacity is set
            let _ = SetLayeredWindowAttributes(h.raw(), COLORREF(0), 255, LWA_ALPHA);
        }
    }
}

/// Moves/resizes and shows the window without blocking the calling thread.
pub fn show_at(h: Hwnd, r: Rect, overlay: bool) {
    unsafe {
        // a minimized window would stay minimized with SW_SHOW: restore it first
        if IsIconic(h.raw()).as_bool() {
            let _ = ShowWindow(h.raw(), SW_RESTORE);
        }
        set_overlay_style(h, overlay);
        let after = if overlay { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let mut flags = SWP_ASYNCWINDOWPOS | SWP_FRAMECHANGED | SWP_SHOWWINDOW;
        if overlay {
            flags |= SWP_NOACTIVATE;
        }
        let _ = SetWindowPos(h.raw(), Some(after), r.x, r.y, r.w, r.h, flags);
        let _ = ShowWindowAsync(h.raw(), if overlay { SW_SHOWNOACTIVATE } else { SW_SHOW });
        if !overlay {
            let _ = SetForegroundWindow(h.raw());
        }
    }
}

/// Outer window rectangle (screen, physical pixels).
pub fn window_rect(h: Hwnd) -> Option<Rect> {
    unsafe {
        let mut rc = RECT::default();
        GetWindowRect(h.raw(), &mut rc).ok()?;
        Some(Rect { x: rc.left, y: rc.top, w: rc.right - rc.left, h: rc.bottom - rc.top })
    }
}

/// Moves/resizes immediately (used while the user drags the title bar or an edge).
pub fn move_resize(h: Hwnd, r: Rect) {
    unsafe {
        let _ = SetWindowPos(h.raw(), None, r.x, r.y, r.w, r.h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub fn hide(h: Hwnd) {
    unsafe {
        let _ = ShowWindowAsync(h.raw(), SW_HIDE);
    }
}

pub fn minimize(h: Hwnd) {
    unsafe {
        let _ = ShowWindowAsync(h.raw(), SW_MINIMIZE);
    }
}

pub fn focus_game() {
    if let Some(g) = game_window() {
        unsafe {
            let _ = SetForegroundWindow(g.raw());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clipboard + key input (item copy)
// ---------------------------------------------------------------------------------------------

pub fn clipboard_seq() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

pub fn read_clipboard_text() -> Option<String> {
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        // the clipboard may briefly be locked by the game right after copying
        let mut opened = false;
        for _ in 0..10 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if !opened {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(hglobal);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

fn key_input(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

pub fn key_down(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

fn send_keys(seq: &[INPUT]) {
    unsafe {
        SendInput(seq, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Presses the keys for Ctrl+C (or Ctrl+Alt+C for the advanced item description) in the foreground window.
/// Respects modifiers the user is still physically holding from the hotkey.
/// Returns true if Alt was pressed by us: it is still down and has to be released.
fn send_copy(advanced: bool) -> bool {
    const VK_C: u16 = 0x43;
    let ctrl_held = key_down(VK_CONTROL.0);
    let shift_held = key_down(VK_SHIFT.0);
    let press_alt = advanced && !key_down(VK_MENU.0);
    let mut seq = Vec::with_capacity(8);
    if shift_held {
        // Shift+Ctrl+C would not copy in game
        seq.push(key_input(VK_SHIFT.0, true));
    }
    if !ctrl_held {
        seq.push(key_input(VK_CONTROL.0, false));
    }
    if press_alt {
        seq.push(key_input(VK_MENU.0, false));
    }
    seq.push(key_input(VK_C, false));
    seq.push(key_input(VK_C, true));
    if !ctrl_held {
        seq.push(key_input(VK_CONTROL.0, true));
    }
    send_keys(&seq);
    press_alt
}

/// In the game Alt does two things: it shows the advanced description, which we copy, and it pins the
/// item's popup ("pin_popups" in its settings), which nobody asked for. A second tap takes the pin away;
/// if the player had pinned the popup before, it is pinned again afterwards.
/// The game looks at the keys once per frame, so the presses must not be too short.
fn undo_pin() {
    const FRAMES: std::time::Duration = std::time::Duration::from_millis(45);
    std::thread::sleep(FRAMES);
    // not while the player is using Alt, and never into another program (Alt opens menus there)
    if key_down(VK_MENU.0) || !is_game(unsafe { GetForegroundWindow() }) {
        return;
    }
    send_keys(&[key_input(VK_MENU.0, false)]);
    std::thread::sleep(FRAMES);
    send_keys(&[key_input(VK_MENU.0, true)]);
}

/// Copies the item under the cursor and returns the clipboard text, or None if nothing was copied.
pub fn copy_item_text(advanced: bool) -> Option<String> {
    let before = clipboard_seq();
    let alt = send_copy(advanced);
    let start = std::time::Instant::now();
    let mut copied = false;
    while !copied && start.elapsed() < std::time::Duration::from_millis(500) {
        std::thread::sleep(std::time::Duration::from_millis(15));
        copied = clipboard_seq() != before;
    }
    if copied {
        // give the game a moment to finish writing
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let text = if copied { read_clipboard_text() } else { None };
    if alt {
        // at least one frame of the game has seen the key by now
        send_keys(&[key_input(VK_MENU.0, true)]);
        if text.is_some() {
            // the price does not have to wait for this
            std::thread::spawn(undo_pin);
        } else {
            undo_pin();
        }
    }
    text
}

pub fn open_url(url: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

// ---------------------------------------------------------------------------------------------
// Single instance: the second start signals the running one to show its dashboard.
// ---------------------------------------------------------------------------------------------

/// Names of the single-instance objects; an RC build has its own, so it can run next to the normal app.
fn instance_object(kind: &str) -> HSTRING {
    match crate::updater::RC {
        Some(rc) => HSTRING::from(format!("Local\\PoE2MultiTool_BETA_{rc}_{kind}")),
        None => HSTRING::from(format!("Local\\PoE2MultiTool_{kind}")),
    }
}

/// Returns false if another instance is already running (and signals it).
pub fn acquire_single_instance() -> bool {
    unsafe {
        let m = CreateMutexW(None, true, &instance_object("SingleInstance"));
        if m.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, &instance_object("ShowDashboard")) {
                let _ = SetEvent(ev);
                let _ = CloseHandle(ev);
            }
            return false;
        }
        // keep the mutex handle alive for the whole process lifetime
        std::mem::forget(m);
        true
    }
}

/// Calls `on_signal` whenever another instance asks us to show the dashboard.
pub fn spawn_activation_listener(on_signal: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("activation".into())
        .spawn(move || unsafe {
            let Ok(ev) = CreateEventW(None, false, false, &instance_object("ShowDashboard")) else { return };
            loop {
                if WaitForSingleObject(ev, INFINITE) == WAIT_OBJECT_0 {
                    on_signal();
                } else {
                    break;
                }
            }
        })
        .ok();
}

/// Full path of the program that owns the window (e.g. the game's exe).
pub fn process_path(h: Hwnd) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h.raw(), Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(proc);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Local time now as (year, month, day, hour, minute, second).
pub fn local_time() -> (i64, i64, i64, i64, i64, i64) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (t.wYear as i64, t.wMonth as i64, t.wDay as i64, t.wHour as i64, t.wMinute as i64, t.wSecond as i64)
}

/// Plays a sound file (whatever Windows can play) and returns when it is over; at most 30 seconds.
pub fn play_sound(file: &std::path::Path, volume: f32) -> Result<(), String> {
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::{MediaPlaybackState, MediaPlayer};
    use windows::Storage::StorageFile;
    let run = || -> windows::core::Result<()> {
        let source = MediaSource::CreateFromStorageFile(&StorageFile::GetFileFromPathAsync(&HSTRING::from(file.as_os_str()))?.get()?)?;
        source.OpenAsync()?.get()?;
        let length = source.Duration()?.Value()?.Duration as u64 / 10_000;
        let player = MediaPlayer::new()?;
        // no entry in the media controls of Windows
        player.CommandManager()?.SetIsEnabled(false)?;
        player.SetVolume(volume.clamp(0.0, 1.0) as f64)?;
        player.SetSource(&source)?;
        player.Play()?;
        let start = std::time::Instant::now();
        // loading takes a moment, then until the end
        while start.elapsed().as_millis() < (length + 1500).min(30_000) as u128 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let session = player.PlaybackSession()?;
            if session.PlaybackState()? == MediaPlaybackState::Paused && session.Position()?.Duration > 0 {
                break;
            }
        }
        player.Close()
    };
    run().map_err(|e| e.message().to_string())
}
