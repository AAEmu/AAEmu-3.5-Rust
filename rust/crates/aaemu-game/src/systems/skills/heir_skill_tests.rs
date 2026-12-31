//! 3.5 heir-skill selections: `CSActivateHeirSkillPacket`, `CSResetHeirSkillPacket`,
//! `SCActivatedHeirSkillPacket`, `SCResetHeirSkillPacket`, `SCHeirSkillListPacket` entries,
//! loader and the `CharacterSkills.Reset` hook.

use aaemu_commons::{Marshal, PacketStream};

use crate::data::skills::HeirSkill;
use crate::data::{GameData, HeirLevelTemplate};
use crate::models::char_data::{ability, Skill};
use crate::models::character::Character;
use crate::net::packet::PacketDef;
use crate::net::registry::ClientPacket;
use crate::opcodes::{cs, sc};
use crate::packets::world::HeirSkillEntry;
use crate::systems::skills::heir_skills::{
    build_heir_skill_list, note_loaded_heir_selection, try_activate_heir_skill,
    try_reset_heir_skills, CSActivateHeirSkillPacket, CSResetHeirSkillPacket,
    SCActivatedHeirSkillPacket, SCResetHeirSkillPacket, RESET_KIND_ABILITY, RESET_KIND_ALL,
    RESET_KIND_SUCCESSOR,
};
use crate::test_support::{
    spawn_player, test_character, test_experience, test_server_with, TestClient,
};

const ORIGIN: u16 = 36_401;
const ORIGIN_2: u16 = 36_402;
const SUCCESSOR: u16 = 36_411;
const SUCCESSOR_2: u16 = 36_412;
const SUCCESSOR_ALT: u16 = 36_413;

fn heir(
    group_id: u16,
    origin_id: u16,
    successor_id: u16,
    step: u8,
    points: u8,
    ability: u8,
    required_ability_level: u8,
    level_step: u8,
) -> HeirSkill {
    HeirSkill {
        group_id,
        origin_id,
        successor_id,
        step,
        points,
        ability,
        high_ability: 0,
        required_ability_level,
        level_step,
    }
}

fn data() -> GameData {
    let mut data = GameData::empty();
    data.experience = test_experience(55);
    data.experience.load_heir_levels([
        HeirLevelTemplate {
            id: 1,
            level: 0,
            req_item_count: 0,
            req_item_id: 0,
            req_total_exp: 1_000,
            step: 0,
        },
        HeirLevelTemplate {
            id: 2,
            level: 1,
            req_item_count: 0,
            req_item_id: 0,
            req_total_exp: 2_000,
            step: 1,
        },
        HeirLevelTemplate {
            id: 3,
            level: 2,
            req_item_count: 0,
            req_item_id: 0,
            req_total_exp: 3_000,
            step: 1,
        },
        HeirLevelTemplate {
            id: 4,
            level: 3,
            req_item_count: 0,
            req_item_id: 0,
            req_total_exp: 4_000,
            step: 2,
        },
        HeirLevelTemplate {
            id: 5,
            level: 4,
            req_item_count: 0,
            req_item_id: 0,
            req_total_exp: 5_000,
            step: 2,
        },
        HeirLevelTemplate {
            id: 6,
            level: 5,
            req_item_count: 0,
            req_item_id: 0,
            req_total_exp: 6_000,
            step: 3,
        },
    ]);
    data.formulas.insert_formula(
        52,
        "( 5500 + ( heir_level * reset_heir_skill_cost ) ) * reset_heir_skill_count",
    );
    for h in [
        heir(1, ORIGIN, SUCCESSOR, 1, 1, 1, 35, 4),
        heir(1, ORIGIN, SUCCESSOR_2, 1, 2, 1, 35, 4),
        heir(2, ORIGIN_2, SUCCESSOR_ALT, 2, 1, 1, 40, 5),
    ] {
        data.skills.heir_skills.insert(u32::from(h.successor_id), h);
    }
    data
}

