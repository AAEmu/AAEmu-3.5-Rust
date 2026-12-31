//! 3.5 `DoodadRemovalResolver` and special effects 58 (`RemoveDoodad`), 130
//! (`RemoveDoodadGroup`), 140 (`RemoveAllDoodad`).

use std::sync::Arc;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::doodad::{doodad_owner_type, Doodad};
use aaemu_game::models::npc::Npc;
use aaemu_game::models::transform::PositionAndRotation;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::doodad::templates::DoodadTemplate;
use aaemu_game::systems::skills::data::SkillTemplate;
use aaemu_game::systems::skills::effects::special;
use aaemu_game::systems::skills::effects::{EffectArgs, EffectSource};
use aaemu_game::systems::skills::geometry::{PosUnit, Target};
use aaemu_game::systems::skills::state::SkillRun;
use aaemu_game::systems::skills::types::{
    CastAction, SkillCastTarget, SkillCaster, SkillObject, SkillTargetSelection, SkillTargetType,
};
use aaemu_game::world::{DoodadRef, Entity, WorldObject};

const TPL_MATCH: u32 = 1001;
const TPL_OTHER: u32 = 1002;
const TPL_COLLISION: u32 = 1004;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, 1)],
        Vec::new(),
    )
    .expect("world templates");
    for (id, group_id, despawn_on_collision) in [
        (TPL_MATCH, 77, false),
        (TPL_OTHER, 78, false),
        (TPL_COLLISION, 77, true),
    ] {
        data.systems.npcs.doodad.templates.insert(
            id,
            DoodadTemplate {
                id,
                group_id,
                despawn_on_collision,
                ..DoodadTemplate::default()
            },
        );
    }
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

fn doodad_at(
    world: &aaemu_game::world::WorldInstance,
    ctx: &aaemu_game::world::ViewCtx<'_>,
    id: u32,
    template_id: u32,
    x: f32,
    y: f32,
) -> DoodadRef {
    let obj = WorldObject::from(Entity::new(id, Doodad::new(template_id)));
    obj.with_transform(|t| t.set_xyz(x, y, 0.0));
    world.spawn(obj, ctx);
    world.doodad(id).expect("spawned doodad")
}

fn skill(id: u32, selection: SkillTargetSelection, target_type: SkillTargetType) -> Arc<SkillRun> {
    SkillRun::new(
        Arc::new(SkillTemplate {
            id,
            target_selection: selection as i32,
            target_type: target_type as i32,
            ..SkillTemplate::default()
        }),
        1,
    )
}

fn effect_args(
    caster: &WorldObject,
    target: Target,
    cast: CastAction,
    source_skill: Arc<SkillRun>,
) -> EffectArgs<'static> {
    let source = EffectSource::from_skill(source_skill);
    let args = EffectArgs {
        caster: Some(caster.clone()),
        caster_caster: SkillCaster::Unit(caster.obj_id()),
        target,
        target_caster: SkillCastTarget::Unit(caster.obj_id()),
        cast,
        source,
        skill_object: &SkillObject::None,
    };
    // Leak-free builder: `skill_object` is `'static` because `SkillObject::None` is const data.
    args
}

#[tokio::test]
async fn remove_doodad_deletes_standalone_matches_in_radius() {
    let server = test_server();
    let world = server.world.world(0).expect("main world");
    let ctx = server.view_ctx();
    let caster = npc_at(500, 100.0, 100.0);
    world.spawn(caster.clone(), &ctx);

    let matched = doodad_at(&world, &ctx, 1, TPL_MATCH, 101.0, 100.0);
    let outside = doodad_at(&world, &ctx, 2, TPL_MATCH, 110.0, 100.0);
    let other = doodad_at(&world, &ctx, 3, TPL_OTHER, 102.0, 100.0);
    let parented = doodad_at(&world, &ctx, 4, TPL_MATCH, 102.0, 101.0);
    parented.data().parent_obj_id = caster.obj_id();
    let housing = doodad_at(&world, &ctx, 5, TPL_MATCH, 103.0, 100.0);
    housing.data().owner_type = doodad_owner_type::HOUSING;
    let transform_child = doodad_at(&world, &ctx, 6, TPL_MATCH, 104.0, 100.0);
    transform_child.data().transform.parent_obj_id = caster.obj_id();

    let sk = skill(1, SkillTargetSelection::Source, SkillTargetType::Hostile);
    let args = effect_args(
        &caster,
        Target::Obj(caster.clone()),
        CastAction::Skill {
            skill_id: 1,
            tl_id: 1,
        },
        sk,
    );
    special::execute(&server, 58, &args, [TPL_MATCH as i32, 5_000, 0, 0]);

    assert!(
        world.doodad(matched.obj_id).is_none(),
        "standalone match removed"
    );
    for (name, d) in [
        ("outside", &outside),
        ("other template", &other),
        ("parent_obj_id", &parented),
        ("housing owner", &housing),
        ("transform parent", &transform_child),
    ] {
        assert!(
            world.doodad(d.obj_id).is_some(),
            "{name} doodad {d:?} must remain"
        );
    }
}

