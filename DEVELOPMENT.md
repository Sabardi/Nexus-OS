# Development

You need Rust (stable, 1.89 or newer), Node.js 22 or newer, and a C compiler for SQLite. The browser tests need Chrome.

```sh
scripts/build.sh        # Linux, macOS
scripts\build.ps1       # Windows
```

The result is `target/release/nexus`. The scripts build the dashboard first, because it is embedded in the program.

The desktop app is a separate build. It needs the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/):

```sh
cd apps/dashboard && npm ci && npm run build
cd ../desktop && npm ci && npm run build
```

## While developing

```sh
cargo run -p nexus-cli -- --data-dir ./data serve --no-open
cd apps/dashboard && npm ci && npm run dev    # live reload, passes API calls to port 7870
```

`/data/` is ignored by Git.

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd apps/dashboard && npm run build && npm test
```

Browser tests are skipped if no Chrome is found. Set `NEXUS_REQUIRE_BROWSER=1` to make that a failure.

## Rules for changes

- Database changes are new files in `crates/nexus-core/migrations`. Never edit a released one.
- Text in the dashboard is written in English and Indonesian side by side: `t('Save', 'Simpan')`. Messages from the server are English and translated in `serverText.ts` and `labText.ts`.
- Inspections and device tests report honestly: emulated values are labelled, and nothing claims to be other hardware.
- A feature without an implementation is shown as Planned and has no button.
- Tests must not contact the internet or change the network of the machine.
