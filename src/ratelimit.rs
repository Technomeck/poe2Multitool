//! Keeps the app below the official trade API rate limits.
//!
//! GGG limits per IP address (shared with the user's own browser on the trade site) and sends the
//! rules with every response, e.g. `X-Rate-Limit-Ip: 5:10:60,15:60:300` (hits:seconds:lockout) and
//! the current usage in `X-Rate-Limit-Ip-State: 1:10:0,3:60:0`. Before each request we check our own
//! request history and the last reported usage, and wait briefly instead of running into a lockout
//! (which can last up to 30 minutes). Background lookups (Ritual) keep a reserve and give way to
//! price checks the user started.
//!
//! The published rules are not the whole truth: in Dec 2026 the site answered "locked for 600 s" although
//! no rule has that penalty and all counters were low. Both times it came after about 30-35 requests,
//! searches and fetches together, within ten minutes. So the app stays below that, gets even more careful
//! after every lockout (repeated ones get longer: 600 s, 600 s, 1800 s), and remembers its requests across
//! restarts.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pool {
    Search,
    Fetch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// started by the user (price check): may use the whole budget
    High,
    /// background lookups: keep a reserve, wait for high-priority requests
    Low,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rule {
    hits: u32,
    period: u64,
    /// last usage reported by the server for this period: (count, when)
    reported: Option<(u32, Instant)>,
}

/// Own limit: all requests (searches + fetches) in ten minutes, and the same after a lockout.
const TOTAL: usize = 24;
/// after the first, second, third lockout of the last hours
const TOTAL_CAREFUL: [usize; 3] = [16, 12, 8];
const TOTAL_PERIOD: Duration = Duration::from_secs(600);
/// One search = the search itself and one fetch of ten listings.
const SEARCH_COST: usize = 2;
const CAREFUL_FOR: Duration = Duration::from_secs(6 * 3600);

struct PoolState {
    rules: Vec<Rule>,
    careful_until: Option<Instant>,
    /// lockouts while being careful
    strikes: usize,
    history: VecDeque<Instant>,
    blocked_until: Option<Instant>,
}

impl PoolState {
    fn new(rules: &[(u32, u64)]) -> Self {
        Self { rules: rules.iter().map(|&(hits, period)| Rule { hits, period, reported: None }).collect(), careful_until: None, strikes: 0, history: VecDeque::new(), blocked_until: None }
    }

    /// Requests counted for a rule: our own, or what the server reported plus ours since then.
    fn used(&self, r: &Rule, now: Instant) -> usize {
        let period = Duration::from_secs(r.period);
        let own = self.history.iter().filter(|t| now.duration_since(**t) < period).count();
        let server = r.reported.filter(|(_, at)| now.duration_since(*at) < period).map_or(0, |(count, at)| {
            count as usize + self.history.iter().filter(|t| **t > at).count()
        });
        own.max(server)
    }

    /// How many more requests fit into the rules of at least `min_period` seconds.
    fn free(&self, now: Instant, min_period: u64) -> usize {
        if self.blocked_until.is_some_and(|b| b > now) {
            return 0;
        }
        self.rules.iter().filter(|r| r.period >= min_period).map(|r| r.allowed(1).saturating_sub(self.used(r, now))).min().unwrap_or(0)
    }

    /// How long to wait before the next request is safe (zero = go).
    fn wait(&mut self, now: Instant, prio: Priority) -> Duration {
        let longest = self.rules.iter().map(|r| r.period).max().unwrap_or(60);
        while self.history.front().is_some_and(|t| now.duration_since(*t).as_secs() >= longest) {
            self.history.pop_front();
        }
        let mut wait = self.blocked_until.map_or(Duration::ZERO, |b| b.saturating_duration_since(now));
        // one request of safety margin, background lookups keep one more for the user
        let reserve = if prio == Priority::Low { 2 } else { 1 };
        for r in &self.rules {
            let period = Duration::from_secs(r.period);
            let limit = r.allowed(reserve);
            let in_window: Vec<&Instant> = self.history.iter().filter(|t| now.duration_since(**t) < period).collect();
            if in_window.len() >= limit {
                // wait until enough of our own requests have left the window
                let t = in_window[in_window.len() - limit];
                wait = wait.max((*t + period).saturating_duration_since(now));
            }
            if let Some((_, at)) = r.reported {
                // usage we did not cause (browser, other tools): trust the server until its window has passed
                let used = self.used(r, now);
                if used >= limit && used > in_window.len() {
                    wait = wait.max((at + period).saturating_duration_since(now));
                }
            }
        }
        wait
    }
}

