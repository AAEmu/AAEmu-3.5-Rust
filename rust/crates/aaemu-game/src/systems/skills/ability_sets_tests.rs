//! 3.5 ability sets (skillsaver): save/delete/expand/activate, packets, persistence,
//! `SkillObject::AbilitySet` and the `ActivateSavedAbilitySet` special effect entry.

use std::sync::PoisonError;

use aaemu_commons::{Marshal, PacketStream};

use crate::data::items::ItemTemplate;
use crate::data::skills::{BuffKind, BuffTemplate, PassiveBuffTemplate, SkillTemplate};
use crate::data::GameData;
use crate::models::char_data::{ability, AbilitySetInfo};
use crate::models::container::slot_type;
use crate::models::item::Item;
use crate::models::item_task::{task_type, ItemFxList};
use crate::net::packet::PacketDef;
use crate::net::registry::ClientPacket;
use crate::opcodes::{cs, sc};
use crate::packets::world::{
    SCAbilitySetAllInfoPacket, SCAbilitySetSlotCountUpdatedPacket, SCAbilitySetUpdatedPacket,
};
use crate::systems::economy::inventory::Inv;
use crate::systems::skills::ability_sets::{
    activate_from_special, try_activate, try_activate_pending, try_delete, try_expand, try_save,
    CSDeleteAbilitySetPacket, CSRequestExpandAbilitySetSlotPacket, CSSaveAbilitySetPacket,
    EMPTY_ABILITY, EXPAND_ITEM_ID, RESPONSE_CHANGED, RESPONSE_DELETED, RESPONSE_FAILED,
    RESPONSE_SAVED,
};
use crate::systems::skills::packets::{SCAbilitySwappedPacket, SCHighAbilityActivedPacket};
use crate::systems::skills::types::SkillObject;
use crate::test_support::{
    spawn_player, test_character, test_experience, test_server_with, TestClient,
};
use crate::world::PlayerRef;

fn skill(id: u32, ability_id: u8, skill_points: i32) -> SkillTemplate {
    SkillTemplate {
        id,
        show: true,
        ability_id,
        ability_level: 1,
        level_step: 1,
        skill_points,
        auto_learn: false,
        need_learn: true,
    }
}

fn passive(
    id: u32,
    ability_id: u8,
    level: u8,
    buff_id: u32,
    req_points: i32,
) -> PassiveBuffTemplate {
    PassiveBuffTemplate {
        id,
        ability_id,
        level,
        buff_id,
        high_ability_id: 0,
        req_points,
        active: true,
        skill_points: 1,
    }
}

fn data() -> GameData {
    let mut data = GameData::empty();
    data.experience = test_experience(55);
    data.formulas
        .insert_formula(42, "pc_level * config_swap_ability_set_cost");
    for t in [
        skill(100, 1, 1),
        skill(101, 1, 1),
        skill(200, 2, 1),
        skill(300, 4, 1),
        skill(400, 3, 1),
        skill(50, 11, 1),
    ] {
        data.skills.add_skill(t);
    }
    for p in [
        passive(500, 1, 1, 1500, 0),
        passive(501, 4, 1, 1501, 0),
        passive(502, 2, 1, 1502, 0),
        passive(503, 11, 1, 1503, 0),
        passive(504, 1, 99, 1504, 0),
    ] {
        data.skills.passive_buffs.insert(p.id, p);
    }
    for id in [1500u32, 1501, 1502, 1503, 1504] {
        data.skills
            .buffs
            .insert(id, BuffTemplate::simple(id, BuffKind::Good));
    }
    data.items
        .templates
        .insert(EXPAND_ITEM_ID, ItemTemplate::plain(EXPAND_ITEM_ID, 10));
    data
}

fn character() -> crate::models::character::Character {
    let mut c = test_character(1, "Setter", 100.0, 100.0);
    c.unit.level = 10;
    c.ability1 = 1;
    c.ability2 = 2;
    c.ability3 = 3;
    c.high_ability1 = 4;
    c.high_ability2 = 5;
    c.high_ability3 = EMPTY_ABILITY;
    for id in [1u8, 2, 3] {
        c.abilities.get_mut(id).expect("ability").exp = 10_000;
    }
    c.money = 10_000;
    c
}

fn body(packet: &impl Marshal) -> Vec<u8> {
    let mut s = PacketStream::new();
    packet.write(&mut s);
    s.into_bytes()
}

