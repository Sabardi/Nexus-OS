# NEXUS OS

**One dashboard for separate browser environments, each on its own route to the internet, using only proxies you own.**

[Bahasa Indonesia](README.id.md) · [Installation](INSTALLATION.md) · [Architecture](ARCHITECTURE.md) · [Security](SECURITY.md) · [Roadmap](ROADMAP.md)

![Browser profiles in the NEXUS dashboard](docs/images/profiles.png)

![An inspection in the Fingerprint Lab](docs/images/fingerprint-lab.png)

NEXUS OS is a self-hosted program for Windows, Linux and macOS. Install it as a desktop app, or run it as a single file that opens in your browser. It is an application, not an operating system, despite the name.

> **Status: 0.2.0, early.** Read [What has been tested](#what-has-been-tested) before you rely on it.

## What it does

- **Separate browser profiles.** Cookies, logins, storage and extensions of one profile never mix with another. Uses the Chrome, Edge, Chromium or Brave you already have. Create up to 200 at once, with labels and templates.
- **A route per environment.** Send an environment through a proxy, a proxy with an approved backup, or directly. If a required proxy fails, traffic is blocked. It never switches to your direct connection by itself.
- **The connection of your own server.** Install NEXUS on the server, choose "Share this connection" and paste one code on your computer. Your browsers then go online through the server, encrypted, without renting a proxy.
- **Your own proxies.** A built-in HTTP, HTTPS CONNECT and SOCKS5 proxy, or any proxy on a server you own. Public proxy lists are not supported on purpose.
- **Fingerprint Lab.** See what a profile's browser really tells websites, whether that fits its settings, and how two inspections differ. Export as JSON or CSV.
- **Device tests.** Open a profile with the screen, touch input and user agent text of a phone, tablet, laptop or desktop, like the device mode of developer tools. Emulated values are labelled.
- **IP and connection.** The IPv4 and IPv6 address websites see, who it is registered to, and tests of DNS and HTTPS.
- **Automation.** Open, click, type, wait, check and take screenshots, by hand or on a schedule. Pause and continue at any step.
- **Nodes.** Other computers report their health to your dashboard over signed requests. If their owner allows it, you can start and stop their browsers and proxies. They accept a short fixed list of commands, never a shell command.
- **Team and audit.** Four roles, environments shared with chosen people, two-step sign-in, and an audit log that shows if a record was changed.
- **Encrypted backups** of profiles, plus clone, restore and a trash folder.
- **Indonesian and English**, light and dark.

## Your network stays yours

NEXUS is made to run on a computer that you reach through Remote Desktop. It reads network settings and has **no code that changes** routes, DNS, adapters, IP addresses, firewall rules or the RDP service. Proxies cannot listen on RDP, SSH and other management ports. Starting a proxy needs your confirmation, and NEXUS compares the management settings before and after.

This lowers the risk; it is not a promise that a remote session never drops. Networks, updates and other programs can still interrupt it.

## What it is not

Profiles are separate browser data, not virtual machines. NEXUS does not disguise your computer as other hardware, solve CAPTCHAs or bypass the protection of other services. Device tests are for checking how websites look: processor, graphics, audio, fonts and address stay real, and websites can see that a test controls the browser. The consistency score is technical and does not say whether a browser can be recognised. Several proxies behind one public IP address still share that address. Respect the terms of the services you use.

## Start

1. Get the program: open the newest successful run under [Actions](https://github.com/Sabardi/nexus-os/actions/workflows/ci.yml), signed in to GitHub, and download `NEXUS-OS-Mac`, `NEXUS-OS-Windows` or `NEXUS-OS-Linux`. Or [build it](DEVELOPMENT.md).
2. Install and open it.
3. Create the owner account.
4. Create an environment, choose its route, and start its browser.

No administrator rights are needed. [INSTALLATION.md](INSTALLATION.md) has the details, including how to connect other computers.

## What has been tested

| | Automated tests | Desktop app installed and opened by a test | Used by hand |
|---|---|---|---|
| Linux x64 | all, with real Chrome | yes | the whole dashboard |
| Windows x64 | all, with real Chrome, on Windows Server 2025 | yes | not yet, also **not over Remote Desktop** |
| macOS (Intel and Apple silicon) | all, with real Chrome, on Apple silicon | yes, on Intel | not yet |

Firefox can be selected but is experimental and untested; automation and device tests need a Chromium-family browser. The tests run on GitHub for all three systems after every change.

## Not built yet

Marked **Planned** in the program as well: start with the system, firewall rules for proxy ports, DNS per environment, PostgreSQL, automatic updates. See the [roadmap](ROADMAP.md).

## License

[Apache-2.0](LICENSE)
