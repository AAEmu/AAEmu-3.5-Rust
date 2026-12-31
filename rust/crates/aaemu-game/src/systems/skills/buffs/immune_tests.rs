//! 3.5 `BuffGameData` required/immune tags and `Buffs.CheckBuffImmune`/`CanApplyTo` rules.

use std::sync::Arc;

use crate::data::GameData;
use crate::models::npc::Npc;
use crate::systems::skills::buffs::{
    add_buff_by_id, apply_template, can_apply_to, check_buff_immune, check_buff_immune_for,
};
use crate::systems::skills::state::SkillRun;
use crate::systems::skills::types::{SkillCaster, SkillTargetRelation};
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{Entity, WorldObject};

const CANDIDATE: u32 = 81_001;
const OTHER: u32 = 81_002;
const REQUIRED: u32 = 81_003;
const IMMUNITY: u32 = 81_010;
const SKILL: u32 = 81_100;
const OTHER_SKILL: u32 = 81_101;
const CAND_TAG: u32 = 5_001;
const REQ_TAG: u32 = 5_002;
const SKILL_TAG: u32 = 5_003;

fn data() -> GameData {
    let mut d = GameData::empty();
    for id in [CANDIDATE, OTHER, REQUIRED, IMMUNITY] {
        d.systems
            .skills
            .add_buff(crate::systems::skills::data::BuffTemplate {
                id,
                kind: 1,
                duration: 0,
                stack_rule: 1,
                max_stack: 1,
                ..Default::default()
            });
    }
    let s = &mut d.systems.skills;
    s.buff_tags.insert(CANDIDATE, vec![CAND_TAG]);
    s.buff_tags.insert(OTHER, vec![CAND_TAG]);
    s.buff_tags.insert(REQUIRED, vec![REQ_TAG]);
    s.tagged_buffs.insert(CAND_TAG, vec![CANDIDATE, OTHER]);
    s.tagged_buffs.insert(REQ_TAG, vec![REQUIRED]);
    s.skill_tags.insert(SKILL, vec![SKILL_TAG]);
    d
}

fn fixture(data: GameData) -> (Arc<crate::GameServer>, TestClient, WorldObject) {
    let server = Arc::new(test_server_with(data));
    server.set_self();
    crate::systems::skills::bind(&server);
    let client = TestClient::new(&server, 1, 1);
    let owner = spawn_player(
        &server,
        &client,
        test_character(1, "Immune", 100.0, 100.0),
        0x300,
    );
    owner.data().unit.buffs = crate::models::buff::Buffs::default();
    (server, client, WorldObject::from(&owner))
}

fn has(owner: &WorldObject, id: u32) -> bool {
    owner.with_base_unit(|u| u.buffs().check_buff(id))
}

fn other_object() -> WorldObject {
    WorldObject::from(Entity::new(0x500, Npc::new(1)))
}

#[tokio::test]
async fn required_buff_tags_gate_can_apply_to_and_apply_template() {
    let mut d = data();
    d.systems
        .skills
        .buff_game_data
        .required_buff_tags
        .insert(CANDIDATE, vec![REQ_TAG]);
    let (server, _client, owner) = fixture(d);
    let candidate = server
        .game_data
        .systems
        .skills
        .buff(CANDIDATE)
        .unwrap()
        .clone();
    assert!(!can_apply_to(
        &server,
        &owner,
        &candidate,
        Some(&owner),
        None
    ));
    apply_template(
        &server,
        &candidate,
        Some(&owner),
        &SkillCaster::Unit(owner.obj_id()),
        &owner,
        None,
    );
    assert!(!has(&owner, CANDIDATE), "missing required buff tag");

    add_buff_by_id(&server, &owner, REQUIRED, &owner, 0);
    assert!(can_apply_to(
        &server,
        &owner,
        &candidate,
        Some(&owner),
        None
    ));
    apply_template(
        &server,
        &candidate,
        Some(&owner),
        &SkillCaster::Unit(owner.obj_id()),
        &owner,
        None,
    );
    assert!(has(&owner, CANDIDATE));
}

