use std::process::Command;

use super::{Fact, Facts};
use crate::discovery::{ConnectionCounts, RemoteDesktop};

const RDP_PORT: u16 = 3389;

pub fn collect() -> Facts {
    let routes = run("/usr/sbin/netstat", &["-rn", "-f", "inet"]);
    let sockets = run("/usr/sbin/netstat", &["-an", "-p", "tcp"]);
    Facts {
        gateways: routes.clone().map(|text| {
            text.lines()
                .filter(|line| line.starts_with("default"))
                .filter_map(|line| line.split_whitespace().nth(1))
                .map(str::to_owned)
                .collect()
        }),
        routes: routes
            .map(|text| text.lines().skip(4).filter(|line| !line.trim().is_empty()).map(str::to_owned).collect()),
        dns: run("/usr/sbin/scutil", &["--dns"]).map(|text| {
            let mut servers: Vec<_> = text
                .lines()
                .filter(|line| line.trim_start().starts_with("nameserver["))
                .filter_map(|line| line.split_once(" : "))
                .map(|(_, server)| server.trim().to_owned())
                .collect();
            servers.sort();
            servers.dedup();
            servers
        }),
        remote_desktop: sockets.clone().map(|text| RemoteDesktop {
            port: RDP_PORT,
            listening: text.lines().any(|line| line.contains("LISTEN") && line.contains(&format!(".{RDP_PORT} "))),
            sessions: Vec::new(),
        }),
        rdp_firewall: Err("macOS has no built-in RDP server".into()),
        connections: sockets.map(|text| ConnectionCounts {
            established: text.lines().filter(|line| line.contains("ESTABLISHED")).count(),
            listening: text.lines().filter(|line| line.contains("LISTEN")).count(),
        }),
    }
}

fn run(program: &str, args: &[&str]) -> Fact<String> {
    let output = Command::new(program).args(args).output().map_err(|e| format!("{program}: {e}"))?;
    if !output.status.success() {
        return Err(format!("{program} failed"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
