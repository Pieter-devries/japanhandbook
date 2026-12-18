use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::default_trusted_proxy_cidrs;
use crate::error::{ApiError, ApiResult};

#[derive(Debug, Clone)]
struct BucketEntry {
    count: u32,
    reset_at_ms: u64,
}

#[derive(Debug, Clone)]
pub struct RateLimitInfo {
    pub limit: u32,
    pub remaining: u32,
    pub reset_epoch_secs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IpCidr {
    V4 { network: u32, mask: u32 },
    V6 { network: u128, mask: u128 },
}

fn normalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                IpAddr::V4(v4)
            } else {
                IpAddr::V6(v6)
            }
        }
        other => other,
    }
}

impl IpCidr {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let (addr_str, prefix_opt) = match trimmed.split_once('/') {
            Some((a, p)) => (a.trim(), Some(p.trim())),
            None => (trimmed, None),
        };
        let ip = normalize_ip(addr_str.parse::<IpAddr>().ok()?);
        match ip {
            IpAddr::V4(v4) => {
                let prefix: u32 = match prefix_opt {
                    Some(p) => p.parse().ok()?,
                    None => 32,
                };
                if prefix > 32 {
                    return None;
                }
                let mask = if prefix == 0 {
                    0u32
                } else {
                    u32::MAX << (32 - prefix)
                };
                Some(Self::V4 {
                    network: u32::from(v4) & mask,
                    mask,
                })
            }
            IpAddr::V6(v6) => {
                let prefix: u32 = match prefix_opt {
                    Some(p) => p.parse().ok()?,
                    None => 128,
                };
                if prefix > 128 {
                    return None;
                }
                let mask = if prefix == 0 {
                    0u128
                } else {
                    u128::MAX << (128 - prefix)
                };
                Some(Self::V6 {
                    network: u128::from(v6) & mask,
                    mask,
                })
            }
        }
    }

    fn contains(&self, ip: IpAddr) -> bool {
        match (self, normalize_ip(ip)) {
            (Self::V4 { network, mask }, IpAddr::V4(v4)) => (u32::from(v4) & *mask) == *network,
            (Self::V6 { network, mask }, IpAddr::V6(v6)) => (u128::from(v6) & *mask) == *network,
            _ => false,
        }
    }
}

fn bucket_key_for_ip(ip: IpAddr) -> String {
    match normalize_ip(ip) {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => {
            // Bucket IPv6 addresses by /64 prefix so single-host SLAAC /128 rotation cannot bypass limits
            let segs = v6.segments();
            let masked = Ipv6Addr::new(segs[0], segs[1], segs[2], segs[3], 0, 0, 0, 0);
            format!("{masked}/64")
        }
    }
}

/// Lightweight, bounded in-memory per-IP fixed-window rate limiter.
/// Executes strictly before JSON body buffering, scrypt hashing, or SQLite reads.
pub struct RateLimiter {
    window_ms: u64,
    max_requests: u32,
    max_entries: usize,
    trust_proxy: bool,
    trust_cf_connecting_ip: bool,
    trusted_proxy_cidrs: Vec<IpCidr>,
    buckets: Mutex<HashMap<String, BucketEntry>>,
}

