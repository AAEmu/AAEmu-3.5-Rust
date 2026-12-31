//! 3.5 buff-tag source checks (`SkillEffect.Check*TagSrc` and `TickEffect.Check*TagSrc`):
//! `SkillTargetingUtil.HasBuffTag(holder, tagId, caster, fromCaster)` filters the matching
//! buff to the one applied by `caster` when the flag is set, and accepts any source otherwise.
//! 3.5 `buff_tick_effects` also carries `check_target_tag_src` / `check_no_target_tag_src`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::character::{Character, Inventory};
use aaemu_game::models::npc::Npc;
use aaemu_game::net::connection::{ConnCommand, GameConnection};
use aaemu_game::net::outbox::{outbox, OutboxReceiver};
use aaemu_game::server::GameServer;
use aaemu_game::systems::skills::buffs;
use aaemu_game::systems::skills::data::effects::{BuffEffect, EffectKind, EffectTemplate};
use aaemu_game::systems::skills::data::{BuffTemplate, SkillEffect, SkillTemplate, TickEffect};
use aaemu_game::systems::skills::skill::use_skill;
use aaemu_game::systems::skills::state::{SkillRef, SkillRun};
use aaemu_game::systems::skills::types::{
    skill_result, ApplicationMethod, SkillCastTarget, SkillCaster, SkillObject,
};
use aaemu_game::world::{Entity, NpcRef, Player, PlayerRef, WorldObject};

const ZONE: u32 = 1;
const PLAYER_OBJ: u32 = 0x100;
const OTHER_CASTER_OBJ: u32 = 0x180;
const TAG: u32 = 9001;
const TAGGED: u32 = 7001;
const MARKER: u32 = 7003;
const MARKER_EFFECT: u32 = 7010;
const MARKER_TYPE: u32 = 5010;

const SKILL_TARGET_REQ_SRC: u32 = 21_001;
const SKILL_TARGET_REQ_ANY: u32 = 21_002;
const SKILL_TARGET_NO_SRC: u32 = 21_003;
const SKILL_TARGET_NO_ANY: u32 = 21_004;
const SKILL_SOURCE_REQ_SRC: u32 = 21_005;
const SKILL_SOURCE_REQ_ANY: u32 = 21_006;
const SKILL_SOURCE_NO_SRC: u32 = 21_007;
const SKILL_SOURCE_NO_ANY: u32 = 21_008;

const TICK_REQ_SRC: u32 = 71_001;
const TICK_REQ_ANY: u32 = 71_002;
const TICK_NO_SRC: u32 = 71_003;
const TICK_NO_ANY: u32 = 71_004;

struct Client {
    conn: GameConnection,
    _out: OutboxReceiver,
    _cmd: mpsc::UnboundedReceiver<ConnCommand>,
}

fn new_client(server: &GameServer) -> Client {
    let (out_tx, out) = outbox();
    let (cmd_tx, cmd) = mpsc::unbounded_channel();
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let (mut conn, handle) = GameConnection::new(1, peer, out_tx, cmd_tx);
    conn.set_account_id(1001);
    server.connections.add(handle);
    Client {
        conn,
        _out: out,
        _cmd: cmd,
    }
}

fn server_with(data: GameData) -> Arc<GameServer> {
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = Arc::new(GameServer::new(config, db, data));
    aaemu_game::systems::skills::bind(&server);
    aaemu_game::systems::npcs::install_hooks(&server);
    server
}

fn skill_effect(method: ApplicationMethod) -> SkillEffect {
    SkillEffect {
        effect_id: 1,
        template: Some((EffectKind::BuffEffect, MARKER_EFFECT)),
        start_level: 0,
        end_level: 255,
        chance: 100,
        application_method: method as u32,
        ..SkillEffect::default()
    }
}

fn skill(id: u32, effect: SkillEffect) -> SkillTemplate {
    SkillTemplate {
        id,
        target_type: 0,
        effects: vec![effect],
        ..SkillTemplate::default()
    }
}

