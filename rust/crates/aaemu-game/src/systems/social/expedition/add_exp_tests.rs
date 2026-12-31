//! `Expedition.AddExperience` / `ExpeditionManager.AddExp` and special effect 131
//! (`AddExpeditionExp`).

use super::*;
use crate::data::world_data::SystemFaction;
use crate::data::GameData;
use crate::opcodes::sc;
use crate::systems::skills::effects::{special, EffectArgs, EffectSource};
use crate::systems::skills::geometry::Target;
use crate::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
use crate::systems::social::expedition_data::ExpeditionGameData;
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{PlayerRef, WorldObject};

const EXPEDITION: u32 = 77;

fn levels() -> ExpeditionGameData {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE expedition_levels (id INT, total_exp INT, daily_exp INT, \
         member_limit INT, need_money INT, similar_buff_tag_id INT, summon_limit INT);\
         CREATE TABLE expedition_level_buffs (expedition_level_id INT, buff_id INT);\
         CREATE TABLE expedition_level_reqs (id INT, expedition_level_id INT, item_id INT, amount INT);",
    )
    .unwrap();
    for (level, total_exp, daily_exp) in [
        (1_u8, 0_i32, 100_i32),
        (2, 1_000, 50),
        (3, 3_000, 0),
        (4, 10_000, 0),
    ] {
        conn.execute(
            "INSERT INTO expedition_levels VALUES (?, ?, ?, 100, 0, 100, 10)",
            rusqlite::params![level, total_exp, daily_exp],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO expedition_level_buffs VALUES (?, ?)",
            rusqlite::params![level, 1000 + u32::from(level)],
        )
        .unwrap();
    }
    ExpeditionGameData::load(&conn).unwrap()
}

fn guild(level: u8, total_exp: i32, daily_exp: i32, daily_exp_date: i64) -> Expedition {
    Expedition {
        faction: SystemFaction {
            id: EXPEDITION,
            name: "Guild".into(),
            owner_id: 1,
            owner_name: "Owner".into(),
            ..SystemFaction::default()
        },
        members: Vec::new(),
        policies: Vec::new(),
        removed_members: Vec::new(),
        is_disbanded: false,
        level,
        total_exp,
        daily_exp,
        daily_exp_date,
    }
}

#[test]
fn add_experience_applies_daily_and_level_caps_and_resets_by_utc_day() {
    let data = levels();
    let t0 = 1_700_000_000_i64;
    let day0 = t0.div_euclid(86_400) * 86_400;
    let mut e = guild(1, 0, 0, 0);

    // A stale date resets the daily counter; the level-1 daily cap is 100.
    assert_eq!(e.add_experience(250, &data, t0), 100);
    assert_eq!(
        (e.total_exp, e.daily_exp, e.daily_exp_date),
        (100, 100, day0)
    );
    assert_eq!(e.add_experience(50, &data, t0 + 10), 0);
    assert_eq!((e.total_exp, e.daily_exp), (100, 100));

    // amount <= 0 returns before resetting the daily date.
    assert_eq!(e.add_experience(0, &data, t0 + 86_400), 0);
    assert_eq!(e.add_experience(-5, &data, t0 + 86_400), 0);
    assert_eq!(e.daily_exp_date, day0);

    // Next UTC day resets the daily cap; the remaining path is applied.
    assert_eq!(e.add_experience(50, &data, t0 + 86_400), 50);
    assert_eq!(
        (e.total_exp, e.daily_exp, e.daily_exp_date),
        (150, 50, day0 + 86_400)
    );

    // The next-level threshold caps the grant; at the threshold nothing is added.
    e.total_exp = 900;
    e.daily_exp = 0;
    e.daily_exp_date = day0 + 86_400;
    assert_eq!(e.add_experience(500, &data, t0 + 86_400), 100);
    assert_eq!((e.total_exp, e.daily_exp), (1_000, 100));
    assert_eq!(e.add_experience(50, &data, t0 + 86_400), 0);

    // Level 2 has a 50 daily cap.
    let mut l2 = guild(2, 0, 0, 0);
    assert_eq!(l2.add_experience(1_000, &data, t0), 50);
    assert_eq!((l2.total_exp, l2.daily_exp), (50, 50));

    // A zero daily cap means unlimited daily experience (level 3).
    let mut l3 = guild(3, 0, 0, 0);
    assert_eq!(l3.add_experience(5_000, &data, t0), 5_000);
    assert_eq!((l3.total_exp, l3.daily_exp), (5_000, 5_000));

    // The last level has no next level: no experience, but the daily date still resets.
    let mut l4 = guild(4, 10_000, 37, 0);
    assert_eq!(l4.add_experience(10, &data, t0), 0);
    assert_eq!(
        (l4.total_exp, l4.daily_exp, l4.daily_exp_date),
        (10_000, 0, day0)
    );
}

