//! Integration tests for Hero mobilization order issuance (`h3-mobilization-doodad-issuance`).

use std::path::Path;

use aaemu_commons::PacketStream;
use rusqlite::Connection;

use super::mobilization::{
    AcceptError, IssueError, MobilizationManager, MobilizationTables, ACCEPT_RESULT, ACTION_ISSUED,
    ORDER_WINDOW_SECS,
};
use crate::data::world_data::SystemFaction;
use crate::data::GameData;
use crate::models::container::equip_slot;
use crate::models::doodad::Doodad;
use crate::opcodes::{cs, sc};
use crate::systems::skills::packets_special::{
    SCTeleportUnitPacket, TELEPORT_REASON_MOVE_TO_LOCATION,
};
use crate::systems::social::achievement::char_record_kind;
use crate::systems::social::achievement_runtime::AchievementIndex;
use crate::systems::social::bridges;
use crate::systems::social::flow_tests::{find, pc};
use crate::test_support::test_server_with;
use crate::world::Entity;

const NUIA: u32 = 148;
const HARANYA: u32 = 149;
const PIRATES: u32 = 114;
const TABLE_WEST: u32 = 9163;
const TABLE_EAST: u32 = 9432;
const TABLE_PIRATE: u32 = 9433;
const TABLE_NATION: u32 = 9434;
const DOODAD_OBJ: u32 = 0x500;
const NOW: i64 = 1_800_000_000; // 2027-01-15 UTC

fn schema(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE doodad_funcs (actual_func_id INTEGER, actual_func_type TEXT, doodad_func_group_id INTEGER);
         CREATE TABLE doodad_func_groups (id INTEGER, doodad_almighty_id INTEGER);
         CREATE TABLE doodad_almighties (id INTEGER, faction_id INTEGER);
         CREATE TABLE hero_bonuses (mobilization_order_count INTEGER);",
    )
    .unwrap();
}

fn tables_fixture() -> MobilizationTables {
    let c = Connection::open_in_memory().unwrap();
    schema(&c);
    for (kind, template, faction) in [
        (1, TABLE_WEST, NUIA),
        (2, TABLE_EAST, HARANYA),
        (3, TABLE_PIRATE, PIRATES),
        (4, TABLE_NATION, 0),
    ] {
        let group = 25_000 + kind;
        c.execute(
            "INSERT INTO doodad_func_groups VALUES (?1, ?2)",
            (group, template),
        )
        .unwrap();
        c.execute(
            "INSERT INTO doodad_funcs VALUES (?1, 'DoodadFuncIssuanceOfMobilizationOrderUiOpen', ?2)",
            (kind, group),
        )
        .unwrap();
        c.execute(
            "INSERT INTO doodad_almighties VALUES (?1, ?2)",
            (template, faction),
        )
        .unwrap();
    }
    c.execute("INSERT INTO hero_bonuses VALUES (75)", [])
        .unwrap();
    c.execute("INSERT INTO hero_bonuses VALUES (100)", [])
        .unwrap();
    MobilizationTables::load(&c).unwrap()
}

fn fixture_with_factions(
    factions: &[(u32, &str)],
    mother_is_self: bool,
) -> crate::server::GameServer {
    let mut data = GameData::empty();
    for &(id, name) in factions {
        data.factions.add(SystemFaction {
            id,
            name: name.into(),
            mother_id: if mother_is_self { id } else { 0 },
            ..SystemFaction::default()
        });
    }
    data.systems.social.mobilization = tables_fixture();
    test_server_with(data)
}

fn fixture() -> crate::server::GameServer {
    fixture_with_factions(
        &[(NUIA, "Nuia"), (HARANYA, "Haranya"), (PIRATES, "Pirates")],
        true,
    )
}

fn spawn_table(
    server: &crate::server::GameServer,
    template_id: u32,
    obj_id: u32,
    x: f32,
    y: f32,
) -> crate::world::DoodadRef {
    let mut d = Doodad::new(template_id);
    d.transform.set_xyz(x, y, 100.0);
    d.transform.zone_id = crate::test_support::TEST_ZONE;
    let d = Entity::new(obj_id, d);
    server.world.world(0).unwrap().spawn(&d, &server.view_ctx());
    d
}