fn tick_buff(id: u32, tag: u32, no_tag: u32, check_tag: bool, check_no_tag: bool) -> BuffTemplate {
    BuffTemplate {
        id,
        duration: 120_000,
        tick: 60_000.0,
        tick_effects: vec![TickEffect {
            effect_id: MARKER_TYPE,
            target_buff_tag_id: tag,
            target_no_buff_tag_id: no_tag,
            check_target_tag_src: check_tag,
            check_no_target_tag_src: check_no_tag,
        }],
        ..BuffTemplate::default()
    }
}

fn base_data() -> GameData {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    let skills = &mut data.systems.skills;
    skills.tagged_buffs.insert(TAG, vec![TAGGED]);
    skills.add_buff(BuffTemplate {
        id: TAGGED,
        duration: 60_000,
        ..BuffTemplate::default()
    });
    skills.add_buff(BuffTemplate {
        id: MARKER,
        duration: 60_000,
        ..BuffTemplate::default()
    });
    skills.add_effect(
        EffectKind::BuffEffect,
        EffectTemplate::Buff(BuffEffect {
            id: MARKER_EFFECT,
            buff_id: Some(MARKER),
            chance: 100,
            stack: 1,
            ab_level: 0,
        }),
        MARKER_TYPE,
    );
    skills.add_buff(tick_buff(TICK_REQ_SRC, TAG, 0, true, false));
    skills.add_buff(tick_buff(TICK_REQ_ANY, TAG, 0, false, false));
    skills.add_buff(tick_buff(TICK_NO_SRC, 0, TAG, false, true));
    skills.add_buff(tick_buff(TICK_NO_ANY, 0, TAG, false, false));

    let mut target_req_src = skill_effect(ApplicationMethod::Target);
    target_req_src.target_buff_tag_id = TAG;
    target_req_src.check_target_tag_src = true;
    skills.add_skill(skill(SKILL_TARGET_REQ_SRC, target_req_src));

    let mut target_req_any = skill_effect(ApplicationMethod::Target);
    target_req_any.target_buff_tag_id = TAG;
    skills.add_skill(skill(SKILL_TARGET_REQ_ANY, target_req_any));

    let mut target_no_src = skill_effect(ApplicationMethod::Target);
    target_no_src.target_no_buff_tag_id = TAG;
    target_no_src.check_no_target_tag_src = true;
    skills.add_skill(skill(SKILL_TARGET_NO_SRC, target_no_src));

    let mut target_no_any = skill_effect(ApplicationMethod::Target);
    target_no_any.target_no_buff_tag_id = TAG;
    skills.add_skill(skill(SKILL_TARGET_NO_ANY, target_no_any));

    let mut source_req_src = skill_effect(ApplicationMethod::Source);
    source_req_src.source_buff_tag_id = TAG;
    source_req_src.check_source_tag_src = true;
    skills.add_skill(skill(SKILL_SOURCE_REQ_SRC, source_req_src));

    let mut source_req_any = skill_effect(ApplicationMethod::Source);
    source_req_any.source_buff_tag_id = TAG;
    skills.add_skill(skill(SKILL_SOURCE_REQ_ANY, source_req_any));

    let mut source_no_src = skill_effect(ApplicationMethod::Source);
    source_no_src.source_no_buff_tag_id = TAG;
    source_no_src.check_no_source_tag_src = true;
    skills.add_skill(skill(SKILL_SOURCE_NO_SRC, source_no_src));

    let mut source_no_any = skill_effect(ApplicationMethod::Source);
    source_no_any.source_no_buff_tag_id = TAG;
    skills.add_skill(skill(SKILL_SOURCE_NO_ANY, source_no_any));
    data
}

fn spawn_player(server: &GameServer, client: &mut Client) -> PlayerRef {
    let mut c = Character::new(1, 1001, Default::default());
    c.obj_id = PLAYER_OBJ;
    c.unit.name = "Caster".into();
    c.unit.level = 10;
    c.unit.hp = 1000;
    c.unit.max_hp = 1000;
    c.unit.mp = 1000;
    c.unit.max_mp = 1000;
    c.unit.transform.set_xyz(100.0, 100.0, 100.0);
    c.unit.transform.zone_id = ZONE;
    c.inventory = Inventory::standalone(1, 50, 50);
    let p = Player::new(c, client.conn.handle());
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("world");
    world.spawn(&p, &server.view_ctx());
    client.conn.active_char = Some(p.clone());
    p
}

