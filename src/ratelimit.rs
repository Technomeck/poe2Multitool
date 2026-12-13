//! Keeps the app below the official trade API rate limits.
//!
//! GGG limits per IP address (shared with the user's own browser on the trade site) and sends the
//! rules with every response, e.g. `X-Rate-Limit-Ip: 5:10:60,15:60:300` (hits:seconds:lockout) and
//! the current usage in `X-Rate-Limit-Ip-State: 1:10:0,3:60:0`. Before each request we check our own
//! request history and the last reported usage, and wait briefly instead of running into a lockout
//! (which can last up to 30 minutes). Background lookups (Ritual) keep a reserve and give way to
//! price checks the user started.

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

struct PoolState {
    rules: Vec<Rule>,
    history: VecDeque<Instant>,
    blocked_until: Option<Instant>,
}

impl PoolState {
    fn new(rules: &[(u32, u64)]) -> Self {
        Self { rules: rules.iter().map(|&(hits, period)| Rule { hits, period, reported: None }).collect(), history: VecDeque::new(), blocked_until: None }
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
            let limit = r.hits.saturating_sub(reserve).max(1) as usize;
            let in_window: Vec<&Instant> = self.history.iter().filter(|t| now.duration_since(**t) < period).collect();
            if in_window.len() >= limit {
                // wait until enough of our own requests have left the window
                let t = in_window[in_window.len() - limit];
                wait = wait.max((*t + period).saturating_duration_since(now));
            }
            if let Some((count, at)) = r.reported {
                // usage we did not cause (browser, other tools): trust the server until its window has passed
                if count as usize >= limit && count as usize > in_window.len() {
                    wait = wait.max((at + period).saturating_duration_since(now));
                }
            }
        }
        wait
    }
}

struct Limiter {
    pools: Mutex<[PoolState; 2]>,
    high_waiting: AtomicUsize,
    /// when the currently waiting request may go (for the UI)
    waiting_until: Mutex<Option<Instant>>,
}

fn limiter() -> &'static Limiter {
    static L: std::sync::OnceLock<Limiter> = std::sync::OnceLock::new();
    L.get_or_init(|| Limiter {
        // defaults as reported by the API in Dec 2026; replaced by the live headers after the first request
        pools: Mutex::new([
            PoolState::new(&[(5, 10), (15, 60), (30, 300), (600, 21600)]),
            PoolState::new(&[(12, 4), (16, 12), (50, 300), (1000, 21600)]),
        ]),
        high_waiting: AtomicUsize::new(0),
        waiting_until: Mutex::new(None),
    })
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
        let mut wait = l.pools.lock().unwrap()[idx(pool)].wait(now, prio);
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
}

/// The server answered 429: locked for `secs`.
pub fn blocked(pool: Pool, secs: u64) {
    limiter().pools.lock().unwrap()[idx(pool)].blocked_until = Some(Instant::now() + Duration::from_secs(secs));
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
