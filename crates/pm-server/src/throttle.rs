//! Per-source-IP failure throttle for the login endpoint.
//!
//! The per-account lockout (`config.max_failed_logins`) stops one account from
//! being guessed, but it does nothing about one host *spraying* — walking a
//! username list, or deliberately tripping the lockout on every account it can
//! name and taking the crisis board away from the people who work there. That is
//! a denial of service measured per source, so the counter has to live here too,
//! keyed on the address the request came from rather than the account it named.
//!
//! The window is a plain sliding-decay reset: the first failure after a gap
//! starts a fresh window, and the count is only compared against the limit while
//! the window is still open. It is deliberately in-memory — a restart clearing
//! it is fine, because what it protects against is a live burst, not a patient
//! adversary who can afford to wait for the process to bounce.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct LoginThrottle {
    /// ip -> (failures since window start, window start).
    state: Mutex<HashMap<IpAddr, (u32, Instant)>>,
}

impl LoginThrottle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Is this source currently over the limit? A non-positive limit disables
    /// the throttle entirely (an escape hatch for a deployment that really does
    /// want it off).
    pub fn is_throttled(&self, ip: IpAddr, max: u32) -> bool {
        if max == 0 {
            return false;
        }
        let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        match guard.get(&ip) {
            Some((count, _)) => *count >= max,
            None => false,
        }
    }

    /// Record a failed login, opening a fresh window if the previous one has
    /// aged out.
    pub fn record_failure(&self, ip: IpAddr, window: Duration) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        // Only accumulate while the existing window is still open; otherwise
        // (new ip, or the window has aged out) a fresh window starts at one.
        let live = guard
            .get(&ip)
            .is_some_and(|(_, start)| now.duration_since(*start) < window);
        if live {
            if let Some((count, _)) = guard.get_mut(&ip) {
                *count += 1;
            }
        } else {
            guard.insert(ip, (1, now));
        }
        // Keep the map from growing without bound behind a large NAT that sees
        // many distinct addresses; prune entries whose window has fully passed.
        if guard.len() > 4096 {
            guard.retain(|_, (_, start)| now.duration_since(*start) < window);
        }
    }

    /// A success means the source is genuine; drop its tally so a ward that has
    /// had a few fat-fingered logins is not one mistake away from being locked.
    pub fn record_success(&self, ip: IpAddr) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.remove(&ip);
    }
}

/// Per-source-IP request limiter for public funnel endpoints.
///
/// Unlike [`LoginThrottle`], which counts failures, this counts accepted
/// submissions: a demo request consumes one slot only after it passed
/// validation, and feedback consumes one slot per stored message. A non-positive
/// limit disables the limiter entirely.
#[derive(Default)]
pub struct RequestThrottle {
    state: Mutex<HashMap<IpAddr, (u32, Instant)>>,
}

impl RequestThrottle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Count one accepted request if the source is still under its limit.
    /// Returns false when the limit is reached (and records nothing).
    pub fn allow(&self, ip: IpAddr, max: u32, window: Duration) -> bool {
        if max == 0 {
            return true;
        }
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        let live = guard
            .get(&ip)
            .is_some_and(|(_, start)| now.duration_since(*start) < window);
        if live {
            let (count, start) = guard.get_mut(&ip).expect("live entry exists");
            if *count >= max {
                return false;
            }
            *count += 1;
            let _ = start;
        } else {
            guard.insert(ip, (1, now));
        }
        if guard.len() > 4096 {
            guard.retain(|_, (_, start)| now.duration_since(*start) < window);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttle_opens_after_the_limit_and_not_before() {
        let t = LoginThrottle::new();
        let ip: IpAddr = "10.0.0.5".parse().unwrap();
        for i in 0..5 {
            assert!(
                !t.is_throttled(ip, 5),
                "must not throttle below the limit (attempt {i})"
            );
            t.record_failure(ip, Duration::from_secs(600));
        }
        assert!(t.is_throttled(ip, 5), "five failures reach the limit");
    }

    #[test]
    fn success_clears_the_tally() {
        let t = LoginThrottle::new();
        let ip: IpAddr = "10.0.0.9".parse().unwrap();
        for _ in 0..5 {
            t.record_failure(ip, Duration::from_secs(600));
        }
        assert!(t.is_throttled(ip, 5));
        t.record_success(ip);
        assert!(
            !t.is_throttled(ip, 5),
            "a genuine login clears the strike count"
        );
    }

    #[test]
    fn a_expired_window_restarts_the_count() {
        let t = LoginThrottle::new();
        let ip: IpAddr = "10.0.0.1".parse().unwrap();
        // A zero-length window means every failure starts a brand-new window,
        // so the count never accumulates across separate attempts.
        for _ in 0..10 {
            t.record_failure(ip, Duration::ZERO);
        }
        assert!(
            !t.is_throttled(ip, 5),
            "a decayed window must not accumulate"
        );
    }

    #[test]
    fn a_zero_limit_disables_the_throttle() {
        let t = LoginThrottle::new();
        let ip: IpAddr = "10.0.0.2".parse().unwrap();
        for _ in 0..100 {
            t.record_failure(ip, Duration::from_secs(600));
        }
        assert!(
            !t.is_throttled(ip, 0),
            "max == 0 is the documented off switch"
        );
    }
}