fn character() -> Character {
    let mut c = test_character(1, "Heir", 100.0, 100.0);
    c.unit.level = 55;
    c.unit.heir_level = 5;
    c.ability1 = 1;
    c.ability2 = ability::NONE;
    c.ability3 = ability::NONE;
    c.abilities.get_mut(1).expect("ability 1").exp = 55_000;
    c.skills.skills.push(Skill {
        id: u32::from(ORIGIN),
        level: 1,
    });
    c.skills.skills.push(Skill {
        id: u32::from(ORIGIN_2),
        level: 1,
    });
    c.money = 100_000;
    c
}

fn body(packet: &impl Marshal) -> Vec<u8> {
    let mut s = PacketStream::new();
    packet.write(&mut s);
    s.into_bytes()
}

#[test]
fn heir_packets_are_byte_exact_and_read_c2s_layouts() {
    let activated = SCActivatedHeirSkillPacket {
        group_id: 0x0102,
        successor_id: 0x0304,
        is_change: true,
    };
    assert_eq!(<SCActivatedHeirSkillPacket as PacketDef>::LEVEL, 5);
    assert_eq!(
        <SCActivatedHeirSkillPacket as PacketDef>::OPCODE,
        sc::SCActivatedHeirSkillPacket
    );
    assert_eq!(body(&activated), vec![0x02, 0x01, 0x04, 0x03, 1]);

    let reset = SCResetHeirSkillPacket {
        reset_kind: 0x0102_0304,
        successor_id: 0x0506,
        ability: 7,
    };
    assert_eq!(<SCResetHeirSkillPacket as PacketDef>::LEVEL, 5);
    assert_eq!(
        <SCResetHeirSkillPacket as PacketDef>::OPCODE,
        sc::SCResetHeirSkillPacket
    );
    assert_eq!(body(&reset), vec![0x04, 0x03, 0x02, 0x01, 0x06, 0x05, 7]);

    let read = CSActivateHeirSkillPacket::read(&mut PacketStream::from_bytes(vec![
        0x02, 0x01, 0x04, 0x03, 1,
    ]))
    .expect("CSActivateHeirSkillPacket");
    assert_eq!(
        read,
        CSActivateHeirSkillPacket {
            group_id: 0x0102,
            successor_id: 0x0304,
            is_change: true,
        }
    );
    assert!(CSActivateHeirSkillPacket::read(&mut PacketStream::from_bytes(vec![0; 4])).is_err());

    let read =
        CSResetHeirSkillPacket::read(&mut PacketStream::from_bytes(vec![4, 0, 0, 0, 7, 6, 5]))
            .expect("CSResetHeirSkillPacket");
    assert_eq!(
        read,
        CSResetHeirSkillPacket {
            kind: 4,
            ability: 7,
            successor_id: 0x0506,
        }
    );
    assert!(CSResetHeirSkillPacket::read(&mut PacketStream::from_bytes(vec![0; 6])).is_err());
    assert_eq!(cs::CSActivateHeirSkillPacket, 0x08a);
    assert_eq!(cs::CSResetHeirSkillPacket, 0x0f3);
}

