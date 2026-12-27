use std::net::Ipv4Addr;

use super::{Fact, Facts};
use crate::discovery::{ConnectionCounts, RemoteDesktop};

const RDP_PORT: u16 = 3389;

pub fn collect() -> Facts {
    let routes = read("/proc/net/route").map(|text| parse_routes(&text));
    let sockets = read("/proc/net/tcp").map(|v4| {
        let mut sockets = parse_sockets(&v4);
        // Absent when IPv6 is disabled.
        sockets.extend(parse_sockets(&read("/proc/net/tcp6").unwrap_or_default()));
        sockets
    });
    Facts {
        gateways: routes.clone().map(|routes| {
            routes
                .iter()
                .filter(|r| r.destination.is_unspecified())
                .map(|r| format!("{} ({})", r.gateway, r.interface))
                .collect()
        }),
        routes: routes.map(|routes| {
            routes
                .iter()
                .map(|r| format!("{}/{} via {} dev {}", r.destination, r.prefix, r.gateway, r.interface))
                .collect()
        }),
        dns: read("/etc/resolv.conf").map(|text| {
            text.lines().filter_map(|l| l.strip_prefix("nameserver")).map(|l| l.trim().to_owned()).collect()
        }),
        remote_desktop: sockets.clone().map(|sockets| RemoteDesktop {
            port: RDP_PORT,
            listening: sockets.iter().any(|s| s.listening && s.port == RDP_PORT),
            sessions: Vec::new(),
        }),
        rdp_firewall: Err("reading firewall rules on Linux needs root, which NEXUS does not ask for".into()),
        connections: sockets.map(|sockets| ConnectionCounts {
            established: sockets.iter().filter(|s| s.established).count(),
            listening: sockets.iter().filter(|s| s.listening).count(),
        }),
    }
}

fn read(path: &str) -> Fact<String> {
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

#[derive(Clone)]
struct RouteLine {
    interface: String,
    destination: Ipv4Addr,
    gateway: Ipv4Addr,
    prefix: u32,
}

fn parse_routes(text: &str) -> Vec<RouteLine> {
    // The kernel prints addresses as native-endian words.
    let address = |hex: &str| u32::from_str_radix(hex, 16).ok().map(|n| Ipv4Addr::from(n.to_ne_bytes()));
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            Some(RouteLine {
                interface: (*fields.first()?).to_owned(),
                destination: address(fields.get(1)?)?,
                gateway: address(fields.get(2)?)?,
                prefix: u32::from_str_radix(fields.get(7)?, 16).ok()?.count_ones(),
            })
        })
        .collect()
}

#[derive(Clone)]
struct Socket {
    port: u16,
    listening: bool,
    established: bool,
}

fn parse_sockets(text: &str) -> Vec<Socket> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            let (_, port) = fields.get(1)?.rsplit_once(':')?;
            let state = *fields.get(3)?;
            Some(Socket {
                port: u16::from_str_radix(port, 16).ok()?,
                listening: state == "0A",
                established: state == "01",
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_endian = "little")]
    fn parses_proc_files() {
        let routes = parse_routes(
            "Iface Destination Gateway Flags RefCnt Use Metric Mask MTU Window IRTT\n\
             eth0 00000000 010011AC 0003 0 0 0 00000000 0 0 0\n\
             eth0 000011AC 00000000 0001 0 0 0 0000FFFF 0 0 0\n",
        );
        assert_eq!(routes[0].gateway, Ipv4Addr::new(172, 17, 0, 1));
        assert_eq!(routes[1].prefix, 16);
        let sockets =
            parse_sockets("head\n 0: 00000000:0D3D 00000000:0000 0A x\n 1: 0100007F:0016 0100007F:9999 01 x\n");
        assert!(sockets[0].listening && sockets[0].port == 3389);
        assert!(sockets[1].established);
    }
}