fn spawn_npc(server: &GameServer, obj_id: u32, x: f32) -> NpcRef {
    let npc = Entity::new(obj_id, Npc::new(1));
    {
        let mut d = npc.data();
        d.unit.hp = 1000;
        d.unit.max_hp = 1000;
        d.unit.mp = 1000;
        d.unit.max_mp = 1000;
        d.unit.transform.set_xyz(x, 100.0, 100.0);
        d.unit.transform.zone_id = ZONE;
    }
    let world = server.world.world(0).expect("world");
    world.spawn(&npc, &server.view_ctx());
    npc
}

fn cast_self(server: &GameServer, player: &PlayerRef, skill_id: u32) -> u8 {
    let template = server
        .game_data
        .systems
        .skills
        .skill(skill_id)
        .expect("skill template")
        .clone();
    let skill: SkillRef = SkillRun::new(template, 1);
    let me = WorldObject::from(player);
    let mut target = SkillCastTarget::Unit(player.obj_id);
    use_skill(
        server,
        &skill,
        &me,
        SkillCaster::Unit(player.obj_id),
        &mut target,
        Some(SkillObject::None),
        true,
    )
    .0
}

fn has_buff(owner: &WorldObject, buff_id: u32) -> bool {
    owner.with_base_unit(|b| b.buffs().check_buff(buff_id))
}

fn apply_buff(
    server: &GameServer,
    buff_id: u32,
    caster: &WorldObject,
    target: &WorldObject,
) -> u32 {
    let template = server
        .game_data
        .systems
        .skills
        .buff(buff_id)
        .expect("buff template")
        .clone();
    buffs::apply_template(
        server,
        &template,
        Some(caster),
        &SkillCaster::Unit(caster.obj_id()),
        target,
        None,
    );
    target
        .with_base_unit(|b| {
            b.buffs()
                .effects
                .iter()
                .find(|e| e.template.id == buff_id && !e.is_ended())
                .map(|e| e.index)
        })
        .expect("buff applied")
}

fn clear_buff(server: &GameServer, owner: &WorldObject, buff_id: u32) {
    buffs::remove_buff(server, owner, buff_id);
}

