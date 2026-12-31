//! 3.5 `KillNpcWithoutCorpseEffect` (`TryQueueEffectDespawn(.., true)`), the
//! `WorldInstance.GetUnitsWithinRadius` sweep, owner-character kill exp and special 109
//! `NpcDespawn` (`TryQueueEffectDespawn(.., false)`).

use std::net::SocketAddr;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::{ExperienceTable, GameData, LevelTemplate};
use aaemu_game::models::character::Character;
use aaemu_game::models::npc::Npc;
use aaemu_game::net::connection::ConnectionHandle;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::npc::data::NpcTemplate;
use aaemu_game::systems::skills::data::effects::{
    EffectKind, EffectTemplate, KillNpcWithoutCorpseEffect,
};
use aaemu_game::systems::skills::effects::{self, special, EffectArgs, EffectSource};
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
use aaemu_game::world::{Entity, Player, PlayerRef, WorldObject};

const ZONE: u32 = 1;
const REMOVED: u32 = 9436;
const OTHER: u32 = 99;
const CASTER: u32 = 1;
const CASTER_VANISH: u32 = 7711;
const EXP_NPC: u32 = 2002;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    for id in [REMOVED, OTHER, CASTER, CASTER_VANISH] {
        data.systems.npcs.npc.templates.insert(
            id,
            NpcTemplate {
                id,
                ..NpcTemplate::default()
            },
        );
    }
    data.systems.npcs.npc.templates.insert(
        EXP_NPC,
        NpcTemplate {
            id: EXP_NPC,
            exp_multiplier: 1.0,
            exp_adder: 250,
            ..NpcTemplate::default()
        },
    );
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = GameServer::new(config, db, data);
    aaemu_game::systems::npcs::install_hooks(&server);
    server
}

fn npc_at(id: u32, template_id: u32, x: f32, y: f32, z: f32) -> WorldObject {
    let obj = WorldObject::from(Entity::new(id, Npc::new(template_id)));
    obj.with_transform(|t| t.set_xyz(x, y, z));
    obj.with_unit(|u| {
        u.unit_mut().hp = 1;
        u.unit_mut().max_hp = 1;
    });
    obj
}

fn kill_effect(
    npc_id: u32,
    radius: f32,
    give_exp: bool,
    vanish: bool,
) -> KillNpcWithoutCorpseEffect {
    KillNpcWithoutCorpseEffect {
        id: 1,
        npc_id,
        radius,
        give_exp,
        vanish,
    }
}

fn apply_kill(
    server: &GameServer,
    effect: &KillNpcWithoutCorpseEffect,
    caster: &WorldObject,
    target: Target,
) {
    let args = EffectArgs {
        caster: Some(caster.clone()),
        caster_caster: SkillCaster::Unit(caster.obj_id()),
        target,
        target_caster: SkillCastTarget::Unit(caster.obj_id()),
        cast: CastAction::Skill {
            skill_id: 1,
            tl_id: 1,
        },
        source: EffectSource::default(),
        skill_object: &SkillObject::None,
    };
    let template = EffectTemplate::KillNpcWithoutCorpse(effect.clone());
    effects::apply(
        server,
        EffectKind::KillNpcWithoutCorpseEffect,
        &template,
        &args,
        None,
    );
}

fn pending_ids(server: &GameServer, world_id: u32) -> Vec<u32> {
    let manager = server
        .systems
        .npcs
        .spawns
        .get(world_id)
        .expect("spawn manager");
    let mut ids: Vec<u32> = manager
        .pending_despawns()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    ids.sort_unstable();
    ids
}

async fn run_despawn_tick(server: &GameServer, world_id: u32) {
    tokio::time::sleep(Duration::from_millis(140)).await;
    let manager = server
        .systems
        .npcs
        .spawns
        .get(world_id)
        .expect("spawn manager");
    manager.check_respawns_tick(server);
}