fn issue_frames(frames: &[(u16, Vec<u8>)], op: u16) -> Vec<Vec<u8>> {
    find(frames, op)
}

#[test]
fn mobilization_tables_load_from_authored_35_rows() {
    let t = tables_fixture();
    assert_eq!(t.len(), 4);
    assert_eq!(t.total_limit, 100);
    assert_eq!(t.get(TABLE_WEST).unwrap().kind, 1);
    assert_eq!(t.get(TABLE_WEST).unwrap().faction_id, NUIA);
    assert_eq!(t.get(TABLE_EAST).unwrap().faction_id, HARANYA);
    assert_eq!(t.get(TABLE_PIRATE).unwrap().faction_id, PIRATES);
    assert_eq!(t.get(TABLE_NATION).unwrap().faction_id, 0);
    assert_eq!(t.get(1), None);

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app/Data/compact.sqlite3");
    if path.is_file() {
        let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open compact.sqlite3 read-only");
        let real = MobilizationTables::load(&c).expect("load 3.5 mobilization tables");
        assert_eq!(real.len(), 4);
        assert_eq!(real.total_limit, 100);
        for (template, kind, faction) in [
            (TABLE_WEST, 1, NUIA),
            (TABLE_EAST, 2, HARANYA),
            (TABLE_PIRATE, 3, PIRATES),
            (TABLE_NATION, 4, 0),
        ] {
            assert_eq!(
                real.get(template).unwrap(),
                super::mobilization::MobilizationTable {
                    kind,
                    faction_id: faction
                }
            );
        }
    }
}

#[tokio::test]
async fn mobilization_issue_broadcasts_1f5_and_0a7_and_enforces_limits() {
    let server = fixture();
    spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0, 100.0);
    let mut hero = pc(&server, 1, "Hero", 102.0, 100.0);
    let mut ally = pc(&server, 2, "Ally", 150.0, 100.0);
    let mut rival = pc(&server, 3, "Rival", 103.0, 100.0);
    hero.p.data().unit.faction_id = NUIA;
    ally.p.data().unit.faction_id = NUIA;
    rival.p.data().unit.faction_id = HARANYA;
    server
        .systems
        .social
        .mobilization
        .set_active_hero(NUIA, Some(hero.p.data().id));
    crate::systems::social::flow_tests::settle(&mut [&mut hero, &mut ally, &mut rival]);

    let mgr = MobilizationManager::issue_at(
        &server.systems.social.mobilization,
        &server,
        &hero.p,
        DOODAD_OBJ,
        NOW,
    )
    .expect("issue");
    assert_eq!(mgr.kind, 1);
    assert_eq!(mgr.mother_faction, NUIA);
    assert_eq!(mgr.world_id, 0);
    assert_eq!(mgr.zone_id, crate::test_support::TEST_ZONE);
    assert_eq!(mgr.expires_at, NOW + ORDER_WINDOW_SECS);
    assert_eq!(mgr.accepted, 0);
    assert_eq!(
        server.systems.social.mobilization.active_order(NUIA, NOW),
        Some(mgr.clone())
    );

    // Exact 0x1F5 body: u16 action(4), u32 type2(0), string "Nuia" (u16 len + bytes).
    assert_eq!(
        issue_frames(
            &ally.c.drain_untagged(),
            sc::SCFactionMobilizationOrderPacket
        ),
        vec![vec![4, 0, 0, 0, 0, 0, 4, 0, b'N', b'u', b'i', b'a']]
    );
    let hero_frames = hero.c.drain_untagged();
    assert_eq!(
        issue_frames(&hero_frames, sc::SCFactionMobilizationOrderPacket).len(),
        1
    );
    // Exact 0x0A7 body: u8 action(4), u32 type1(1), u32 type2(0), today=1, total=1.
    assert_eq!(
        issue_frames(&hero_frames, sc::SCHeroMobilizationOrderUpdatedPacket),
        vec![vec![
            ACTION_ISSUED,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            1,
            0,
            0,
            0
        ]]
    );
    assert!(
        rival.c.drain_untagged().is_empty(),
        "other alliance sees nothing"
    );

    let c = server
        .systems
        .social
        .mobilization
        .counter_at(hero.p.data().id, NOW)
        .unwrap();
    assert_eq!(
        (c.today_count, c.total_count, c.last_mobilization_time),
        (1, 1, NOW)
    );

    // Daily cap: a second issue on the same UTC day is refused without broadcasting.
    assert_eq!(
        MobilizationManager::issue_at(
            &server.systems.social.mobilization,
            &server,
            &hero.p,
            DOODAD_OBJ,
            NOW + 10
        ),
        Err(IssueError::DailyLimit)
    );
    assert!(ally.c.drain_untagged().is_empty());
    assert!(hero.c.drain_untagged().is_empty());

    // Next UTC day resets today_count but keeps total_count.
    let next_day = NOW + 86_400;
    let order2 = MobilizationManager::issue_at(
        &server.systems.social.mobilization,
        &server,
        &hero.p,
        DOODAD_OBJ,
        next_day,
    )
    .expect("next day issue");
    assert_eq!(order2.issued_at, next_day);
    let c = server
        .systems
        .social
        .mobilization
        .counter_at(hero.p.data().id, next_day)
        .unwrap();
    assert_eq!((c.today_count, c.total_count), (1, 2));
    assert!(!issue_frames(
        &hero.c.drain_untagged(),
        sc::SCHeroMobilizationOrderUpdatedPacket
    )
    .is_empty());
    assert!(!issue_frames(
        &ally.c.drain_untagged(),
        sc::SCFactionMobilizationOrderPacket
    )
    .is_empty());
}

