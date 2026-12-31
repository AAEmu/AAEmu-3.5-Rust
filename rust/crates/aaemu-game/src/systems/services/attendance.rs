//! Account-wide monthly attendance (`AttendanceManager`, `AttendanceGameData`,
//! `AttendanceRules`) and its 3.5 C->S trigger `CSEventCenterAddAttendancePacket` (0x019).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use chrono::{DateTime, Datelike, Utc};
use futures::future::BoxFuture;

use aaemu_commons::PacketStream;

use crate::data::sqlite::for_each_row;
use crate::error::Result;
use crate::models::item_task::task_type;
use crate::net::connection::GameConnection;
use crate::net::registry::ClientPacket;
use crate::opcodes::cs;
use crate::packets::world::{SCAccountAttendanceAddedPacket, SCAccountAttendancePacket};
use crate::server::GameServer;
use crate::systems::economy::inventory::{Inv, ItemTxn};
use crate::systems::economy::mail::{self, mail_type};
use crate::world::PlayerRef;

/// `AttendanceRules.DaysInMonth`.
pub const DAYS_IN_MONTH: usize = 31;

/// `AttendanceGameData.AttendanceReward` (`account_attendance_rewards` row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttendanceReward {
    pub id: u32,
    pub month: i32,
    pub year: i32,
    pub day_count: i32,
    pub additional_reward: bool,
    pub item_id: u32,
    pub item_count: i32,
    pub grade_id: u8,
}

/// `AttendanceGameData`: the authored attendance rewards of `compact.sqlite3`.
#[derive(Debug, Clone, Default)]
pub struct AttendanceGameData {
    rewards: HashMap<(i32, i32, i32, bool), AttendanceReward>,
    fallback: HashMap<(i32, i32, bool), AttendanceReward>,
}

impl AttendanceGameData {
    /// `AttendanceGameData.Load`: `account_attendance_rewards` keyed by
    /// `(month, year, day_count, additional_reward)`; the fallback keeps the highest year per
    /// `(month, day_count, additional_reward)`.
    pub fn load(conn: &rusqlite::Connection) -> rusqlite::Result<Self> {
        let mut data = Self::default();
        let mut best_year: HashMap<(i32, i32, bool), i32> = HashMap::new();
        for_each_row(conn, "SELECT * FROM account_attendance_rewards", [], |r| {
            let reward = AttendanceReward {
                id: r.u32("id")?,
                month: r.i32("month")?,
                year: r.i32("year")?,
                day_count: r.i32("day_count")?,
                additional_reward: r.i32_or("additional_reward", 0)? != 0,
                item_id: r.u32_or("item_id", 0)?,
                item_count: r.i32_or("item_count", 0)?,
                grade_id: r.i32_or("item_grade_id", 0)? as u8,
            };
            data.rewards.insert(
                (
                    reward.month,
                    reward.year,
                    reward.day_count,
                    reward.additional_reward,
                ),
                reward,
            );
            let key = (reward.month, reward.day_count, reward.additional_reward);
            let better = best_year.get(&key).is_none_or(|year| reward.year >= *year);
            if better {
                best_year.insert(key, reward.year);
                data.fallback.insert(key, reward);
            }
            Ok(())
        })?;
        Ok(data)
    }

    /// `AttendanceGameData.GetReward(year, month, day, additionalReward)`: the exact
    /// `(month, year, day, additional)` row, else the highest authoring year of
    /// `(month, day, additional)`.
    pub fn get_reward(
        &self,
        year: i32,
        month: i32,
        day: i32,
        additional: bool,
    ) -> Option<AttendanceReward> {
        self.rewards
            .get(&(month, year, day, additional))
            .or_else(|| self.fallback.get(&(month, day, additional)))
            .copied()
    }

    pub fn len(&self) -> usize {
        self.rewards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rewards.is_empty()
    }
}

/// `AttendanceRules`. Day index and apply helpers.
pub struct AttendanceRules;

impl AttendanceRules {
    pub fn empty_month() -> [i64; DAYS_IN_MONTH] {
        [0; DAYS_IN_MONTH]
    }

    /// `Math.Clamp(now.Day - 1, 0, 30)`.
    pub fn day_index(now: DateTime<Utc>) -> usize {
        (now.day() as i32 - 1).clamp(0, DAYS_IN_MONTH as i32 - 1) as usize
    }

