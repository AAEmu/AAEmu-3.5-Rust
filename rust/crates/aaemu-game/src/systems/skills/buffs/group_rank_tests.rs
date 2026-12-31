//! 3.5 buff group priority (`buffs.group_id` / `group_rank`): a higher-ranked buff of the same
//! group rejects lower-ranked arrivals, and a new buff replaces lower-ranked group buffs
//! regardless of kind and equal-ranked same-kind buffs, preserving different-kind auxiliaries and
//! `Independent` pairs.

use std::sync::Arc;

use crate::data::skills::{stack_rule, BuffKind, BuffTemplate as NetBuffTemplate};
use crate::data::GameData;
use crate::models::buff::{Buff, Buffs, SkillCaster};
use crate::server::GameServer;
use crate::systems::skills::buffs::add_buff_by_id;
use crate::systems::skills::data::BuffTemplate;
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::WorldObject;

const GROUP: u32 = 99_001;
const OTHER_GROUP: u32 = 99_002;
const LOW_GOOD: u32 = 73_001;
const LOW_BAD: u32 = 73_002;
const HIGH_GOOD: u32 = 73_003;
const HIGH_BAD: u32 = 73_004;
const HIGH2_GOOD: u32 = 73_005;
const OTHER_GOOD: u32 = 73_006;
const ZERO_LOW: u32 = 73_007;
const ZERO_HIGH: u32 = 73_008;
const IND_LOW: u32 = 73_010;
const IND_HIGH: u32 = 73_011;

fn template(id: u32, kind: i32, group: u32, rank: i32, stack_rule: u32) -> BuffTemplate {
    BuffTemplate {
        id,
        kind,
        duration: 10_000,
        stack_rule,
        max_stack: 5,
        group_id: group,
        group_rank: rank,
        ..BuffTemplate::default()
    }
}

fn data() -> GameData {
    let mut d = GameData::empty();
    for t in [
        template(LOW_GOOD, 1, GROUP, 1, stack_rule::REFRESH),
        template(LOW_BAD, 2, GROUP, 1, stack_rule::REFRESH),
        template(HIGH_GOOD, 1, GROUP, 2, stack_rule::REFRESH),
        template(HIGH_BAD, 2, GROUP, 2, stack_rule::REFRESH),
        template(HIGH2_GOOD, 1, GROUP, 2, stack_rule::REFRESH),
        template(OTHER_GOOD, 1, OTHER_GROUP, 1, stack_rule::REFRESH),
        template(ZERO_LOW, 1, 0, 1, stack_rule::REFRESH),
        template(ZERO_HIGH, 1, 0, 5, stack_rule::REFRESH),
        template(IND_LOW, 1, GROUP, 1, stack_rule::INDEPENDENT),
        template(IND_HIGH, 2, GROUP, 2, stack_rule::INDEPENDENT),
    ] {
        d.systems.skills.add_buff(t);
    }
    d
}

fn fixture() -> (Arc<GameServer>, WorldObject) {
    let server = Arc::new(test_server_with(data()));
    server.set_self();
    crate::systems::skills::bind(&server);
    let client = TestClient::new(&server, 1, 1);
    let owner = spawn_player(
        &server,
        &client,
        test_character(1, "Groups", 100.0, 100.0),
        0x300,
    );
    owner.data().unit.buffs = Buffs::default();
    (server, WorldObject::from(&owner))
}

fn add(server: &GameServer, owner: &WorldObject, id: u32) {
    add_buff_by_id(server, owner, id, owner, 0);
}

fn active_ids(owner: &WorldObject) -> Vec<u32> {
    let mut ids: Vec<u32> = owner.with_base_unit(|u| {
        u.buffs()
            .effects
            .iter()
            .filter(|e| e.in_use && !e.is_ended())
            .map(|e| e.template.id)
            .collect()
    });
    ids.sort_unstable();
    ids
}

fn sorted(ids: &[u32]) -> Vec<u32> {
    let mut v = ids.to_vec();
    v.sort_unstable();
    v
}

