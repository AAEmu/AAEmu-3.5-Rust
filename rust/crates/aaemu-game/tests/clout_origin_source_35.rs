//! 3.5 skill-summoned doodads record `Doodad.SourceSkillId` (`SummonDoodad` and `SpawnDoodad`)
//! and a `use_origin_source` clout phase run with the doodad as caster resolves the summoning
//! unit from `owner_obj_id` (`DoodadFuncClout.ResolveTriggerCaster`).

use std::sync::Arc;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_data::SystemFaction;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::npc::Npc;
use aaemu_game::models::transform::PositionAndRotation;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::area_trigger::{
    skill_target_relation::HOSTILE, AreaShape, AREA_SHAPE_CUBOID,
};
use aaemu_game::systems::npcs::doodad::manager;
use aaemu_game::systems::npcs::doodad::templates::{
    doodad_func_group_kind, DoodadFuncClout, DoodadFuncGroups, DoodadPhaseFunc, DoodadTemplate,
    FuncTemplate,
};
use aaemu_game::systems::npcs::doodad::{interactions, interactions::world_interaction_type as wi};
use aaemu_game::systems::skills::data::effects::{EffectKind, EffectTemplate};
use aaemu_game::systems::skills::data::SkillTemplate;
use aaemu_game::systems::skills::effects::{self, EffectArgs, EffectSource};
use aaemu_game::systems::skills::geometry::{PosUnit, Target};
use aaemu_game::systems::skills::state::SkillRun;
use aaemu_game::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
use aaemu_game::world::{DoodadRef, Entity, NpcRef, WorldObject};

const ZONE: u32 = 1;
const TEMPLATE: u32 = 8_000;
const START_GROUP: u32 = 10;
const CLOUT_GROUP: u32 = 11;
const CLOUT_FUNC: u32 = 1;
const SHAPE: u32 = 1;
const OWNER_FACTION: u32 = 115;
const SKILL: u32 = 16_084;
const EFFECT: u32 = 77;

fn test_server(use_origin_source: bool) -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.factions.add(SystemFaction {
        id: OWNER_FACTION,
        ..SystemFaction::default()
    });
    data.systems.npcs.area_trigger.shapes.insert(
        SHAPE,
        AreaShape {
            id: SHAPE,
            kind: AREA_SHAPE_CUBOID,
            value1: 2.0,
            value2: 15.5,
            value3: 4.0,
        },
    );
    let mut template = DoodadTemplate {
        id: TEMPLATE,
        ..DoodadTemplate::default()
    };
    for (group_id, kind) in [
        (START_GROUP, doodad_func_group_kind::START),
        (CLOUT_GROUP, doodad_func_group_kind::NORMAL),
    ] {
        let group = DoodadFuncGroups {
            id: group_id,
            almighty: TEMPLATE,
            group_kind_id: kind,
            ..DoodadFuncGroups::default()
        };
        template.func_groups.push(group.clone());
        let index = data.systems.npcs.doodad.all_func_groups.len();
        data.systems
            .npcs
            .doodad
            .all_func_groups_index
            .insert(group_id, index);
        data.systems.npcs.doodad.all_func_groups.push(group);
    }
    data.systems.npcs.doodad.template_order.push(TEMPLATE);
    data.systems
        .npcs
        .doodad
        .templates
        .insert(TEMPLATE, template);
    data.systems
        .npcs
        .doodad
        .phase_func_templates
        .entry("DoodadFuncClout".into())
        .or_default()
        .insert(
            CLOUT_FUNC,
            FuncTemplate::Clout(DoodadFuncClout {
                id: CLOUT_FUNC,
                duration: 0,
                tick: 100,
                target_relation: HOSTILE,
                next_phase: -1,
                aoe_shape_id: SHAPE,
                use_origin_source,
                effects: vec![EFFECT],
                ..DoodadFuncClout::default()
            }),
        );
    data.systems.npcs.doodad.phase_funcs.insert(
        CLOUT_GROUP,
        vec![DoodadPhaseFunc {
            group_id: CLOUT_GROUP,
            func_id: CLOUT_FUNC,
            func_type: "DoodadFuncClout".into(),
        }],
    );
    data.systems.skills.add_skill(SkillTemplate {
        id: SKILL,
        max_range: 10,
        ..SkillTemplate::default()
    });
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = GameServer::new(config, db, data);
    aaemu_game::systems::skills::install_hooks(&server);
    aaemu_game::systems::npcs::install_hooks(&server);
    server
}

fn spawn_owner(server: &GameServer) -> NpcRef {
    let npc = Entity::new(0x500, Npc::new(1));
    {
        let mut d = npc.data();
        d.unit.hp = 1000;
        d.unit.max_hp = 1000;
        d.unit.faction_id = OWNER_FACTION;
        d.unit.transform.set_xyz(100.0, 100.0, 10.0);
    }
    let world = server.world.world(0).expect("world");
    world.spawn(&npc, &server.view_ctx());
    npc
}

fn find_doodad(server: &GameServer) -> DoodadRef {
    let world = server.world.world(0).expect("world");
    world
        .all_doodads()
        .into_iter()
        .find(|doodad| doodad.data().template_id == TEMPLATE)
        .expect("the summon must create the doodad")
}

fn skill_run(id: u32) -> Arc<SkillRun> {
    SkillRun::new(
        Arc::new(SkillTemplate {
            id,
            ..SkillTemplate::default()
        }),
        1,
    )
}

