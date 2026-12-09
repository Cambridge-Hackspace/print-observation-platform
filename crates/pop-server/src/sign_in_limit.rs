//! Failed sign-ins, limited (#135): per account and per client address.
//!
//! Every failed sign-in with a password costs an Argon2 hash and adds an
//! audit row. Without a limit, that is unbounded password guessing, and a
//! cheap way to load the server and grow the audit log. So POP keeps, for
//! each username tried and each client address, when its recent failures
//! were. Once either holds `[sign_in] failures_per_account` (or
//! `failures_per_address`) failures within `failure_window_secs`, a sign-in
//! from it is refused before any hashing, until the oldest of those ages out.
//!
//! The account is the username as typed (trimmed, lowercased), whether or
//! not an account has it, so the refusal says nothing about which usernames
//! exist. An IPv6 client counts by its /64, the block one device is given.
//!
//! Kept in memory: a restart forgets them. Card taps and providers' sign-ins
//! (#14, #18) are not limited here: neither guesses a password POP checks.

use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    sync::{Arc, Mutex},
};

use crate::config;

/// The failures recently counted, shared by every request.
#[derive(Clone)]
pub struct SignInLimit {
    rules: Rules,
    seen: Arc<Mutex<Seen>>,
}

/// The limits, from `[sign_in]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rules {
    per_account: usize,
    per_address: usize,
    window: i64,
}

#[derive(Default)]
struct Seen {
    accounts: HashMap<String, VecDeque<i64>>,
    addresses: HashMap<IpAddr, VecDeque<i64>>,
}

impl Default for SignInLimit {
    fn default() -> Self {
        Self::new(&config::SignIn::default())
    }
}

impl SignInLimit {
    pub fn new(c: &config::SignIn) -> Self {
        Self {
            rules: Rules {
                per_account: c.failures_per_account as usize,
                per_address: c.failures_per_address as usize,
                window: i64::from(c.failure_window_secs),
            },
            seen: Arc::new(Mutex::new(Seen::default())),
        }
    }

    /// Whether a sign-in as `username` from `client` may be tried at `now`
    /// (Unix seconds): `None` if it may, or how many seconds until it may.
    pub fn held(&self, username: &str, client: Option<IpAddr>, now: i64) -> Option<i64> {
        let seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        let account = wait(
            seen.accounts.get(&account_key(username)),
            self.rules.per_account,
            self.rules.window,
            now,
        );
        let address = client.and_then(|c| {
            wait(
                seen.addresses.get(&address_key(c)),
                self.rules.per_address,
                self.rules.window,
                now,
            )
        });
        account.max(address)
    }

    /// Count a failed sign-in as `username` from `client` at `now`.
    pub fn failed(&self, username: &str, client: Option<IpAddr>, now: i64) {
        let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        let window = self.rules.window;
        // What has aged out counts for nothing: forget it, so the map holds
        // only what one window can add.
        seen.accounts
            .retain(|_, t| t.back().is_some_and(|&b| b > now - window));
        seen.addresses
            .retain(|_, t| t.back().is_some_and(|&b| b > now - window));
        push(
            seen.accounts.entry(account_key(username)).or_default(),
            now,
            self.rules.per_account,
        );
        if let Some(c) = client {
            push(
                seen.addresses.entry(address_key(c)).or_default(),
                now,
                self.rules.per_address,
            );
        }
    }
}

/// Seconds until a key holding `times` may try again, if it is held.
fn wait(times: Option<&VecDeque<i64>>, limit: usize, window: i64, now: i64) -> Option<i64> {
    let times = times?;
    let within = times.iter().filter(|&&t| t > now - window).count();
    if within < limit {
        return None;
    }
    // Held until the oldest failure that makes up the limit ages out.
    let oldest = times.get(times.len().checked_sub(limit)?)?;
    Some((oldest + window - now).max(1))
}

/// Keep the newest `limit` times: no more are ever needed to decide.
fn push(times: &mut VecDeque<i64>, now: i64, limit: usize) {
    times.push_back(now);
    while times.len() > limit {
        times.pop_front();
    }
}

fn account_key(username: &str) -> String {
    username.trim().to_lowercase()
}

/// An IPv4 address as itself; an IPv6 one as its /64.
fn address_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let s = v6.segments();
                IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(per_account: u32, per_address: u32, window: u32) -> SignInLimit {
        SignInLimit::new(&config::SignIn {
            failures_per_account: per_account,
            failures_per_address: per_address,
            failure_window_secs: window,
            ..config::SignIn::default()
        })
    }

    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    #[test]
    fn an_account_is_held_at_its_limit_and_free_once_the_oldest_ages_out() {
        let l = limit(3, 100, 900);
        for t in [1000, 1010, 1020] {
            assert_eq!(l.held("grace", ip("203.0.113.1"), t), None, "at {t}");
            l.failed("grace", ip("203.0.113.1"), t);
        }
        // The third failure was at 1020: held, from any address, until the
        // first (1000) is a window old.
        assert_eq!(l.held("grace", ip("198.51.100.7"), 1021), Some(879));
        assert_eq!(l.held("grace", None, 1899), Some(1));
        assert_eq!(l.held("grace", None, 1900), None);
        // Another account is not held.
        assert_eq!(l.held("ada", ip("198.51.100.7"), 1021), None);
    }

    #[test]
    fn an_address_is_held_at_its_limit_whatever_the_usernames() {
        let l = limit(100, 3, 600);
        for (n, t) in ["a", "b", "c"].into_iter().zip([10, 20, 30]) {
            l.failed(n, ip("203.0.113.1"), t);
        }
        assert_eq!(l.held("d", ip("203.0.113.1"), 31), Some(579));
        assert_eq!(l.held("d", ip("203.0.113.2"), 31), None);
        assert_eq!(l.held("d", None, 31), None);
        assert_eq!(l.held("d", ip("203.0.113.1"), 610), None);
    }

    #[test]
    fn the_account_is_the_username_as_typed_however_it_is_cased() {
        let l = limit(2, 100, 900);
        l.failed("Grace", None, 1);
        l.failed(" grace ", None, 2);
        assert!(l.held("GRACE", None, 3).is_some());
    }

    #[test]
    fn an_ipv6_client_counts_by_its_64() {
        let l = limit(100, 2, 900);
        l.failed("a", ip("2001:db8:1:2::1"), 1);
        l.failed("b", ip("2001:db8:1:2:ffff::9"), 2);
        assert!(l.held("c", ip("2001:db8:1:2::abcd"), 3).is_some());
        assert_eq!(l.held("c", ip("2001:db8:1:3::1"), 3), None);
        // An IPv4 address written as IPv6 is that IPv4 address.
        l.failed("a", ip("::ffff:203.0.113.9"), 1);
        l.failed("b", ip("203.0.113.9"), 2);
        assert!(l.held("c", ip("203.0.113.9"), 3).is_some());
    }

    #[test]
    fn what_has_aged_out_is_forgotten() {
        let l = limit(5, 5, 60);
        for i in 0..50 {
            l.failed(&format!("u{i}"), ip(&format!("203.0.113.{i}")), 100);
        }
        l.failed("late", ip("198.51.100.1"), 161);
        let seen = l.seen.lock().unwrap();
        assert_eq!(seen.accounts.len(), 1);
        assert_eq!(seen.addresses.len(), 1);
    }
}
