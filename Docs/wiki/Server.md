# Server Downloads

- Audience: Contributors, players, and testers
- Reference revision: `e308e7461` on `main`
- Prerequisites: Rust (rustup) if building from source

Build from a checkout or use a Windows or Linux archive when one is available.
From a source checkout, run `cargo run -p xtask -- publish --archive` in `rust/`
to produce the same application layout locally.

The archives contain `aaemu-login`, `aaemu-game`, default configuration, tools,
and SQL scripts. Set up MySQL, supply `compact.sqlite3` (client database),
`compact.server.table.sqlite3` (server tables) and the 3.5 `game_pak`
(`3.5.3.0 r350000` AAClassic), and configure each server's `Config.Local.json`.
Follow the
[published build setup](Installation-&-Setup.md#running-a-published-build).

## Related

- [Home](Home.md)
- [Installation & Setup](Installation-&-Setup.md)
- [Local Development Guide](Local-Development-Guide.md)
