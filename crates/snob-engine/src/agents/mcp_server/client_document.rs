use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use snob_ig::http;
use url::Url;

pub const MOST_BYTES: usize = 64 * 1024;

pub const WITHIN: Duration = Duration::from_secs(8);

pub async fn fetch(address: Url) -> Result<String, &'static str> {
    const UNREACHABLE: &str = "the client's metadata document could not be fetched";
    let Some(url::Host::Domain(host)) = address.host() else {
        return Err("the client's metadata document is not at a named host");
    };
    let host = host.to_string();
    let resolving = tokio::net::lookup_host((host.as_str(), 443));
    let addresses: Vec<SocketAddr> = tokio::time::timeout(WITHIN, resolving)
        .await
        .map_err(|_| UNREACHABLE)?
        .map_err(|_| UNREACHABLE)?
        .collect();
    if addresses.is_empty() {
        return Err(UNREACHABLE);
    }
    if !addresses.iter().all(|address| public(address.ip())) {
        return Err("the client's metadata document is at an address that is not public");
    }
    let client = http::plain_pinned(
        &format!("snob/{}", env!("CARGO_PKG_VERSION")),
        &host,
        &addresses,
        WITHIN,
    )
    .map_err(|_| UNREACHABLE)?;
    let response = client
        .get(address)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|_| UNREACHABLE)?;
    if response.status() != http::reqwest::StatusCode::OK {
        return Err(UNREACHABLE);
    }
    if response
        .content_length()
        .is_some_and(|length| length > MOST_BYTES as u64)
    {
        return Err("the client's metadata document is too large");
    }
    http::read_capped(response, MOST_BYTES)
        .await
        .map_err(|_| UNREACHABLE)
}

pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (18..20).contains(&b))
        || a >= 240)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let segments = ip.segments();
    let first = segments[0];
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || segments[..6] == [0; 6]
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || (first & 0xffc0) == 0xfec0
        || (first == 0x2001 && segments[1] == 0x0db8)
        || (first == 0x0064 && segments[1] == 0xff9b)
        || first == 0x2002
        || (first == 0x2001 && segments[1] == 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_public_address_is_fetched_from() {
        for taken in [
            "1.1.1.1",
            "160.79.104.10",
            "104.18.32.47",
            "2606:4700::6812:202f",
            "2a00:1450:4003:80f::200e",
        ] {
            assert!(public(taken.parse().unwrap()), "{taken}");
        }
        for refused in [
            "127.0.0.1",
            "127.8.8.8",
            "10.0.0.1",
            "172.16.5.5",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "0.1.2.3",
            "192.0.0.8",
            "198.18.0.1",
            "192.0.2.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::127.0.0.1",
            "fc00::1",
            "fd00:ec2::254",
            "fe80::1",
            "fe80::a9fe:a9fe",
            "fec0::1",
            "ff02::1",
            "2001:db8::1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
        ] {
            assert!(!public(refused.parse().unwrap()), "{refused}");
        }
    }

    #[tokio::test]
    async fn a_document_on_this_computer_is_never_fetched() {
        let refused = fetch(Url::parse("https://localhost/client.json").unwrap()).await;
        assert_eq!(
            refused,
            Err("the client's metadata document is at an address that is not public")
        );
        let refused = fetch(Url::parse("https://127.0.0.1/client.json").unwrap()).await;
        assert_eq!(
            refused,
            Err("the client's metadata document is not at a named host")
        );
    }
}