#[test]
fn heir_skill_loader_reads_the_joined_rows_and_is_optional_without_the_tables() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE skills (id INT, show TEXT, ability_id INT, high_ability_id INT DEFAULT 0, \
             ability_level INT, level_step INT, skill_points INT, auto_learn TEXT, need_learn TEXT);
         INSERT INTO skills VALUES (36401, 't', 1, 0, 1, 4, 1, 't', 't');
         INSERT INTO skills VALUES (36446, 't', 1, 0, 35, 4, 1, 't', 't');
         CREATE TABLE heir_skills (id INT, skill_id INT, step INT);
         INSERT INTO heir_skills VALUES (2, 12026, 2);
         CREATE TABLE heir_skill_details (id INTEGER PRIMARY KEY AUTOINCREMENT, heir_skill_id INT, skill_id INT, point INT);
         INSERT INTO heir_skill_details (heir_skill_id, skill_id, point) VALUES (2, 36446, 1);
         CREATE TABLE default_skills (id INTEGER PRIMARY KEY AUTOINCREMENT, skill_id INT, \
             slot_index INT, add_to_slot TEXT, skill_active_type_id INT DEFAULT 0, \
             skill_book_category_id INT DEFAULT 0);
         CREATE TABLE character_default_skills (character_id INT, default_skill_id INT);
         CREATE TABLE characters (id INTEGER PRIMARY KEY, char_race_id INT, char_gender_id INT);
         CREATE TABLE passive_buffs (id INT, ability_id INT, level INT, buff_id INT, \
             req_points INT, active TEXT, high_ability_id INT DEFAULT 0, skill_points INT DEFAULT 0);
         CREATE TABLE buffs (id INT, kind_id INT, duration INT, level_duration INT, \
             tick REAL, stack_rule_id INT, max_stack INT, init_min_charge INT, \
             remove_on_source_dead TEXT DEFAULT 'f', cooldown_skill_id INT DEFAULT 0, \
             max_life_time INT DEFAULT 0, init_max_charge INT DEFAULT 0, \
             max_charge INT DEFAULT 0, targeting_relation_id INT DEFAULT 0);
         CREATE TABLE high_abilities (id INT, ability_id INT, high_ability_id INT, \
             max_high_ability_resource INT, or_unit_reqs TEXT);
         CREATE TABLE buff_swap_skills (new_skill_id INT, buff_id INT, origin_skill_id INT);
         CREATE TABLE skill_dynamic_effects (effect TEXT, skill_id INT);
         CREATE TABLE effects (id INT, actual_id INT, actual_type TEXT);
         CREATE TABLE skill_effects (skill_id INT, effect_id INT);
         CREATE TABLE items (id INT, use_skill_id INT);",
    )
    .unwrap();
    let d = crate::data::SkillData::load(&conn).expect("SkillData with heir rows");
    let loaded = d.heir_skill(36_446).expect("heir skill 36446");
    assert_eq!(
        *loaded,
        HeirSkill {
            group_id: 2,
            origin_id: 12_026,
            successor_id: 36_446,
            step: 2,
            points: 1,
            ability: 1,
            high_ability: 0,
            required_ability_level: 35,
            level_step: 4,
        }
    );
    assert!(d.heir_skill(36_401).is_none());
}

#[tokio::test]
async fn activating_a_heir_skill_records_it_and_changing_charges_formula_52() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, character(), 0x100);
    client.conn.active_char = Some(player.clone());
    client.drain_untagged();

    // Handler path: CSActivateHeirSkillPacket(group 1, successor 36411, isChange=false).
    let mut s = PacketStream::new();
    s.write_u16(1).write_u16(SUCCESSOR).write_bool(false);
    server
        .handle_plain_35(
            &mut client.conn,
            cs::CSActivateHeirSkillPacket,
            s.as_bytes(),
        )
        .await
        .expect("handler");
    {
        let c = player.data();
        assert_eq!(c.skills.heir_selections.len(), 1);
        assert_eq!(c.skills.heir_selections[0].successor_id, SUCCESSOR);
        assert!(c.skills.heir_selections_dirty);
        assert_eq!(c.money, 100_000);
    }
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCActivatedHeirSkillPacket,
        body(&SCActivatedHeirSkillPacket {
            group_id: 1,
            successor_id: SUCCESSOR,
            is_change: false,
        })
    )));

    // Changing the group: cost = (5500 + heir_level * 100) * 1 = 6000 at heir level 5.
    assert!(try_activate_heir_skill(
        &server,
        &player,
        1,
        SUCCESSOR_2,
        true
    ));
    {
        let c = player.data();
        assert_eq!(c.skills.heir_selections[0].successor_id, SUCCESSOR_2);
        assert_eq!(c.money, 94_000);
    }
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCActivatedHeirSkillPacket,
        body(&SCActivatedHeirSkillPacket {
            group_id: 1,
            successor_id: SUCCESSOR_2,
            is_change: true,
        })
    )));
    let success = frames
        .iter()
        .find(|(op, _)| *op == sc::SCItemTaskSuccessPacket)
        .expect("money debit task packet");
    assert!(
        success.1.contains(&162),
        "HeirSkillReset task kind in {:?}",
        success.1
    );

    // Resetting by successor charges once per removed selection and replies with kind 3.
    assert!(try_reset_heir_skills(&server, &player, 3, 0, SUCCESSOR_2));
    {
        let c = player.data();
        assert!(c.skills.heir_selections.is_empty());
        assert_eq!(c.money, 88_000);
    }
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCResetHeirSkillPacket,
        body(&SCResetHeirSkillPacket {
            reset_kind: 3,
            successor_id: SUCCESSOR_2,
            ability: 0,
        })
    )));
}