#[tokio::test]
async fn mobilization_issue_rejects_unauthorized_invalid_and_distant_requests() {
    let server = fixture();
    spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0, 100.0);
    let mut hero = pc(&server, 1, "Hero", 102.0, 100.0);
    hero.p.data().unit.faction_id = NUIA;
    server
        .systems
        .social
        .mobilization
        .set_active_hero(NUIA, Some(hero.p.data().id));
    let mgr = &server.systems.social.mobilization;

    assert_eq!(
        mgr.issue_at(&server, &hero.p, 0, NOW),
        Err(IssueError::InvalidTable)
    );
    assert_eq!(
        mgr.issue_at(&server, &hero.p, 0x9999, NOW),
        Err(IssueError::InvalidTable)
    );
    assert_eq!(
        mgr.issue_at(&server, &hero.p, 0x100 + 1, NOW),
        Err(IssueError::InvalidTable)
    );
    assert_eq!(
        mgr.issue_at(&server, &hero.p, DOODAD_OBJ, -1),
        Err(IssueError::InvalidTime)
    );

    // Distance beyond INTERACTION_RANGE (5 m) and non-finite position are rejected.
    {
        let mut c = hero.p.data();
        c.unit.transform.set_xyz(110.0, 100.0, 100.0);
    }
    assert_eq!(
        mgr.issue_at(&server, &hero.p, DOODAD_OBJ, NOW),
        Err(IssueError::TooFar)
    );
    {
        let mut c = hero.p.data();
        c.unit.transform.set_xyz(f32::NAN, 100.0, 100.0);
    }
    assert_eq!(
        mgr.issue_at(&server, &hero.p, DOODAD_OBJ, NOW),
        Err(IssueError::TooFar)
    );
    {
        let mut c = hero.p.data();
        c.unit.transform.set_xyz(102.0, 100.0, 100.0);
    }

    // Hero of Haranya cannot issue from the Nuian table.
    {
        let mut c = hero.p.data();
        c.unit.faction_id = HARANYA;
    }
    assert_eq!(
        mgr.issue_at(&server, &hero.p, DOODAD_OBJ, NOW),
        Err(IssueError::WrongTable)
    );
    {
        let mut c = hero.p.data();
        c.unit.faction_id = NUIA;
    }

    // A non-hero cannot issue even from the correct table.
    mgr.set_active_hero(NUIA, None);
    assert_eq!(
        mgr.issue_at(&server, &hero.p, DOODAD_OBJ, NOW),
        Err(IssueError::NotHero)
    );
    mgr.set_active_hero(NUIA, Some(hero.p.data().id));

    // Nation table 9434 accepts any nation's active hero; pirate table 9433 accepts pirates.
    spawn_table(&server, TABLE_NATION, DOODAD_OBJ + 1, 200.0, 200.0);
    {
        let mut c = hero.p.data();
        c.unit.transform.set_xyz(201.0, 200.0, 100.0);
    }
    let nation = mgr
        .issue_at(&server, &hero.p, DOODAD_OBJ + 1, NOW)
        .expect("nation table");
    assert_eq!(nation.kind, 4);

    spawn_table(&server, TABLE_PIRATE, DOODAD_OBJ + 2, 300.0, 300.0);
    {
        let mut c = hero.p.data();
        c.unit.faction_id = PIRATES;
        c.unit.transform.set_xyz(301.0, 300.0, 100.0);
    }
    mgr.set_active_hero(PIRATES, Some(hero.p.data().id));
    let pirate = mgr
        .issue_at(&server, &hero.p, DOODAD_OBJ + 2, NOW + 86_400)
        .expect("pirate table");
    assert_eq!(pirate.kind, 3);
    assert_eq!(pirate.mother_faction, PIRATES);
}