#[tokio::test]
async fn skill_effect_tag_checks_respect_source_flags() {
    let server = server_with(base_data());
    let mut client = new_client(&server);
    let player = spawn_player(&server, &mut client);
    let other_npc = spawn_npc(&server, OTHER_CASTER_OBJ, 101.0);
    let me = WorldObject::from(&player);
    let other = WorldObject::from(&other_npc);

    // Tagged buff on the caster applied by another unit.
    apply_buff(&server, TAGGED, &other, &me);
    assert!(!buffs::has_buff_tag(&server, &me, TAG, Some(&me), true));
    assert!(buffs::has_buff_tag(&server, &me, TAG, Some(&me), false));
    assert!(buffs::has_buff_tag(&server, &me, TAG, Some(&other), true));
    assert!(!buffs::has_buff_tag(&server, &me, TAG, None, true));
    assert!(!buffs::has_buff_tag(&server, &me, 9999, Some(&other), true));

    // `TargetBuffTagId` with `CheckTargetTagSrc=true` only accepts a buff from the caster.
    assert_eq!(
        cast_self(&server, &player, SKILL_TARGET_REQ_SRC),
        skill_result::SUCCESS
    );
    assert!(!has_buff(&me, MARKER));
    // The same condition without the source flag accepts any source.
    assert_eq!(
        cast_self(&server, &player, SKILL_TARGET_REQ_ANY),
        skill_result::SUCCESS
    );
    assert!(has_buff(&me, MARKER));
    clear_buff(&server, &me, MARKER);

    // `TargetNoBuffTagId` with `CheckNoTargetTagSrc=true` ignores debuffs from other casters.
    assert_eq!(
        cast_self(&server, &player, SKILL_TARGET_NO_SRC),
        skill_result::SUCCESS
    );
    assert!(has_buff(&me, MARKER));
    clear_buff(&server, &me, MARKER);
    assert_eq!(
        cast_self(&server, &player, SKILL_TARGET_NO_ANY),
        skill_result::SUCCESS
    );
    assert!(!has_buff(&me, MARKER));

    // `SourceBuffTagId` with `CheckSourceTagSrc=true` requires the caster's own tagged buff.
    assert_eq!(
        cast_self(&server, &player, SKILL_SOURCE_REQ_SRC),
        skill_result::SUCCESS
    );
    assert!(!has_buff(&me, MARKER));
    assert_eq!(
        cast_self(&server, &player, SKILL_SOURCE_REQ_ANY),
        skill_result::SUCCESS
    );
    assert!(has_buff(&me, MARKER));
    clear_buff(&server, &me, MARKER);
    assert_eq!(
        cast_self(&server, &player, SKILL_SOURCE_NO_SRC),
        skill_result::SUCCESS
    );
    assert!(has_buff(&me, MARKER));
    clear_buff(&server, &me, MARKER);
    assert_eq!(
        cast_self(&server, &player, SKILL_SOURCE_NO_ANY),
        skill_result::SUCCESS
    );
    assert!(!has_buff(&me, MARKER));

    // Re-apply the tagged buff from the caster itself: the source-restricted checks flip.
    clear_buff(&server, &me, TAGGED);
    apply_buff(&server, TAGGED, &me, &me);
    assert!(buffs::has_buff_tag(&server, &me, TAG, Some(&me), true));
    assert_eq!(
        cast_self(&server, &player, SKILL_TARGET_REQ_SRC),
        skill_result::SUCCESS
    );
    assert!(has_buff(&me, MARKER));
    clear_buff(&server, &me, MARKER);
    assert_eq!(
        cast_self(&server, &player, SKILL_TARGET_NO_SRC),
        skill_result::SUCCESS
    );
    assert!(!has_buff(&me, MARKER));
    assert_eq!(
        cast_self(&server, &player, SKILL_SOURCE_REQ_SRC),
        skill_result::SUCCESS
    );
    assert!(has_buff(&me, MARKER));
    clear_buff(&server, &me, MARKER);
    assert_eq!(
        cast_self(&server, &player, SKILL_SOURCE_NO_SRC),
        skill_result::SUCCESS
    );
    assert!(!has_buff(&me, MARKER));
}

#[tokio::test]
async fn tick_effect_tag_checks_respect_source_flags() {
    let server = server_with(base_data());
    let mut client = new_client(&server);
    let player = spawn_player(&server, &mut client);
    let other_npc = spawn_npc(&server, OTHER_CASTER_OBJ, 101.0);
    let caster_a = WorldObject::from(&player);
    let caster_b = WorldObject::from(&other_npc);

    let cases = [
        (
            0x200,
            TICK_REQ_SRC,
            &caster_a,
            true,
            "required tag from ticking caster",
        ),
        (
            0x201,
            TICK_REQ_SRC,
            &caster_b,
            false,
            "required tag from another caster",
        ),
        (
            0x202,
            TICK_REQ_ANY,
            &caster_b,
            true,
            "required tag without source flag",
        ),
        (
            0x203,
            TICK_NO_SRC,
            &caster_a,
            false,
            "forbidden tag from ticking caster",
        ),
        (
            0x204,
            TICK_NO_SRC,
            &caster_b,
            true,
            "forbidden tag from another caster",
        ),
        (
            0x205,
            TICK_NO_ANY,
            &caster_b,
            false,
            "forbidden tag without source flag",
        ),
    ];
    for (obj_id, tick_id, tag_source, expect_marker, label) in cases {
        let target_npc = spawn_npc(&server, obj_id, 102.0);
        let target = WorldObject::from(&target_npc);
        apply_buff(&server, TAGGED, tag_source, &target);
        let index = apply_buff(&server, tick_id, &caster_a, &target);
        buffs::schedule_effect(&server, &target, index, false);
        assert_eq!(
            has_buff(&target, MARKER),
            expect_marker,
            "{label}: tick {tick_id} with tag source {}",
            tag_source.obj_id()
        );
    }
}