impl RateLimiter {
    pub fn new(window_ms: u64, max_requests: u32, trust_proxy: bool) -> Self {
        let default_cidrs = default_trusted_proxy_cidrs()
            .iter()
            .filter_map(|s| IpCidr::parse(s))
            .collect();
        Self {
            window_ms: window_ms.max(100),
            max_requests: max_requests.max(1),
            max_entries: 10_000,
            trust_proxy,
            trust_cf_connecting_ip: false,
            trusted_proxy_cidrs: default_cidrs,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_trust_cf_connecting_ip(mut self, trust_cf: bool) -> Self {
        self.trust_cf_connecting_ip = trust_cf;
        self
    }

    pub fn with_trusted_proxy_cidrs(mut self, cidrs: &[String]) -> Self {
        self.trusted_proxy_cidrs = cidrs.iter().filter_map(|s| IpCidr::parse(s)).collect();
        self
    }

    fn is_trusted_proxy_peer(&self, peer_ip: IpAddr) -> bool {
        self.trusted_proxy_cidrs
            .iter()
            .any(|cidr| cidr.contains(peer_ip))
    }

    pub fn extract_ip(
        &self,
        remote_ip: &str,
        cf_connecting_ip: Option<&str>,
        x_forwarded_for: Option<&str>,
    ) -> String {
        let parsed_peer = remote_ip.trim().parse::<IpAddr>().ok();
        let fallback = parsed_peer
            .map(bucket_key_for_ip)
            .unwrap_or_else(|| remote_ip.trim().to_string());
        if self.trust_proxy && parsed_peer.is_some_and(|ip| self.is_trusted_proxy_peer(ip)) {
            if self.trust_cf_connecting_ip {
                if let Some(cf_ip) = cf_connecting_ip
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .and_then(|s| s.parse::<IpAddr>().ok())
                {
                    return bucket_key_for_ip(cf_ip);
                }
            }
            if let Some(xff) = x_forwarded_for {
                if let Some(rightmost) = xff
                    .rsplit(',')
                    .map(str::trim)
                    .find(|s| !s.is_empty())
                    .and_then(|s| s.parse::<IpAddr>().ok())
                {
                    return bucket_key_for_ip(rightmost);
                }
            }
        }
        fallback
    }

    pub fn check(&self, ip: &str) -> ApiResult<RateLimitInfo> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= self.max_entries {
            map.retain(|_, v| v.reset_at_ms > now_ms);
            if !map.contains_key(ip) && map.len() >= self.max_entries {
                // Evict oldest low-count buckets (10% of table) instead of clearing all active lockouts.
                let evict_count = (self.max_entries / 10).max(1);
                let mut candidates: Vec<(String, u32, u64)> = map
                    .iter()
                    .map(|(k, v)| (k.clone(), v.count, v.reset_at_ms))
                    .collect();
                candidates.sort_by_key(|(_, count, reset_at)| (*count, *reset_at));
                for (k, _, _) in candidates.into_iter().take(evict_count) {
                    map.remove(&k);
                }
            }
        }

        let entry = map.entry(ip.to_string()).or_insert_with(|| BucketEntry {
            count: 0,
            reset_at_ms: now_ms.saturating_add(self.window_ms),
        });

        if now_ms >= entry.reset_at_ms {
            entry.count = 0;
            entry.reset_at_ms = now_ms.saturating_add(self.window_ms);
        }

        let reset_epoch_secs = entry.reset_at_ms.div_ceil(1000);

        if entry.count >= self.max_requests {
            let remaining_ms = entry.reset_at_ms.saturating_sub(now_ms);
            let retry_after = remaining_ms.div_ceil(1000).max(1);
            return Err(ApiError::rate_limited(
                retry_after,
                self.max_requests,
                reset_epoch_secs,
            ));
        }

        entry.count += 1;
        let remaining = self.max_requests.saturating_sub(entry.count);

        Ok(RateLimitInfo {
            limit: self.max_requests,
            remaining,
            reset_epoch_secs,
        })
    }

    pub fn refund(&self, ip: &str) {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get_mut(ip) {
            if now_ms < entry.reset_at_ms && entry.count > 0 {
                entry.count -= 1;
            }
        }
    }

    pub fn active_bucket_stats(&self) -> (usize, usize) {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        let active = map.values().filter(|v| v.reset_at_ms > now_ms).count();
        (active, self.max_entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_ip_gates_cf_header_canonicalizes_ipv6_slash64_and_enforces_trusted_proxy_cidrs() {
        let proxy_only = RateLimiter::new(60_000, 10, true);
        assert_eq!(
            proxy_only.extract_ip("127.0.0.1", Some("203.0.113.5"), Some("198.51.100.7")),
            "198.51.100.7"
        );

        let cf_enabled = proxy_only.with_trust_cf_connecting_ip(true);
        // S11: IPv6 addresses in the same /64 prefix share one rate-limit bucket
        assert_eq!(
            cf_enabled.extract_ip("127.0.0.1", Some("  2001:0db8::1 "), Some("198.51.100.7")),
            "2001:db8::/64"
        );
        assert_eq!(
            cf_enabled.extract_ip("127.0.0.1", Some("2001:db8::cafe:1234"), None),
            "2001:db8::/64"
        );
        // S11: IPv4-mapped IPv6 maps to canonical IPv4
        assert_eq!(
            cf_enabled.extract_ip("127.0.0.1", Some("::ffff:203.0.113.1"), None),
            "203.0.113.1"
        );
        assert_eq!(
            cf_enabled.extract_ip("127.0.0.1", Some("[2001:db8::1]"), Some("198.51.100.7")),
            "198.51.100.7"
        );
        assert_eq!(
            cf_enabled.extract_ip("127.0.0.1", Some("bad"), Some("bad")),
            "127.0.0.1"
        );

        // S08: Untrusted direct peer IP cannot spoof CF-Connecting-IP or X-Forwarded-For even with trust_proxy=true
        assert_eq!(
            cf_enabled.extract_ip("203.0.113.10", Some("198.51.100.1"), Some("198.51.100.2")),
            "203.0.113.10"
        );
        // Docker bridge proxy peer (172.16.0.0/12) IS trusted by default
        assert_eq!(
            cf_enabled.extract_ip("172.18.0.2", Some("198.51.100.9"), None),
            "198.51.100.9"
        );

        let no_proxy = RateLimiter::new(60_000, 10, false).with_trust_cf_connecting_ip(true);
        assert_eq!(
            no_proxy.extract_ip("127.0.0.1", Some("203.0.113.5"), Some("198.51.100.7")),
            "127.0.0.1"
        );
    }

    #[test]
    fn refund_restores_capacity_without_underflow() {
        let limiter = RateLimiter::new(60_000, 2, true);
        limiter.refund("203.0.113.9");
        assert!(limiter.check("203.0.113.9").is_ok());
        assert!(limiter.check("203.0.113.9").is_ok());
        assert!(limiter.check("203.0.113.9").is_err());

        limiter.refund("203.0.113.9");
        let Ok(info) = limiter.check("203.0.113.9") else {
            panic!("expected refunded slot to succeed");
        };
        assert_eq!(info.remaining, 0);
        assert!(limiter.check("203.0.113.9").is_err());
    }
}