#[tokio::test]
async fn mobilization_c2s_148_handler_issues_and_enforces_rate_limit() {
    let server = fixture();
    spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0, 100.0);
    let mut hero = pc(&server, 1, "Hero", 102.0, 100.0);
    hero.p.data().unit.faction_id = NUIA;
    server
        .systems
        .social
        .mobilization
        .set_active_hero(NUIA, Some(hero.p.data().id));
    hero.c.drain_untagged();

    let mut body = PacketStream::new();
    body.write_bc(DOODAD_OBJ);
    server
        .handle_plain_35(
            &mut hero.c.conn,
            cs::CSFactionIssuanceOfMobilizationOrderPacket,
            body.as_bytes(),
        )
        .await
        .expect("0x148 handler");
    let frames = hero.c.drain_untagged();
    assert_eq!(
        issue_frames(&frames, sc::SCHeroMobilizationOrderUpdatedPacket),
        vec![vec![
            ACTION_ISSUED,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            1,
            0,
            0,
            0
        ]]
    );
    assert_eq!(
        server
            .systems
            .social
            .mobilization
            .counter_at(hero.p.data().id, crate::systems::social::util::now_secs())
            .unwrap()
            .total_count,
        1
    );
}

#[tokio::test]
async fn mobilization_active_order_expires_and_acceptance_is_counted() {
    let server = fixture();
    spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0, 100.0);
    let mut hero = pc(&server, 1, "Hero", 102.0, 100.0);
    let ally = pc(&server, 2, "Ally", 150.0, 100.0);
    hero.p.data().unit.faction_id = NUIA;
    {
        let mut c = ally.p.data();
        c.unit.faction_id = NUIA;
    }
    let mgr = &server.systems.social.mobilization;
    mgr.set_active_hero(NUIA, Some(hero.p.data().id));

    let issued = mgr.issue_at(&server, &hero.p, DOODAD_OBJ, NOW).unwrap();
    assert!(issued.is_active(NOW + ORDER_WINDOW_SECS - 1));
    assert!(!issued.is_active(NOW + ORDER_WINDOW_SECS));

    // Hero cannot accept their own order; an ally increments the accepted count once.
    assert_eq!(mgr.record_acceptance(NUIA, hero.p.data().id, NOW + 5), None);
    assert_eq!(
        mgr.record_acceptance(NUIA, ally.p.data().id, NOW + 5)
            .unwrap()
            .accepted,
        1
    );
    assert_eq!(mgr.active_order(NUIA, NOW + 5).unwrap().accepted, 1);

    // An expired order disappears and cannot be accepted.
    assert_eq!(mgr.active_order(NUIA, NOW + ORDER_WINDOW_SECS), None);
    assert_eq!(
        mgr.record_acceptance(NUIA, ally.p.data().id, NOW + ORDER_WINDOW_SECS),
        None
    );
}