fn abilities(p: &PlayerRef) -> [u8; 3] {
    let c = p.data();
    [c.ability1, c.ability2, c.ability3]
}

fn add_bag_item(
    server: &crate::server::GameServer,
    player: &PlayerRef,
    id: u64,
    template_id: u32,
    count: i32,
) {
    let template = server
        .game_data
        .items
        .template(template_id)
        .expect("item template");
    let item = Item::create(id, template, count, 0, 0, &server.game_data.items, 0);
    let bag = Inv::of(player).bag();
    let mut fx = ItemFxList::default();
    bag.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .add_item(
            task_type::INVALID,
            item,
            -1,
            &server.game_data.items,
            &mut fx,
        )
        .expect("bag add");
}

fn register_containers(server: &crate::server::GameServer, player: &PlayerRef) {
    let inv = Inv::of(player);
    server.items.add_container(inv.bag());
    if let Some(mail) = inv.get(slot_type::MAIL) {
        server.items.add_container(mail);
    }
}

#[test]
fn ability_set_packets_and_c2s_reads() {
    let updated = SCAbilitySetUpdatedPacket {
        response_type: RESPONSE_SAVED,
        slot_index: 2,
        used_free_activation_count: 0,
    };
    assert_eq!(<SCAbilitySetUpdatedPacket as PacketDef>::LEVEL, 5);
    assert_eq!(
        <SCAbilitySetUpdatedPacket as PacketDef>::OPCODE,
        sc::SCAbilitySetUpdatedPacket
    );
    assert_eq!(body(&updated), vec![1, 2, 0, 0, 0, 0]);

    let failed = SCAbilitySetUpdatedPacket {
        response_type: -1,
        slot_index: 0x0102_0304,
        used_free_activation_count: -2,
    };
    let mut expected = vec![0xFF];
    expected.extend_from_slice(&0x0102_0304u32.to_le_bytes());
    expected.push(0xFE);
    assert_eq!(body(&failed), expected);

    // `SCAbilitySetAllInfoPacket`: free count, three slots with type caps 36 / 32.
    let mut slot = AbilitySetInfo {
        saved_ability_sets: [1, 2, 3],
        saved_high_ability_sets: [4, 5, 13],
        types: (100..140).collect(),
        extra_types: (500..540).collect(),
    };
    let all = SCAbilitySetAllInfoPacket {
        free_activation_count: 7,
        sets: vec![slot.clone()],
    };
    let bytes = body(&all);
    // 1 free + slot0 (4 + 6 + 36*4 + 4 + 32*4) + slot1/slot2 (4 + 6 + 4 each).
    assert_eq!(bytes.len(), 1 + (4 + 6 + 144 + 4 + 128) + 2 * 14);
    assert_eq!(bytes[0], 7);
    assert_eq!(&bytes[1..5], &36i32.to_le_bytes());
    assert_eq!(&bytes[5..11], &[1, 4, 2, 5, 3, 13]);
    assert_eq!(&bytes[11..15], &100u32.to_le_bytes());
    assert_eq!(&bytes[11 + 35 * 4..11 + 36 * 4], &135u32.to_le_bytes());
    assert_eq!(&bytes[155..159], &32i32.to_le_bytes());
    assert_eq!(&bytes[159..163], &500u32.to_le_bytes());
    slot.types.truncate(1);
    assert_eq!(
        body(&SCAbilitySetAllInfoPacket {
            free_activation_count: 0,
            sets: vec![]
        })
        .len(),
        1 + 3 * 14
    );

    let read = CSSaveAbilitySetPacket::read(&mut PacketStream::from_bytes(vec![0xFF]))
        .expect("CSSaveAbilitySetPacket");
    assert_eq!(read.slot_index, -1);
    let read = CSDeleteAbilitySetPacket::read(&mut PacketStream::from_bytes(vec![2]))
        .expect("CSDeleteAbilitySetPacket");
    assert_eq!(read.slot_index, 2);
    assert!(
        CSRequestExpandAbilitySetSlotPacket::read(&mut PacketStream::from_bytes(vec![])).is_ok()
    );
    assert!(CSSaveAbilitySetPacket::read(&mut PacketStream::from_bytes(vec![])).is_err());
    assert!(CSDeleteAbilitySetPacket::read(&mut PacketStream::from_bytes(vec![])).is_err());
    assert_eq!(cs::CSRequestExpandAbilitySetSlotPacket, 0x006);
    assert_eq!(cs::CSDeleteAbilitySetPacket, 0x057);
    assert_eq!(cs::CSSaveAbilitySetPacket, 0x0d7);

    // SkillObject 14: one byte slot index.
    let mut s = PacketStream::new();
    SkillObject::AbilitySet(2).write(&mut s);
    assert_eq!(s.as_bytes(), &[14, 2]);
    let mut s = PacketStream::from_bytes(vec![2]);
    assert_eq!(
        SkillObject::read(14, &mut s).unwrap(),
        SkillObject::AbilitySet(2)
    );
}

