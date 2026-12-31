# AAEmu-3.5-Rust

**AAEmu-3.5-Rust** is an open source server emulator for **ArcheAge 3.5**
(client `3.5.3.0 r350000` AAClassic), written in Rust.

It is a spin-off of [AAEmu](https://github.com/AAEmu/AAEmu-3.5), which is written in
C# for ArcheAge 3.5. The workspace and some infrastructure and test tooling started from
the [AAEmu 1.2 Rust](https://github.com/AAEmu/AAEmu-1.2-Rust) port; the login server,
game server, protocol, opcode tables and game-data loaders in this repository target
ArcheAge 3.5. The reference C# server and the client oracle are not included here.

## Contents

- [What you need](#what-you-need)
- [Project status](#project-status)
- [Quick start (MySQL in Docker)](#quick-start-mysql-in-docker)
- [Setup without Docker](#setup-without-docker)
- [Game data](#game-data)
- [Configuration](#configuration)
- [Development](#development)
- [Repository layout](#repository-layout)
- [Help and contributing](#help-and-contributing)
- [License](#license)

## What you need

| | Notes |
| --- | --- |
| **Rust** (stable) | Rust 1.98+ (edition 2021), tested on Windows/MSVC and Linux. Install with [rustup](https://rustup.rs/). |
| **Python 3.10+** | Required for the opcode/data tools under `rust/tools/` and the coverage ratchet checks. |
| **MySQL 8** | Runs in Docker or installed locally. The base schemas use syntax available as of MySQL 8.0.29. |
| **ArcheAge 3.5 client** | The `game_pak` and client binaries. Not distributed here. |
| **`compact.sqlite3`** | The 3.5 client database (game data, about 177 MB). Not distributed here. |
| **`compact.server.table.sqlite3`** | The 3.5 server tables database; must sit next to `compact.sqlite3`. Not distributed here. |

See [Dependencies and Downloads](Docs/wiki/Dependencies-and-Downloads.md) for background
on client and database dependencies.

## Project status

The project is under active porting to ArcheAge 3.5. The client protocol and most game
subsystems are already ported, but full parity with the C# 3.5 server and end-to-end
verification with a live 3.5 client are not complete yet.

What is implemented and covered by tests:

- **Login server `aaemu-login`:** 3.5 client protocol (C2L/L2C: Trion/Mail.Ru auth,
  `u64` account IDs, `ACJoinResponse` with `authId`, `ACAuthResponse` with the key,
  world list, world cookies, login queue, 2FA OTP/PC certificate, reconnect tokens),
  the internal login↔game link and the MySQL `aaemu_login` schema.
- **Game server `aaemu-game`:**
  - 3.5 opcode tables (`opcodes.rs`) and level-5 G2C packets;
  - incoming level-5 channel: RSA-1024 key exchange (`X2EnterWorldResponse` /
    `CSAesXorKey_05`) and AES-128-CBC + XOR (`net/crypto.rs`);
  - outgoing level-5 S→C frames: `StoCEncrypt` + `Crc8`;
  - C→S registrations matching the C# 3.5 `GameNetwork()` fixture, with remaining
    unported registrations tracked in `rust/tools/opcode_coverage/cs_unported_35.tsv`;
  - 3.5 lobby (`X2EnterWorldResponse`, `SCInitialConfig`, `CharacterListPacket` /
    `Character.Write`, `Inventory_Equip`), character selection, world entry
    (`SCCharacterState`, `SCUnitState`, spawning, visibility, movement) and gameplay
    subsystems such as inventory, skills/combat, NPC/AI/doodads/portals, quests,
    economy, housing, transport, social systems, instances, achievements, GM commands
    and WebAPI;
  - 3.5 data loaded from `compact.sqlite3` (client database),
    `compact.server.table.sqlite3` (server tables) and the MySQL `aaemu_game` schema.
- **Headless client `aaemu-testclient`:** 3.5 login/game modules plus inherited 1.2
  scenarios, including the login-to-game TCP end-to-end test.

Remaining work and known blockers:

- Full parity with the C# 3.5 server and live verification with a real 3.5 client.
- Some `#[ignore]`d tests require external data (`AAEMU_COMPACT_DB`,
  `AAEMU_CLIENT_DATA`, `AAEMU_GAME_PAK`, `AAEMU_TEST_MYSQL`) or generated files that
  are not part of the repository.
- A number of C→S handlers from the C# 3.5 `GameNetwork()` are still unported.

See [Docs/lib-test-triage-35.md](Docs/lib-test-triage-35.md),
[Docs/data-inventory-35.md](Docs/data-inventory-35.md) and
[Docs/x2game-verification.md](Docs/x2game-verification.md) for details.

## Quick start (MySQL in Docker)

1. **Clone the repository:**

   ```sh
   git clone <repository-url> AAEmu-3.5-Rust
   cd AAEmu-3.5-Rust
   ```

2. **Add the game data:**
   - Copy `compact.sqlite3` (ArcheAge 3.5 client database) and
     `compact.server.table.sqlite3` (server tables) to `rust/crates/aaemu-game/app/Data/`.
   - Copy the client `game_pak` to `rust/crates/aaemu-game/app/ClientData/`.
     Alternatively, list its path in `rust/crates/aaemu-game/app/Configurations/ClientData.json`.

3. **Start everything:**

   ```sh
   cd rust
   cargo run -p xtask -- dev --release
   ```

   This creates `.env` from `.env.example` if needed, starts the `db` service from
   `docker-compose.yaml` (MySQL), then starts the login server and the game server once
   the login server accepts game-server registrations.

4. **Connect with the ArcheAge 3.5 client.** See [Game data](#game-data) for the
   client files the game server expects.

## Setup without Docker

1. Create the databases by importing `SQL/aaemu_login.sql` and `SQL/aaemu_game.sql`
   into MySQL:

   ```sql
   CREATE DATABASE aaemu_login CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
   CREATE DATABASE aaemu_game  CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
   ```

   ```sh
   mysql -u root -p aaemu_login < SQL/aaemu_login.sql
   mysql -u root -p aaemu_game  < SQL/aaemu_game.sql
   ```

2. Add the game data, as in step 2 of the quick start.
3. Set the MySQL credentials for both servers. Put them in a `Config.Local.json` next to
   each `Config.json` (see [Configuration](#configuration)).
4. Start the login server first, then the game server in a second terminal:

   ```sh
   cd rust
   cargo run --release -p aaemu-login
   cargo run --release -p aaemu-game
   ```

   The scripts `Scripts/start_login.sh` / `Scripts/start_game.sh` (Linux/macOS) and
   `Scripts/start AAEmu.Login.bat` / `Scripts/start AAEmu.Game.bat` (Windows) do the same.

The servers apply the database updates in `SQL/updates/` at startup when
`Connections:AutoApplyUpdates` is `true`.

### Ports

| Port | Server | Used by |
| --- | --- | --- |
| 1237 | login | clients |
| 1234 | login | game server registration (listens on loopback by default) |
| 1239 | game | clients |
| 1250 | game | stream channel (UCC, emblems) |
| 1280 | game | optional web API |

To check that the stack is up:
- The login server listens on 1237.
- The game server listens on 1239 and 1250.
- The login log shows `Registered GameServer`.

## Game data

- **`compact.sqlite3`** (the client database) is required for `aaemu-game`. Put it in
  `rust/crates/aaemu-game/app/Data/` (or in `Data/` of a published application
  directory). Without it the game server does not start.
- **`compact.server.table.sqlite3`** (the server tables database, attached next to the
  client DB) is also required. Put it in the same `Data/` directory as
  `compact.sqlite3`; without it the server tables are not loaded.
- **Client files** (`game_pak`) go in `rust/crates/aaemu-game/app/ClientData/` or in a
  directory listed under `ClientData.Sources` in
  `rust/crates/aaemu-game/app/Configurations/ClientData.json`.
- Other generated/authored files under `app/Data/` (`Worlds/`, `Path/`, `Portal/`,
  `CharTemplates.json`, `housing_bindings.json`, etc.) are described in
  [Docs/data-inventory-35.md](Docs/data-inventory-35.md).
- `*.sqlite3`, `Config.Local.json`, `game_pak`, logs and `target/` are not committed
  (see `.gitignore`).

`aaemu-launcher` and the old 1.2 scenarios in `aaemu-testclient` are inherited from
the 1.2 skeleton; for 3.5 use the headless `login`/`game35` test-client modules and
the integration tests in `rust/crates/aaemu-testclient/tests/`.

## Configuration

Each server reads its files from its application directory:

| Server | Directory | Contents |
| --- | --- | --- |
| Login | `rust/crates/aaemu-login/app/` | `Config.json`, `ExampleConfig.Local.json` |
| Game | `rust/crates/aaemu-game/app/` | `Config.json`, `Configurations/*.json`, `Data/`, `ClientData/`, `Scripts/Commands/` |

- **Local overrides** (database password, hosts and so on) go in a `Config.Local.json`
  next to `Config.json`. This file is gitignored. Start from `ExampleConfig.Local.json`.
- **Environment variables and arguments** override the files. Environment variables use
  the form `Connections__MySQLProvider__Password=...`, command-line arguments the form
  `--Section:Key=value`.
- **`SecretKey`** must be the same on the login and game servers.
- **`GameServers[].Id` / `Port`** in the login config must match `Id` and `Network.Port`
  of the game server.
- **`InternalNetwork.Host`** must be set to `"*"` or an IP address in the login
  `Config.Local.json` if the game server runs on another host.
- **`AAEMU_APP_PATH`** selects another application directory. The game server also
  accepts the directory as its first argument.
- **Logging** goes to the console and the application directory's `Logs/` folder
  (`Logs/Server.log`, `Logs/Error.log`). Set `RUST_LOG` to change the default `info`
  filter, and `NO_COLOR=1` to disable ANSI colors.

For more detail, see:
- [Working with the Config.json files](Docs/wiki/Working-with-the-Config.json-files-and-server-listings.md)
- the [login server README](rust/crates/aaemu-login/README.md)
- the [game server README](rust/crates/aaemu-game/README.md)

## Development

```sh
cd rust
cargo build --release                       # build everything
cargo test -p aaemu-login                   # login server tests
cargo test -p aaemu-game --lib              # game server library tests
cargo test -p aaemu-game --tests            # library + integration suites
cargo test -p aaemu-testclient --lib        # headless test-client tests
cargo test -p aaemu-testclient --test login_game_tcp_35
cargo run -p xtask -- ci                    # fmt, clippy, tests and packet coverage (requires Python 3)
cargo run -p xtask -- publish --archive     # self-contained server folders in publish/
```

- **Packet coverage:** `python tools/opcode_coverage/sc_usage.py --check` runs the S→C
  coverage ratchet; the C→S unported list is kept in
  `tools/opcode_coverage/cs_unported_35.tsv` and may only shrink.
- **Publishing:** `cargo run -p xtask -- publish` creates
  `publish/aaemu-<version>-<target>/`, containing `AAEmu.Login/`, `AAEmu.Game/`,
  `Tools/` and `SQL/`. Start the binaries from their folders.
- **Live testing:** [`rust/LIVE-TESTING.md`](rust/LIVE-TESTING.md) documents the live
  setup and the headless `aaemu-testclient` bot (the original guide describes the
  inherited 1.2 stack; for 3.5 use the `login` and `game35` modules).
- **Build times:** [Build performance](Docs/build-performance.md) records measured
  Windows build times, the `live` profile, and commands for shorter edit-test cycles.
- **Networking:** [Docs/networking.md](Docs/networking.md) describes the network layer.
- **Before changing game code,** read
  [`rust/crates/aaemu-game/CONTRIBUTING-PORT.md`](rust/crates/aaemu-game/CONTRIBUTING-PORT.md)
  (layout, locking rules, packet conventions).
- **Differences from the C# server** are recorded in
  [`PORTING.md`](rust/crates/aaemu-game/PORTING.md).
- **Agent/automation notes** for this repository are in [AGENTS.md](AGENTS.md).

## Repository layout

| Path | Contents |
| --- | --- |
| `rust/` | Cargo workspace. Crates: `aaemu-login`, `aaemu-game`, shared `aaemu-commons`, `aaemu-physics`, `aaemu-pak`, `aaemu-testclient`, the inherited `aaemu-launcher`, `aaemu-clientdriver`, tool crates and `xtask`. |
| `rust/tools/` | Opcode/data generators, parity audits and the packet coverage ratchet (`opcode_coverage/`). |
| `rust/verify/` | Verify suites (`.vtest`) inherited from the Rust scaffold. |
| `SQL/` | Base MySQL schemas (`aaemu_login.sql`, `aaemu_game.sql`), `updates/` and `patches/` (including 3.5 compact/server data patches). |
| `Docs/` | 3.5 verification notes, data inventory, test triage, networking, build performance and the [wiki](Docs/wiki/Home.md). |
| `Scripts/` | Start, publish, live-stack and audit helper scripts (some inherited from the 1.2 scaffold). |
| `docker-compose.yaml` | Local MySQL/Adminer stack used by `xtask dev`. |

## Help and contributing

- **Documentation:** [Docs](Docs/) and the [wiki](Docs/wiki/Home.md), including the
  [FAQ](Docs/wiki/FAQ.md) and the
  [mini troubleshooting guide](Docs/wiki/Mini-troubleshoot-guide.md).
- **Questions:** the upstream [AAEmu community Discord](https://discord.gg/aaemu).
  Please don't use the issue tracker for support requests.
- **Contributing:** follow the repository conventions in [AGENTS.md](AGENTS.md) and
  [`rust/crates/aaemu-game/CONTRIBUTING-PORT.md`](rust/crates/aaemu-game/CONTRIBUTING-PORT.md).
  Client packets must match the 3.5 C# server and client byte-for-byte, with tests.
- **Third-party attribution:** see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## License

	This program is free software: you can redistribute it and/or modify
	it under the terms of the GNU Lesser General Public License as published by
	the Free Software Foundation, either version 3 of the License, or
	(at your option) any later version.

	This program is distributed in the hope that it will be useful,
	but WITHOUT ANY WARRANTY; without even the implied warranty of
	MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
	GNU Lesser General Public License for more details.

	You should have received a copy of the GNU Lesser General Public License
	along with this program. If not, see <http://www.gnu.org/licenses/>.

See [LICENSE](LICENSE) for the GNU LGPL v3 text. `LICENSE.GPL` (GPL v3) and
`LICENSE.MIT` (MIT) are retained for components received under those licenses; see
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

AAEmu is not affiliated with XLGames. All brands and trademarks belong to their
respective owners. AAEmu is not XLGames-approved software, nor is it associated with
XLGames.
