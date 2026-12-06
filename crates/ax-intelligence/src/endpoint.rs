//! Where a request may go. The host is resolved once, every address it
//! resolves to must be allowed, and the connection is pinned to the checked
//! address so that a second lookup cannot point somewhere else.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::error::IntelligenceError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    /// Path of the base URL, without a trailing slash.
    pub path: String,
    pub address: SocketAddr,
}

impl Pinned {
    pub fn base_url(&self) -> String {
        let default = if self.scheme == "https" { 443 } else { 80 };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == default {
            format!("{}://{}{}", self.scheme, host, self.path)
        } else {
            format!("{}://{}:{}{}", self.scheme, host, self.port, self.path)
        }
    }
}

pub trait Resolve: Send + Sync {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, IntelligenceError>;
}

/// The operating system's resolver.
pub struct SystemResolver;

impl Resolve for SystemResolver {
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<IpAddr>, IntelligenceError> {
        use std::net::ToSocketAddrs;
        (host, port)
            .to_socket_addrs()
            .map(|addresses| addresses.map(|address| address.ip()).collect())
            .map_err(|_| IntelligenceError::ProviderUnavailable)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressClass {
    Public,
    Loopback,
    /// Private, link-local (which holds cloud metadata), carrier-grade NAT,
    /// unspecified, multicast, documentation and reserved ranges.
    Internal,
}

fn class_v4(ip: Ipv4Addr) -> AddressClass {
    let [a, b, c, _] = ip.octets();
    if ip.is_loopback() {
        return AddressClass::Loopback;
    }
    let internal = ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240;
    if internal {
        AddressClass::Internal
    } else {
        AddressClass::Public
    }
}

pub fn classify(ip: IpAddr) -> AddressClass {
    match ip {
        IpAddr::V4(ip) => class_v4(ip),
        IpAddr::V6(ip) => {
            if ip.is_loopback() {
                return AddressClass::Loopback;
            }
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return class_v4(mapped);
            }
            let segments = ip.segments();
            // NAT64 64:ff9b::/96 and 6to4 2002::/16 carry an IPv4 address.
            if segments[0] == 0x64 && segments[1] == 0xff9b && segments[2..6] == [0, 0, 0, 0] {
                return class_v4(Ipv4Addr::new(
                    (segments[6] >> 8) as u8,
                    segments[6] as u8,
                    (segments[7] >> 8) as u8,
                    segments[7] as u8,
                ));
            }
            if segments[0] == 0x2002 {
                return class_v4(Ipv4Addr::new(
                    (segments[1] >> 8) as u8,
                    segments[1] as u8,
                    (segments[2] >> 8) as u8,
                    segments[2] as u8,
                ));
            }
            let internal = ip.is_unspecified()
                || ip.is_multicast()
                || (segments[0] & 0xfe00) == 0xfc00
                || (segments[0] & 0xffc0) == 0xfe80
                || (segments[0] == 0x2001 && segments[1] == 0x0db8)
                || ip == Ipv6Addr::UNSPECIFIED;
            if internal {
                AddressClass::Internal
            } else {
                AddressClass::Public
            }
        }
    }
}

fn refused(reason: &str) -> IntelligenceError {
    IntelligenceError::ConfigInvalid {
        key: "endpoint".into(),
        reason: reason.into(),
    }
}

/// Split `scheme://host[:port][/path]`. Userinfo, query and fragment are refused.
fn parse(url: &str) -> Result<(String, String, u16, String), IntelligenceError> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| refused("is not a URL"))?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err(refused("must be https, or http to this machine"));
    }
    if rest.contains(['?', '#', '@', ' ', '\\']) || rest.chars().any(char::is_control) {
        return Err(refused("must not hold credentials, a query or a fragment"));
    }
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], rest[index..].trim_end_matches('/')),
        None => (rest, ""),
    };
    let default = if scheme == "https" { 443 } else { 80 };
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let (host, after) = inner
            .split_once(']')
            .ok_or_else(|| refused("has a malformed address"))?;
        let port = match after.strip_prefix(':') {
            Some(port) => port.parse().map_err(|_| refused("has a malformed port"))?,
            None if after.is_empty() => default,
            None => return Err(refused("has a malformed address")),
        };
        (host.to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (
                host.to_string(),
                port.parse().map_err(|_| refused("has a malformed port"))?,
            ),
            None => (authority.to_string(), default),
        }
    };
    if host.is_empty() || port == 0 {
        return Err(refused("has no host"));
    }
    Ok((scheme, host.to_ascii_lowercase(), port, path.to_string()))
}

/// Check a provider's base URL and pin its address.
///
/// - Every resolved address must be public, or loopback when the provider is
///   marked `local` and `allow_loopback` is on. One internal address among
///   several refuses the host.
/// - `http` is accepted only to loopback.
pub fn validate(
    url: &str,
    local: bool,
    allow_loopback: bool,
    resolver: &dyn Resolve,
) -> Result<Pinned, IntelligenceError> {
    let (scheme, host, port, path) = parse(url)?;
    let addresses = match host.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => resolver.resolve(&host, port)?,
    };
    let first = *addresses
        .first()
        .ok_or(IntelligenceError::ProviderUnavailable)?;
    for address in &addresses {
        match classify(*address) {
            AddressClass::Public => {}
            AddressClass::Loopback if local && allow_loopback => {}
            AddressClass::Loopback => {
                return Err(refused(
                    "points at this machine; mark the provider local and allow loopback",
                ))
            }
            AddressClass::Internal => {
                return Err(refused("points at a private or reserved address"))
            }
        }
    }
    let all_loopback = addresses
        .iter()
        .all(|address| classify(*address) == AddressClass::Loopback);
    if scheme == "http" && !all_loopback {
        return Err(refused("must be https, or http to this machine"));
    }
    if local && !all_loopback {
        return Err(refused(
            "is marked local but does not point at this machine",
        ));
    }
    Ok(Pinned {
        scheme,
        host,
        port,
        path,
        address: SocketAddr::new(first, port),
    })
}