    /// Applies today's timestamp; an already marked day keeps its first timestamp.
    pub fn apply_day(days: &mut [i64; DAYS_IN_MONTH], day_index: usize, attended_at: i64) {
        if day_index < DAYS_IN_MONTH && days[day_index] == 0 {
            days[day_index] = attended_at;
        }
    }
}

/// `AttendanceManager`: per-account claim serialization and the monthly claim.
#[derive(Debug, Default)]
pub struct AttendanceManager {
    locks: Mutex<HashMap<u32, Weak<tokio::sync::Mutex<()>>>>,
}

impl AttendanceManager {
    fn account_lock(&self, account_id: u32) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if locks.len() > 4096 {
            locks.retain(|_, weak| weak.strong_count() > 0);
        }
        if let Some(existing) = locks.get(&account_id).and_then(Weak::upgrade) {
            return existing;
        }
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        locks.insert(account_id, Arc::downgrade(&lock));
        lock
    }

    /// `AttendanceManager.LoadMonth(accountId, now)`: the 31 day timestamps of the account's
    /// month; a database error leaves the calendar empty.
    pub async fn load_month(
        &self,
        server: &GameServer,
        account_id: u32,
        now: DateTime<Utc>,
    ) -> [i64; DAYS_IN_MONTH] {
        crate::db::load_account_attendance(&server.db, account_id, now.year(), now.month()).await
    }

    /// `AttendanceManager.ClaimToday(accountId, character, now)`: marks today's slot once and
    /// delivers the authored attendance rewards (normal + additional) to `character`. Returns
    /// the refreshed 31-day calendar.
    pub async fn claim_today(
        &self,
        server: &GameServer,
        account_id: u32,
        character: Option<&PlayerRef>,
        now: DateTime<Utc>,
    ) -> [i64; DAYS_IN_MONTH] {
        let lock = self.account_lock(account_id);
        let _guard = lock.lock().await;
        let mut days = self.load_month(server, account_id, now).await;
        let day_index = AttendanceRules::day_index(now);
        if days[day_index] != 0 {
            return days;
        }
        let attended_at = now.timestamp();
        let inserted = sqlx::query(
            "INSERT IGNORE INTO `account_attendance` (`account_id`, `year`, `month`, `day`, `attended_at`) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(account_id)
        .bind(now.year())
        .bind(now.month() as i32)
        .bind(now.day() as i32)
        .bind(attended_at)
        .execute(&server.db)
        .await;
        if let Err(error) = inserted {
            tracing::error!("Attendance: failed to mark account {account_id}: {error}");
            return days;
        }
        if let Some(character) = character {
            for additional in [false, true] {
                let reward = server.game_data.systems.services.attendance.get_reward(
                    now.year(),
                    now.month() as i32,
                    now.day() as i32,
                    additional,
                );
                if let Some(reward) = reward {
                    if reward.item_id > 0 && reward.item_count > 0 {
                        grant_reward(server, character, &reward);
                    }
                }
            }
        }
        AttendanceRules::apply_day(&mut days, day_index, attended_at);
        days
    }
}

/// `AttendanceManager.GrantReward`: tries `Bag.AcquireDefaultItem(GiveRewardItem, item, count,
/// grade)` first; a full bag falls back to a Promotion letter from `.attendance` carrying the
/// item (grade 0, like the C# `SendWithItem(attachments, itemId, count)`).
fn grant_reward(server: &GameServer, character: &PlayerRef, reward: &AttendanceReward) -> bool {
    let acquired = {
        let mut txn = ItemTxn::begin(server);
        let bag = Inv::of(character).bag();
        let mut guard = bag
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ok = guard.acquire_default_item(
            task_type::GIVE_REWARD_ITEM,
            reward.item_id,
            reward.item_count,
            i32::from(reward.grade_id),
            0,
            &mut txn.env,
        );
        drop(guard);
        drop(txn);
        ok
    };
    if acquired {
        return true;
    }
    let character_id = character.character_id;
    let Some(item) = server.items.create(
        reward.item_id,
        reward.item_count,
        0,
        server.config.id,
        &server.game_data.items,
        &server.ids.item,
        Utc::now().timestamp(),
    ) else {
        return false;
    };
    let mut txn = ItemTxn::begin(server);
    let sent = mail::send_system_mail(
        &mut txn,
        mail_type::PROMOTION,
        ".attendance",
        character_id,
        "Attendance reward",
        "Your attendance reward is enclosed.",
        0,
        vec![item],
    );
    drop(txn);
    sent
}