impl Rule {
    /// Usable requests: a margin of 10 % (at least `reserve`) stays free for the user's browser.
    fn allowed(&self, reserve: u32) -> usize {
        self.hits.saturating_sub(reserve.max(self.hits / 10)).max(1) as usize
    }
}

/// Own limit over both pools: (searches still free, wait for the next one).
fn total_left(pools: &[PoolState; 2], now: Instant) -> (usize, Duration) {
    let careful = pools[0].careful_until.is_some_and(|t| t > now);
    let limit = if careful { TOTAL_CAREFUL[pools[0].strikes.clamp(1, TOTAL_CAREFUL.len()) - 1] } else { TOTAL };
    let mut ages: Vec<Duration> = pools.iter().flat_map(|p| &p.history).map(|t| now.duration_since(*t)).filter(|a| *a < TOTAL_PERIOD).collect();
    ages.sort();
    let free = limit.saturating_sub(ages.len()) / SEARCH_COST;
    if free > 0 {
        return (free, Duration::ZERO);
    }
    // the next search fits once only `limit - cost` requests are left in the window
    (0, TOTAL_PERIOD.saturating_sub(ages[limit - SEARCH_COST]))
}

struct Limiter {
    pools: Mutex<[PoolState; 2]>,
    high_waiting: AtomicUsize,
    /// when the currently waiting request may go (for the UI)
    waiting_until: Mutex<Option<Instant>>,
}

fn limiter() -> &'static Limiter {
    static L: std::sync::OnceLock<Limiter> = std::sync::OnceLock::new();
    L.get_or_init(|| {
        // defaults as reported by the API in Dec 2026; replaced by the live headers after the first request
        let mut pools = [PoolState::new(&[(5, 10), (15, 60), (30, 300), (600, 21600)]), PoolState::new(&[(12, 4), (16, 12), (50, 300), (1000, 21600)])];
        if let Some(saved) = std::fs::read_to_string(state_path()).ok().and_then(|s| serde_json::from_str::<[Saved; 2]>(&s).ok()) {
            for (p, s) in pools.iter_mut().zip(saved) {
                p.restore(&s, crate::http::now_secs(), Instant::now());
            }
        }
        Limiter { pools: Mutex::new(pools), high_waiting: AtomicUsize::new(0), waiting_until: Mutex::new(None) }
    })
}

/// What survives a restart (unix seconds).
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    history: Vec<u64>,
    blocked_until: u64,
    careful_until: u64,
    strikes: usize,
}

impl PoolState {
    fn save(&self, unix: u64, now: Instant) -> Saved {
        let later = |t: Option<Instant>| t.map_or(0, |t| unix + t.saturating_duration_since(now).as_secs());
        Saved {
            history: self.history.iter().map(|t| unix.saturating_sub(now.duration_since(*t).as_secs())).collect(),
            blocked_until: later(self.blocked_until),
            careful_until: later(self.careful_until),
            strikes: self.strikes,
        }
    }

    fn restore(&mut self, s: &Saved, unix: u64, now: Instant) {
        // checked_sub: an Instant cannot lie before the PC was started
        self.history = s.history.iter().filter_map(|t| now.checked_sub(Duration::from_secs(unix.saturating_sub(*t)))).collect();
        let later = |t: u64| (t > unix).then(|| now + Duration::from_secs(t - unix));
        self.blocked_until = later(s.blocked_until);
        self.careful_until = later(s.careful_until);
        self.strikes = s.strikes;
    }
}

fn state_path() -> std::path::PathBuf {
    // not in the cache folder: "Cache leeren" must not forget a lockout
    crate::settings::data_dir().join("ratelimit.json")
}

fn persist(pools: &[PoolState; 2]) {
    let (unix, now) = (crate::http::now_secs(), Instant::now());
    let saved = [pools[0].save(unix, now), pools[1].save(unix, now)];
    if let Ok(json) = serde_json::to_string(&saved) {
        let _ = std::fs::write(state_path(), json);
    }
}

/// For the counter in the overlays. One "search" = one search request and one fetch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Budget {
    pub searches: usize,
    /// the site has locked us for this many more seconds
    pub locked: Option<u64>,
    /// seconds until the next search may go (the site also limits a few searches in 10 s)
    pub next: Option<u64>,
}

