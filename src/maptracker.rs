//! Map tracker: reads the game's log file (logs\Client.txt) for play time and map runs.
//!
//! Every area the game creates is logged as `Generating level 79 area "MapStronghold" with seed 1807258826`,
//! followed by `[SCENE] Set Source [Stronghold]` with its display name. Every map has its own seed, so all
//! visits with the same seed (going back in through the portal) belong to one run.
//! The file is read once completely (it can be hundreds of MB), then only what was added since.

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// No log line for this long: the player was away, that time does not count as play time.
pub const IDLE: i64 = 20 * 60;
/// Bump when the cache format or the parsing changes (reads the whole log again).
const CACHE_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Map,
    Boss,
    Logbook,
    Breach,
    Delirium,
    Abyss,
    Trial,
    Temple,
    Campaign,
    Town,
    Hideout,
    Other,
}

impl Kind {
    pub fn of(area: &str) -> Kind {
        let lower = area.to_ascii_lowercase();
        if lower.contains("town") || area.starts_with("IncursionHub") {
            Kind::Town
        } else if area.starts_with("Hideout") {
            Kind::Hideout
        } else if area.starts_with("MapUberBoss") {
            Kind::Boss
        } else if area.starts_with("Map") {
            Kind::Map
        } else if area.starts_with("ExpeditionLogBook") {
            Kind::Logbook
        } else if area.starts_with("Breach") {
            Kind::Breach
        } else if area.starts_with("Delirium") {
            Kind::Delirium
        } else if area.starts_with("Abyss") {
            Kind::Abyss
        } else if area.starts_with("Sanctum") || area.starts_with("Chayula") {
            Kind::Trial
        } else if area.starts_with("Incursion") {
            Kind::Temple
        } else if campaign(area) {
            Kind::Campaign
        } else {
            Kind::Other
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Map => "Maps",
            Kind::Boss => "Bosse",
            Kind::Logbook => "Logbooks",
            Kind::Breach => "Breach",
            Kind::Delirium => "Delirium",
            Kind::Abyss => "Abyss",
            Kind::Trial => "Trials",
            Kind::Temple => "Tempel",
            Kind::Campaign => "Kampagne",
            Kind::Town => "Städte",
            Kind::Hideout => "Hideout",
            Kind::Other => "Sonstiges",
        }
    }

    /// Content you start on purpose (a run of its own), not towns or the hideout.
    pub fn is_run(self) -> bool {
        !matches!(self, Kind::Town | Kind::Hideout | Kind::Campaign | Kind::Other)
    }
}

/// Campaign areas: "G1_4", "G3_10_Airlock", "P2_..." (interludes), "C_G3_..." (cruel).
fn campaign(area: &str) -> bool {
    let b = area.as_bytes();
    let act = |i: usize| b.get(i).is_some_and(|c| c.is_ascii_digit()) || b.get(i) == Some(&b'_');
    (b.first() == Some(&b'G') && act(1)) || (b.first() == Some(&b'P') && act(1)) || area.starts_with("C_")
}

/// Time in an area, from entering until the next area, the end of the session or a long break.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    /// local time in seconds (see `secs`)
    pub start: i64,
    pub end: i64,
    pub area: String,
    pub name: String,
    pub level: u32,
    pub seed: u64,
}

impl Visit {
    pub fn kind(&self) -> Kind {
        Kind::of(&self.area)
    }
}

/// The game was open and in use (no long break).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub start: i64,
    pub end: i64,
}

/// Everything read from the log so far, plus where reading stopped.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    version: u32,
    /// bytes of the log already read (up to the end of the last complete line)
    offset: u64,
    pub visits: Vec<Visit>,
    pub spans: Vec<Span>,
    /// still open at the end of what was read
    current: Option<Visit>,
    span_start: Option<i64>,
    last: i64,
    /// the next `[SCENE]` line names the current area
    naming: bool,
    /// the game says the player is AFK: no play time until it says otherwise
    afk: bool,
}

