# NEXUS OS

**One dashboard for separate browser environments, each on its own route to the internet, using only proxies you own.**

[Bahasa Indonesia](README.id.md) · [Installation](INSTALLATION.md) · [Architecture](ARCHITECTURE.md) · [Security](SECURITY.md) · [Roadmap](ROADMAP.md)

![Browser profiles in the NEXUS dashboard](docs/images/profiles.png)

NEXUS OS is a self-hosted program for Windows, Linux and macOS. It is a single file: start it, and the dashboard opens in your browser. It is an application, not an operating system, despite the name.

> **Status: 0.1.0, early.** Read [What has been tested](#what-has-been-tested) before you rely on it.

## What it does

- **Separate browser profiles.** Cookies, logins, storage and extensions of one profile never mix with another. Uses the Chrome, Edge, Chromium or Brave you already have.
- **A route per environment.** Send an environment through a proxy, a proxy with an approved backup, or directly. If a required proxy fails, traffic is blocked. It never switches to your direct connection by itself.
- **Your own proxies.** A built-in HTTP, HTTPS CONNECT and SOCKS5 proxy, or a proxy on a server you own. Public proxy lists are not supported on purpose.
- **Automation.** Open, click, type, wait, check and take screenshots, by hand or on a schedule.
- **Nodes.** Other computers report their health to your dashboard over signed requests. They accept a short fixed list of read-only commands, never a shell command.
- **Team and audit.** Four roles, and an audit log that shows if a record was changed.
- **Encrypted backups** of profiles, plus clone, restore and a trash folder.
- **Indonesian and English**, light and dark.

## Your network stays yours

NEXUS is made to run on a computer that you reach through Remote Desktop. It reads network settings and has **no code that changes** routes, DNS, adapters, IP addresses, firewall rules or the RDP service. Proxies cannot listen on RDP, SSH and other management ports. Starting a proxy needs your confirmation, and NEXUS compares the management settings before and after.

This lowers the risk; it is not a promise that a remote session never drops. Networks, updates and other programs can still interrupt it.

## What it is not

Profiles are separate browser data, not virtual machines. NEXUS does not imitate other hardware, solve CAPTCHAs or bypass the protection of other services. Several proxies behind one public IP address still share that address. Respect the terms of the services you use.

## Start

1. Get the program for your system, or [build it](DEVELOPMENT.md).
2. Start it: double-click `nexus.exe` on Windows, run `./nexus` elsewhere.
3. The dashboard opens at `http://127.0.0.1:7870`. Create the owner account.
4. Create an environment, choose its route, and start its browser.

No administrator rights are needed. [INSTALLATION.md](INSTALLATION.md) has the details, including how to connect other computers.

## What has been tested

| | Built | Automated tests | Used by hand |
|---|---|---|---|
| Linux x64 | yes | all, with real Chrome | the whole dashboard |
| Windows x64 | yes | all, with real Chrome, on Windows Server 2025 | not yet, also **not over Remote Desktop** |
| macOS | not yet | not yet | not yet |

Firefox can be selected but is experimental and untested; automation needs a Chromium-family browser. CI builds and tests on Windows and Linux; the macOS run has not finished yet.

## Not built yet

Marked **Planned** in the program as well: desktop window (Tauri), installers and system services, firewall rules for proxy ports, DNS per environment, controlling browsers and proxies on nodes, MFA, PostgreSQL, automatic updates. See the [roadmap](ROADMAP.md).

## License

[Apache-2.0](LICENSE)