#[tokio::test]
async fn save_captures_the_active_triad_and_resolves_the_slot_like_csharp() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let mut c = character();
    c.skills
        .skills
        .push(crate::models::char_data::Skill { id: 100, level: 1 });
    c.skills
        .skills
        .push(crate::models::char_data::Skill { id: 200, level: 1 });
    c.skills
        .skills
        .push(crate::models::char_data::Skill { id: 300, level: 1 });
    c.skills.passive_buffs.push(500);
    c.skills.passive_buffs.push(501);
    let player = spawn_player(&server, &client, c, 0x100);
    client.conn.active_char = Some(player.clone());
    client.drain_untagged();

    // Handler path: CSSaveAbilitySetPacket(-1) auto-picks the first empty usable slot (0).
    server
        .handle_plain_35(&mut client.conn, cs::CSSaveAbilitySetPacket, &[0xFF])
        .await
        .expect("handler");
    {
        let c = player.data();
        let slot = &c.ability_sets[0];
        assert_eq!(slot.saved_ability_sets, [1, 2, 3]);
        assert_eq!(slot.saved_high_ability_sets, [4, 5, EMPTY_ABILITY]);
        // Only skills/passives of the active triad [1, 2, 3] are captured (in dictionary order).
        assert_eq!(slot.types, vec![100, 200]);
        assert_eq!(slot.extra_types, vec![500]);
        assert_eq!(c.ability_set_free_activation_count, 0);
    }
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCAbilitySetUpdatedPacket,
        body(&SCAbilitySetUpdatedPacket {
            response_type: RESPONSE_SAVED,
            slot_index: 0,
            used_free_activation_count: 0,
        })
    )));
    assert!(frames
        .iter()
        .any(|(op, _)| *op == sc::SCAbilitySetAllInfoPacket));

    // usable = 1: no second empty usable slot -> Fail(0).
    client.drain_untagged();
    assert!(!try_save(&server, &player, -1).await);
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCAbilitySetUpdatedPacket,
        body(&SCAbilitySetUpdatedPacket {
            response_type: RESPONSE_FAILED,
            slot_index: 0,
            used_free_activation_count: 0,
        })
    )));

    // usable = 3: explicit slot 1, then -1 resolves the first empty usable slot (2).
    player.data().ability_set_usable_slot_count = 3;
    assert!(try_save(&server, &player, 1).await);
    assert!(try_save(&server, &player, -1).await);
    {
        let c = player.data();
        assert_eq!(c.ability_sets[1].saved_ability_sets, [1, 2, 3]);
        assert_eq!(c.ability_sets[2].saved_ability_sets, [1, 2, 3]);
    }
    client.drain_untagged();
    // Now all usable slots are occupied -> Fail(0).
    assert!(!try_save(&server, &player, -1).await);
    let frames = client.drain_untagged();
    assert_eq!(frames.len(), 1);
    assert_eq!(
        frames[0].1,
        body(&SCAbilitySetUpdatedPacket {
            response_type: RESPONSE_FAILED,
            slot_index: 0,
            used_free_activation_count: 0,
        })
    );

    // Active ability None / General: refused with Fail(slot).
    player.data().ability2 = EMPTY_ABILITY;
    assert!(!try_save(&server, &player, 0).await);
    player.data().ability2 = ability::GENERAL;
    assert!(!try_save(&server, &player, 0).await);
    player.data().ability2 = 2;
    let frames = client.drain_untagged();
    assert!(frames
        .iter()
        .all(|(op, b)| *op == sc::SCAbilitySetUpdatedPacket
            && b == &body(&SCAbilitySetUpdatedPacket {
                response_type: RESPONSE_FAILED,
                slot_index: 0,
                used_free_activation_count: 0,
            })));

    // Delete: valid slot clears to zeros and sends Deleted + AllInfo.
    assert!(try_delete(&server, &player, 1).await);
    {
        let c = player.data();
        assert_eq!(c.ability_sets[1], AbilitySetInfo::default());
        assert_eq!(c.ability_sets[2].saved_ability_sets, [1, 2, 3]);
    }
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCAbilitySetUpdatedPacket,
        body(&SCAbilitySetUpdatedPacket {
            response_type: RESPONSE_DELETED,
            slot_index: 1,
            used_free_activation_count: 0,
        })
    )));
    assert!(frames
        .iter()
        .any(|(op, _)| *op == sc::SCAbilitySetAllInfoPacket));

    // Delete invalid indices: out of range -> Fail(0); beyond usable -> Fail(slot).
    player.data().ability_set_usable_slot_count = 1;
    assert!(!try_delete(&server, &player, -1).await);
    assert!(!try_delete(&server, &player, 3).await);
    assert!(!try_delete(&server, &player, 2).await);
    let frames = client.drain_untagged();
    let slots: Vec<u8> = frames
        .iter()
        .filter(|(op, _)| *op == sc::SCAbilitySetUpdatedPacket)
        .map(|(_, b)| b[1])
        .collect();
    assert_eq!(slots, vec![0, 0, 2]);

    // Explicit out-of-usable index on a fresh character saves into the first empty usable slot.
    let mut fresh = character();
    fresh.unit.name = "Fresh".into();
    let mut fresh_client = TestClient::new(&server, 2, 1002);
    let fresh_player = spawn_player(&server, &fresh_client, fresh, 0x101);
    fresh_client.drain_untagged();
    assert!(try_save(&server, &fresh_player, 2).await);
    assert_eq!(
        fresh_player.data().ability_sets[0].saved_ability_sets,
        [1, 2, 3]
    );
    assert_eq!(
        fresh_player.data().ability_sets[2],
        AbilitySetInfo::default()
    );
}