/// "2026/12/20 20:13:15" as seconds on a continuous local clock (days * 86400 + time of day).
pub fn secs(ts: &[u8]) -> Option<i64> {
    if ts.len() < 19 || ts[4] != b'/' || ts[7] != b'/' || ts[10] != b' ' || ts[13] != b':' || ts[16] != b':' {
        return None;
    }
    let num = |a: usize, b: usize| -> Option<i64> {
        let mut v = 0i64;
        for &c in &ts[a..b] {
            if !c.is_ascii_digit() {
                return None;
            }
            v = v * 10 + (c - b'0') as i64;
        }
        Some(v)
    };
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hh, mm, ss) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    Some(days_from_civil(y, m, d) * 86400 + hh * 3600 + mm * 60 + ss)
}

/// Days since 1970-01-01 (proleptic Gregorian calendar).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// (year, month, day) of a day number.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { yoe + era * 400 + 1 } else { yoe + era * 400 }, m, d)
}

/// Monday = 0 … Sunday = 6.
pub fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// The same local clock for "now".
pub fn now() -> i64 {
    let (y, mo, d, h, mi, s) = crate::win::local_time();
    days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + s
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

impl History {
    fn close(&mut self, at: i64) {
        if let Some(mut v) = self.current.take() {
            v.end = at.max(v.start);
            if v.end > v.start {
                self.visits.push(v);
            }
        }
    }

    fn end_span(&mut self, at: i64) {
        if let Some(start) = self.span_start.take() {
            if at > start {
                self.spans.push(Span { start, end: at });
            }
        }
    }

    /// A break starts: the visit and the play time stop, the area is kept for `resume`.
    fn pause(&mut self, at: i64) {
        let area = self.current.clone();
        self.close(at);
        self.end_span(at);
        self.current = area.map(|mut v| {
            v.start = i64::MAX;
            v
        });
    }

    fn resume(&mut self, at: i64) {
        self.span_start = Some(at);
        self.last = at;
        if let Some(v) = &mut self.current {
            if v.start == i64::MAX {
                v.start = at;
            }
        }
    }

    /// One line of the log (without the line break).
    fn line(&mut self, line: &[u8]) {
        let Some(t) = secs(line) else { return };
        if find(line, b"***** LOG FILE OPENING *****").is_some() {
            self.close(self.last);
            self.end_span(self.last);
            self.span_start = Some(t);
            self.last = t;
            self.afk = false;
            return;
        }
        if find(line, b"AFK mode is now ON").is_some() {
            self.pause(t);
            self.afk = true;
            return;
        }
        if find(line, b"AFK mode is now OFF").is_some() {
            self.afk = false;
            self.resume(t);
            return;
        }
        if self.afk {
            if find(line, b"Generating level ").is_none() {
                return;
            }
            // entering an area: not AFK any more, even if the log missed it
            self.afk = false;
            self.resume(t);
        }
        if self.span_start.is_none() {
            self.span_start = Some(t);
        } else if t - self.last > IDLE {
            // a long break: still in the same area afterwards
            let at = self.last;
            self.pause(at);
            self.resume(t);
        }
        self.last = t;
        if let Some(i) = find(line, b"Generating level ") {
            let rest = &line[i + 17..];
            let text = String::from_utf8_lossy(rest);
            // `65 area "HideoutMaze" with seed 1`
            let mut parts = text.splitn(2, " area \"");
            let level = parts.next().and_then(|l| l.trim().parse().ok()).unwrap_or(0);
            let Some(rest) = parts.next() else { return };
            let Some((area, rest)) = rest.split_once('"') else { return };
            let seed = rest.trim().strip_prefix("with seed ").and_then(|s| s.trim().parse().ok()).unwrap_or(0);
            self.close(t);
            self.current = Some(Visit { start: t, end: t, area: area.to_string(), name: area.to_string(), level, seed });
            self.naming = true;
        } else if self.naming {
            if let Some(i) = find(line, b"[SCENE] Set Source [") {
                let rest = &line[i + 20..];
                if let Some(end) = rest.iter().position(|&c| c == b']') {
                    let name = String::from_utf8_lossy(&rest[..end]).to_string();
                    if name != "(null)" {
                        if let Some(v) = &mut self.current {
                            v.name = name;
                        }
                        self.naming = false;
                    }
                }
            }
        }
    }

    /// Reads everything after `offset` (only complete lines).
    fn read_from(&mut self, mut r: impl BufRead) -> std::io::Result<()> {
        let mut buf = Vec::with_capacity(512);
        loop {
            buf.clear();
            let n = r.read_until(b'\n', &mut buf)?;
            if n == 0 || buf.last() != Some(&b'\n') {
                // end of file, or a line the game is still writing
                return Ok(());
            }
            self.offset += n as u64;
            let line = buf.strip_suffix(b"\r\n").or_else(|| buf.strip_suffix(b"\n")).unwrap_or(&buf);
            self.line(line);
        }
    }

    /// Visits including the one still open (it lasts until the last line, or until now while playing).
    pub fn all_visits(&self, now: i64, live: bool) -> Vec<Visit> {
        let mut v = self.visits.clone();
        if let Some(c) = &self.current {
            let mut c = c.clone();
            c.end = if live && now - self.last < IDLE { now } else { self.last };
            if c.end > c.start {
                v.push(c);
            }
        }
        v
    }

    /// Play time including the session still running.
    pub fn all_spans(&self, now: i64, live: bool) -> Vec<Span> {
        let mut v = self.spans.clone();
        if let Some(start) = self.span_start {
            let end = if live && now - self.last < IDLE { now } else { self.last };
            if end > start {
                v.push(Span { start, end });
            }
        }
        v
    }

    /// The area you are in right now (while the game runs).
    pub fn current(&self) -> Option<&Visit> {
        self.current.as_ref()
    }

    pub fn last_line(&self) -> i64 {
        self.last
    }
}

/// All visits of one map (same area and seed), e.g. in and out through the portal.
#[derive(Clone, Debug)]
pub struct Run {
    pub kind: Kind,
    pub name: String,
    pub level: u32,
    pub start: i64,
    pub end: i64,
    /// time actually spent inside
    pub inside: i64,
    pub visits: usize,
}

pub fn runs(visits: &[Visit]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut index: std::collections::HashMap<(String, u64), usize> = Default::default();
    for v in visits {
        let kind = v.kind();
        if !kind.is_run() {
            continue;
        }
        // the same seed again within a day is the same map (a new map gets a new seed)
        let key = (v.area.clone(), v.seed);
        match index.get(&key).copied().filter(|&i| v.start - out[i].end < 6 * 3600) {
            Some(i) => {
                let r = &mut out[i];
                r.end = v.end;
                r.inside += v.end - v.start;
                r.visits += 1;
            }
            None => {
                index.insert(key, out.len());
                out.push(Run { kind, name: v.name.clone(), level: v.level, start: v.start, end: v.end, inside: v.end - v.start, visits: 1 });
            }
        }
    }
    out.sort_by_key(|r| r.start);
    out
}

/// Seconds of each span per day (spans over midnight are split).
pub fn per_day(spans: &[Span]) -> std::collections::BTreeMap<i64, i64> {
    let mut out = std::collections::BTreeMap::new();
    for s in spans {
        let mut t = s.start;
        while t < s.end {
            let day = t.div_euclid(86400);
            let stop = s.end.min((day + 1) * 86400);
            *out.entry(day).or_insert(0) += stop - t;
            t = stop;
        }
    }
    out
}

/// Where the game writes its log: next to the running game, in the Steam libraries, or the standalone install.
pub fn find_log(known: &str) -> Option<PathBuf> {
    let ok = |p: &Path| p.is_file();
    if !known.is_empty() && ok(Path::new(known)) {
        return Some(PathBuf::from(known));
    }
    if let Some(exe) = crate::win::game_window().and_then(crate::win::process_path) {
        if let Some(dir) = Path::new(&exe).parent() {
            let p = dir.join("logs").join("Client.txt");
            if ok(&p) {
                return Some(p);
            }
        }
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    for steam in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
        dirs.push(Path::new(steam).join(r"steamapps\common\Path of Exile 2"));
        if let Ok(vdf) = std::fs::read_to_string(Path::new(steam).join(r"steamapps\libraryfolders.vdf")) {
            for line in vdf.lines() {
                if let Some(p) = line.trim().strip_prefix("\"path\"") {
                    let p = p.trim().trim_matches('"').replace("\\\\", "\\");
                    dirs.push(Path::new(&p).join(r"steamapps\common\Path of Exile 2"));
                }
            }
        }
    }
    dirs.push(PathBuf::from(r"C:\Program Files (x86)\Grinding Gear Games\Path of Exile 2"));
    dirs.push(PathBuf::from(r"C:\Program Files\Grinding Gear Games\Path of Exile 2"));
    dirs.into_iter().map(|d| d.join("logs").join("Client.txt")).find(|p| ok(p))
}

fn cache_path() -> PathBuf {
    crate::settings::cache_dir().join("maptracker.json")
}

/// The history in the background: read on demand, kept up to date while the page is open.
#[derive(Default)]
pub struct Tracker {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    history: Option<Arc<History>>,
    log: Option<PathBuf>,
    busy: bool,
    error: Option<String>,
    checked: Option<Instant>,
}

impl Tracker {
    /// Reads what the game added since the last time (at most every few seconds).
    pub fn refresh(&self, known_log: &str, ctx: &eframe::egui::Context) {
        {
            let mut st = self.state.lock().unwrap();
            if st.busy || st.checked.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                return;
            }
            st.busy = true;
            st.checked = Some(Instant::now());
        }
        let state = self.state.clone();
        let known = known_log.to_string();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let old = state.lock().unwrap().history.clone();
            let res = find_log(&known).ok_or_else(|| "Logdatei des Spiels nicht gefunden".to_string()).and_then(|log| {
                let h = update(&log, old.as_deref()).map_err(|e| format!("Logdatei nicht lesbar: {e}"))?;
                Ok((log, h))
            });
            let mut st = state.lock().unwrap();
            match res {
                Ok((log, h)) => {
                    st.history = Some(Arc::new(h));
                    st.log = Some(log);
                    st.error = None;
                }
                Err(e) => st.error = Some(e),
            }
            st.busy = false;
            ctx.request_repaint();
        });
    }

    pub fn history(&self) -> Option<Arc<History>> {
        self.state.lock().unwrap().history.clone()
    }

    pub fn log_path(&self) -> Option<PathBuf> {
        self.state.lock().unwrap().log.clone()
    }

    pub fn busy(&self) -> bool {
        self.state.lock().unwrap().busy
    }

    pub fn error(&self) -> Option<String> {
        self.state.lock().unwrap().error.clone()
    }
}