#[tokio::test]
async fn remove_doodad_target_selection_includes_anchor_and_uses_position_impact() {
    let server = test_server();
    let world = server.world.world(0).expect("main world");
    let ctx = server.view_ctx();
    let caster = npc_at(501, 100.0, 100.0);
    world.spawn(caster.clone(), &ctx);

    // Selection Target: the target doodad itself is included (C# includeAnchor=true).
    let anchor = doodad_at(&world, &ctx, 10, TPL_MATCH, 200.0, 200.0);
    let near = doodad_at(&world, &ctx, 11, TPL_MATCH, 203.0, 200.0);
    let far = doodad_at(&world, &ctx, 12, TPL_MATCH, 220.0, 200.0);
    let sk = skill(2, SkillTargetSelection::Target, SkillTargetType::Hostile);
    let args = effect_args(
        &caster,
        Target::Obj(WorldObject::from(&anchor)),
        CastAction::Skill {
            skill_id: 2,
            tl_id: 1,
        },
        sk,
    );
    special::execute(&server, 58, &args, [TPL_MATCH as i32, 5_000, 0, 0]);
    assert!(
        world.doodad(anchor.obj_id).is_none(),
        "anchor doodad included"
    );
    assert!(world.doodad(near.obj_id).is_none());
    assert!(world.doodad(far.obj_id).is_some());

    // Ballistic position cast: the position impact point is the anchor.
    let pos_doodad = doodad_at(&world, &ctx, 13, TPL_MATCH, 301.0, 300.0);
    let pos_out = doodad_at(&world, &ctx, 14, TPL_MATCH, 320.0, 300.0);
    let pos_sk = skill(
        3,
        SkillTargetSelection::Target,
        SkillTargetType::BallisticPos,
    );
    pos_sk.state().initial_target = u32::MAX;
    let pos_target = Target::Pos(PosUnit {
        instance_id: world.id,
        zone_id: 1,
        pos: PositionAndRotation::new(300.0, 300.0, 0.0, 0.0, 0.0, 0.0),
    });
    let pos_args = effect_args(
        &caster,
        pos_target,
        CastAction::Skill {
            skill_id: 3,
            tl_id: 1,
        },
        pos_sk,
    );
    special::execute(&server, 58, &pos_args, [TPL_MATCH as i32, 5_000, 0, 0]);
    assert!(world.doodad(pos_doodad.obj_id).is_none());
    assert!(world.doodad(pos_out.obj_id).is_some());

    // SourceToPos dispatches an individual unit target, but the cast kept the impact
    // position (`Skill.InitialTarget == uint.MaxValue`): the doodads around the impact point
    // are removed, not those around the dispatched unit.
    let pos_doodad2 = doodad_at(&world, &ctx, 15, TPL_MATCH, 301.0, 300.0);
    let dispatched_unit = npc_at(504, 450.0, 450.0);
    world.spawn(dispatched_unit.clone(), &ctx);
    let pos_sk2 = skill(
        3,
        SkillTargetSelection::Target,
        SkillTargetType::BallisticPos,
    );
    pos_sk2.state().initial_target = u32::MAX;
    let pos_args2 = EffectArgs {
        target_caster: SkillCastTarget::Position {
            obj_id: 0,
            x: 300.0,
            y: 300.0,
            z: 0.0,
            rot: 0.0,
            obj_id1: 0,
            obj_id2: 0,
            obj_id3: 0,
        },
        ..effect_args(
            &caster,
            Target::Obj(dispatched_unit),
            CastAction::Skill {
                skill_id: 3,
                tl_id: 1,
            },
            pos_sk2,
        )
    };
    special::execute(&server, 58, &pos_args2, [TPL_MATCH as i32, 5_000, 0, 0]);
    assert!(world.doodad(pos_doodad2.obj_id).is_none());
}

