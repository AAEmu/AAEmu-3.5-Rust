//! 3.5 buff target-selection restrictions (`Buffs.RestrictsTargetSelection`,
//! `HoldsCurrentTarget`, `WorldInstance.GetUnitsTargeting`, special 146
//! `LoseTargetingTheTarget`).

use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::npc::Npc;
use aaemu_game::server::GameServer;
use aaemu_game::systems::skills::buffs;
use aaemu_game::systems::skills::data::BuffTemplate;
use aaemu_game::systems::skills::effects::special;
use aaemu_game::systems::skills::effects::{EffectArgs, EffectSource};
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
use aaemu_game::world::{Entity, WorldObject};

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, 1)],
        Vec::new(),
    )
    .expect("world templates");
    data.systems.skills.add_buff(BuffTemplate {
        id: 601,
        duration: 600_000,
        impossible_targeting: true,
        targeting_relation_id: 0, // Any
        ..BuffTemplate::default()
    });
    data.systems.skills.add_buff(BuffTemplate {
        id: 602,
        duration: 600_000,
        impossible_change_targeting: true,
        ..BuffTemplate::default()
    });
    data.systems.skills.add_buff(BuffTemplate {
        id: 603,
        duration: 600_000,
        impossible_targeting: true,
        targeting_relation_id: 4, // Hostile
        ..BuffTemplate::default()
    });
    data.systems.skills.add_buff(BuffTemplate {
        id: 604,
        duration: 600_000,
        impossible_targeting: true,
        targeting_relation_id: 1, // Friendly
        ..BuffTemplate::default()
    });
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    GameServer::new(config, db, data)
}

fn npc_at(id: u32, x: f32, y: f32) -> WorldObject {
    let obj = WorldObject::from(Entity::new(id, Npc::new(1)));
    obj.with_transform(|t| t.set_xyz(x, y, 0.0));
    obj
}

fn set_target(unit: &WorldObject, target: u32) {
    unit.with_unit(|u| u.unit_mut().current_target = target);
}

fn target_of(unit: &WorldObject) -> u32 {
    unit.with_unit(|u| u.unit().current_target).unwrap_or(0)
}

fn apply_lose_targeting(server: &GameServer, unit: &WorldObject) {
    let args = EffectArgs {
        caster: Some(unit.clone()),
        caster_caster: SkillCaster::Unit(unit.obj_id()),
        target: Target::Obj(unit.clone()),
        target_caster: SkillCastTarget::Unit(unit.obj_id()),
        cast: CastAction::Skill {
            skill_id: 1,
            tl_id: 1,
        },
        source: EffectSource::default(),
        skill_object: &SkillObject::None,
    };
    special::execute(server, 146, &args, [0; 4]);
}

#[tokio::test]
async fn target_restriction_and_target_pin_follow_35_buff_rules() {
    let server = test_server();
    let world = server.world.world(0).expect("main world");
    let ctx = server.view_ctx();
    let target = npc_at(101, 100.0, 100.0);
    let observer = npc_at(102, 105.0, 100.0);
    let other = npc_at(103, 110.0, 100.0);
    for obj in [&target, &observer, &other] {
        world.spawn(obj.clone(), &ctx);
    }

    // No restriction before the buff.
    assert!(!buffs::is_target_restricted(&server, &observer, &target));
    assert!(!buffs::restricts_target_selection(
        &server, &target, &observer
    ));
    assert!(!buffs::holds_current_target(&observer));

    set_target(&observer, target.obj_id());
    set_target(&other, target.obj_id());
    set_target(&target, observer.obj_id());
    let mut holders: Vec<u32> = world
        .get_units_targeting(&target)
        .into_iter()
        .map(|o| o.obj_id())
        .collect();
    holders.sort_unstable();
    assert_eq!(holders, vec![102, 103]);

    // Special 146 without a restriction: the target's own target is cleared; observers keep it.
    apply_lose_targeting(&server, &target);
    assert_eq!(target_of(&target), 0);
    assert_eq!(target_of(&observer), target.obj_id());
    assert_eq!(target_of(&other), target.obj_id());

    // `impossible_targeting` with relation Any (0): another unit is restricted, self is not.
    buffs::add_buff_by_id(&server, &target, 601, &target, 0);
    assert!(buffs::restricts_target_selection(
        &server, &target, &observer
    ));
    assert!(buffs::is_target_restricted(&server, &observer, &target));
    assert!(!buffs::is_target_restricted(&server, &target, &target));

    // Special 146 now clears the observers targeting the restricted unit.
    set_target(&target, observer.obj_id());
    set_target(&observer, target.obj_id());
    set_target(&other, target.obj_id());
    apply_lose_targeting(&server, &target);
    assert_eq!(target_of(&target), 0);
    assert_eq!(target_of(&observer), 0);
    assert_eq!(target_of(&other), 0);

    // `impossible_change_targeting`: pins the holder to its current target.
    buffs::add_buff_by_id(&server, &observer, 602, &observer, 0);
    assert!(buffs::holds_current_target(&observer));
    assert!(!buffs::holds_current_target(&other));

    // A relation-specific restriction: buff 603 blocks Hostile (4). These NPCs have no
    // faction rows, and `CanAttack` treats unknown factions as attackable, so the Hostile
    // rule applies; a Friendly (1) rule does not (the relation is neutral). The target itself
    // is still never restricted (`IsTargetRestricted`).
    buffs::remove_buff(&server, &target, 601);
    buffs::add_buff_by_id(&server, &target, 603, &target, 0);
    assert!(buffs::restricts_target_selection(
        &server, &target, &observer
    ));
    assert!(buffs::is_target_restricted(&server, &observer, &target));
    assert!(!buffs::is_target_restricted(&server, &target, &target));
    buffs::remove_buff(&server, &target, 603);
    buffs::add_buff_by_id(&server, &target, 604, &target, 0);
    assert!(!buffs::restricts_target_selection(
        &server, &target, &observer
    ));
    assert!(!buffs::is_target_restricted(&server, &observer, &target));
}