/// Continues from `old` (or the disk cache); reads the whole log again if it was replaced.
fn update(log: &Path, old: Option<&History>) -> std::io::Result<History> {
    let len = std::fs::metadata(log)?.len();
    let mut h = match old {
        Some(h) => h.clone(),
        None => std::fs::read(cache_path()).ok().and_then(|b| serde_json::from_slice::<History>(&b).ok()).unwrap_or_default(),
    };
    if h.version != CACHE_VERSION || h.offset > len {
        h = History { version: CACHE_VERSION, ..Default::default() };
    }
    if h.offset == len {
        return Ok(h);
    }
    let before = h.offset;
    let mut f = std::fs::File::open(log)?;
    f.seek(SeekFrom::Start(h.offset))?;
    h.read_from(BufReader::with_capacity(1 << 20, f.take(len - h.offset)))?;
    if h.offset - before > 1 << 20 || old.is_none() {
        if let Ok(json) = serde_json::to_vec(&h) {
            let _ = std::fs::write(cache_path(), json);
        }
    }
    Ok(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "2026/12/20 17:31:43 ***** LOG FILE OPENING *****
2026/12/20 17:31:50 1 a [INFO Client 1] something
2026/12/20 20:00:00 2 b [DEBUG Client 1] Generating level 65 area \"HideoutMaze\" with seed 1
2026/12/20 20:00:01 3 c [INFO Client 1] [SCENE] Set Source [(null)]
2026/12/20 20:00:01 3 c [INFO Client 1] [SCENE] Set Source [Labyrinth Hideout]
2026/12/20 20:13:15 4 d [DEBUG Client 1] Generating level 79 area \"MapStronghold\" with seed 1807258826
2026/12/20 20:13:16 5 e [INFO Client 1] [SCENE] Set Source [(null)]
2026/12/20 20:13:16 5 e [INFO Client 1] [SCENE] Set Source [Stronghold]
2026/12/20 20:19:10 6 f [DEBUG Client 1] Generating level 65 area \"HideoutMaze\" with seed 1
2026/12/20 20:19:10 6 f [INFO Client 1] [SCENE] Set Source [Labyrinth Hideout]
2026/12/20 20:20:57 7 g [INFO Client 1] [SCENE] Set Source [Atlas]
2026/12/20 20:21:00 8 h [DEBUG Client 1] Generating level 79 area \"MapStronghold\" with seed 1807258826
2026/12/20 20:21:01 8 h [INFO Client 1] [SCENE] Set Source [Stronghold]
2026/12/20 20:24:00 9 i [DEBUG Client 1] Generating level 79 area \"MapUberBoss_FallenStar\" with seed 22
2026/12/20 20:24:01 9 i [INFO Client 1] [SCENE] Set Source [Ruins of Kingsmarch]
2026/12/20 20:30:00 9 j [INFO Client 1] bye
2026/12/20 21:30:00 9 k [INFO Client 1] back after a break
2026/12/20 21:31:00 9 l [INFO Client 1] last line
";

    fn parse(text: &str) -> History {
        let mut h = History { version: CACHE_VERSION, ..Default::default() };
        h.read_from(text.as_bytes()).unwrap();
        h
    }

    #[test]
    fn reads_areas_and_names() {
        let h = parse(LOG);
        let v = h.all_visits(0, false);
        let names: Vec<&str> = v.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["Labyrinth Hideout", "Stronghold", "Labyrinth Hideout", "Stronghold", "Ruins of Kingsmarch", "Ruins of Kingsmarch"]);
        // the break splits the boss visit: until the last line before it, then from the line after
        assert_eq!(v[4].end - v[4].start, 6 * 60);
        assert_eq!(v[5].end - v[5].start, 60);
        assert_eq!(v[1].level, 79);
    }

    #[test]
    fn portal_visits_are_one_run() {
        let h = parse(LOG);
        let r = runs(&h.all_visits(0, false));
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].name.as_str(), r[0].kind, r[0].visits), ("Stronghold", Kind::Map, 2));
        // 20:13:15-20:19:10 and 20:21:00-20:24:00
        assert_eq!(r[0].inside, 355 + 180);
        assert_eq!(r[1].kind, Kind::Boss);
    }

    #[test]
    fn breaks_are_not_play_time() {
        let h = parse(LOG);
        let spans = h.all_spans(0, false);
        // 17:31:43-17:31:50, (break) 20:00-20:30, (break) 21:30-21:31
        let len: Vec<i64> = spans.iter().map(|s| s.end - s.start).collect();
        assert_eq!(len, [7, 30 * 60, 60]);
    }

    #[test]
    fn afk_is_not_play_time() {
        let log = "2026/12/20 20:00:00 1 a [DEBUG Client 1] Generating level 79 area \"MapCrypt\" with seed 5
2026/12/20 20:05:00 1 a [INFO Client 1] : AFK mode is now ON. Autoreply \"This player is AFK.\"
2026/12/20 20:10:00 1 a [INFO Client 1] #someone: chat while away
2026/12/20 21:00:00 1 a [INFO Client 1] : AFK mode is now OFF.
2026/12/20 21:02:00 1 a [DEBUG Client 1] Generating level 65 area \"HideoutMaze\" with seed 1
2026/12/20 21:03:00 1 a [INFO Client 1] : AFK mode is now ON. Autoreply \"This player is AFK.\"
2026/12/20 21:30:00 1 a [DEBUG Client 1] Generating level 79 area \"MapBluff\" with seed 6
2026/12/20 21:31:00 1 a [INFO Client 1] x
";
        let h = parse(log);
        let len: Vec<i64> = h.all_spans(0, false).iter().map(|s| s.end - s.start).collect();
        assert_eq!(len, [300, 180, 60]);
        let r = runs(&h.all_visits(0, false));
        assert_eq!(r.iter().map(|r| r.inside).collect::<Vec<_>>(), [300 + 120, 60]);
    }

    #[test]
    fn reading_in_parts_gives_the_same() {
        let whole = parse(LOG);
        let cut = LOG.find("2026/12/20 20:21:00").unwrap() + 5;
        let mut h = History { version: CACHE_VERSION, ..Default::default() };
        // the first part ends inside a line: that line is read with the second part
        h.read_from(&LOG.as_bytes()[..cut]).unwrap();
        let rest = &LOG.as_bytes()[h.offset as usize..];
        h.read_from(rest).unwrap();
        assert_eq!(h.all_visits(0, false), whole.all_visits(0, false));
        assert_eq!(h.offset as usize, LOG.len());
    }

    /// CLIENT_LOG=<path to Client.txt> cargo test real_log -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_log() {
        let path = std::env::var("CLIENT_LOG").unwrap();
        let t = Instant::now();
        let mut h = History { version: CACHE_VERSION, ..Default::default() };
        h.read_from(BufReader::with_capacity(1 << 20, std::fs::File::open(&path).unwrap())).unwrap();
        println!("read {} MB in {:?}", h.offset >> 20, t.elapsed());
        let visits = h.all_visits(0, false);
        let r = runs(&visits);
        let days = per_day(&h.all_spans(0, false));
        println!("{} visits, {} runs, {} days, {} spans", visits.len(), r.len(), days.len(), h.spans.len());
        for (d, s) in days.iter().rev().take(8) {
            let (y, m, dd) = civil_from_days(*d);
            let maps = r.iter().filter(|r| r.kind == Kind::Map && r.start.div_euclid(86400) == *d).count();
            println!("{y}-{m:02}-{dd:02}: {:.1} h, {maps} maps", *s as f64 / 3600.0);
        }
        for run in r.iter().rev().take(12) {
            let (hh, mm) = (run.start.rem_euclid(86400) / 3600, run.start.rem_euclid(86400) / 60 % 60);
            println!("{hh:02}:{mm:02} {:?} {} L{} inside {}:{:02} visits {}", run.kind, run.name, run.level, run.inside / 60, run.inside % 60, run.visits);
        }
        let json = serde_json::to_vec(&h).unwrap();
        println!("cache {} KB", json.len() / 1024);
    }

    #[test]
    fn kinds() {
        for (a, k) in [
            ("MapStronghold", Kind::Map),
            ("MapUberBoss_FallenStar", Kind::Boss),
            ("HideoutShoreline", Kind::Hideout),
            ("G1_town", Kind::Town),
            ("Delirium_Act1Town", Kind::Town),
            ("G3_10_Airlock", Kind::Campaign),
            ("C_G3_5", Kind::Campaign),
            ("P2_1", Kind::Campaign),
            ("ExpeditionLogBook_Desert", Kind::Logbook),
            ("BreachDomain_01", Kind::Breach),
            ("IncursionHubEndgame", Kind::Town),
            ("IncursionTemple1", Kind::Temple),
            ("ChayulaLeague", Kind::Trial),
        ] {
            assert_eq!(Kind::of(a), k, "{a}");
        }
    }

    #[test]
    fn calendar() {
        let d = days_from_civil(2026, 12, 20);
        assert_eq!(civil_from_days(d), (2026, 12, 20));
        assert_eq!(weekday(d), 6); // Sunday
        assert_eq!(secs(b"1970/01/02 00:00:01 x"), Some(86401));
        let spans = [Span { start: d * 86400 + 23 * 3600, end: d * 86400 + 25 * 3600 }];
        let days = per_day(&spans);
        assert_eq!(days.get(&d), Some(&3600));
        assert_eq!(days.get(&(d + 1)), Some(&3600));
    }
}