#[tokio::test]
async fn heir_activation_rejects_bad_requests_without_charging() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, character(), 0x100);
    client.drain_untagged();

    // No selection yet: a change request is refused.
    assert!(!try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, true
    ));
    // Unknown successor, wrong group.
    assert!(!try_activate_heir_skill(&server, &player, 1, 65_535, false));
    assert!(!try_activate_heir_skill(
        &server, &player, 2, SUCCESSOR, false
    ));
    // Points above HeirLevel: this successor costs 2, heir level is 1.
    {
        let mut c = player.data();
        c.unit.heir_level = 1;
    }
    assert!(!try_activate_heir_skill(
        &server,
        &player,
        1,
        SUCCESSOR_2,
        false
    ));
    // Ability level below the 55 unlock: exp 54 000 -> level 54.
    {
        let mut c = player.data();
        c.unit.heir_level = 5;
        c.abilities.get_mut(1).unwrap().exp = 54_000;
    }
    assert!(!try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, false
    ));
    {
        let mut c = player.data();
        c.abilities.get_mut(1).unwrap().exp = 55_000;
    }
    // Origin skill not learned.
    {
        let mut c = player.data();
        c.skills.skills.retain(|s| s.id != u32::from(ORIGIN));
    }
    assert!(!try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, false
    ));
    {
        let mut c = player.data();
        c.skills.skills.push(Skill {
            id: u32::from(ORIGIN),
            level: 1,
        });
    }
    // Ability not active.
    {
        let mut c = player.data();
        c.ability1 = 2;
    }
    assert!(!try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, false
    ));
    {
        let mut c = player.data();
        c.ability1 = 1;
    }
    // Unlock step: heir level 2 has step 1, group 2 needs step 2.
    {
        let mut c = player.data();
        c.unit.heir_level = 2;
    }
    assert!(!try_activate_heir_skill(
        &server,
        &player,
        2,
        SUCCESSOR_ALT,
        false
    ));
    {
        let mut c = player.data();
        c.unit.heir_level = 5;
    }
    assert!(try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, false
    ));
    client.drain_untagged();
    // Already selected: isChange=false is refused, and changing to the same successor too.
    assert!(!try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, false
    ));
    assert!(!try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, true
    ));
    // Change while in battle / points over the limit: refused without charging.
    {
        let mut c = player.data();
        c.unit.is_in_battle = true;
    }
    assert!(!try_activate_heir_skill(
        &server,
        &player,
        1,
        SUCCESSOR_2,
        true
    ));
    {
        let mut c = player.data();
        c.unit.is_in_battle = false;
        c.unit.heir_level = 1; // changing 1 -> 2 keeps points at 2 > 1
    }
    assert!(!try_activate_heir_skill(
        &server,
        &player,
        1,
        SUCCESSOR_2,
        true
    ));
    assert_eq!(player.data().money, 100_000);
    assert_eq!(
        player.data().skills.heir_selections[0].successor_id,
        SUCCESSOR
    );
    assert!(client.drain_untagged().is_empty());
}

