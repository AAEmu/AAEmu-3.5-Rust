//! 3.5 BigMonster combat: the post-skill delay only paces the next cast. After the cast and
//! animation end, a BigMonster resumes chasing while `skillDelay` is still running even with
//! `strafeDuringDelay = false` (Stonebrother Colossus 11363 uses 3-5 s delays with strafe
//! false). Other combat behaviors keep standing until their delay ends.

use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::npc::Npc;
use aaemu_game::server::GameServer;
use aaemu_game::systems::ai::combat;
use aaemu_game::systems::ai::framework::{AiKind, BehaviorKind};
use aaemu_game::systems::ai::manager;
use aaemu_game::systems::npcs::npc::data::NpcTemplate;
use aaemu_game::systems::skills::controllers::Vec3;
use aaemu_game::systems::skills::data::SkillTemplate;
use aaemu_game::systems::skills::state::AggroKind;
use aaemu_game::world::{now_ms, Entity, NpcRef, WorldObject};

const ZONE: u32 = 1;
const TEMPLATE: u32 = 7000;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.systems.npcs.npc.templates.insert(
        TEMPLATE,
        NpcTemplate {
            id: TEMPLATE,
            base_skill_id: 2,
            base_skill_delay: 5.0,
            base_skill_strafe: false,
            attack_start_range_scale: 1.0,
            return_distance: 100.0,
            ..NpcTemplate::default()
        },
    );
    data.systems.skills.add_skill(SkillTemplate {
        id: 2,
        max_range: 4,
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

fn travel(behavior: BehaviorKind, ai_kind: AiKind, delay_ms: i64) -> f32 {
    let server = test_server();
    let world = server.world.world(0).expect("world");
    let ctx = server.view_ctx();

    let npc = Entity::new(0x300, Npc::new(TEMPLATE));
    {
        let mut d = npc.data();
        d.unit.hp = 10_000;
        d.unit.max_hp = 10_000;
        d.unit
            .transform
            .set_position(100.0, 100.0, 100.0, 0.0, 0.0, 0.0);
    }
    let npc: NpcRef = npc;
    world.spawn(&npc, &ctx);
    let target_entity = Entity::new(0x301, Npc::new(TEMPLATE));
    {
        let mut d = target_entity.data();
        d.unit.hp = 10_000;
        d.unit.max_hp = 10_000;
        d.unit
            .transform
            .set_position(115.0, 100.0, 100.0, 0.0, 0.0, 0.0);
    }
    let target = WorldObject::from(&target_entity);
    world.spawn(&target, &ctx);

    server.systems.ai.ais.add_ai(&npc, ai_kind);
    combat::add_unit_aggro(
        &server,
        &WorldObject::from(&npc),
        AggroKind::Damage,
        &target,
        1,
    );

    for tick in 0..5 {
        manager::run_now(&server, npc.obj_id, |c| {
            if tick == 0 {
                c.set_current(Some(behavior));
                c.ai.idle_position = Vec3::new(100.0, 100.0, 100.0);
                c.ai.home_position = c.ai.idle_position;
                let s = c.st(behavior);
                s.enter = true;
                s.delay_end = now_ms() + delay_ms;
                s.strafe_during_delay = false;
                s.max_weapon_range = 4.0;
                s.min_weapon_range = 0.0;
                s.next_time_to_delay = 5.0;
            }
            c.tick(100, true);
        })
        .expect("AI");
    }
    let moved = npc.data().unit.transform.x - 100.0;
    moved
}

#[tokio::test]
async fn big_monster_resumes_chasing_while_skill_delay_runs() {
    let moved = travel(
        BehaviorKind::BigMonsterAttack,
        AiKind::BigMonsterHoldPosition,
        5_000,
    );
    assert!(
        moved > 0.2,
        "BigMonster must chase after the cast while skillDelay runs, moved {moved} m"
    );
}

#[tokio::test]
async fn ordinary_attack_keeps_standing_until_skill_delay_ends() {
    let moved = travel(BehaviorKind::Attack, AiKind::HoldPosition, 5_000);
    assert!(
        moved.abs() < 0.001,
        "other behaviors keep standing during the delay, moved {moved} m"
    );
}