#[tokio::test]
async fn expand_consumes_one_seal_per_slot_and_reports_the_new_count() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, character(), 0x100);
    register_containers(&server, &player);
    client.conn.active_char = Some(player.clone());
    client.drain_untagged();

    // No seal: refused with NotEnoughExpandItem (686), count stays 1.
    assert!(!try_expand(&server, &player).await);
    assert_eq!(player.data().ability_set_usable_slot_count, 1);
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCErrorMsgPacket,
        body(&crate::packets::world::SCErrorMsgPacket::new(686, 0, true))
    )));

    // Two seals, handler path: 1 -> 2 -> 3, broadcasting each new count.
    add_bag_item(&server, &player, 0x9001, EXPAND_ITEM_ID, 2);
    client.drain_untagged();
    server
        .handle_plain_35(
            &mut client.conn,
            cs::CSRequestExpandAbilitySetSlotPacket,
            &[],
        )
        .await
        .expect("handler");
    assert_eq!(player.data().ability_set_usable_slot_count, 2);
    assert_eq!(Inv::of(&player).items_count(EXPAND_ITEM_ID, -1), 1);
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCAbilitySetSlotCountUpdatedPacket,
        body(&SCAbilitySetSlotCountUpdatedPacket {
            usable_slot_count: 2
        })
    )));

    assert!(try_expand(&server, &player).await);
    assert_eq!(player.data().ability_set_usable_slot_count, 3);
    assert_eq!(Inv::of(&player).items_count(EXPAND_ITEM_ID, -1), 0);
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCAbilitySetSlotCountUpdatedPacket,
        body(&SCAbilitySetSlotCountUpdatedPacket {
            usable_slot_count: 3
        })
    )));

    // At MaxSlots the request is silently ignored (no seal check, no error).
    assert!(!try_expand(&server, &player).await);
    assert!(client.drain_untagged().is_empty());
}