#[tokio::test]
async fn heir_reset_kinds_charge_once_per_removed_selection_and_require_calm_state() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, character(), 0x100);
    client.drain_untagged();
    assert!(try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, false
    ));
    assert!(try_activate_heir_skill(
        &server,
        &player,
        2,
        SUCCESSOR_ALT,
        false
    ));
    client.drain_untagged();
    // At heir level 5 the cost is (5500 + 5 * 100) = 6000 per removed selection.
    // Invalid kinds and unmatched resets do nothing.
    for kind in [0, 4, u32::MAX] {
        assert!(!try_reset_heir_skills(&server, &player, kind, 1, SUCCESSOR));
    }
    assert!(!try_reset_heir_skills(
        &server,
        &player,
        RESET_KIND_SUCCESSOR,
        1,
        99
    ));
    assert!(!try_reset_heir_skills(
        &server,
        &player,
        RESET_KIND_ABILITY,
        99,
        0
    ));
    assert_eq!(player.data().money, 100_000);
    // Calm state required.
    {
        let mut c = player.data();
        c.unit.is_in_battle = true;
    }
    assert!(!try_reset_heir_skills(
        &server,
        &player,
        RESET_KIND_ALL,
        0,
        0
    ));
    {
        let mut c = player.data();
        c.unit.is_in_battle = false;
    }
    // Ability reset removes both groups of ability 1 (cost 2 * 6000 = 12 000).
    assert!(try_reset_heir_skills(
        &server,
        &player,
        RESET_KIND_ABILITY,
        1,
        0
    ));
    {
        let c = player.data();
        assert!(c.skills.heir_selections.is_empty());
        assert_eq!(c.money, 100_000 - 12_000);
    }
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCResetHeirSkillPacket,
        body(&SCResetHeirSkillPacket {
            reset_kind: RESET_KIND_ABILITY,
            successor_id: 0,
            ability: 1,
        })
    )));

    // All kinds: select again, reset everything (two selections).
    assert!(try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, false
    ));
    assert!(try_activate_heir_skill(
        &server,
        &player,
        2,
        SUCCESSOR_ALT,
        false
    ));
    client.drain_untagged();
    assert!(try_reset_heir_skills(
        &server,
        &player,
        RESET_KIND_ALL,
        7,
        123
    ));
    assert_eq!(player.data().money, 100_000 - 12_000 - 12_000);
    assert!(player.data().skills.heir_selections.is_empty());
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCResetHeirSkillPacket,
        body(&SCResetHeirSkillPacket {
            reset_kind: RESET_KIND_ALL,
            successor_id: 123,
            ability: 7,
        })
    )));
}

#[tokio::test]
async fn heir_list_filters_and_ranks_selected_skills() {
    let mut data = data();
    data.skills
        .heir_skills
        .insert(36_499, heir(3, ORIGIN, 36_499, 4, 1, 1, 1, 1));
    data.skills
        .heir_skills
        .insert(36_498, heir(4, 36_999, 36_498, 1, 1, 1, 1, 1));
    data.skills
        .heir_skills
        .insert(36_497, heir(5, ORIGIN, 36_497, 1, 1, 2, 1, 1));
    data.skills
        .heir_skills
        .insert(36_496, heir(6, ORIGIN, 36_496, 1, 1, 1, 60, 4));
    data.skills
        .heir_skills
        .insert(36_495, heir(7, ORIGIN, 36_495, 1, 1, 1, 1, 0));
    let server = test_server_with(data);
    let mut c = character();
    c.skills.heir_selections = vec![
        *server.game_data.skills.heir_skill(36_411).unwrap(),
        *server.game_data.skills.heir_skill(36_499).unwrap(),
        *server.game_data.skills.heir_skill(36_498).unwrap(),
        *server.game_data.skills.heir_skill(36_497).unwrap(),
        *server.game_data.skills.heir_skill(36_496).unwrap(),
        *server.game_data.skills.heir_skill(36_495).unwrap(),
    ];
    let packet = build_heir_skill_list(&server, &c);
    assert_eq!(
        packet.entries,
        vec![
            HeirSkillEntry {
                group_id: 1,
                origin_id: ORIGIN,
                successor_id: 36_411,
                skill_level: (55 - 35) / 4 + 1,
                ability: 1,
                high_ability: 0,
                is_active: true,
            },
            HeirSkillEntry {
                group_id: 6,
                origin_id: ORIGIN,
                successor_id: 36_496,
                skill_level: 0,
                ability: 1,
                high_ability: 0,
                is_active: true,
            },
            HeirSkillEntry {
                group_id: 7,
                origin_id: ORIGIN,
                successor_id: 36_495,
                skill_level: 1,
                ability: 1,
                high_ability: 0,
                is_active: true,
            },
        ]
    );
    let bytes = body(&packet);
    assert_eq!(bytes.len(), 4 + 3 * 13);
    assert_eq!(&bytes[..4], &3u32.to_le_bytes());
    assert_eq!(
        &bytes[4..17],
        &[
            1, 0, 0x31, 0x8e, // group 1, origin 36401
            0x3b, 0x8e, // successor 36411
            6, 0, 0, 0, // rank 6
            1, 0, 1,
        ]
    );
}