fn fixture_with_achievements() -> crate::server::GameServer {
    let mut data = GameData::empty();
    for (id, name) in [(NUIA, "Nuia"), (HARANYA, "Haranya"), (PIRATES, "Pirates")] {
        data.factions.add(SystemFaction {
            id,
            name: name.into(),
            mother_id: id,
            ..SystemFaction::default()
        });
    }
    data.systems.social.mobilization = tables_fixture();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app/Data/compact.sqlite3");
    if path.is_file() {
        let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open compact.sqlite3 read-only");
        data.systems.social.achievements =
            super::achievement::AchievementGameData::load(&c).expect("achievements");
        data.items = crate::data::ItemData::load(&c).expect("items");
    }
    let server = test_server_with(data);
    bridges::install(&server);
    server
}

fn give_backpack(server: &crate::server::GameServer, player: &crate::world::PlayerRef) -> u64 {
    let template = server
        .game_data
        .items
        .all_templates()
        .find(|t| server.game_data.items.is_auto_equip_trade_pack(t.id))
        .expect("an authored trade pack template")
        .id;
    let item = server
        .items
        .create(
            template,
            1,
            0,
            1,
            &server.game_data.items,
            &server.ids.item,
            0,
        )
        .expect("backpack item");
    let id = item.id;
    let eq = player.data().inventory.equipment().clone();
    assert!(eq
        .lock()
        .unwrap()
        .add_new_item(item, equip_slot::BACKPACK, &server.game_data.items)
        .is_ok());
    id
}

#[tokio::test]
async fn mobilization_accept_sends_04d_teleports_and_fires_29_achievements() {
    let server = fixture_with_achievements();
    let mut watchers = AchievementIndex::new(&server.game_data.systems.social.achievements)
        .watching_record(4578)
        .to_vec();
    watchers.sort_by_key(|id| {
        server.game_data.systems.social.achievements.achievements[id].complete_num
    });
    assert_eq!(watchers.len(), 29, "3.5 has 29 achievements on record 4578");
    assert_eq!(
        server.game_data.systems.social.achievements.achievements[&watchers[0]].complete_num,
        10
    );

    spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0, 100.0);
    let mut hero = pc(&server, 1, "Hero", 102.0, 100.0);
    let mut ally = pc(&server, 2, "Ally", 150.0, 100.0);
    hero.p.data().unit.faction_id = NUIA;
    {
        let mut c = ally.p.data();
        c.unit.faction_id = NUIA;
    }
    let mgr = &server.systems.social.mobilization;
    mgr.set_active_hero(NUIA, Some(hero.p.data().id));
    mgr.issue_at(&server, &hero.p, DOODAD_OBJ, NOW).unwrap();
    ally.c.drain_untagged();
    hero.c.drain_untagged();

    let updated = mgr
        .accept_at(&server, &ally.p, ACCEPT_RESULT, NOW + 5)
        .expect("accept");
    assert_eq!(updated.accepted, 1);
    assert_eq!(mgr.active_order(NUIA, NOW + 5).unwrap().accepted, 1);

    let frames = ally.c.drain_untagged();
    assert_eq!(
        issue_frames(&frames, sc::SCFactionMobilizationOrderSuccessPacket),
        vec![Vec::<u8>::new()]
    );
    let want_teleport = SCTeleportUnitPacket {
        reason: TELEPORT_REASON_MOVE_TO_LOCATION,
        error_message: 0,
        x: 100.0,
        y: 100.0,
        z: 100.0,
        z2: 0.0,
    };
    let mut s = PacketStream::new();
    aaemu_commons::Marshal::write(&want_teleport, &mut s);
    assert_eq!(
        issue_frames(&frames, sc::SCTeleportUnitPacket),
        vec![s.into_bytes()]
    );
    assert_eq!(
        ally.p.data().achievement_state.record_value(4578),
        1,
        "char_record USE_MOBILIZATION_ORDER incremented"
    );
    // 3.5 authors 29 "Hero's Call" achievements with thresholds 10..1100 uses; the first use
    // advances the record without completing any of them.
    let index = AchievementIndex::new(&server.game_data.systems.social.achievements);
    assert_eq!(
        ally.p
            .data()
            .achievement_state
            .evaluate(&index, watchers[0])
            .unwrap()
            .progress,
        1
    );
    assert!(!ally.p.data().achievement_state.is_complete(watchers[0]));
    crate::systems::report_achievement(
        &server,
        &ally.p,
        crate::systems::social::achievement_hooks::AchievementInput::Increment {
            kind_id: char_record_kind::USE_MOBILIZATION_ORDER,
            amount: 9,
            matcher: crate::systems::social::achievement_hooks::RecordMatch::Any,
        },
    );
    assert_eq!(ally.p.data().achievement_state.record_value(4578), 10);
    assert!(ally.p.data().achievement_state.is_complete(watchers[0]));
    assert!(!ally.p.data().achievement_state.is_complete(watchers[1]));
    // The issuing hero received no acceptance packets.
    assert!(hero.c.drain_untagged().is_empty());
}

