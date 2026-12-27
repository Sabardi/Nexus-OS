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
| `crates/nexus-lab` | Browser inspection, device settings, consistency checks, IP and connection tests |
| `crates/nexus-agent` | Metrics, node protocol and client, the fixed list of node commands |
| `crates/nexus-controller` | HTTP API and the services that join the parts |
| `crates/nexus-cli` | The `nexus` command, startup, TLS setup |
| `apps/dashboard` | The web interface |
| `apps/desktop` | The desktop app: a Tauri window around the same controller |

## Decisions

**Every browser gets a gateway.** A profile with a proxy connects to a small proxy on `127.0.0.1`, which passes traffic on to the real one. The policy is enforced there: with no working proxy, the gateway refuses, so the browser has no direct way out. Passwords for the proxy never reach the browser.

**Route policies.** `proxy_required` does not start the browser without a working proxy. `fail_closed` starts it but loads nothing. `approved_failover` uses the second proxy you chose. `manual_direct` uses the connection of the computer. A proxy set on a profile wins over that of its environment.

**Network changes have no implementation.** `nexus-net/src/operations.rs` lists each operation with its risk and rule. Changing routes, DNS, adapters, RDP, firewall or addresses is listed as prohibited and has no code behind it. Discovery reads `/proc`, runs read-only system commands, or runs a short PowerShell script that only reads (`windows.ps1`).

**Nodes cannot run commands.** A node sends signed (Ed25519) reports and fetches commands from a closed list: `ping`, `network_report`, `browser_report`, and, only if the owner of the node allows it, `inventory` and starting or stopping a profile or proxy (`nexus-agent/src/actions.rs`).

**Honest browser settings.** Each profile setting is labelled as native, reported value only, or unsupported. NEXUS does not alter canvas, WebGL, audio or fonts.

**Inspections measure from outside.** NEXUS serves one page on a random loopback port, opens the profile normally on it and waits for the answer. It does not attach developer tools, because that would change what is measured. Each value has its status, method, time and limits. Values that could not be read are reported as such.

**Device tests use the developer tools of the browser** (`nexus-browser/src/emulate.rs`), so only what those can emulate changes, and `navigator.webdriver` stays true. The consistency score is the share of passed checks, each traceable to the values it is based on.

**A shared connection is a normal proxy with TLS** and a certificate pinned by the code. The server resolves names, so DNS queries leave there as well.

**The dashboard is served locally** so that one build works on a desktop and on a server without a screen. The desktop window shows the same page and gets no extra rights.

**The API is versioned.** Other programs should use `/api/v1`. The dashboard uses `/api`, because it always has the same version as the program.
