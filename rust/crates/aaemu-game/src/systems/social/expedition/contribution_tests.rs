//! `ExpeditionManager.AddContribution` and special effect 132
//! (`AddExpeditionContributionPoint`).

use super::*;
use crate::data::world_data::SystemFaction;
use crate::data::GameData;
use crate::opcodes::sc;
use crate::packets::world::SCCharacterGamePointsPacket;
use crate::systems::skills::effects::{special, EffectArgs, EffectSource};
use crate::systems::skills::geometry::Target;
use crate::systems::skills::progress::{SCGamePointChangedPacket, GAME_POINT_CONTRIBUTION};
use crate::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
use crate::systems::social::packets::body;
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{PlayerRef, WorldObject};

const EXPEDITION: u32 = 77;

struct Fixture {
    server: GameServer,
    client: TestClient,
    other_client: TestClient,
    owner: PlayerRef,
    other: PlayerRef,
}

fn fixture() -> Fixture {
    let server = test_server_with(GameData::empty());
    crate::systems::social::install_hooks(&server);
    let mut client = TestClient::new(&server, 1, 1001);
    let owner = spawn_player(
        &server,
        &client,
        test_character(1, "Owner", 100.0, 100.0),
        0x100,
    );
    let mut other_client = TestClient::new(&server, 2, 1002);
    let other = spawn_player(
        &server,
        &other_client,
        test_character(2, "Other", 101.0, 100.0),
        0x101,
    );
    owner.data().unit.expedition_id = EXPEDITION;
    other.data().unit.expedition_id = EXPEDITION;
    owner.data().contribution_point = 10;
    other.data().contribution_point = 3;
    let mut owner_member = member_from_character(&server, EXPEDITION, &owner, true);
    owner_member.contribution_point = 10;
    let mut other_member = member_from_character(&server, EXPEDITION, &other, false);
    other_member.contribution_point = 3;
    server.expeditions.add(Expedition {
        faction: SystemFaction {
            id: EXPEDITION,
            name: "Guild".into(),
            owner_id: 1,
            owner_name: "Owner".into(),
            ..SystemFaction::default()
        },
        members: vec![owner_member, other_member],
        policies: Vec::new(),
        removed_members: Vec::new(),
        is_disbanded: false,
        level: 1,
        total_exp: 0,
        daily_exp: 0,
        daily_exp_date: 0,
    });
    client.conn.active_char = Some(owner.clone());
    other_client.conn.active_char = Some(other.clone());
    client.drain_untagged();
    other_client.drain_untagged();
    Fixture {
        server,
        client,
        other_client,
        owner,
        other,
    }
}

fn contribution_of(f: &Fixture, character_id: u32) -> i32 {
    f.server
        .expeditions
        .get(EXPEDITION)
        .and_then(|e| e.member(character_id).map(|m| m.contribution_point))
        .unwrap()
}

fn points_packet(f: &Fixture, contribution: i32) -> Vec<u8> {
    let c = f.owner.data();
    body(&SCCharacterGamePointsPacket {
        honor_point: c.honor_point,
        vocation_point: c.vocation_point,
        contribution_point: contribution,
        leadership_point: c.leadership_point,
        last_season_leadership: c.last_season_leadership,
    })
}

#[tokio::test]
async fn add_contribution_updates_member_and_sends_points_packets() {
    let mut f = fixture();
    assert_eq!(add_contribution(&f.server, &f.owner, 5), 5);
    assert_eq!(contribution_of(&f, 1), 15);
    assert_eq!(f.owner.data().contribution_point, 15);
    assert_eq!(contribution_of(&f, 2), 3);
    assert_eq!(
        f.client.drain_untagged(),
        vec![
            (
                sc::SCGamePointChangedPacket,
                body(&SCGamePointChangedPacket {
                    kind: GAME_POINT_CONTRIBUTION,
                    amount: 5,
                })
            ),
            (sc::SCCharacterGamePointsPacket, points_packet(&f, 15)),
        ]
    );
    assert!(f.other_client.drain_untagged().is_empty());

    // Negative deltas clamp at zero and report only the actual change.
    assert_eq!(add_contribution(&f.server, &f.owner, -100), -15);
    assert_eq!(contribution_of(&f, 1), 0);
    assert_eq!(f.owner.data().contribution_point, 0);
    assert_eq!(
        f.client.drain_untagged(),
        vec![
            (
                sc::SCGamePointChangedPacket,
                body(&SCGamePointChangedPacket {
                    kind: GAME_POINT_CONTRIBUTION,
                    amount: -15,
                })
            ),
            (sc::SCCharacterGamePointsPacket, points_packet(&f, 0)),
        ]
    );
    assert!(f.other_client.drain_untagged().is_empty());

    // Zero actual change, zero delta and non-members send nothing.
    assert_eq!(add_contribution(&f.server, &f.owner, -5), 0);
    assert_eq!(add_contribution(&f.server, &f.owner, 0), 0);
    f.owner.data().unit.expedition_id = 0;
    assert_eq!(add_contribution(&f.server, &f.owner, 5), 0);
    f.owner.data().unit.expedition_id = EXPEDITION;
    f.other.data().unit.expedition_id = 999;
    assert_eq!(add_contribution(&f.server, &f.other, 5), 0);
    assert!(f.client.drain_untagged().is_empty());
    assert!(f.other_client.drain_untagged().is_empty());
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
async fn contribution_special_effect_132_routes_caster_and_value1() {
    let mut f = fixture();
    let none = SkillObject::None;
    let owner_obj = WorldObject::from(&f.owner);
    let args = effect_args(Some(&owner_obj), &owner_obj, &none);
    special::execute(&f.server, 132, &args, [7, 0, 0, 0]);
    assert_eq!(contribution_of(&f, 1), 17);
    assert_eq!(f.owner.data().contribution_point, 17);
    assert_eq!(contribution_of(&f, 2), 3);
    assert_eq!(
        f.client.drain_untagged(),
        vec![
            (
                sc::SCGamePointChangedPacket,
                body(&SCGamePointChangedPacket {
                    kind: GAME_POINT_CONTRIBUTION,
                    amount: 7,
                })
            ),
            (sc::SCCharacterGamePointsPacket, points_packet(&f, 17)),
        ]
    );
    assert!(f.other_client.drain_untagged().is_empty());

    // value1 == 0 and a non-character caster are no-ops.
    special::execute(&f.server, 132, &args, [0, 0, 0, 0]);
    let no_caster = effect_args(None, &owner_obj, &none);
    special::execute(&f.server, 132, &no_caster, [5, 0, 0, 0]);
    assert_eq!(contribution_of(&f, 1), 17);
    assert!(f.client.drain_untagged().is_empty());

    // Negative value1 goes through the same clamp.
    special::execute(&f.server, 132, &args, [-100, 0, 0, 0]);
    assert_eq!(contribution_of(&f, 1), 0);
    assert_eq!(
        f.client.drain_untagged(),
        vec![
            (
                sc::SCGamePointChangedPacket,
                body(&SCGamePointChangedPacket {
                    kind: GAME_POINT_CONTRIBUTION,
                    amount: -17,
                })
            ),
            (sc::SCCharacterGamePointsPacket, points_packet(&f, 0)),
        ]
    );
}