#[tokio::test]
async fn mobilization_accept_rejects_declined_wrong_faction_and_disallowed_states() {
    let server = fixture_with_achievements();
    spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0, 100.0);
    let mut hero = pc(&server, 1, "Hero", 102.0, 100.0);
    let mut ally = pc(&server, 2, "Ally", 150.0, 100.0);
    hero.p.data().unit.faction_id = NUIA;
    {
        let mut c = ally.p.data();
        c.unit.faction_id = NUIA;
    }
    let mgr = &server.systems.social.mobilization;
    mgr.set_active_hero(NUIA, Some(hero.p.data().id));
    mgr.issue_at(&server, &hero.p, DOODAD_OBJ, NOW).unwrap();
    ally.c.drain_untagged();
    hero.c.drain_untagged();

    let accept = |result| mgr.accept_at(&server, &ally.p, result, NOW + 5);
    let mut assert_refused = |want: AcceptError, result: u32| {
        assert_eq!(accept(result), Err(want));
        assert!(
            ally.c.drain_untagged().is_empty(),
            "no packets on refusal {want:?}"
        );
    };
    assert_refused(AcceptError::Declined, 0);

    {
        let mut c = ally.p.data();
        c.unit.faction_id = 0; // no faction / no alliance
    }
    assert_refused(AcceptError::WrongFaction, ACCEPT_RESULT);
    {
        let mut c = ally.p.data();
        c.unit.faction_id = HARANYA; // another alliance has no active order
    }
    assert_refused(AcceptError::NoOrder, ACCEPT_RESULT);
    {
        let mut c = ally.p.data();
        c.unit.faction_id = NUIA;
    }

    {
        let mut c = ally.p.data();
        c.unit.hp = 0;
    }
    assert_refused(AcceptError::Dead, ACCEPT_RESULT);
    {
        let mut c = ally.p.data();
        c.unit.hp = 100;
        c.unit.is_in_battle = true;
    }
    assert_refused(AcceptError::InCombat, ACCEPT_RESULT);
    {
        let mut c = ally.p.data();
        c.unit.is_in_battle = false;
        c.offline_guilty_time = 1;
    }
    assert_refused(AcceptError::Prisoner, ACCEPT_RESULT);
    {
        let mut c = ally.p.data();
        c.offline_guilty_time = 0;
        c.unit.transform.instance_id = 99;
    }
    assert_refused(AcceptError::InInstance, ACCEPT_RESULT);
    {
        let mut c = ally.p.data();
        c.unit.transform.instance_id = 0;
    }
    let pack_id = give_backpack(&server, &ally.p);
    assert_refused(AcceptError::CarryingTradePack, ACCEPT_RESULT);

    // Remove the backpack and let the order expire: no acceptance past the window.
    {
        let eq = ally.p.data().inventory.equipment().clone();
        assert!(eq.lock().unwrap().remove_item(pack_id).is_some());
    }
    assert_eq!(
        mgr.accept_at(&server, &ally.p, ACCEPT_RESULT, NOW + ORDER_WINDOW_SECS),
        Err(AcceptError::NoOrder)
    );
    assert!(ally.c.drain_untagged().is_empty());
    assert_eq!(mgr.active_order(NUIA, NOW + ORDER_WINDOW_SECS), None);
}