fn player_with_exp(server: &GameServer, obj_id: u32, x: f32, y: f32) -> PlayerRef {
    let mut c = Character::new(1, 1001, Default::default());
    c.obj_id = obj_id;
    c.unit.name = "Hero".into();
    c.unit.level = 10;
    c.experience = 0;
    c.unit.transform.set_xyz(x, y, 0.0);
    c.unit.transform.zone_id = ZONE;
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let p = Player::new(c, ConnectionHandle::detached(1, peer, 1001));
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("main world");
    world.spawn(&p, &server.view_ctx());
    p
}

fn exp_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.experience = ExperienceTable::from_templates(
        (1..=55u8)
            .map(|level| LevelTemplate {
                level,
                total_exp: i32::from(level) * 1000,
                total_mate_exp: i32::from(level) * 1000,
                skill_points: i32::from(level),
            })
            .collect(),
        55,
    )
    .expect("experience");
    for id in [REMOVED, OTHER, CASTER] {
        data.systems.npcs.npc.templates.insert(
            id,
            NpcTemplate {
                id,
                ..NpcTemplate::default()
            },
        );
    }
    data.systems.npcs.npc.templates.insert(
        EXP_NPC,
        NpcTemplate {
            id: EXP_NPC,
            exp_multiplier: 1.0,
            exp_adder: 250,
            ..NpcTemplate::default()
        },
    );
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = GameServer::new(config, db, data);
    aaemu_game::systems::npcs::install_hooks(&server);
    server
}

#[tokio::test]
async fn kill_without_corpse_queues_matching_target_and_neighbors_not_caster_or_distant() {
    let server = test_server();
    let world = server.world.world(0).expect("world");
    let ctx = server.view_ctx();
    let manager = server.systems.npcs.spawns.get_or_create(&world);
    let caster = npc_at(10, CASTER, 5.0, 5.0, 10.0);
    let target = npc_at(11, REMOVED, 6.0, 5.0, 10.0);
    let neighbor = npc_at(12, REMOVED, 8.0, 5.0, 10.0);
    let distant = npc_at(13, REMOVED, 30.0, 5.0, 10.0);
    let other = npc_at(14, OTHER, 8.0, 5.0, 10.0);
    for obj in [&caster, &target, &neighbor, &distant, &other] {
        world.spawn(obj.clone(), &ctx);
    }

    let effect = kill_effect(REMOVED, 6.0, false, false);
    apply_kill(&server, &effect, &caster, Target::Obj(target.clone()));
    assert_eq!(
        pending_ids(&server, 0),
        vec![target.obj_id(), neighbor.obj_id()],
        "target + in-radius neighbor are queued once; caster, distant and other template are not"
    );
    // A second application sees the effect queue as already owned and adds nothing.
    apply_kill(&server, &effect, &caster, Target::Obj(target.clone()));
    assert_eq!(pending_ids(&server, 0).len(), 2);
    assert!(
        world.npc(target.obj_id()).is_some(),
        "queued, not deleted yet"
    );

    run_despawn_tick(&server, 0).await;
    assert!(pending_ids(&server, 0).is_empty());
    assert!(world.npc(target.obj_id()).is_none());
    assert!(world.npc(neighbor.obj_id()).is_none());
    assert!(world.npc(caster.obj_id()).is_some());
    assert!(world.npc(distant.obj_id()).is_some());
    assert!(world.npc(other.obj_id()).is_some());
    assert!(manager.pending_despawns().is_empty());
}

