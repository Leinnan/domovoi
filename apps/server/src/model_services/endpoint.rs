//! Which API addresses a service may use.
//!
//! HTTPS is accepted everywhere. Plain HTTP only reaches hosts that cannot be
//! on the public internet: this machine, private and link-local networks,
//! carrier-grade NAT (Tailscale), and names that only resolve locally. That
//! covers a self-hosted model server on the LAN without sending a key in the
//! clear across the internet.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Hostname suffixes that only resolve on a local network.
const LOCAL_SUFFIXES: [&str; 7] = [
    ".localhost",
    ".local",
    ".internal",
    ".lan",
    ".home.arpa",
    ".ts.net",
    ".test",
];

/// The protocol an address is for, which decides what its path may end in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// Claude Code appends `/v1/messages`.
    Anthropic,
    /// Codex appends `/responses`.
    Responses,
}

/// Normalises and checks an address: no credentials, query or fragment;
/// HTTPS, or HTTP to a local host.
pub fn validate(endpoint: &str, protocol: Protocol) -> Result<String, String> {
    let endpoint = endpoint.trim().trim_end_matches('/').to_owned();
    let url = url::Url::parse(&endpoint).map_err(|_| "Enter a complete API address.")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Put the credential in the API key field, not in the address.".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("The API address cannot include a query or fragment.".into());
    }
    match url.scheme() {
        "https" => {}
        "http" if is_local(&url) => {}
        "http" => {
            return Err(
                "Use HTTPS for this address. Plain HTTP is accepted only for this machine and local networks."
                    .into(),
            );
        }
        _ => return Err("The API address must start with https:// or http://.".into()),
    }
    let path = url.path().trim_end_matches('/');
    match protocol {
        Protocol::Anthropic if path.ends_with("/v1/messages") || path.ends_with("/v1") => {
            Err("Leave /v1 off the Anthropic address: Claude Code adds /v1/messages itself.".into())
        }
        Protocol::Responses if path.ends_with("/responses") => {
            Err("Leave /responses off the address: Codex adds it itself.".into())
        }
        _ => Ok(endpoint),
    }
}

/// Whether the address's host cannot be on the public internet.
pub fn is_local(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(ip)) => local_v4(ip),
        Some(url::Host::Ipv6(ip)) => local_v6(ip),
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost"
                || LOCAL_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
                // A single label (`gpu-box`) resolves only on a local network.
                || !name.contains('.')
                || name.parse::<IpAddr>().is_ok_and(|ip| match ip {
                    IpAddr::V4(v4) => local_v4(v4),
                    IpAddr::V6(v6) => local_v6(v6),
                })
        }
        None => false,
    }
}

fn local_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        // 100.64.0.0/10: carrier-grade NAT, which Tailscale uses.
        || (a == 100 && (64..128).contains(&b))
}

fn local_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    ip.is_loopback()
        // fc00::/7 unique local, fe80::/10 link-local.
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || ip.to_ipv4_mapped().is_some_and(local_v4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_is_accepted_and_trailing_slashes_dropped() {
        assert_eq!(
            validate("https://api.deepseek.com/anthropic/", Protocol::Anthropic).unwrap(),
            "https://api.deepseek.com/anthropic"
        );
        assert_eq!(
            validate(" https://api.z.ai/api/v1 ", Protocol::Responses).unwrap(),
            "https://api.z.ai/api/v1"
        );
    }

    #[test]
    fn plain_http_reaches_only_local_hosts() {
        for ok in [
            "http://localhost:11434",
            "http://127.0.0.1:8000",
            "http://[::1]:8000",
            "http://192.168.1.20:8000",
            "http://10.0.0.5",
            "http://172.20.1.1",
            "http://100.101.102.103:4000",
            "http://169.254.10.10",
            "http://[fd12:3456::1]:8000",
            "http://gpu-box:8000",
            "http://ollama.local:11434",
            "http://llm.home.arpa",
            "http://box.tailnet-name.ts.net",
            "http://host.docker.internal:4000",
        ] {
            assert!(validate(ok, Protocol::Responses).is_ok(), "{ok}");
        }
        for refused in [
            "http://api.deepseek.com",
            "http://8.8.8.8",
            "http://100.200.1.1",
            "http://[2001:db8::1]",
            "ftp://localhost",
            "api.deepseek.com",
        ] {
            assert!(validate(refused, Protocol::Responses).is_err(), "{refused}");
        }
    }

    #[test]
    fn credentials_queries_and_appended_paths_are_refused() {
        assert!(validate("https://user:pw@api.example.test", Protocol::Responses).is_err());
        assert!(validate("https://api.example.test?key=1", Protocol::Responses).is_err());
        assert!(validate("https://api.example.test/v1", Protocol::Anthropic).is_err());
        assert!(validate("https://api.example.test/v1/messages", Protocol::Anthropic).is_err());
        assert!(validate("https://api.example.test/v1/responses", Protocol::Responses).is_err());
        // A Responses base often ends in /v1: that is where Codex appends.
        assert!(validate("https://api.example.test/v1", Protocol::Responses).is_ok());
    }
}
