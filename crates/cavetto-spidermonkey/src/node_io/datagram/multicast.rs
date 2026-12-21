//! Multicast options on the existing scoped UDP handle.
use serde_json::Value;
use tokio::net::UdpSocket;

const INVALID: &str = "EINVAL: invalid multicast option";

fn multicast_result(result: std::io::Result<()>) -> Result<Value, &'static str> {
    use std::io::ErrorKind;
    result.map(|_| Value::Null).map_err(|e| match e.kind() {
        ErrorKind::AddrInUse => "EADDRINUSE: duplicate membership",
        ErrorKind::AddrNotAvailable => "EADDRNOTAVAIL: no membership",
        ErrorKind::PermissionDenied => "EACCES: multicast interface",
        _ => INVALID,
    })
}

pub(super) fn apply(
    socket: &UdpSocket,
    op: &str,
    group: &str,
    interface: &str,
    source: Option<&str>,
) -> Result<Value, &'static str> {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
    let sock = socket2::SockRef::from(socket);
    let local = socket.local_addr().map_err(|_| "EBADF: socket address")?;
    let join = match op {
        "add" => true,
        "drop" | "interface" => false,
        _ => return Err(INVALID),
    };
    // Membership cannot change the authorized peer or the packet filter.
    // Select the bound loopback interface for implicit membership requests.
    if let SocketAddr::V4(local) = local {
        let mut addr = if interface.is_empty() && op != "interface" {
            *local.ip()
        } else {
            interface.parse::<Ipv4Addr>().map_err(|_| INVALID)?
        };
        if addr.is_multicast() {
            return Err(INVALID);
        }
        if op == "interface" {
            return multicast_result(sock.set_multicast_if_v4(&addr));
        }
        if addr.is_unspecified() {
            addr = *local.ip();
        }
        if !addr.is_loopback() {
            return Err("EACCES: expected loopback");
        }
        let group = group.parse::<Ipv4Addr>().map_err(|_| INVALID)?;
        if !group.is_multicast() {
            return Err(INVALID);
        }
        if let Some(source) = source {
            let source = source.parse::<Ipv4Addr>().map_err(|_| INVALID)?;
            #[cfg(any(
                target_os = "linux",
                target_os = "macos",
                target_os = "windows",
                target_os = "android",
                target_os = "ios",
                target_os = "freebsd"
            ))]
            return multicast_result(if join {
                sock.join_ssm_v4(&source, &group, &addr)
            } else {
                sock.leave_ssm_v4(&source, &group, &addr)
            });
            #[cfg(not(any(
                target_os = "linux",
                target_os = "macos",
                target_os = "windows",
                target_os = "android",
                target_os = "ios",
                target_os = "freebsd"
            )))]
            return Err("ENOTSUP: IPv4 source membership");
        }
        return multicast_result(if join {
            sock.join_multicast_v4(&group, &addr)
        } else {
            sock.leave_multicast_v4(&group, &addr)
        });
    }
    let (address, scope) = interface.split_once('%').unwrap_or((interface, ""));
    if !address.is_empty() || op == "interface" {
        address.parse::<Ipv6Addr>().map_err(|_| INVALID)?;
    }
    #[cfg(unix)]
    let index = |s: &str| {
        s.parse::<u32>()
            .ok()
            .or_else(|| nix::net::if_::if_nametoindex(s).ok())
            .unwrap_or(0)
    };
    #[cfg(not(unix))]
    let index = |s: &str| s.parse::<u32>().unwrap_or(0);
    let requested = index(scope);
    if op == "interface" {
        return multicast_result(sock.set_multicast_if_v6(requested));
    }
    let group = group.parse::<Ipv6Addr>().map_err(|_| INVALID)?;
    if !group.is_multicast() {
        return Err(INVALID);
    }
    if source.is_some() {
        return Err("ENOTSUP: IPv6 source membership");
    }
    let loopback = index("lo").max(index("lo0"));
    if loopback == 0 || (requested != 0 && requested != loopback) {
        return Err("EACCES: expected loopback");
    }
    multicast_result(if join {
        sock.join_multicast_v6(&group, loopback)
    } else {
        sock.leave_multicast_v6(&group, loopback)
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn loopback_join_and_leave() {
        let socket = UdpSocket::bind("127.0.0.1:0").await.expect("loopback");
        let address = socket.local_addr().expect("local address");
        for (group, source) in [("239.255.0.25", None), ("232.0.0.25", Some("127.0.0.1"))] {
            apply(&socket, "add", group, "", source).expect("join");
            apply(&socket, "drop", group, "127.0.0.1", source).expect("leave");
            assert!(apply(&socket, "drop", group, "", source).is_err());
        }
        assert_eq!(socket.local_addr().expect("still bound"), address);
        assert!(apply(&socket, "add", "127.0.0.1", "", None).is_err());
    }
}