fn server_with_levels() -> GameServer {
    let mut game = GameData::empty();
    game.systems.social.expedition = levels();
    let server = test_server_with(game);
    crate::systems::social::install_hooks(&server);
    server
}

fn add_to_guild(server: &GameServer, p: &PlayerRef) {
    let mut e = guild(1, 0, 0, 0);
    e.members
        .push(member_from_character(server, EXPEDITION, p, true));
    server.expeditions.add(e);
}

fn effect_args<'a>(
    caster: Option<&WorldObject>,
    target: &WorldObject,
    skill_object: &'a SkillObject,
) -> EffectArgs<'a> {
    EffectArgs {
        caster: caster.cloned(),
        caster_caster: SkillCaster::Unit(caster.map_or(0, WorldObject::obj_id)),
        target: Target::Obj(target.clone()),
        target_caster: SkillCastTarget::Unit(target.obj_id()),
        cast: CastAction::Skill {
            skill_id: 1,
            tl_id: 1,
        },
        source: EffectSource::default(),
        skill_object,
    }
}

#[tokio::test]
async fn add_exp_and_special_131_update_the_guild_without_packets() {
    let server = server_with_levels();
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(
        &server,
        &client,
        test_character(1, "Hero", 100.0, 100.0),
        0x100,
    );
    player.data().unit.expedition_id = EXPEDITION;
    add_to_guild(&server, &player);
    client.conn.active_char = Some(player.clone());
    client.drain_untagged();
    let now = chrono::Utc::now().timestamp();
    let today = now.div_euclid(86_400) * 86_400;

    assert_eq!(add_exp(&server, &player, 150), 100);
    let e = server.expeditions.get(EXPEDITION).unwrap();
    assert_eq!(
        (e.level, e.total_exp, e.daily_exp, e.daily_exp_date),
        (1, 100, 100, today)
    );
    assert_eq!(add_exp(&server, &player, 50), 0);
    assert_eq!(add_exp(&server, &player, 0), 0);
    assert!(client.drain_untagged().is_empty());

    // Reset the guild progression and drive the same path through special 131.
    server.expeditions.with_mut(EXPEDITION, |e| {
        e.total_exp = 0;
        e.daily_exp = 0;
        e.daily_exp_date = 0;
    });
    let none = SkillObject::None;
    let player_obj = WorldObject::from(&player);
    let args = effect_args(Some(&player_obj), &player_obj, &none);
    special::execute(&server, 131, &args, [40, 0, 0, 0]);
    let e = server.expeditions.get(EXPEDITION).unwrap();
    assert_eq!(
        (e.total_exp, e.daily_exp, e.daily_exp_date),
        (40, 40, today)
    );

    // value1 <= 0 and a non-character caster are no-ops; no client packets are sent.
    special::execute(&server, 131, &args, [0, 0, 0, 0]);
    special::execute(&server, 131, &args, [-10, 0, 0, 0]);
    let no_caster = effect_args(None, &player_obj, &none);
    special::execute(&server, 131, &no_caster, [50, 0, 0, 0]);
    let e = server.expeditions.get(EXPEDITION).unwrap();
    assert_eq!((e.total_exp, e.daily_exp), (40, 40));
    assert!(client.drain_untagged().is_empty());

    player.data().unit.expedition_id = 0;
    assert_eq!(add_exp(&server, &player, 50), 0);
}
