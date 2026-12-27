# Changelog

## 0.2.0 (not released yet)

- Desktop app with installers for Windows, macOS and Linux
- Use the connection of your own server: share it there, paste one code here. Encrypted, with a pinned certificate
- Fingerprint Lab: inspection of a profile's browser, technical consistency, comparison, history, export
- Device tests with labelled emulation of screen, touch, user agent text, language and time zone
- Public IPv4 and IPv6 address, registration data, optional local MMDB files, DNS and connection tests
- Two-step sign-in with recovery codes
- Start and stop browsers and proxies on nodes, if the owner of the node allows it
- Up to 200 profiles at once, labels, templates, environments shared with chosen people
- Automation runs can be paused and continued
- The API is also available under `/api/v1`

The database changes. NEXUS makes a backup and asks before it updates an existing one.

## 0.1.0 (not released)

First version.

- Environments and isolated browser profiles, with clone, encrypted backup, restore and import/export of environments
- Built-in HTTP, HTTPS CONNECT and SOCKS5 proxy, owned remote proxies, egress check and IP inventory
- Route policies that block traffic when a proxy fails
- Automation workflows with schedule, retries and screenshots
- Node agent with signed requests
- Read-only network report, comparison with a saved baseline, protected management ports
- Accounts with four roles, audit log, alerts, resource monitoring
- Dashboard in Indonesian and English