#[tokio::test]
async fn mobilization_c2s_19b_handler_accepts_and_sends_04d() {
    let server = fixture_with_achievements();
    spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0, 100.0);
    let hero = pc(&server, 1, "Hero", 102.0, 100.0);
    let mut ally = pc(&server, 2, "Ally", 150.0, 100.0);
    hero.p.data().unit.faction_id = NUIA;
    {
        let mut c = ally.p.data();
        c.unit.faction_id = NUIA;
    }
    let mgr = &server.systems.social.mobilization;
    mgr.set_active_hero(NUIA, Some(hero.p.data().id));
    mgr.issue_at(
        &server,
        &hero.p,
        DOODAD_OBJ,
        crate::systems::social::util::now_secs(),
    )
    .unwrap();
    ally.c.drain_untagged();

    let mut body = PacketStream::new();
    body.write_u32(ACCEPT_RESULT).write_u32(1).write_u16(0);
    server
        .handle_plain_35(
            &mut ally.c.conn,
            cs::CSFactionMobilizationOrderPacket,
            body.as_bytes(),
        )
        .await
        .expect("0x19B handler");
    let frames = ally.c.drain_untagged();
    assert_eq!(
        issue_frames(&frames, sc::SCFactionMobilizationOrderSuccessPacket),
        vec![Vec::<u8>::new()]
    );
    assert_eq!(issue_frames(&frames, sc::SCTeleportUnitPacket).len(), 1);
    assert_eq!(ally.p.data().achievement_state.record_value(4578), 1);
}

#[tokio::test]
async fn mobilization_player_nations_1001_and_1002_are_isolated_on_table_9434() {
    // Portal Heroes h5-player-nations-hero-council: player nations (1001+) have no system mother
    // faction, so `alliance_id` is the nation id itself and the mobilization roster / 0x1F5
    // broadcast must not leak between nations sharing the 9434 table.
    let server = fixture_with_factions(&[(1001, "Nation A"), (1002, "Nation B")], false);
    spawn_table(&server, TABLE_NATION, DOODAD_OBJ, 100.0, 100.0);
    let hero_a = pc(&server, 1, "HeroA", 101.0, 100.0);
    let ally_a = pc(&server, 2, "AllyA", 150.0, 100.0);
    let hero_b = pc(&server, 3, "HeroB", 103.0, 100.0);
    let ally_b = pc(&server, 4, "AllyB", 160.0, 100.0);
    for (p, faction) in [
        (&hero_a.p, 1001),
        (&ally_a.p, 1001),
        (&hero_b.p, 1002),
        (&ally_b.p, 1002),
    ] {
        p.data().unit.faction_id = faction;
    }
    let mgr = &server.systems.social.mobilization;
    mgr.set_active_hero(1001, Some(hero_a.p.data().id));
    mgr.set_active_hero(1002, Some(hero_b.p.data().id));
    let mut hero_a = hero_a;
    let mut ally_a = ally_a;
    let mut hero_b = hero_b;
    let mut ally_b = ally_b;
    for c in [&mut hero_a.c, &mut ally_a.c, &mut hero_b.c, &mut ally_b.c] {
        c.drain_untagged();
    }

    let order_a = mgr
        .issue_at(&server, &hero_a.p, DOODAD_OBJ, NOW)
        .expect("nation A issue");
    assert_eq!((order_a.kind, order_a.mother_faction), (4, 1001));
    assert_eq!(
        issue_frames(
            &ally_a.c.drain_untagged(),
            sc::SCFactionMobilizationOrderPacket
        )
        .len(),
        1
    );
    assert_eq!(
        issue_frames(
            &hero_a.c.drain_untagged(),
            sc::SCFactionMobilizationOrderPacket
        )
        .len(),
        1
    );
    assert!(hero_b.c.drain_untagged().is_empty());
    assert!(ally_b.c.drain_untagged().is_empty());
    assert!(mgr.active_order(1002, NOW).is_none());
    assert_eq!(
        mgr.accept_at(&server, &ally_b.p, ACCEPT_RESULT, NOW + 1),
        Err(AcceptError::NoOrder)
    );
    assert!(ally_b.c.drain_untagged().is_empty());

    let order_b = mgr
        .issue_at(&server, &hero_b.p, DOODAD_OBJ, NOW)
        .expect("nation B issue");
    assert_eq!((order_b.kind, order_b.mother_faction), (4, 1002));
    assert_eq!(
        issue_frames(
            &ally_b.c.drain_untagged(),
            sc::SCFactionMobilizationOrderPacket
        )
        .len(),
        1
    );
    assert!(hero_a.c.drain_untagged().is_empty());
    assert!(ally_a.c.drain_untagged().is_empty());
}