#[tokio::test]
async fn higher_rank_group_buff_rejects_lower_and_equal_rank_same_kind_replaces() {
    let (server, owner) = fixture();
    add(&server, &owner, HIGH_GOOD);
    assert_eq!(active_ids(&owner), vec![HIGH_GOOD]);

    // A higher-ranked buff of the same group rejects lower-ranked arrivals, whatever their kind.
    add(&server, &owner, LOW_GOOD);
    add(&server, &owner, LOW_BAD);
    assert_eq!(active_ids(&owner), vec![HIGH_GOOD]);

    // Equal rank, different kind: allowed and preserved as a group auxiliary.
    add(&server, &owner, HIGH_BAD);
    assert_eq!(active_ids(&owner), sorted(&[HIGH_GOOD, HIGH_BAD]));

    // Equal rank, same kind: the old one is replaced while the different-kind auxiliary stays.
    add(&server, &owner, HIGH2_GOOD);
    assert_eq!(active_ids(&owner), sorted(&[HIGH_BAD, HIGH2_GOOD]));
}

#[tokio::test]
async fn higher_rank_replaces_lower_across_kinds_and_preserves_other_groups() {
    let (server, owner) = fixture();
    for id in [LOW_GOOD, LOW_BAD, OTHER_GOOD, ZERO_LOW] {
        add(&server, &owner, id);
    }
    assert_eq!(
        active_ids(&owner),
        sorted(&[LOW_GOOD, LOW_BAD, OTHER_GOOD, ZERO_LOW])
    );

    add(&server, &owner, HIGH_GOOD);
    assert_eq!(
        active_ids(&owner),
        sorted(&[HIGH_GOOD, OTHER_GOOD, ZERO_LOW])
    );

    // A zero group id ignores ranks completely: both are accepted and neither replaces the other.
    add(&server, &owner, ZERO_HIGH);
    assert_eq!(
        active_ids(&owner),
        sorted(&[HIGH_GOOD, OTHER_GOOD, ZERO_LOW, ZERO_HIGH])
    );
}

#[tokio::test]
async fn independent_pairs_are_preserved_but_a_normal_buff_replaces_lower_ranks() {
    let (server, owner) = fixture();
    add(&server, &owner, IND_LOW);
    add(&server, &owner, IND_HIGH);
    assert_eq!(active_ids(&owner), sorted(&[IND_LOW, IND_HIGH]));

    // A normal rank-2 Good buff removes the lower-ranked Independent buff but keeps the
    // equal-ranked different-kind Independent auxiliary.
    add(&server, &owner, HIGH_GOOD);
    assert_eq!(active_ids(&owner), sorted(&[HIGH_GOOD, IND_HIGH]));
}

#[test]
fn model_add_buff_enforces_group_rank_directly() {
    let net = |id: u32, kind: BuffKind, rank: i32| NetBuffTemplate {
        id,
        kind,
        duration: 10_000,
        stack_rule: stack_rule::REFRESH,
        group_id: GROUP,
        group_rank: rank,
        ..NetBuffTemplate::simple(id, kind)
    };
    let mut buffs = Buffs::default();
    let high = net(HIGH_GOOD, BuffKind::Good, 2);
    let low = net(LOW_GOOD, BuffKind::Good, 1);
    buffs.add_buff(
        Buff::new(high.clone(), SkillCaster::default(), None, 0),
        0,
        0,
        0,
    );
    buffs.add_buff(Buff::new(low, SkillCaster::default(), None, 0), 0, 0, 0);
    assert_eq!(buffs.effects.len(), 1);
    assert_eq!(buffs.effects[0].template.id, HIGH_GOOD);

    // A direct equal-rank same-kind application replaces the existing one.
    let high2 = net(HIGH2_GOOD, BuffKind::Good, 2);
    buffs.add_buff(Buff::new(high2, SkillCaster::default(), None, 0), 0, 0, 0);
    assert_eq!(buffs.effects.len(), 1);
    assert_eq!(buffs.effects[0].template.id, HIGH2_GOOD);
}
