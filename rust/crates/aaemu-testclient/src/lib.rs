//! Headless ArcheAge client bot for live testing of the login, game and stream servers:
//! 3.5 modules (`login`, `game35`) plus inherited 1.2 scripted scenarios with assertions, S->C
//! packet capture, a parity diff between two server implementations and a concurrent load driver.
//! See `rust/LIVE-TESTING.md`.

pub mod ddos;
pub mod diff;
pub mod game;
pub mod game35;
pub mod load;
pub mod login;
pub mod record;
pub mod scenario;
mod social;
pub mod stream;
pub mod verify;