#[tokio::test]
async fn remove_doodad_group_deletes_only_loose_group_matches() {
    let server = test_server();
    let world = server.world.world(0).expect("main world");
    let ctx = server.view_ctx();
    let caster = npc_at(502, 100.0, 100.0);
    world.spawn(caster.clone(), &ctx);

    let matched = doodad_at(&world, &ctx, 20, TPL_MATCH, 101.0, 100.0);
    let other_group = doodad_at(&world, &ctx, 21, TPL_OTHER, 102.0, 100.0);
    let spawned = doodad_at(&world, &ctx, 22, TPL_MATCH, 103.0, 100.0);
    spawned.data().spawner_id = 5;
    let parented = doodad_at(&world, &ctx, 23, TPL_MATCH, 104.0, 100.0);
    parented.data().parent_obj_id = caster.obj_id();
    let housing = doodad_at(&world, &ctx, 24, TPL_MATCH, 105.0, 100.0);
    housing.data().owner_type = doodad_owner_type::HOUSING;
    let outside = doodad_at(&world, &ctx, 25, TPL_MATCH, 120.0, 100.0);

    let sk = skill(4, SkillTargetSelection::Source, SkillTargetType::AnyUnit);
    let args = effect_args(
        &caster,
        Target::Obj(caster.clone()),
        CastAction::Skill {
            skill_id: 4,
            tl_id: 1,
        },
        sk,
    );
    special::execute(&server, 130, &args, [77, 5_000, 0, 0]);
    assert!(world.doodad(matched.obj_id).is_none());
    for (name, d) in [
        ("other group", &other_group),
        ("spawner-owned", &spawned),
        ("parented", &parented),
        ("housing", &housing),
        ("outside", &outside),
    ] {
        assert!(world.doodad(d.obj_id).is_some(), "{name} must remain");
    }
}

#[tokio::test]
async fn remove_all_doodad_is_leviathan_plot_only_for_loose_collision_doodads() {
    let server = test_server();
    let world = server.world.world(0).expect("main world");
    let ctx = server.view_ctx();
    let caster = npc_at(503, 100.0, 100.0);
    world.spawn(caster.clone(), &ctx);

    let matched = doodad_at(&world, &ctx, 30, TPL_COLLISION, 101.0, 100.0);
    matched.data().owner_obj_id = caster.obj_id();
    let no_collision = doodad_at(&world, &ctx, 31, TPL_MATCH, 102.0, 100.0);
    no_collision.data().owner_obj_id = caster.obj_id();
    let unowned = doodad_at(&world, &ctx, 32, TPL_COLLISION, 103.0, 100.0);
    let persistent = doodad_at(&world, &ctx, 33, TPL_COLLISION, 104.0, 100.0);
    persistent.data().owner_obj_id = caster.obj_id();
    persistent.data().is_persistent = true;
    let spawned = doodad_at(&world, &ctx, 34, TPL_COLLISION, 105.0, 100.0);
    spawned.data().owner_obj_id = caster.obj_id();
    spawned.data().spawner_id = 7;
    let outside = doodad_at(&world, &ctx, 35, TPL_COLLISION, 120.0, 100.0);
    outside.data().owner_obj_id = caster.obj_id();
    let wrong_cast = doodad_at(&world, &ctx, 36, TPL_COLLISION, 101.0, 101.0);
    wrong_cast.data().owner_obj_id = caster.obj_id();

    let sk = skill(
        27_749,
        SkillTargetSelection::Source,
        SkillTargetType::SelfTarget,
    );
    let plot = CastAction::Plot {
        plot_id: 1,
        tl_id: 1,
        event_id: 1,
        skill_id: 27_749,
    };
    let args = effect_args(&caster, Target::Obj(caster.clone()), plot, sk.clone());
    // Non-zero value2..4 or a non-plot cast are refused.
    special::execute(&server, 140, &args, [5_000, 1, 0, 0]);
    assert!(world.doodad(matched.obj_id).is_some());
    assert!(world.doodad(wrong_cast.obj_id).is_some());
    let args_skill = effect_args(
        &caster,
        Target::Obj(caster.clone()),
        CastAction::Skill {
            skill_id: 27_749,
            tl_id: 1,
        },
        sk.clone(),
    );
    special::execute(&server, 140, &args_skill, [5_000, 0, 0, 0]);
    assert!(world.doodad(matched.obj_id).is_some());
    assert!(world.doodad(wrong_cast.obj_id).is_some());

    special::execute(&server, 140, &args, [5_000, 0, 0, 0]);
    assert!(world.doodad(matched.obj_id).is_none());
    assert!(world.doodad(wrong_cast.obj_id).is_none());
    for (name, d) in [
        ("no collision template", &no_collision),
        ("owner_obj_id 0", &unowned),
        ("persistent", &persistent),
        ("spawned", &spawned),
        ("outside", &outside),
    ] {
        assert!(world.doodad(d.obj_id).is_some(), "{name} must remain");
    }
}
