// ============================================================================
// FILE SUMMARY: SSRF protection & DNS-rebinding defense for outbound Web-lane
// requests (§6.3-D of architecture.md).
// CONNECTIONS:
//   - Called by: crates/egress/src/lib.rs before every fetch_page / search / MCP HTTP call.
//   - Uses: `url`, `ipnet`, and `tokio::net::lookup_host` (allowed ONLY inside crates/egress).
// ============================================================================

use ipnet::{Ipv4Net, Ipv6Net};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use thiserror::Error;
use url::Url;

#[derive(Debug, Error)]
pub enum SsrfError {
    #[error("Invalid URL '{0}': {1}")]
    InvalidUrl(String, String),
    #[error("Disallowed URL scheme '{0}' (only http and https are allowed)")]
    DisallowedScheme(String),
    #[error("URL missing host")]
    MissingHost,
    #[error("Blocked internal or local hostname '{0}'")]
    BlockedHostname(String),
    #[error("DNS lookup failed for '{0}': {1}")]
    DnsResolutionFailed(String, String),
    #[error("SSRF blocked non-public IP address '{0}' for host '{1}'")]
    BlockedIpAddress(IpAddr, String),
}

pub fn is_public_ip(ip: IpAddr) -> bool {
    // is_public_ip(ip) checks that an IPv4/IPv6 address is globally routable and not private/loopback/metadata
    // Called from: validate_and_resolve_url() in crates/egress/src/ssrf.rs
    // Connects to: EgressClient::build_pinned_client() in crates/egress/src/lib.rs
    match ip {
        IpAddr::V4(v4) => is_public_ipv4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return is_public_ipv4(mapped_v4);
            }
            is_public_ipv6(v6)
        }
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    // is_public_ipv4(ip) rejects loopback, RFC1918, link-local (169.254/16), CGNAT (100.64/10), broadcast, multicast
    // Called from: is_public_ip() in crates/egress/src/ssrf.rs
    // Connects to: ipnet::Ipv4Net range matchers
    let blocked_nets = [
        Ipv4Net::new(Ipv4Addr::new(0, 0, 0, 0), 8).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(10, 0, 0, 0), 8).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(100, 64, 0, 0), 10).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(127, 0, 0, 0), 8).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(169, 254, 0, 0), 16).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(172, 16, 0, 0), 12).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(192, 0, 0, 0), 24).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(192, 168, 0, 0), 16).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(198, 18, 0, 0), 15).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(224, 0, 0, 0), 4).unwrap(),
        Ipv4Net::new(Ipv4Addr::new(240, 0, 0, 0), 4).unwrap(),
    ];
    !blocked_nets.iter().any(|net| net.contains(&ip))
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    // is_public_ipv6(ip) rejects unspecified, loopback (::1), ULA (fc00::/7), link-local (fe80::/10), multicast
    // Called from: is_public_ip() in crates/egress/src/ssrf.rs
    // Connects to: ipnet::Ipv6Net range matchers
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    let ula = Ipv6Net::new(Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7).unwrap();
    let link_local = Ipv6Net::new(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10).unwrap();
    !(ula.contains(&ip) || link_local.contains(&ip))
}

pub async fn validate_and_resolve_url(
    raw_url: &str,
    explicitly_whitelisted_searxng_origin: Option<&str>,
) -> Result<(Url, String, Vec<SocketAddr>), SsrfError> {
    // validate_and_resolve_url() parses URL, rejects internal hosts/IPs, and returns validated SocketAddrs for DNS pinning
    // Called from: EgressClient::fetch_page and EgressClient::execute_public_request in crates/egress/src/lib.rs
    // Connects to: tokio::net::lookup_host and EgressClient DNS-pinned reqwest client
    let parsed = Url::parse(raw_url).map_err(|e| SsrfError::InvalidUrl(raw_url.to_string(), e.to_string()))?;

    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(SsrfError::DisallowedScheme(scheme.to_string()));
    }

    let host = parsed.host_str().ok_or(SsrfError::MissingHost)?.to_lowercase();
    let port = parsed.port_or_known_default().unwrap_or(443);

    let is_whitelisted_searxng = explicitly_whitelisted_searxng_origin
        .and_then(|orig| Url::parse(orig).ok())
        .map(|orig_url| {
            orig_url.scheme() == parsed.scheme()
                && orig_url.host_str().map(|h| h.eq_ignore_ascii_case(&host)).unwrap_or(false)
                && orig_url.port_or_known_default() == parsed.port_or_known_default()
        })
        .unwrap_or(false);

    if !is_whitelisted_searxng
        && (host == "localhost"
            || host.ends_with(".local")
            || host.ends_with(".internal")
            || host.ends_with(".localhost"))
    {
        return Err(SsrfError::BlockedHostname(host));
    }

    let lookup_target = format!("{host}:{port}");
    let resolved: Vec<SocketAddr> = tokio::net::lookup_host(&lookup_target)
        .await
        .map_err(|e| SsrfError::DnsResolutionFailed(host.clone(), e.to_string()))?
        .collect();

    if resolved.is_empty() {
        return Err(SsrfError::DnsResolutionFailed(
            host,
            "zero addresses returned".to_string(),
        ));
    }

    if !is_whitelisted_searxng {
        for addr in &resolved {
            if !is_public_ip(addr.ip()) {
                return Err(SsrfError::BlockedIpAddress(addr.ip(), host));
            }
        }
    }

    Ok((parsed, host, resolved))
}