#[tokio::test]
async fn activate_charges_formula_42_wipes_old_trees_silently_and_restores_the_snapshot() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let mut c = character();
    c.skills
        .skills
        .push(crate::models::char_data::Skill { id: 100, level: 1 });
    c.skills
        .skills
        .push(crate::models::char_data::Skill { id: 400, level: 1 });
    c.skills.passive_buffs.push(500);
    // Apply the current passives so the wipe has something to remove.
    crate::db_character::apply_passive_buff(&server, &mut c, 500, crate::world::now_ms());
    c.ability_sets[0] = AbilitySetInfo {
        saved_ability_sets: [2, 3, 1],
        saved_high_ability_sets: [5, 4, EMPTY_ABILITY],
        types: vec![200, 101, 50],
        extra_types: vec![502, 503, 504],
    };
    let player = spawn_player(&server, &client, c, 0x100);
    client.drain_untagged();

    assert!(try_activate(&server, &player, 0));
    {
        let mut c = player.data();
        assert_eq!(c.money, 4_000, "formula 42: 10 * 600 = 6000");
        assert_eq!([c.ability1, c.ability2, c.ability3], [2, 3, 1]);
        assert_eq!(c.abilities.get_mut(2).unwrap().order, 0);
        assert_eq!(c.abilities.get_mut(3).unwrap().order, 1);
        assert_eq!(c.abilities.get_mut(1).unwrap().order, 2);
        let ids: Vec<u32> = c.skills.skills.iter().map(|s| s.id).collect();
        assert_eq!(
            ids,
            vec![200, 101],
            "old 100/400 wiped; 50 (special ability) skipped"
        );
        assert!(c.skills.removed.contains(&100));
        assert!(c.skills.removed.contains(&400));
        assert_eq!(c.skills.passive_buffs, vec![502]);
        assert!(c.skills.removed.contains(&500));
        assert!(!c.unit.buffs.check_buff(1500));
        assert!(c.unit.buffs.check_buff(1502));
        assert!(
            !c.unit.buffs.check_buff(1503),
            "special ability passive skipped"
        );
        assert!(
            !c.unit.buffs.check_buff(1504),
            "level 99 passive skipped at level 10"
        );
        assert_eq!(
            [c.high_ability1, c.high_ability2, c.high_ability3],
            [5, 4, EMPTY_ABILITY]
        );
        assert_eq!(c.abilities.get_mut(5).unwrap().order, 0);
        assert_eq!(c.abilities.get_mut(4).unwrap().order, 1);
        assert_eq!(c.ability_set_pending_slot, -1);
    }
    let frames = client.drain_untagged();
    assert!(
        !frames.iter().any(|(op, _)| *op == sc::SCSkillsResetPacket),
        "silent reset"
    );
    assert!(!frames
        .iter()
        .any(|(op, _)| *op == sc::SCAbilitySetAllInfoPacket));
    assert!(frames.contains(&(
        sc::SCAbilitySwappedPacket,
        body(&SCAbilitySwappedPacket {
            obj_id: 0x100,
            old_abilities: [1, 2, 3],
            new_abilities: [2, 3, 1],
        })
    )));
    assert!(frames.contains(&(
        sc::SCHighAbilityActivedPacket,
        body(&SCHighAbilityActivedPacket {
            obj_id: 0x100,
            old_kind: 1,
            old_ability: 4,
            new_kind: 1,
            new_ability: 5,
            is_swap_ability_set: true,
        })
    )));
    assert!(frames.contains(&(
        sc::SCHighAbilityActivedPacket,
        body(&SCHighAbilityActivedPacket {
            obj_id: 0x100,
            old_kind: 1,
            old_ability: 5,
            new_kind: 1,
            new_ability: 4,
            is_swap_ability_set: true,
        })
    )));
    assert!(frames.contains(&(
        sc::SCAbilitySetUpdatedPacket,
        body(&SCAbilitySetUpdatedPacket {
            response_type: RESPONSE_CHANGED,
            slot_index: 0,
            used_free_activation_count: 0,
        })
    )));
    assert!(frames
        .iter()
        .any(|(op, _)| *op == sc::SCItemTaskSuccessPacket));
}