pub fn budget() -> Budget {
    let now = Instant::now();
    let mut pools = limiter().pools.lock().unwrap();
    let locked = pools.iter().filter_map(|p| p.blocked_until).filter(|b| *b > now).max().map(|b| b.duration_since(now).as_secs() + 1);
    let searches = pools[0].free(now, 60).min(pools[1].free(now, 60)).min(total_left(&pools, now).0);
    let wait = pools.iter_mut().map(|p| p.wait(now, Priority::High)).max().unwrap_or_default().max(total_left(&pools, now).1);
    let next = (!wait.is_zero()).then(|| wait.as_secs() + 1);
    Budget { searches, locked, next }
}

fn idx(p: Pool) -> usize {
    match p {
        Pool::Search => 0,
        Pool::Fetch => 1,
    }
}

struct HighGuard;
impl Drop for HighGuard {
    fn drop(&mut self) {
        limiter().high_waiting.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Blocks until a request may be sent. Fails (without waiting) if that would take longer than `max_wait`.
pub fn acquire(pool: Pool, prio: Priority, max_wait: Duration) -> Result<(), String> {
    let l = limiter();
    let _guard = (prio == Priority::High).then(|| {
        l.high_waiting.fetch_add(1, Ordering::Relaxed);
        HighGuard
    });
    loop {
        let now = Instant::now();
        let mut wait = {
            let mut pools = l.pools.lock().unwrap();
            let w = pools[idx(pool)].wait(now, prio);
            // the fetch that belongs to a started search always goes through
            if pool == Pool::Search { w.max(total_left(&pools, now).1) } else { w }
        };
        if prio == Priority::Low && l.high_waiting.load(Ordering::Relaxed) > 0 {
            wait = wait.max(Duration::from_millis(300));
        }
        if wait.is_zero() {
            l.pools.lock().unwrap()[idx(pool)].history.push_back(now);
            *l.waiting_until.lock().unwrap() = None;
            return Ok(());
        }
        if wait > max_wait {
            return Err(format!("Trade-Limit fast erreicht – bitte in {} s erneut suchen", wait.as_secs().max(1)));
        }
        *l.waiting_until.lock().unwrap() = Some(now + wait);
        std::thread::sleep(wait.min(Duration::from_millis(250)));
    }
}

/// Remaining seconds of the current wait for the trade limit, if any (for "warte X s").
pub fn waiting_secs() -> Option<u64> {
    let until = (*limiter().waiting_until.lock().unwrap())?;
    let left = until.saturating_duration_since(Instant::now());
    (!left.is_zero()).then(|| left.as_secs() + 1)
}

/// Takes over the rules and usage from the response headers.
pub fn record(pool: Pool, rules: Option<&str>, state: Option<&str>) {
    let now = Instant::now();
    let mut pools = limiter().pools.lock().unwrap();
    let p = &mut pools[idx(pool)];
    if let Some(rules) = rules.map(parse_triples).filter(|r| !r.is_empty()) {
        let new: Vec<(u32, u64)> = rules.iter().map(|&(h, s, _)| (h, s)).collect();
        if new != p.rules.iter().map(|r| (r.hits, r.period)).collect::<Vec<_>>() {
            p.rules = new.iter().map(|&(hits, period)| Rule { hits, period, reported: None }).collect();
        }
    }
    for (count, period, lockout) in state.map(parse_triples).unwrap_or_default() {
        if lockout > 0 {
            p.blocked_until = Some(now + Duration::from_secs(lockout));
        }
        if let Some(r) = p.rules.iter_mut().find(|r| r.period == period) {
            r.reported = Some((count, now));
        }
    }
    persist(&pools);
}

/// The server answered 429: locked for `secs`.
pub fn blocked(pool: Pool, secs: u64) {
    let now = Instant::now();
    let mut pools = limiter().pools.lock().unwrap();
    for (i, p) in pools.iter().enumerate() {
        let used: Vec<String> = p.rules.iter().map(|r| format!("{}/{} in {}s", p.used(r, now), r.hits, r.period)).collect();
        log::warn!("locked for {secs} s (pool {}), usage of pool {i}: {}", idx(pool), used.join(", "));
    }
    // searches and fetches come from the same address: leave both alone
    for p in pools.iter_mut() {
        p.blocked_until = p.blocked_until.max(Some(now + Duration::from_secs(secs)));
    }
    // several requests may run into the same lockout
    let same = pools[0].careful_until.is_some_and(|t| t > now + CAREFUL_FOR - Duration::from_secs(30));
    if !same {
        pools[0].strikes = if pools[0].careful_until.is_some_and(|t| t > now) { pools[0].strikes + 1 } else { 1 };
    }
    pools[0].careful_until = Some(now + Duration::from_secs(secs) + CAREFUL_FOR);
    persist(&pools);
}

/// "5:10:60,15:60:300" -> [(5, 10, 60), (15, 60, 300)]
fn parse_triples(s: &str) -> Vec<(u32, u64, u64)> {
    s.split(',')
        .filter_map(|part| {
            let mut it = part.trim().split(':').map(|n| n.parse::<u64>().ok());
            Some((it.next()?? as u32, it.next()??, it.next()??))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headers() {
        assert_eq!(parse_triples("5:10:60,15:60:300"), vec![(5, 10, 60), (15, 60, 300)]);
        assert_eq!(parse_triples(""), vec![]);
    }

    #[test]
    fn waits_before_the_limit() {
        let mut p = PoolState::new(&[(5, 10), (15, 60)]);
        let t0 = Instant::now();
        for i in 0..4 {
            assert!(p.wait(t0 + Duration::from_secs(i), Priority::High).is_zero(), "request {i}");
            p.history.push_back(t0 + Duration::from_secs(i));
        }
        // 4 of 5 used (1 kept as margin): next one has to wait until the first leaves the 10 s window
        let w = p.wait(t0 + Duration::from_secs(4), Priority::High);
        assert_eq!(w, Duration::from_secs(6));
        // background lookups keep a larger reserve
        assert!(!p.wait(t0 + Duration::from_secs(4), Priority::Low).is_zero());
    }

    #[test]
    fn own_rules_and_counter() {
        let mut p = PoolState::new(&[(15, 60), (30, 300)]);
        let t = Instant::now();
        assert_eq!(p.free(t, 60), 14);
        // the browser used 25 of 30: 3 kept as margin, 2 left
        p.rules[1].reported = Some((25, t + Duration::from_secs(61)));
        assert_eq!(p.free(t + Duration::from_secs(62), 60), 2);
    }

    #[test]
    fn total_over_both_pools() {
        let mut p = [PoolState::new(&[]), PoolState::new(&[])];
        let t = Instant::now();
        assert_eq!(total_left(&p, t).0, TOTAL / 2);
        for i in 0..TOTAL as u64 {
            p[i as usize % 2].history.push_back(t + Duration::from_secs(i));
        }
        let now = t + Duration::from_secs(100);
        // two requests have to leave the window: the second one was made at 1 s
        assert_eq!(total_left(&p, now), (0, Duration::from_secs(501)));
        assert_eq!(total_left(&p, t + Duration::from_secs(601)).0, 1);
        p[0].careful_until = Some(t + Duration::from_secs(3600));
        assert_eq!(total_left(&p, t + Duration::from_secs(601)).0, 0);
        assert_eq!(total_left(&p, t + Duration::from_secs(700)).0, TOTAL_CAREFUL[0] / 2);
        p[0].strikes = 5;
        assert_eq!(total_left(&p, t + Duration::from_secs(700)).0, TOTAL_CAREFUL[2] / 2);
    }

    #[test]
    fn survives_restart() {
        let now = Instant::now();
        let mut p = PoolState::new(&[(15, 60)]);
        p.history.push_back(now);
        p.blocked_until = Some(now + Duration::from_secs(600));
        let saved = p.save(1000, now);
        let mut q = PoolState::new(&[(15, 60)]);
        q.restore(&saved, 1100, now);
        assert!(q.wait(now, Priority::High) > Duration::from_secs(495));
        assert_eq!(q.free(now, 60), 0);
        q.restore(&saved, 1700, now);
        assert!(q.wait(now, Priority::High).is_zero());
    }

    #[test]
    fn respects_foreign_usage_and_lockout() {
        let mut p = PoolState::new(&[(15, 60)]);
        let now = Instant::now();
        p.rules[0].reported = Some((14, now));
        assert!(p.wait(now, Priority::High) > Duration::from_secs(50));
        let mut p = PoolState::new(&[(15, 60)]);
        p.blocked_until = Some(now + Duration::from_secs(300));
        assert!(p.wait(now, Priority::High) > Duration::from_secs(290));
    }
}