#[tokio::test]
async fn kill_without_corpse_vanish_requires_the_authored_caster_template_and_zero_id_self() {
    let server = test_server();
    let world = server.world.world(0).expect("world");
    let ctx = server.view_ctx();
    server.systems.npcs.spawns.get_or_create(&world);
    let caster = npc_at(20, CASTER_VANISH, 5.0, 5.0, 10.0);
    let other = npc_at(21, OTHER, 6.0, 5.0, 10.0);
    world.spawn(caster.clone(), &ctx);
    world.spawn(other.clone(), &ctx);

    // A null/target-less effect (position target) falls back to the caster as origin.
    let effect = kill_effect(CASTER_VANISH, 0.0, false, true);
    let pos = Target::Pos(aaemu_game::systems::skills::geometry::PosUnit {
        instance_id: 0,
        zone_id: ZONE,
        pos: aaemu_game::models::transform::PositionAndRotation::new(5.0, 5.0, 10.0, 0.0, 0.0, 0.0),
    });
    apply_kill(&server, &effect, &other, pos.clone());
    assert!(
        pending_ids(&server, 0).is_empty(),
        "other template is not queued"
    );
    apply_kill(&server, &effect, &caster, pos);
    assert_eq!(pending_ids(&server, 0), vec![caster.obj_id()]);

    // NpcId == 0 only matches the caster itself and only with Vanish set.
    let other2 = npc_at(22, OTHER, 7.0, 5.0, 10.0);
    world.spawn(other2.clone(), &ctx);
    let zero_no_vanish = kill_effect(0, 0.0, false, false);
    apply_kill(
        &server,
        &zero_no_vanish,
        &other2,
        Target::Obj(other2.clone()),
    );
    assert!(pending_ids(&server, 0)
        .iter()
        .all(|id| *id != other2.obj_id()));
    let zero_vanish = kill_effect(0, 0.0, false, true);
    let pos2 = Target::Pos(aaemu_game::systems::skills::geometry::PosUnit {
        instance_id: 0,
        zone_id: ZONE,
        pos: aaemu_game::models::transform::PositionAndRotation::new(7.0, 5.0, 10.0, 0.0, 0.0, 0.0),
    });
    apply_kill(&server, &zero_vanish, &other2, pos2);
    assert_eq!(
        pending_ids(&server, 0),
        vec![caster.obj_id(), other2.obj_id()]
    );
}

#[tokio::test]
async fn kill_without_corpse_radius_strict_boundary_dead_and_other_template_filters() {
    let server = test_server();
    let world = server.world.world(0).expect("world");
    let ctx = server.view_ctx();
    server.systems.npcs.spawns.get_or_create(&world);
    let caster = npc_at(30, CASTER, 400.5, 400.0, 10.0);
    let target = npc_at(31, REMOVED, 400.0, 400.0, 10.0);
    let inside = npc_at(32, REMOVED, 405.9, 400.0, 10.0);
    let edge = npc_at(33, REMOVED, 406.0, 400.0, 10.0);
    let dead = npc_at(34, REMOVED, 402.0, 400.0, 10.0);
    let other = npc_at(35, OTHER, 403.0, 400.0, 10.0);
    dead.with_unit(|u| {
        u.unit_mut().hp = 0;
        u.unit_mut().max_hp = 1;
    });
    for obj in [&caster, &target, &inside, &edge, &dead, &other] {
        world.spawn(obj.clone(), &ctx);
    }

    let effect = kill_effect(REMOVED, 6.0, false, false);
    apply_kill(&server, &effect, &caster, Target::Obj(target.clone()));
    assert_eq!(
        pending_ids(&server, 0),
        vec![target.obj_id(), inside.obj_id()],
        "radius is strict < 6 m; dead target and other template are ignored"
    );

    run_despawn_tick(&server, 0).await;
    assert!(world.npc(target.obj_id()).is_none());
    assert!(world.npc(inside.obj_id()).is_none());
    for obj in [&caster, &edge, &dead, &other] {
        assert!(
            world.npc(obj.obj_id()).is_some(),
            "{} must remain",
            obj.obj_id()
        );
    }
}

