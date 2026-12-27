# Contributing

Bug reports, translations, tests on real Windows and macOS computers, and code are all welcome.

1. For anything larger than a small fix, open an issue first.
2. Fork, create a branch, and follow [DEVELOPMENT.md](DEVELOPMENT.md).
3. Run the checks listed there and add a test for changed behaviour.
4. Open a pull request that says what changes for the user and how you tested it.

## What will not be accepted

- Code that changes routes, DNS, adapters, RDP or firewall rules without a separate design that the maintainers approved first.
- Public, scraped or shared proxy sources, or a silent switch to a direct connection.
- CAPTCHA bypass, credential theft, or claims that a profile is different hardware.
- Shell commands from the controller to nodes.
- Real passwords, keys, addresses, databases or profiles, also in tests and screenshots.

Contributions are licensed under [Apache-2.0](LICENSE).
