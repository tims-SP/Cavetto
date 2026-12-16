//! Public HTTPS transport for the desktop feed and video apps.
//! Clients must be used only for the exact URL validated here. Direct requests
//! pin all resolved addresses. An explicit trusted HTTPS proxy owns its upstream
//! DNS and network policy. HTTP redirects never inherit approval.
use reqwest::{blocking::Client, NoProxy, Proxy};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;
use url::Url;

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_documentation()
                || v.octets()[0] == 0
                || v.octets()[0] >= 224
                || matches!(
                    v.octets(),
                    [100, 64..=127, _, _] | [198, 18..=19, _, _] | [192, 0, 0, _]
                ))
        }
        IpAddr::V6(v) => {
            (v.segments()[0] & 0xe000) == 0x2000
                && !matches!(v.segments(), [0x2001, 0 | 0xdb8, ..] | [0x2002, ..])
        }
    }
}

pub fn public_endpoint(url: &Url) -> Result<Vec<SocketAddr>, String> {
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.as_str().len() > 4096
        || url.port_or_known_default() != Some(443)
    {
        return Err("Use public HTTPS on port 443 without credentials or fragments".into());
    }
    let host = url.domain().ok_or("Use a public domain name")?;
    let domain = host.trim_end_matches('.');
    if !domain.contains('.') || domain.ends_with(".local") || domain.ends_with(".localhost") {
        return Err("Use a public domain name".into());
    }
    let addresses: Vec<_> = (host, 443)
        .to_socket_addrs()
        .map_err(|_| "Cannot resolve public hostname")?
        .collect();
    if addresses.is_empty() || !addresses.iter().all(|addr| public(addr.ip())) {
        return Err("Private or non-public address".into());
    }
    Ok(addresses)
}

pub fn public_client(url: &Url, timeout: Duration) -> Result<Client, String> {
    let addresses = public_endpoint(url)?;
    let mut client = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(url.domain().unwrap(), &addresses)
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout);
    if let Some(raw) = ["HTTPS_PROXY", "https_proxy"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|s| !s.is_empty())
    {
        let proxy = Proxy::https(raw)
            .map_err(|_| "Invalid HTTPS proxy setting")?
            .no_proxy(NoProxy::from_env());
        client = client.proxy(proxy);
    }
    client
        .build()
        .map_err(|_| "Unable to initialize HTTPS".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restricts_egress_before_creating_a_network_client() {
        for addr in [
            "127.0.0.1",
            "169.254.2.3",
            "100.65.0.1",
            "192.168.3.2",
            "::1",
            "::ffff:127.0.0.1",
            "fd11::2",
        ] {
            assert!(!public(addr.parse().unwrap()));
        }
        for uri in [
            "http://localhost",
            "file:///tmp/a",
            "https://127.0.0.1/movie.mp4",
            "https://user@localhost",
        ] {
            assert!(public_client(&Url::parse(uri).unwrap(), Duration::from_secs(5)).is_err());
        }

        assert!(public("1.1.1.1".parse().unwrap()));
        assert!(public("2606:4700:4700::1111".parse().unwrap()));
    }
}