/// `CSEventCenterAddAttendancePacket` (0x019): `eventId u32` (the remaining fixed padding is
/// ignored). Marks today's attendance and answers `SCAccountAttendance` + `SCDbAttendanceTime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSEventCenterAddAttendancePacket {
    pub event_id: u32,
}

impl ClientPacket for CSEventCenterAddAttendancePacket {
    const NAME: &'static str = "CSEventCenterAddAttendancePacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            event_id: s.read_u32()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            tracing::debug!("EventCenterAddAttendance, eventId: {}", self.event_id);
            let now = Utc::now();
            let days = server
                .systems
                .services
                .attendance
                .claim_today(server, conn.account_id(), conn.active_char.as_ref(), now)
                .await;
            conn.send(&SCAccountAttendancePacket { days });
            conn.send(&SCAccountAttendanceAddedPacket {
                result: true,
                db_attendance_time: now.timestamp(),
            });
            Ok(())
        })
    }
}

pub fn register(reg: &mut crate::net::registry::PacketRegistry) {
    reg.register::<CSEventCenterAddAttendancePacket>(
        crate::net::packet::LEVEL_ENCRYPTED,
        cs::CSEventCenterAddAttendancePacket,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    use chrono::{TimeZone, Utc};
    use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};
    use std::str::FromStr;

    use crate::data::items::ItemTemplate;
    use crate::data::GameData;
    use crate::models::character::Inventory;
    use crate::net::packet::PacketDef;
    use crate::net::registry::ClientPacket;
    use crate::opcodes::{cs, sc};
    use crate::systems::economy::mail::mail_type;
    use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};

    fn body(p: &impl aaemu_commons::Marshal) -> Vec<u8> {
        let mut s = PacketStream::new();
        p.write(&mut s);
        s.into_bytes()
    }

    fn rewards_table(conn: &rusqlite::Connection) {
        conn.execute_batch(
            "CREATE TABLE account_attendance_rewards (id INT, additional_reward INT, comment TEXT, \
             day_count INT, item_count INT, item_grade_id INT, item_id INT, month INT, name TEXT, year INT);",
        )
        .unwrap();
    }

    fn on(day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, 12, 0, 0).unwrap()
    }

    #[test]
    fn rewards_loader_resolves_exact_and_highest_year_fallback() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        rewards_table(&conn);
        conn.execute_batch(
            "INSERT INTO account_attendance_rewards VALUES \
             (1, 0, '', 3, 5, 2, 1000, 5, 'a', 2024), \
             (2, 0, '', 3, 6, 1, 1001, 5, 'b', 2025), \
             (3, 1, '', 3, 1, 0, 1002, 5, 'c', 2024), \
             (4, 0, '', 4, 7, 0, 1003, 5, 'd', 2025);",
        )
        .unwrap();
        let data = AttendanceGameData::load(&conn).unwrap();
        assert_eq!(data.len(), 4);
        let exact = data.get_reward(2024, 5, 3, false).unwrap();
        assert_eq!(
            (exact.id, exact.item_id, exact.item_count, exact.grade_id),
            (1, 1000, 5, 2)
        );
        // An unauthored year falls back to the highest authored year of that day.
        let fallback = data.get_reward(2026, 5, 3, false).unwrap();
        assert_eq!((fallback.id, fallback.item_id), (2, 1001));
        let additional = data.get_reward(2026, 5, 3, true).unwrap();
        assert_eq!((additional.id, additional.item_id), (3, 1002));
        assert!(data.get_reward(2026, 5, 9, false).is_none());
        assert!(data.get_reward(2026, 6, 3, false).is_none());
    }

    #[test]
    fn attendance_rules_day_index_and_apply_day() {
        assert_eq!(AttendanceRules::day_index(on(1)), 0);
        assert_eq!(AttendanceRules::day_index(on(24)), 23);
        assert_eq!(AttendanceRules::day_index(on(31)), 30);
        let mut days = AttendanceRules::empty_month();
        AttendanceRules::apply_day(&mut days, 23, 111);
        assert_eq!(days[23], 111);
        // An already marked day keeps its first timestamp.
        AttendanceRules::apply_day(&mut days, 23, 222);
        assert_eq!(days[23], 111);
        // An out-of-range index is ignored.
        AttendanceRules::apply_day(&mut days, 31, 5);
        assert_eq!(days.iter().filter(|d| **d != 0).count(), 1);
    }

    #[test]
    fn db_attendance_time_and_calendar_packets_are_byte_exact() {
        let packet = SCAccountAttendanceAddedPacket {
            result: true,
            db_attendance_time: 0x0102_0304_0506_0708,
        };
        assert_eq!(<SCAccountAttendanceAddedPacket as PacketDef>::LEVEL, 5);
        assert_eq!(
            <SCAccountAttendanceAddedPacket as PacketDef>::OPCODE,
            sc::SCAccountAttendanceAddedPacket
        );
        let mut expected = vec![1];
        expected.extend_from_slice(&0x0102_0304_0506_0708i64.to_le_bytes());
        assert_eq!(body(&packet), expected);
        let mut days = [0i64; 31];
        days[0] = 1_700_000_000;
        days[30] = 42;
        let calendar = body(&SCAccountAttendancePacket { days });
        assert_eq!(calendar.len(), 248);
        assert_eq!(&calendar[..8], &1_700_000_000i64.to_le_bytes());
        assert_eq!(&calendar[240..], &42i64.to_le_bytes());
    }

    #[tokio::test]
    async fn add_attendance_request_answers_with_calendar_and_time_without_db() {
        let server = test_server_with(GameData::empty());
        let mut client = TestClient::new(&server, 1, 1001);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Attendant", 100.0, 100.0),
            0x100,
        );
        client.conn.active_char = Some(player);
        client.drain_untagged();
        let mut s = PacketStream::new();
        s.write_u32(77).write_raw(&[0u8; 8]); // event id + fixed client padding
        let body = s.into_bytes();
        let packet =
            CSEventCenterAddAttendancePacket::read(&mut PacketStream::from_bytes(body.clone()))
                .expect("read CSEventCenterAddAttendancePacket");
        assert_eq!(packet.event_id, 77);
        assert!(
            CSEventCenterAddAttendancePacket::read(&mut PacketStream::from_bytes(vec![1, 2, 3]))
                .is_err()
        );

        let before = Utc::now().timestamp();
        server
            .handle_plain_35(
                &mut client.conn,
                cs::CSEventCenterAddAttendancePacket,
                &body,
            )
            .await
            .expect("handler");
        let after = Utc::now().timestamp();
        let frames = client.drain_untagged();
        assert_eq!(frames.len(), 2, "{frames:x?}");
        assert_eq!(frames[0].0, sc::SCAccountAttendancePacket);
        assert_eq!(frames[0].1, vec![0u8; 248]);
        assert_eq!(frames[1].0, sc::SCAccountAttendanceAddedPacket);
        assert_eq!(frames[1].1[0], 1);
        let ts = i64::from_le_bytes(frames[1].1[1..9].try_into().unwrap());
        assert!(
            (before..=after).contains(&ts),
            "{ts} not in {before}..={after}"
        );
    }

    fn reward_data() -> GameData {
        let mut data = GameData::empty();
        data.items
            .templates
            .insert(2108, ItemTemplate::plain(2108, 10));
        data.items
            .templates
            .insert(2109, ItemTemplate::plain(2109, 10));
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        rewards_table(&conn);
        conn.execute_batch(
            "INSERT INTO account_attendance_rewards VALUES \
             (1, 0, '', 24, 3, 2, 2108, 12, 'day', 2026), \
             (2, 1, '', 24, 1, 0, 2109, 12, 'extra', 2026);",
        )
        .unwrap();
        data.systems.services.attendance = AttendanceGameData::load(&conn).unwrap();
        data
    }

    #[tokio::test]
    #[ignore = "requires private MySQL3317 via AAEMU_TEST_MYSQL; uses only temporary tables"]
    async fn private_mysql_claim_today_persists_once_and_grants_both_rewards() {
        let Ok(url) = std::env::var("AAEMU_TEST_MYSQL") else {
            return;
        };
        let options = MySqlConnectOptions::from_str(&url).expect("valid private MySQL URL");
        assert_eq!(
            options.get_port(),
            3317,
            "only private MySQL3317 is allowed"
        );
        let pool = MySqlPoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .expect("private MySQL");
        sqlx::query(
            "CREATE TEMPORARY TABLE account_attendance (\
             account_id bigint unsigned NOT NULL, year smallint unsigned NOT NULL, \
             month tinyint unsigned NOT NULL, day tinyint unsigned NOT NULL, \
             attended_at bigint NOT NULL DEFAULT 0, PRIMARY KEY (account_id, year, month, day))",
        )
        .execute(&pool)
        .await
        .unwrap();
        let mut server = test_server_with(reward_data());
        server.db = pool.clone();
        let mut client = TestClient::new(&server, 1, 1001);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Attendant", 100.0, 100.0),
            0x100,
        );
        let now = on(24);
        let attendance = &server.systems.services.attendance;
        let days = attendance.claim_today(&server, 7, Some(&player), now).await;
        assert_eq!(days[23], now.timestamp());
        assert_eq!(days.iter().filter(|d| **d != 0).count(), 1);
        let inv = Inv::of(&player);
        assert_eq!(inv.items_count(2108, 2), 3);
        assert_eq!(inv.items_count(2109, 0), 1);

        // A second claim on the same day returns the calendar without granting again.
        let again = attendance.claim_today(&server, 7, Some(&player), now).await;
        assert_eq!(again, days);
        assert_eq!(inv.items_count(2108, 2), 3);
        assert_eq!(inv.items_count(2109, 0), 1);
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT CAST(account_id AS SIGNED), CAST(attended_at AS SIGNED) FROM account_attendance",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(rows, vec![(7, now.timestamp())]);
        // The handler path sends the claimed calendar and acknowledgement time.
        client.conn.active_char = Some(player.clone());
        client.drain_untagged();
        let mut s = PacketStream::new();
        s.write_u32(1);
        server
            .handle_plain_35(
                &mut client.conn,
                cs::CSEventCenterAddAttendancePacket,
                s.as_bytes(),
            )
            .await
            .expect("handler");
        let frames = client.drain_untagged();
        let calendar = frames
            .iter()
            .find(|(op, _)| *op == sc::SCAccountAttendancePacket)
            .map(|(_, b)| b.clone())
            .expect("SCAccountAttendancePacket");
        assert_eq!(calendar.len(), 248);
        assert!(frames
            .iter()
            .any(|(op, b)| *op == sc::SCAccountAttendanceAddedPacket && b[0] == 1));
        pool.close().await;
    }

    #[tokio::test]
    async fn grant_reward_falls_back_to_a_promotion_mail_when_the_bag_is_full() {
        let mut data = GameData::empty();
        data.items
            .templates
            .insert(2108, ItemTemplate::plain(2108, 1));
        data.items
            .templates
            .insert(7000, ItemTemplate::plain(7000, 1));
        let server = test_server_with(data);
        server.names.add_character(1, "Atten", 1001);
        let mut client = TestClient::new(&server, 1, 1001);
        let mut c = test_character(1, "Atten", 100.0, 100.0);
        c.num_inventory_slots = 1;
        c.inventory = Inventory::standalone(1, 1, 0);
        let player = spawn_player(&server, &client, c, 0x100);
        let inv = Inv::of(&player);
        server.items.add_container(inv.bag());
        if let Some(mail_container) = inv.get(crate::models::container::slot_type::MAIL) {
            server.items.add_container(mail_container);
        }
        {
            let mut txn = ItemTxn::begin(&server);
            let bag = Inv::of(&player).bag();
            let mut guard = bag
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            assert!(guard.acquire_default_item(
                task_type::GIVE_REWARD_ITEM,
                7000,
                1,
                0,
                0,
                &mut txn.env
            ));
        }
        let reward = AttendanceReward {
            id: 1,
            month: 12,
            year: 2026,
            day_count: 24,
            additional_reward: false,
            item_id: 2108,
            item_count: 1,
            grade_id: 0,
        };
        assert!(grant_reward(&server, &player, &reward));
        assert_eq!(Inv::of(&player).items_count(2108, -1), 0);
        let state = server.systems.economy.mail.state();
        assert_eq!(state.all.len(), 1);
        let mail = state
            .all
            .iter()
            .next()
            .map(|(_, mail)| mail)
            .expect("attendance mail");
        assert_eq!(mail.mail_type, mail_type::PROMOTION);
        assert_eq!(mail.title, "Attendance reward");
        assert_eq!(mail.header.sender_name, ".attendance");
        assert_eq!(mail.header.receiver_id, 1);
        assert_eq!(mail.body.attachments.len(), 1);
        let _ = &mut client;
    }
}
