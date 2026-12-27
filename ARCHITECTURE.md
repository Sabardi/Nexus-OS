# Architecture

One Rust program contains the controller, the dashboard, the proxy engine and the node agent. State is one SQLite database in the data folder.

```
 dashboard (React, embedded) ──HTTP──▶ nexus-controller ──▶ nexus-core (SQLite, secrets, accounts, audit)
                                          │      │
                    nexus agent run ──────┘      ├──▶ nexus-browser ──▶ Chrome, one data folder per profile
                    (signed requests)            │                          │
                                                 │                    loopback gateway
                                                 └──▶ nexus-net ◀───────────┘
                                                        └──▶ your proxy ──▶ internet
```

| Path | Responsibility |
|---|---|
| `crates/nexus-core` | Config, database and migrations, encryption, accounts, roles, audit log |
| `crates/nexus-net` | Proxy engine, egress checks, read-only network discovery, registry of allowed network operations |
| `crates/nexus-browser` | Finding and starting browsers, automation over the DevTools protocol, backups |
| `crates/nexus-agent` | Metrics, node protocol and client, the fixed list of node commands |
| `crates/nexus-controller` | HTTP API and the services that join the parts |
| `crates/nexus-cli` | The `nexus` command, startup, TLS setup |
| `apps/dashboard` | The web interface |

## Decisions

**Every browser gets a gateway.** A profile with a proxy connects to a small proxy on `127.0.0.1`, which passes traffic on to the real one. The policy is enforced there: with no working proxy, the gateway refuses, so the browser has no direct way out. Passwords for the proxy never reach the browser.

**Route policies.** `proxy_required` does not start the browser without a working proxy. `fail_closed` starts it but loads nothing. `approved_failover` uses the second proxy you chose. `manual_direct` uses the connection of the computer. A proxy set on a profile wins over that of its environment.

**Network changes have no implementation.** `nexus-net/src/operations.rs` lists each operation with its risk and rule. Changing routes, DNS, adapters, RDP, firewall or addresses is listed as prohibited and has no code behind it. Discovery reads `/proc`, runs read-only system commands, or runs a short PowerShell script that only reads (`windows.ps1`).

**Nodes cannot run commands.** A node sends signed (Ed25519) reports and fetches commands from a closed list: `ping`, `network_report`, `browser_report`.

**Honest browser settings.** Each profile setting is labelled as native, reported value only, or unsupported. NEXUS does not alter canvas, WebGL, audio or fonts.

**The dashboard is served locally** so that one build works on a desktop and on a server without a screen. A Tauri window can wrap the same interface later.
