//! 3.5 special abilities: Predator/Trooper learning (`LearnSpecialAbility` 141), the
//! `SkillForce`-independent `CanUseSpecialAbilitySkill` gate and the `SkillObject` wire shape.

use std::sync::Arc;

use aaemu_commons::PacketStream;

use crate::data::character_templates::CharacterTemplate;
use crate::data::items::ItemTemplate;
use crate::data::GameData;
use crate::models::char_data::Skill;
use crate::models::container::slot_type;
use crate::models::item::Item;
use crate::opcodes::sc;
use crate::systems::skills::data::effects::{EffectTemplate, SpecialEffect};
use crate::systems::skills::data::{EffectKind, SkillEffect, SkillTemplate};
use crate::systems::skills::effects::{EffectArgs, EffectSource};
use crate::systems::skills::geometry::Target;
use crate::systems::skills::state::SkillRun;
use crate::systems::skills::types::{
    skill_result, CastAction, SkillCastTarget, SkillCaster, SkillObject,
};
use crate::test_support::{
    spawn_player, test_character, test_experience, test_server_with, TestClient,
};
use crate::world::WorldObject;

use super::special_ability;

const CATALYST: u32 = 61_001;
const LEARN_SKILL: u32 = 31_200;
const LEARN_EFFECT: u32 = 31_201;
const GATE_SKILL: u32 = 31_210;

fn data() -> GameData {
    let mut d = GameData::empty();
    d.experience = test_experience(55);
    d.characters.templates.insert(
        17,
        CharacterTemplate {
            race: 1,
            gender: 1,
            creatable: true,
            ..Default::default()
        },
    );
    d.items
        .templates
        .insert(CATALYST, ItemTemplate::plain(CATALYST, 10));
    d.systems.skills.add_effect(
        EffectKind::SpecialEffect,
        EffectTemplate::Special(SpecialEffect {
            id: LEARN_EFFECT,
            special_effect_type_id: 141,
            value1: 0,
            value2: 0,
            value3: 0,
            value4: 0,
        }),
        LEARN_EFFECT,
    );
    let mut learn = crate::systems::skills::tests::skill_template(LEARN_SKILL);
    learn.ability_id = 11;
    learn.ability_level = 1;
    learn.target_type = 0;
    learn.damage_type_id = 0;
    learn.effects = vec![SkillEffect {
        effect_id: LEARN_EFFECT,
        template: Some((EffectKind::SpecialEffect, LEARN_EFFECT)),
        consume_source_item: true,
        consume_item_id: CATALYST,
        consume_item_count: 2,
        ..Default::default()
    }];
    d.systems.skills.add_skill(learn);
    let mut gate = crate::systems::skills::tests::skill_template(GATE_SKILL);
    gate.ability_id = 11;
    gate.ability_level = 5;
    gate.need_learn = true;
    gate.target_type = 0;
    gate.damage_type_id = 0;
    d.systems.skills.add_skill(gate);
    d
}

fn give_item(server: &crate::GameServer, player: &crate::world::PlayerRef, count: i32) {
    let template = server
        .game_data
        .items
        .template(CATALYST)
        .expect("catalyst template");
    let mut item = Item::create(0x7100, template, count, 0, 1, &server.game_data.items, 0);
    item.owner_id = u64::from(player.character_id);
    item.slot_type = slot_type::INVENTORY;
    item.slot = 0;
    let bag = crate::systems::economy::inventory::Inv::of(player).bag();
    bag.lock().unwrap().items.push(item);
    server.items.add_container(bag);
}

fn started_result(client: &mut TestClient, skill: u32) -> Option<u8> {
    client
        .drain_untagged()
        .into_iter()
        .find_map(|(op, body)| (op == sc::SCSkillStartedPacket).then_some(body))
        .and_then(|body| {
            let mut s = PacketStream::from_bytes(body);
            if s.read_u32().ok() != Some(skill) {
                return None;
            }
            let _ = s.read_u16();
            let _ = s.read_u8();
            let _ = s.read_bc();
            let _ = s.read_u8();
            let _ = s.read_bc();
            let _ = s.read_u8();
            let _ = s.read_u16();
            let _ = s.read_u16();
            let _ = s.read_u8();
            let flags = s.read_u8().ok()?;
            (flags & 1 != 0).then(|| s.read_u8().ok()).flatten()
        })
}

#[tokio::test]
async fn special_ability_level_gate_uses_race_and_learned_level() {
    let server = Arc::new(test_server_with(data()));
    let mut c = test_character(1, "Caster", 100.0, 100.0);
    c.race = 1;
    c.abilities.get_mut(11).unwrap().exp = 5_000;
    assert_eq!(special_ability::learned_level(&server, &c, 11), 5);
    assert_eq!(special_ability::learned_level(&server, &c, 12), 0);
    let mut t = SkillTemplate {
        ability_id: 11,
        ability_level: 5,
        char_race_id: 0,
        ..Default::default()
    };
    assert!(special_ability::can_use_skill(&server, &c, &t));
    t.ability_level = 6;
    assert!(!special_ability::can_use_skill(&server, &c, &t));
    t.ability_level = 5;
    t.char_race_id = 2;
    assert!(!special_ability::can_use_skill(&server, &c, &t));
    c.race = 2;
    assert!(special_ability::can_use_skill(&server, &c, &t));
    c.abilities.get_mut(11).unwrap().exp = 0;
    t.ability_level = 1;
    t.char_race_id = 0;
    assert!(!special_ability::can_use_skill(&server, &c, &t));
    t.ability_id = 1;
    assert!(!special_ability::is_special_ability(1));
    assert!(!special_ability::can_use_skill(&server, &c, &t));
}

