use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// %APPDATA%\PoE2MultiTool (created on demand); %APPDATA%\PoE2MultiTool-BETA-<name> for an RC build,
/// so testing an RC never changes the normal app's settings.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let normal = base.join("PoE2MultiTool");
    let dir = match crate::updater::RC {
        Some(rc) => {
            let dir = base.join(format!("PoE2MultiTool-BETA-{rc}"));
            if !dir.exists() {
                // first start of this RC: take over the normal app's settings and window positions
                let _ = std::fs::create_dir_all(&dir);
                for f in ["settings.json", "windows.json"] {
                    let _ = std::fs::copy(normal.join(f), dir.join(f));
                }
            }
            dir
        }
        None => normal,
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn cache_dir() -> PathBuf {
    let dir = data_dir().join("cache");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    pub price_check: String,
    pub ritual_loot: String,
    pub reveal_mods: String,
    pub rune_rewards: String,
    pub essences: String,
    pub expedition: String,
    pub instilling: String,
    pub dashboard: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            price_check: "Ctrl+E".into(),
            ritual_loot: "F5".into(),
            reveal_mods: "F9".into(),
            rune_rewards: "F6".into(),
            essences: "F10".into(),
            expedition: "F11".into(),
            instilling: "Ctrl+Shift+CapsLock".into(),
            dashboard: "Ctrl+Shift+F12".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Trade / economy league name, e.g. "Standard".
    pub league: String,
    pub hotkeys: Hotkeys,
    /// Ritual Loot and Essences: highlight items worth at least this many Exalted Orbs.
    pub ritual_threshold_ex: f32,
    /// Copy items with Ctrl+Alt+C (advanced description with mod tiers).
    pub advanced_copy: bool,
    /// Only react to hotkeys while Path of Exile 2 is the foreground window.
    pub hotkeys_only_in_game: bool,
    /// Ask for updates on startup.
    pub check_updates: bool,
    /// Start hidden in the tray instead of showing the dashboard.
    pub start_minimized: bool,
    /// The name spins in when the app starts.
    pub start_animation: bool,
    pub start_sound: bool,
    /// 0..1
    pub start_volume: f32,
    /// UI zoom for overlays (1.0 = 100 %).
    pub overlay_scale: f32,
    /// Width of the menu on the left of the main window (logical pixels).
    pub nav_width: f32,
    /// The game's log file (logs\Client.txt), found automatically.
    pub game_log: String,
    /// Regex builder: the last selection.
    pub regex: crate::regex::Choice,
    pub colors: crate::theme::Palette,
    /// The user's own colours, kept while a preset is in use.
    pub personal_colors: Option<crate::theme::Palette>,
    /// Save screenshots of scans to %APPDATA%\PoE2MultiTool\debug (for calibration).
    pub debug_captures: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            // empty = pick the current challenge league automatically on first start
            league: String::new(),
            hotkeys: Hotkeys::default(),
            ritual_threshold_ex: 5.0,
            advanced_copy: true,
            hotkeys_only_in_game: true,
            check_updates: true,
            start_minimized: false,
            start_animation: true,
            start_sound: true,
            start_volume: 0.5,
            overlay_scale: 1.0,
            nav_width: 196.0,
            game_log: String::new(),
            regex: Default::default(),
            colors: Default::default(),
            personal_colors: None,
            debug_captures: false,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        data_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                log::warn!("settings file {} unreadable ({e}), using defaults", path.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        match serde_json::to_string_pretty(self) {
            Ok(json) => {
                let tmp = Self::path().with_extension("json.tmp");
                if std::fs::write(&tmp, json).is_ok() {
                    let _ = std::fs::rename(&tmp, Self::path());
                }
            }
            Err(e) => log::error!("settings serialize failed: {e}"),
        }
    }
}

