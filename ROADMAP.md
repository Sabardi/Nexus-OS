# Roadmap

Nothing on this page exists yet. The order can change.

**Next: prove it on every system**
- Run the full tests on macOS, and use the program by hand on Windows over Remote Desktop
- Firefox support out of experimental
- Code signing, checksums and third-party license notices for downloads

**Then**
- Desktop window with Tauri, installers, start with the system
- Master key in Windows DPAPI, macOS Keychain and Linux Secret Service
- MFA
- Password on the loopback gateway
- Bandwidth limits, extensions managed per environment
- Start and stop browsers and proxies on nodes, mTLS for nodes

**Later, each with its own design and approval**
- Firewall rules limited to proxy ports
- DNS per environment
- PostgreSQL, Prometheus metrics, automatic updates, external proxy engines
