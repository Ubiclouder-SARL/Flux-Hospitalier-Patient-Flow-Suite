//! Short-lived, single-use tickets for the WebSocket handshake.
//!
//! A browser cannot put an `Authorization` header on a WebSocket upgrade, so
//! *something* has to travel in the URL — and a URL is the leakiest place a
//! credential can be. Full request lines end up in every proxy, load balancer
//! and CDN log between the ward terminal and this box; the URL lands in browser
//! history; a `Referer` can carry it onward. Putting the session token there
//! means the long-lived credential is written down in places we do not control,
//! for its whole twelve-hour life.
//!
//! So the session token never enters a URL. The client asks the API for a
//! ticket: a random string that is worth nothing on its own, good for exactly
//! one connection, dead after a few seconds, and bound to the session that
//! minted it. A ticket lifted off a proxy log buys an attacker a race they have
//! already lost, and nothing at all once it is spent.
//!
//! In-memory is the right home. A restart dropping outstanding tickets is a
//! non-event: the client reconnects and mints a new one. Persisting them would
//! put a credential-shaped thing on disk for no benefit.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::auth::hash_token;

/// What redeeming a ticket proves about the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    /// The user the ticket was minted for.
    pub user_id: Uuid,
    /// SHA-256 of the session token that minted it. Re-checked against the
    /// sessions table at handshake time, so a logout or a revocation between
    /// mint and connect kills the ticket rather than riding through on it.
    pub session_hash: String,
}

/// The set of outstanding tickets, keyed by the hash of the presented string.
///
/// Keyed by hash so that dumping this map, or leaking it through a debug log or
/// a core dump, does not hand out usable tickets — the same reason the sessions
/// table stores `token_hash` and never the token.
#[derive(Default)]
pub struct TicketStore {
    /// hash(ticket) -> (user_id, session_hash, deadline)
    entries: Mutex<HashMap<String, (Uuid, String, Instant)>>,
}

impl TicketStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Mint a ticket for `user_id` bound to the session `session_hash`.
    ///
    /// Returns the raw ticket, which is the only form the client ever sees; the
    /// store keeps only its hash.
    pub fn mint(&self, user_id: Uuid, session_hash: String, ttl: Duration) -> String {
        let raw = crate::auth::random_hex(32);
        let key = hash_token(&raw);
        let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        guard.insert(key, (user_id, session_hash, Instant::now() + ttl));
        Self::prune_locked(&mut guard);
        raw
    }

    /// Spend a ticket.
    ///
    /// Single-use by construction: the entry is removed *before* it is examined,
    /// so a ticket cannot be replayed even by two requests that arrive at once,
    /// and an expired ticket is cleaned up on the attempt rather than lingering
    /// until the next mint.
    pub fn redeem(&self, raw: &str) -> Option<Ticket> {
        let key = hash_token(raw);
        let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let (user_id, session_hash, deadline) = guard.remove(&key)?;
        if Instant::now() >= deadline {
            return None;
        }
        Some(Ticket {
            user_id,
            session_hash,
        })
    }

    /// Outstanding tickets. Nothing in the server needs to count them; they are
    /// here so the tests can prove a ticket is spent and pruning works.
    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.entries.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Drop entries whose deadline has passed.
    ///
    /// A client that mints and never connects — a page opened and closed, a
    /// socket refused by the network — would otherwise leave a row per attempt
    /// forever. Tickets are cheap but an unbounded map is not.
    fn prune_locked(guard: &mut HashMap<String, (Uuid, String, Instant)>) {
        if guard.len() > 1024 {
            let now = Instant::now();
            guard.retain(|_, (_, _, deadline)| *deadline > now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> (Uuid, Uuid) {
        (Uuid::now_v7(), Uuid::now_v7())
    }

    #[test]
    fn a_ticket_redeems_once_and_never_again() {
        let store = TicketStore::new();
        let (uid, _) = ids();
        let raw = store.mint(uid, "session-hash".into(), Duration::from_secs(60));

        let first = store.redeem(&raw).expect("the ticket must redeem");
        assert_eq!(first.user_id, uid);
        assert_eq!(first.session_hash, "session-hash");

        assert!(
            store.redeem(&raw).is_none(),
            "a spent ticket must not open a second socket"
        );
    }

    #[test]
    fn an_expired_ticket_is_refused() {
        let store = TicketStore::new();
        let (uid, _) = ids();
        // A zero-length TTL is already dead the moment it is minted.
        let raw = store.mint(uid, "h".into(), Duration::ZERO);
        assert!(store.redeem(&raw).is_none(), "a dead ticket must not redeem");
    }

    #[test]
    fn an_unknown_ticket_is_refused() {
        let store = TicketStore::new();
        assert!(store.redeem("not-a-ticket").is_none());
        assert!(store.is_empty());
    }

    #[test]
    fn spending_one_ticket_does_not_spend_another() {
        let store = TicketStore::new();
        let (uid_a, uid_b) = ids();
        let a = store.mint(uid_a, "ha".into(), Duration::from_secs(60));
        let b = store.mint(uid_b, "hb".into(), Duration::from_secs(60));

        assert_eq!(store.redeem(&a).map(|t| t.user_id), Some(uid_a));
        assert_eq!(store.redeem(&b).map(|t| t.user_id), Some(uid_b));
        assert!(store.is_empty(), "both are spent");
    }

    #[test]
    fn the_raw_ticket_is_not_the_stored_key() {
        let store = TicketStore::new();
        let (uid, _) = ids();
        let raw = store.mint(uid, "h".into(), Duration::from_secs(60));
        // The map is keyed by the hash, so the raw ticket is not a key and the
        // stored key is not the ticket.
        assert_eq!(raw.len(), 64);
        assert_ne!(raw, hash_token(&raw));
        assert!(
            !store
                .entries
                .lock()
                .unwrap()
                .keys()
                .any(|k| k == &raw),
            "the raw ticket must never be the stored key"
        );
    }

    #[test]
    fn tickets_are_distinct_across_mints() {
        let store = TicketStore::new();
        let (uid, _) = ids();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..50 {
            assert!(seen.insert(store.mint(uid, "h".into(), Duration::from_secs(60))));
        }
    }

    #[test]
    fn pruning_drops_dead_entries() {
        let store = TicketStore::new();
        let (uid, _) = ids();
        // Everything is already expired; the next mint past the prune threshold
        // must clear them rather than accumulate.
        for _ in 0..1100 {
            store.mint(uid, "h".into(), Duration::ZERO);
        }
        assert!(
            store.len() <= 1024,
            "dead tickets must be pruned, got {}",
            store.len()
        );
    }
}