#[test]
fn special_ability_skill_object_round_trips_on_the_wire() {
    let mut s = PacketStream::new();
    s.write_u32(11);
    let mut r = PacketStream::from_bytes(s.into_bytes());
    assert_eq!(
        SkillObject::read(18, &mut r).unwrap(),
        SkillObject::SpecialAbility(11)
    );
    let mut out = PacketStream::new();
    SkillObject::SpecialAbility(12).write(&mut out);
    assert_eq!(out.into_bytes(), vec![18, 12, 0, 0, 0]);
}

#[tokio::test]
async fn learn_special_ability_effect_pays_catalyst_and_announces_the_ability() {
    let server = Arc::new(test_server_with(data()));
    server.set_self();
    crate::systems::skills::bind(&server);
    crate::systems::economy::bridges::install(&server);
    let mut client = TestClient::new(&server, 1, 1001);
    let mut ch = test_character(1, "Caster", 100.0, 100.0);
    ch.race = 1;
    ch.unit.level = 10;
    ch.experience = 25_000;
    let p = spawn_player(&server, &client, ch, 0x100);
    client.conn.active_char = Some(p.clone());
    client.drain_untagged();
    give_item(&server, &p, 3);

    let template = server
        .game_data
        .systems
        .skills
        .skill(LEARN_SKILL)
        .unwrap()
        .clone();
    let obj = WorldObject::from(&p);
    let run = |skill_obj: SkillObject| {
        let skill = SkillRun::new(template.clone(), 1);
        let args = EffectArgs {
            caster: Some(obj.clone()),
            caster_caster: SkillCaster::Unit(p.obj_id),
            target: Target::Obj(obj.clone()),
            target_caster: SkillCastTarget::Unit(p.obj_id),
            cast: CastAction::Skill {
                skill_id: LEARN_SKILL,
                tl_id: 1,
            },
            source: EffectSource::from_skill(skill.clone()),
            skill_object: Box::leak(Box::new(skill_obj)),
        };
        (skill, args)
    };

    let (skill, args) = run(SkillObject::SpecialAbility(11));
    crate::systems::skills::effects::special::execute(&server, 141, &args, [0; 4]);
    assert!(!skill.cancelled());
    assert_eq!(
        p.data()
            .abilities
            .abilities
            .iter()
            .find(|a| a.id == 11)
            .unwrap()
            .exp,
        10_000,
        "exp is capped at the level-10 threshold"
    );
    assert_eq!(
        crate::systems::economy::inventory::Inv::of(&p).items_count(CATALYST, -1),
        1
    );
    let frames = client.drain_untagged();
    assert!(frames
        .iter()
        .any(|(op, body)| { *op == sc::SCSpecialAbilityLearnedPacket && body.as_slice() == [11] }));

    // Already learned: the cast is cancelled and consumes nothing.
    let (skill, args) = run(SkillObject::SpecialAbility(11));
    crate::systems::skills::effects::special::execute(&server, 141, &args, [0; 4]);
    assert!(skill.cancelled());
    assert_eq!(
        crate::systems::economy::inventory::Inv::of(&p).items_count(CATALYST, -1),
        1
    );
    assert!(!client
        .drain_untagged()
        .iter()
        .any(|(op, _)| *op == sc::SCSpecialAbilityLearnedPacket));

    // Trooper with only one catalyst left (cost 2): cancelled, nothing charged.
    let (skill, args) = run(SkillObject::SpecialAbility(12));
    crate::systems::skills::effects::special::execute(&server, 141, &args, [0; 4]);
    assert!(skill.cancelled());
    assert_eq!(
        crate::systems::economy::inventory::Inv::of(&p).items_count(CATALYST, -1),
        1
    );
    assert_eq!(
        p.data()
            .abilities
            .abilities
            .iter()
            .find(|a| a.id == 12)
            .unwrap()
            .exp,
        0
    );
}

#[tokio::test]
async fn handler_refuses_special_ability_skill_until_the_ability_level_is_learned() {
    let server = Arc::new(test_server_with(data()));
    server.set_self();
    crate::systems::skills::bind(&server);
    let mut client = TestClient::new(&server, 1, 1001);
    let mut ch = test_character(1, "Caster", 100.0, 100.0);
    ch.race = 1;
    ch.skills.skills.push(Skill {
        id: GATE_SKILL,
        level: 1,
    });
    let p = spawn_player(&server, &client, ch, 0x100);
    client.conn.active_char = Some(p.clone());
    client.drain_untagged();
    let packet = || super::handlers::CSStartSkillPacket {
        skill_id: GATE_SKILL,
        caster: SkillCaster::Unit(p.obj_id),
        target: SkillCastTarget::Unit(p.obj_id),
        flag: 0,
        skill_object: SkillObject::None,
    };
    super::handlers::start_skill(&server, &mut client.conn, packet());
    assert_eq!(p.data().unit.skill_last_used_ms, 0);
    assert_eq!(
        started_result(&mut client, GATE_SKILL),
        Some(skill_result::INVALID_SKILL)
    );
    p.data().abilities.get_mut(11).unwrap().exp = 5_000;
    p.data().unit.skill_last_used_ms = 0;
    p.data().unit.global_cooldown_ms = 0;
    super::handlers::start_skill(&server, &mut client.conn, packet());
    assert!(p.data().unit.skill_last_used_ms > 0);
    assert!(!client
        .drain_untagged()
        .iter()
        .any(|(op, _)| *op == sc::SCSkillStartedPacket));
}
