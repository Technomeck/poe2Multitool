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
    pub upgrade: String,
    pub ritual_loot: String,
    pub reveal_mods: String,
    pub rune_rewards: String,
    pub essences: String,
    pub instilling: String,
    pub dashboard: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            price_check: "Ctrl+E".into(),
            upgrade: "F7".into(),
            ritual_loot: "F5".into(),
            reveal_mods: "F9".into(),
            rune_rewards: "F6".into(),
            essences: "F10".into(),
            instilling: "Ctrl+Shift+CapsLock".into(),
            dashboard: "Ctrl+Shift+F12".into(),
        }
    }
}

/// The user's character, for "Upgrade Item": only items it can equip. 0 = not entered, no limit.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Character {
    pub level: u32,
    pub strength: u32,
    pub dexterity: u32,
    pub intelligence: u32,
}

/// More from the character panel, for rating items. None = not readable.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Panel {
    pub life: Option<u32>,
    pub es: Option<u32>,
    /// chances in %
    pub evasion: Option<u32>,
    pub armour: Option<u32>,
    /// fire, cold, lightning, chaos in %, not capped
    pub res: [Option<i32>; 4],
}

impl Panel {
    pub fn known(&self) -> bool {
        self.life.is_some() && self.res[..3].iter().any(|r| r.is_some())
    }

    /// Unknown values filled with typical ones for the level.
    pub fn or_typical(&self, level: u32) -> Self {
        let l = level.max(1);
        let r = |i: usize, v| Some(self.res[i].unwrap_or(v));
        Self {
            life: Some(self.life.unwrap_or(l * 18)),
            es: Some(self.es.unwrap_or(0)),
            evasion: Some(self.evasion.unwrap_or(0)),
            armour: Some(self.armour.unwrap_or(0)),
            res: [r(0, 40), r(1, 40), r(2, 40), r(3, 0)],
        }
    }

    /// Newer readings win, what could not be read stays.
    pub fn update(&mut self, new: &Panel) {
        self.life = new.life.or(self.life);
        self.es = new.es.or(self.es);
        self.evasion = new.evasion.or(self.evasion);
        self.armour = new.armour.or(self.armour);
        for (a, b) in self.res.iter_mut().zip(new.res) {
            *a = b.or(*a);
        }
    }
}

/// The last attack weapon looked up with "Upgrade Item": rings, gloves etc. are rated with it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SavedWeapon {
    pub name: String,
    pub class: String,
    /// average physical/fire/cold/lightning/chaos hit
    pub hit: [f64; 5],
    pub aps: f64,
    pub crit: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Trade / economy league name, e.g. "Standard".
    pub league: String,
    pub hotkeys: Hotkeys,
    pub character: Character,
    /// Take level/attributes from the game's character panel when it is opened with C.
    pub read_character: bool,
    /// Bargain finder: highest price and its currency ("divine" / "exalted" / "chaos").
    pub deal_budget: f64,
    pub deal_unit: String,
    pub panel: Panel,
    pub weapon: Option<SavedWeapon>,
    /// main skill for the total damage, empty = average of all skills
    pub main_skill: String,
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
    /// UI zoom for overlays (1.0 = 100 %).
    pub overlay_scale: f32,
    /// Save screenshots of scans to %APPDATA%\PoE2MultiTool\debug (for calibration).
    pub debug_captures: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            // empty = pick the current challenge league automatically on first start
            league: String::new(),
            hotkeys: Hotkeys::default(),
            character: Character::default(),
            read_character: true,
            deal_budget: 1.0,
            deal_unit: "divine".into(),
            panel: Panel::default(),
            weapon: None,
            main_skill: String::new(),
            ritual_threshold_ex: 5.0,
            advanced_copy: true,
            hotkeys_only_in_game: true,
            check_updates: true,
            start_minimized: false,
            overlay_scale: 1.0,
            debug_captures: false,
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        data_dir().join("settings.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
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