#[tokio::test]
async fn shared_immunity_tag_allows_only_reapplicable_same_buff() {
    use crate::data::skills::stack_rule;
    for (stack_rule_id, max_stack, shared, expected_blocked) in [
        (stack_rule::REFRESH, 1, true, false),
        (stack_rule::REFRESH, 1, false, true),
        (stack_rule::CHARGE_REFRESH, 1, true, false),
        (stack_rule::EXTEND, 1, true, false),
        (stack_rule::MULTIPLE, 2, true, false),
        (stack_rule::MULTIPLE, 1, true, true),
        (stack_rule::INDEPENDENT, 2, true, true),
    ] {
        let mut d = data();
        {
            let t = Arc::make_mut(d.systems.skills.buffs.get_mut(&CANDIDATE).unwrap());
            t.stack_rule = stack_rule_id;
            t.max_stack = max_stack;
        }
        d.systems
            .skills
            .buff_game_data
            .immune_buff_tags
            .insert(CANDIDATE, vec![CAND_TAG]);
        if !shared {
            d.systems
                .skills
                .tagged_buffs
                .insert(CAND_TAG, vec![CANDIDATE]);
        }
        let (server, _client, owner) = fixture(d);
        // Direct add bypasses CanApplyTo; the active buff is its own immunity provider.
        add_buff_by_id(&server, &owner, CANDIDATE, &owner, 0);
        let candidate = server
            .game_data
            .systems
            .skills
            .buff(CANDIDATE)
            .unwrap()
            .clone();
        assert_eq!(
            check_buff_immune_for(&server, &owner, &candidate, None, None),
            expected_blocked,
            "stack_rule {stack_rule_id} max_stack {max_stack} shared {shared}"
        );
    }
}

#[tokio::test]
async fn immune_except_creator_exempts_only_the_source_caster() {
    let mut d = data();
    d.systems
        .skills
        .buff_game_data
        .immune_buff_tags
        .insert(IMMUNITY, vec![CAND_TAG]);
    Arc::make_mut(d.systems.skills.buffs.get_mut(&IMMUNITY).unwrap()).immune_except_creator = true;
    let (server, _client, owner) = fixture(d);
    add_buff_by_id(&server, &owner, IMMUNITY, &owner, 0);
    let candidate = server.game_data.systems.skills.buff(OTHER).unwrap().clone();
    assert!(!check_buff_immune_for(
        &server,
        &owner,
        &candidate,
        Some(&owner),
        None
    ));
    assert!(check_buff_immune_for(
        &server, &owner, &candidate, None, None
    ));
    let stranger = other_object();
    assert!(check_buff_immune_for(
        &server,
        &owner,
        &candidate,
        Some(&stranger),
        None
    ));
    // The id-only wrapper uses no caster and therefore sees the immunity.
    assert!(check_buff_immune(&server, &owner, OTHER));
}

#[tokio::test]
async fn immune_except_creator_relation_check_uses_relation_to_caster() {
    let mut d = data();
    d.systems
        .skills
        .buff_game_data
        .immune_buff_tags
        .insert(IMMUNITY, vec![CAND_TAG]);
    {
        let t = Arc::make_mut(d.systems.skills.buffs.get_mut(&IMMUNITY).unwrap());
        t.immune_except_creator_relation_check = true;
        t.immune_except_creator_relation_id = u32::from(SkillTargetRelation::Others as u8);
    }
    let (server, _client, owner) = fixture(d);
    add_buff_by_id(&server, &owner, IMMUNITY, &owner, 0);
    let candidate = server.game_data.systems.skills.buff(OTHER).unwrap().clone();
    let stranger = other_object();
    assert!(!check_buff_immune_for(
        &server,
        &owner,
        &candidate,
        Some(&stranger),
        None
    ));
    assert!(check_buff_immune_for(
        &server,
        &owner,
        &candidate,
        Some(&owner),
        None
    ));
    assert!(check_buff_immune_for(
        &server, &owner, &candidate, None, None
    ));
}

#[tokio::test]
async fn immune_except_skill_tag_exempts_matching_cast_skill() {
    let mut d = data();
    d.systems
        .skills
        .buff_game_data
        .immune_buff_tags
        .insert(IMMUNITY, vec![CAND_TAG]);
    Arc::make_mut(d.systems.skills.buffs.get_mut(&IMMUNITY).unwrap()).immune_except_skill_tag_id =
        SKILL_TAG;
    let (server, _client, owner) = fixture(d);
    add_buff_by_id(&server, &owner, IMMUNITY, &owner, 0);
    let candidate = server.game_data.systems.skills.buff(OTHER).unwrap().clone();
    let allowed = SkillRun::new(
        Arc::new(crate::systems::skills::tests::skill_template(SKILL)),
        1,
    );
    let blocked = SkillRun::new(
        Arc::new(crate::systems::skills::tests::skill_template(OTHER_SKILL)),
        1,
    );
    assert!(!check_buff_immune_for(
        &server,
        &owner,
        &candidate,
        Some(&owner),
        Some(&allowed)
    ));
    assert!(check_buff_immune_for(
        &server,
        &owner,
        &candidate,
        Some(&owner),
        Some(&blocked)
    ));
    assert!(check_buff_immune_for(
        &server,
        &owner,
        &candidate,
        Some(&owner),
        None
    ));
}