#[tokio::test]
async fn activation_refusals_and_pending_slot_flow() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, character(), 0x100);
    client.drain_untagged();

    // Empty slot -> Fail(0); slot beyond usable -> Fail(1).
    assert!(!try_activate(&server, &player, 0));
    assert!(!try_activate(&server, &player, 1));
    let frames = client.drain_untagged();
    let slots: Vec<u8> = frames
        .iter()
        .filter(|(op, _)| *op == sc::SCAbilitySetUpdatedPacket)
        .map(|(_, b)| b[1])
        .collect();
    assert_eq!(slots, vec![0, 1]);
    assert_eq!(player.data().money, 10_000);

    // A valid slot but not enough money: ChangeMoney fails and the state is untouched.
    player.data().ability_sets[0].saved_ability_sets = [2, 3, 1];
    player.data().money = 5_999;
    assert!(!try_activate(&server, &player, 0));
    assert_eq!(player.data().money, 5_999);
    assert_eq!(abilities(&player), [1, 2, 3]);
    let frames = client.drain_untagged();
    assert!(!frames
        .iter()
        .any(|(op, _)| *op == sc::SCAbilitySetUpdatedPacket));
    assert!(frames.iter().any(|(op, _)| *op == sc::SCErrorMsgPacket));

    // Pending slot flow: pending = 0 -> activation; pending reset to -1 even when refused.
    player.data().money = 10_000;
    player.data().ability_set_pending_slot = 0;
    assert!(try_activate_pending(&server, &player));
    assert_eq!(player.data().ability_set_pending_slot, -1);
    assert_eq!(abilities(&player), [2, 3, 1]);
    client.drain_untagged();
    player.data().ability_set_pending_slot = -1;
    assert!(!try_activate_pending(&server, &player));
    assert_eq!(player.data().ability_set_pending_slot, -1);

    // Special effect fallback with no pending: `SkillObject::AbilitySet(0)` supplies slot 0.
    player.data().money = 10_000;
    activate_from_special(&server, &player, &SkillObject::AbilitySet(0));
    assert_eq!(player.data().ability_set_pending_slot, -1);
    assert_eq!(player.data().money, 4_000, "charged again");
    client.drain_untagged();
    // `Unk5(0)` and `PortalInfo{id:0}` also mean slot 0; an unrelated object does nothing.
    player.data().money = 10_000;
    activate_from_special(&server, &player, &SkillObject::Unk5(0));
    assert_eq!(player.data().money, 4_000);
    player.data().money = 10_000;
    activate_from_special(
        &server,
        &player,
        &SkillObject::PortalInfo {
            kind: 0,
            id: 0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            indun_zone_key: 0,
        },
    );
    assert_eq!(player.data().money, 4_000);
    player.data().money = 10_000;
    activate_from_special(&server, &player, &SkillObject::None);
    assert_eq!(player.data().money, 10_000);
    assert_eq!(player.data().ability_set_pending_slot, -1);

    // Missing formula 42: Fail(slot) and no charge.
    let no_formula = test_server_with(GameData::empty());
    let mut nf_client = TestClient::new(&no_formula, 1, 1001);
    let mut nf = character();
    nf.ability_sets[0].saved_ability_sets = [2, 3, 1];
    let nf_player = spawn_player(&no_formula, &nf_client, nf, 0x100);
    nf_client.drain_untagged();
    assert!(!try_activate(&no_formula, &nf_player, 0));
    assert_eq!(nf_player.data().money, 10_000);
    let frames = nf_client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCAbilitySetUpdatedPacket,
        body(&SCAbilitySetUpdatedPacket {
            response_type: RESPONSE_FAILED,
            slot_index: 0,
            used_free_activation_count: 0,
        })
    )));
}
#[tokio::test]
async fn activate_skill_set_pending_slot_hook_matches_csharp() {
    // `CSStartSkillPacket.handle`: skill 32189 with `SkillObject 14` stores the slot in
    // `ability_set_pending_slot` before the cast is refused/accepted.
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, character(), 0x100);
    client.conn.active_char = Some(player.clone());
    client.drain_untagged();
    {
        let p = player.data();
        assert_eq!(p.ability_set_pending_slot, -1);
    }
    let mut s = PacketStream::new();
    s.write_u32(32_189)
        .write_u8(0) // SkillCasterUnit
        .write_bc(0x100)
        .write_u8(0) // SkillCastUnitTarget
        .write_bc(0x100)
        .write_u8(14) // ActiveAbilitySet
        .write_u8(0); // slot 0
    let bytes = s.into_bytes();
    let parsed = crate::systems::skills::handlers::CSStartSkillPacket::read(
        &mut PacketStream::from_bytes(bytes.clone()),
    )
    .expect("CSStartSkillPacket");
    assert_eq!(parsed.skill_object, SkillObject::AbilitySet(0));
    server
        .handle_plain_35(&mut client.conn, cs::CSStartSkillPacket, &bytes)
        .await
        .expect("handler");
    assert_eq!(player.data().ability_set_pending_slot, 0);

    // Another skill with the same object does not touch the pending slot.
    player.data().ability_set_pending_slot = -1;
    let mut s = PacketStream::new();
    s.write_u32(1)
        .write_u8(0)
        .write_bc(0x100)
        .write_u8(0)
        .write_bc(0x100)
        .write_u8(14)
        .write_u8(2);
    server
        .handle_plain_35(&mut client.conn, cs::CSStartSkillPacket, s.as_bytes())
        .await
        .expect("handler");
    assert_eq!(player.data().ability_set_pending_slot, -1);
}