#[tokio::test]
async fn summoned_clout_resolves_summoner_from_source_skill_and_owner_obj_id() {
    let server = test_server(true);
    let world = server.world.world(0).expect("world");
    let npc = spawn_owner(&server);
    let owner = WorldObject::from(&npc);
    assert!(interactions::execute_interaction(
        &server,
        wi::SUMMON_DOODAD,
        &owner,
        Some(&owner),
        SKILL,
        TEMPLATE,
        None,
    ));
    let doodad = find_doodad(&server);
    assert_eq!(doodad.data().source_skill_id, SKILL);
    assert_eq!(doodad.data().func_group_id, START_GROUP);

    manager::do_change_phase(
        &server,
        &world,
        &doodad,
        Some(&WorldObject::from(&doodad)),
        CLOUT_GROUP as i32,
    );
    let attached = server.systems.npcs.area_triggers.attached_to(doodad.obj_id);
    assert_eq!(attached.len(), 1);
    assert_eq!(
        attached[0].caster.as_ref().map(WorldObject::obj_id),
        Some(npc.obj_id),
        "the summoning unit is resolved from owner_obj_id"
    );
    assert_eq!(
        attached[0].effects_per_buff.get(&0),
        Some(&vec![EFFECT]),
        "the resolved unit's known faction selects the sided relation payload"
    );
}

#[tokio::test]
async fn doodad_without_source_skill_or_origin_source_keeps_the_doodad_as_caster() {
    // No source skill recorded: even with owner_obj_id and use_origin_source=1, a phase change
    // run with the doodad as caster does not invent an origin unit.
    let server = test_server(true);
    let world = server.world.world(0).expect("world");
    let npc = spawn_owner(&server);
    let owner = WorldObject::from(&npc);
    let doodad = manager::create(&server, &world, 0, TEMPLATE, Some(&owner), true).expect("create");
    doodad.data().transform.set_xyz(100.0, 100.0, 10.0);
    manager::spawn(&server, &world, &doodad);
    manager::init_doodad(&server, &world, &doodad);
    assert_eq!(doodad.data().source_skill_id, 0);
    manager::do_change_phase(
        &server,
        &world,
        &doodad,
        Some(&WorldObject::from(&doodad)),
        CLOUT_GROUP as i32,
    );
    let attached = server.systems.npcs.area_triggers.attached_to(doodad.obj_id);
    assert_eq!(attached.len(), 1);
    assert_eq!(
        attached[0].caster.as_ref().map(WorldObject::obj_id),
        Some(doodad.obj_id)
    );
    assert_eq!(attached[0].effects_per_buff.get(&0), Some(&Vec::new()));

    // Source skill recorded, but the clout does not use the origin source: unchanged.
    let server = test_server(false);
    let world = server.world.world(0).expect("world");
    let npc = spawn_owner(&server);
    let owner = WorldObject::from(&npc);
    assert!(interactions::execute_interaction(
        &server,
        wi::SUMMON_DOODAD,
        &owner,
        Some(&owner),
        SKILL,
        TEMPLATE,
        None,
    ));
    let doodad = find_doodad(&server);
    assert_eq!(doodad.data().source_skill_id, SKILL);
    manager::do_change_phase(
        &server,
        &world,
        &doodad,
        Some(&WorldObject::from(&doodad)),
        CLOUT_GROUP as i32,
    );
    let attached = server.systems.npcs.area_triggers.attached_to(doodad.obj_id);
    assert_eq!(
        attached[0].caster.as_ref().map(WorldObject::obj_id),
        Some(doodad.obj_id)
    );
}

#[tokio::test]
async fn position_summon_and_spawn_doodad_record_source_skill() {
    let server = test_server(true);
    let npc = spawn_owner(&server);
    let owner = WorldObject::from(&npc);
    let template = EffectTemplate::Interaction {
        id: 1,
        world_interaction: wi::SUMMON_DOODAD as i32,
        doodad_id: TEMPLATE,
    };
    let pos = PosUnit {
        instance_id: 0,
        zone_id: ZONE,
        pos: PositionAndRotation {
            x: 104.0,
            y: 100.0,
            z: 10.0,
            ..Default::default()
        },
    };
    let args = EffectArgs {
        caster: Some(owner.clone()),
        caster_caster: SkillCaster::Unit(npc.obj_id),
        target: Target::Pos(pos),
        target_caster: SkillCastTarget::Unit(npc.obj_id),
        cast: CastAction::Skill {
            skill_id: SKILL,
            tl_id: 0,
        },
        source: EffectSource::from_skill(skill_run(SKILL)),
        skill_object: &SkillObject::None,
    };
    effects::apply(
        &server,
        EffectKind::InteractionEffect,
        &template,
        &args,
        None,
    );
    let doodad = find_doodad(&server);
    assert_eq!(doodad.data().source_skill_id, SKILL);

    let spawned = server
        .systems
        .skills
        .ext
        .npcs()
        .spawn_doodad(
            &server,
            &owner,
            TEMPLATE,
            ZONE,
            PositionAndRotation::new(106.0, 100.0, 10.0, 0.0, 0.0, 0.0),
            0,
            SKILL,
        )
        .expect("SpawnDoodad creates the doodad");
    assert_eq!(spawned.data().source_skill_id, SKILL);
}