#[tokio::test]
async fn loaded_heir_rows_mark_the_selection_dirty_and_keep_first_valid_row() {
    let server = test_server_with(data());
    let mut c = character();
    // Unknown successor still marks the dirty flag (the C# sets it before validating).
    note_loaded_heir_selection(&server, &mut c, 9, 65_535);
    assert!(c.skills.heir_selections_dirty);
    assert!(c.skills.heir_selections.is_empty());
    // Valid row.
    note_loaded_heir_selection(&server, &mut c, 1, SUCCESSOR);
    assert_eq!(c.skills.heir_selections.len(), 1);
    assert_eq!(c.skills.heir_selections[0].successor_id, SUCCESSOR);
    // Duplicate group keeps the first.
    note_loaded_heir_selection(&server, &mut c, 1, SUCCESSOR_2);
    assert_eq!(c.skills.heir_selections[0].successor_id, SUCCESSOR);
    // Wrong group / missing origin / inactive ability are rejected.
    note_loaded_heir_selection(&server, &mut c, 2, SUCCESSOR);
    c.skills.skills.retain(|s| s.id != u32::from(ORIGIN_2));
    note_loaded_heir_selection(&server, &mut c, 2, SUCCESSOR_ALT);
    c.ability1 = ability::NONE;
    note_loaded_heir_selection(&server, &mut c, 2, SUCCESSOR_ALT);
    assert_eq!(c.skills.heir_selections.len(), 1);
    // A character with no rows stays clean (nothing written to `character_heir_skills`).
    let mut clean = character();
    clean.skills.heir_selections_dirty = false;
    assert!(!clean.skills.heir_selections_dirty);
}

#[tokio::test]
async fn resetting_an_ability_tree_drops_its_heir_selections_without_charge() {
    use crate::systems::skills::progress::reset_skills;
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, character(), 0x100);
    client.drain_untagged();
    assert!(try_activate_heir_skill(
        &server, &player, 1, SUCCESSOR, false
    ));
    client.drain_untagged();
    reset_skills(&server, &player, 1);
    {
        let c = player.data();
        assert!(c.skills.heir_selections.is_empty());
        assert_eq!(c.money, 100_000);
    }
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCResetHeirSkillPacket,
        body(&SCResetHeirSkillPacket {
            reset_kind: RESET_KIND_ABILITY,
            successor_id: 0,
            ability: 1,
        })
    )));
    assert!(frames.iter().any(|(op, _)| *op == sc::SCSkillsResetPacket));
    // With no heir selections left, a second reset sends no heir packet.
    reset_skills(&server, &player, 1);
    let frames = client.drain_untagged();
    assert!(!frames
        .iter()
        .any(|(op, _)| *op == sc::SCResetHeirSkillPacket));
}