#[tokio::test]
async fn kill_without_corpse_give_exp_uses_caster_owner_then_aggro_then_target_owner() {
    // 1. Caster is a player: primary GetOwnerCharacter() -> the player.
    let server = exp_server();
    let world = server.world.world(0).expect("world");
    let ctx = server.view_ctx();
    server.systems.npcs.spawns.get_or_create(&world);
    let p = player_with_exp(&server, 100, 100.0, 100.0);
    let victim = npc_at(40, EXP_NPC, 101.0, 100.0, 10.0);
    let caster_npc = npc_at(41, CASTER, 100.0, 100.0, 10.0);
    world.spawn(victim.clone(), &ctx);
    world.spawn(caster_npc.clone(), &ctx);
    let effect = kill_effect(EXP_NPC, 0.0, true, false);
    apply_kill(
        &server,
        &effect,
        &WorldObject::from(&p),
        Target::Obj(victim.clone()),
    );
    assert_eq!(p.data().experience, 250);

    // 2. Caster is a plain NPC (no owner character): the victim's current aggro target
    //    supplies the owner character.
    let p = player_with_exp(&server, 101, 200.0, 200.0);
    let victim = npc_at(42, EXP_NPC, 201.0, 200.0, 10.0);
    victim
        .as_npc()
        .expect("victim npc")
        .data()
        .current_aggro_target = p.obj_id;
    world.spawn(victim.clone(), &ctx);
    let effect = kill_effect(EXP_NPC, 5.0, true, false);
    apply_kill(
        &server,
        &effect,
        &caster_npc,
        Target::Obj(WorldObject::from(&p)),
    );
    assert_eq!(p.data().experience, 250, "aggro target owner gets kill exp");

    // 3. Neither caster nor aggro target has an owner character: the effect target does.
    let p = player_with_exp(&server, 102, 300.0, 300.0);
    let victim = npc_at(43, EXP_NPC, 301.0, 300.0, 10.0);
    world.spawn(victim.clone(), &ctx);
    let effect = kill_effect(EXP_NPC, 5.0, true, false);
    apply_kill(
        &server,
        &effect,
        &caster_npc,
        Target::Obj(WorldObject::from(&p)),
    );
    assert_eq!(
        p.data().experience,
        250,
        "effect target owner gets kill exp"
    );
}

#[tokio::test]
async fn npc_despawn_special_queues_only_the_caster_once() {
    let server = test_server();
    let world = server.world.world(0).expect("world");
    let ctx = server.view_ctx();
    server.systems.npcs.spawns.get_or_create(&world);
    let caster = npc_at(50, CASTER, 100.0, 100.0, 10.0);
    let target = npc_at(51, OTHER, 101.0, 100.0, 10.0);
    world.spawn(caster.clone(), &ctx);
    world.spawn(target.clone(), &ctx);

    let args = EffectArgs {
        caster: Some(caster.clone()),
        caster_caster: SkillCaster::Unit(caster.obj_id()),
        target: Target::Obj(target.clone()),
        target_caster: SkillCastTarget::Unit(target.obj_id()),
        cast: CastAction::Skill {
            skill_id: 1,
            tl_id: 1,
        },
        source: EffectSource::default(),
        skill_object: &SkillObject::None,
    };
    special::execute(&server, 109, &args, [0; 4]);
    special::execute(&server, 109, &args, [0; 4]);
    assert_eq!(pending_ids(&server, 0), vec![caster.obj_id()]);
    let unrelated = npc_at(52, OTHER, 200.0, 200.0, 10.0);
    world.spawn(unrelated.clone(), &ctx);
    let p = player_with_exp(&server, 200, 200.0, 200.0);
    let non_npc_args = EffectArgs {
        caster: Some(WorldObject::from(&p)),
        caster_caster: SkillCaster::Unit(p.obj_id),
        target: Target::Obj(unrelated.clone()),
        target_caster: SkillCastTarget::Unit(unrelated.obj_id()),
        cast: CastAction::Skill {
            skill_id: 1,
            tl_id: 1,
        },
        source: EffectSource::default(),
        skill_object: &SkillObject::None,
    };
    special::execute(&server, 109, &non_npc_args, [0; 4]);

    run_despawn_tick(&server, 0).await;
    assert!(world.npc(caster.obj_id()).is_none());
    assert!(
        world.npc(target.obj_id()).is_some(),
        "NpcDespawn ignores the effect target"
    );
    assert!(world.npc(unrelated.obj_id()).is_some());
}
