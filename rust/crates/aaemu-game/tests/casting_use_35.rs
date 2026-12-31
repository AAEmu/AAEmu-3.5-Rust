//! 3.5 `CastingUse` (`CSFireCastingSkillPacket` 0x119):
//! * a timed direct cast with `skills.casting_useable` can be fired early when the released
//!   percent is inside an effect's `[start_casting_use_chance, end_casting_use_chance]` band,
//!   and only the effects inside that band are applied;
//! * a plot cast wait reached through `plot_next_events.casting_useable` can be released early,
//!   carrying the released percent into `PlotCondition` kind 18 (`CastingUseable`) and its
//!   children.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use aaemu_commons::PacketStream;
use tokio::sync::mpsc;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_data::{FactionRelation, SystemFaction};
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::character::{Character, Inventory};
use aaemu_game::models::npc::Npc;
use aaemu_game::net::connection::{ConnCommand, GameConnection};
use aaemu_game::net::outbox::{outbox, OutboxReceiver};
use aaemu_game::net::registry::ClientPacket;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::npc::data::NpcTemplate;
use aaemu_game::systems::skills::data::effects::{DamageEffect, EffectKind, EffectTemplate};
use aaemu_game::systems::skills::data::plots::{
    Plot, PlotCondition, PlotEventCondition, PlotEventEffect, PlotEventTemplate, PlotNextEvent,
    PlotNode, PlotTree,
};
use aaemu_game::systems::skills::data::{SkillEffect, SkillTemplate};
use aaemu_game::systems::skills::handlers::CSFireCastingSkillPacket;
use aaemu_game::systems::skills::skill::{stop, use_skill};
use aaemu_game::systems::skills::state::{SkillRef, SkillRun, SkillTaskKind};
use aaemu_game::systems::skills::types::{
    skill_result, RelationState, SkillCastTarget, SkillCaster, SkillObject, SkillTargetSelection,
};
use aaemu_game::world::{Entity, NpcRef, Player, PlayerRef, WorldObject};

const ZONE: u32 = 1;
const PLAYER_OBJ: u32 = 0x100;
const NPC_OBJ: u32 = 0x200;
const NPC_TEMPLATE: u32 = 1000;
const PLAYER_FACTION: u32 = 101;
const NPC_FACTION: u32 = 109;

const DIRECT_SKILL: u32 = 20_001;
const NO_FLAG_SKILL: u32 = 20_002;
const BAND_SKILL: u32 = 20_003;
const PLOT_SKILL: u32 = 20_004;
const PLOT_ID: u32 = 9001;

const EFFECT_A: u32 = 1;
const EFFECT_B: u32 = 2;

struct Client {
    conn: GameConnection,
    out: OutboxReceiver,
    _cmd: mpsc::UnboundedReceiver<ConnCommand>,
}

fn new_client(server: &GameServer, id: u32, account: u32) -> Client {
    let (out_tx, out) = outbox();
    let (cmd_tx, cmd) = mpsc::unbounded_channel();
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let (mut conn, handle) = GameConnection::new(id, peer, out_tx, cmd_tx);
    conn.set_account_id(account);
    server.connections.add(handle);
    Client {
        conn,
        out,
        _cmd: cmd,
    }
}

impl Client {
    fn drain(&mut self) -> Vec<(u16, Vec<u8>)> {
        let mut v = Vec::new();
        while let Ok(f) = self.out.try_recv() {
            if f[1] == 1 {
                v.push((u16::from_le_bytes([f[4], f[5]]), f[6..].to_vec()));
            } else {
                v.push((u16::from_le_bytes([f[2], f[3]]), f[4..].to_vec()));
            }
        }
        v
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

fn base_data() -> GameData {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    for id in [PLAYER_FACTION, NPC_FACTION] {
        data.factions.add(SystemFaction {
            id,
            ..SystemFaction::default()
        });
    }
    data.factions.relations.push(FactionRelation {
        id: PLAYER_FACTION,
        id2: NPC_FACTION,
        state: RelationState::Hostile as u8,
        exp_time: 0,
    });
    data.systems.npcs.npc.templates.insert(
        NPC_TEMPLATE,
        NpcTemplate {
            id: NPC_TEMPLATE,
            name: "Dummy".into(),
            level: 10,
            ..NpcTemplate::default()
        },
    );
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
    c.unit.faction_id = PLAYER_FACTION;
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

fn spawn_npc(server: &GameServer) -> NpcRef {
    let npc = Entity::new(NPC_OBJ, Npc::new(NPC_TEMPLATE));
    {
        let mut d = npc.data();
        d.unit.template_id = NPC_TEMPLATE;
        d.unit.name = "Dummy".into();
        d.unit.level = 10;
        d.unit.hp = 1000;
        d.unit.max_hp = 1000;
        d.unit.mp = 1000;
        d.unit.max_mp = 1000;
        d.unit.faction_id = NPC_FACTION;
        d.unit.transform.set_xyz(105.0, 100.0, 100.0);
        d.unit.transform.zone_id = ZONE;
    }
    let world = server.world.world(0).expect("world");
    world.spawn(&npc, &server.view_ctx());
    npc
}

fn damage_effect(id: u32, amount: i32) -> DamageEffect {
    DamageEffect {
        id,
        damage_type: 1,
        fixed_min: amount,
        fixed_max: amount,
        multiplier: 1.0,
        use_mainhand_weapon: false,
        use_offhand_weapon: false,
        use_ranged_weapon: false,
        critical_bonus: 0,
        target_buff_tag_id: 0,
        target_buff_bonus: 0,
        use_fixed_damage: true,
        use_level_damage: false,
        level_md: 0.0,
        level_va_start: 0,
        level_va_end: 0,
        target_buff_bonus_mul: 1.0,
        use_charged_buff: false,
        charged_buff_id: 0,
        charged_mul: 0.0,
        aggro_multiplier: 1.0,
        health_steal_ratio: 0,
        mana_steal_ratio: 0,
        dps_multiplier: 0.0,
        weapon_slot_id: -1,
        check_crime: false,
        hit_anim_timing_id: 0,
        use_target_charged_buff: false,
        target_charged_buff_id: 0,
        target_charged_mul: 0.0,
        dps_inc_multiplier: 0.0,
        engage_combat: true,
        synergy: false,
        actability_group_id: 0,
        actability_step: 0,
        actability_mul: 0.0,
        actability_add: 0.0,
        charged_level_mul: 0.0,
        adjust_damage_by_height: false,
        use_percent_damage: false,
        percent_min: 0,
        percent_max: 0,
        use_current_health: false,
        target_health_min: 0,
        target_health_max: 0,
        target_health_mul: 0.0,
        target_health_add: 0,
        fire_proc: false,
        bonuses: Vec::new(),
    }
}

fn damage_effect_row(effect_id: u32, actual_id: u32, start: i32, end: i32) -> SkillEffect {
    SkillEffect {
        effect_id,
        template: Some((EffectKind::DamageEffect, actual_id)),
        weight: 0,
        start_level: 0,
        end_level: 255,
        friendly: false,
        non_friendly: false,
        chance: 100,
        application_method: 1,
        start_casting_use_chance: start,
        end_casting_use_chance: end,
        ..SkillEffect::default()
    }
}

fn base_skill(id: u32) -> SkillTemplate {
    SkillTemplate {
        id,
        target_type: 4, // Hostile
        max_range: 30,
        level_rule_no_consideration: true,
        damage_type_id: 1,
        default_gcd: false,
        ..SkillTemplate::default()
    }
}

fn next_event(
    id: u32,
    event_id: u32,
    casting: bool,
    casting_useable: bool,
    delay: i32,
) -> PlotNextEvent {
    PlotNextEvent {
        id,
        event_id,
        position: 1,
        per_target: false,
        casting,
        casting_useable,
        delay,
        speed: 0,
        channeling: false,
        casting_inc: 0,
        add_anim_cs_time: false,
        casting_delayable: false,
        casting_cancelable: false,
        cancel_on_big_hit: false,
        use_exe_time: false,
        fail: false,
    }
}

fn casting_use_condition(kind_param1: i32, kind_param2: i32) -> PlotCondition {
    PlotCondition {
        id: 1,
        not_condition: false,
        or_unit_reqs: false,
        kind: 18, // CastingUseable
        param1: kind_param1,
        param2: kind_param2,
        param3: 0,
    }
}

fn plot_data(casting_useable: bool) -> GameData {
    let mut data = base_data();
    data.systems.skills.add_effect(
        EffectKind::DamageEffect,
        EffectTemplate::Damage(Box::new(damage_effect(EFFECT_A, 350))),
        EFFECT_A,
    );
    data.systems.skills.add_effect(
        EffectKind::DamageEffect,
        EffectTemplate::Damage(Box::new(damage_effect(EFFECT_B, 100))),
        EFFECT_B,
    );
    let mut skill = base_skill(PLOT_SKILL);
    skill.plot_id = Some(PLOT_ID);
    skill.plot_only = true;
    skill.casting_useable = casting_useable;
    skill.target_selection = SkillTargetSelection::Target as i32;
    data.systems.skills.add_skill(skill);

    let event3_cond = casting_use_condition(5, 90);
    let event4_cond = casting_use_condition(90, 100);
    let root = PlotEventTemplate {
        id: 1,
        plot_id: PLOT_ID,
        position: 1,
        source_update_method_id: 1,
        target_update_method_id: 2,
        tickets: 1,
        next_events: vec![next_event(10, 2, false, false, 0)],
        ..PlotEventTemplate::default()
    };
    let event2 = PlotEventTemplate {
        id: 2,
        plot_id: PLOT_ID,
        position: 2,
        source_update_method_id: 1,
        target_update_method_id: 2,
        tickets: 1,
        next_events: vec![next_event(11, 3, true, casting_useable, 4000)],
        ..PlotEventTemplate::default()
    };
    let event3 = PlotEventTemplate {
        id: 3,
        plot_id: PLOT_ID,
        position: 3,
        source_update_method_id: 1,
        target_update_method_id: 2,
        tickets: 1,
        conditions: vec![PlotEventCondition {
            condition: event3_cond,
            position: 1,
            source_id: 1,
            target_id: 4,
        }],
        effects: vec![PlotEventEffect {
            position: 1,
            source_id: 1,
            target_id: 4,
            actual_id: EFFECT_A,
            actual_type: "DamageEffect".into(),
        }],
        next_events: vec![next_event(12, 4, false, false, 0)],
        ..PlotEventTemplate::default()
    };
    let event4 = PlotEventTemplate {
        id: 4,
        plot_id: PLOT_ID,
        position: 4,
        source_update_method_id: 1,
        target_update_method_id: 2,
        tickets: 1,
        conditions: vec![PlotEventCondition {
            condition: event4_cond,
            position: 1,
            source_id: 1,
            target_id: 4,
        }],
        effects: vec![PlotEventEffect {
            position: 1,
            source_id: 1,
            target_id: 4,
            actual_id: EFFECT_B,
            actual_type: "DamageEffect".into(),
        }],
        ..PlotEventTemplate::default()
    };
    let plots = &mut data.systems.skills.plots;
    plots.plots.insert(
        PLOT_ID,
        Plot {
            id: PLOT_ID,
            target_type_id: 0,
            event_id: Some(1),
        },
    );
    for event in [root, event2, event3, event4] {
        plots.events.insert(event.id, event);
    }
    plots.trees.insert(
        PLOT_ID,
        PlotTree {
            plot_id: PLOT_ID,
            nodes: vec![
                PlotNode {
                    event_id: 1,
                    parent: None,
                    parent_next_event: None,
                    children: vec![1],
                },
                PlotNode {
                    event_id: 2,
                    parent: Some(0),
                    parent_next_event: Some((1, 0)),
                    children: vec![2],
                },
                PlotNode {
                    event_id: 3,
                    parent: Some(1),
                    parent_next_event: Some((2, 0)),
                    children: vec![3],
                },
                PlotNode {
                    event_id: 4,
                    parent: Some(2),
                    parent_next_event: Some((3, 0)),
                    children: Vec::new(),
                },
            ],
        },
    );
    data
}

async fn fire_casting(
    server: &GameServer,
    client: &mut Client,
    unit_id: u32,
    skill_tl_id: u16,
    plot_tl_id: u16,
) {
    let mut stream = PacketStream::new();
    stream
        .write_bc(unit_id)
        .write_u16(skill_tl_id)
        .write_u16(plot_tl_id);
    let bytes = stream.into_bytes();
    let packet = CSFireCastingSkillPacket::read(&mut PacketStream::from_bytes(bytes))
        .expect("CSFireCastingSkillPacket::read");
    assert_eq!(
        packet,
        CSFireCastingSkillPacket {
            unit_id,
            skill_tl_id,
            plot_tl_id,
        }
    );
    packet
        .handle(server, &mut client.conn)
        .await
        .expect("CSFireCastingSkillPacket::handle");
}

fn start_player_skill(
    server: &GameServer,
    player: &PlayerRef,
    npc: &NpcRef,
    skill_id: u32,
) -> SkillRef {
    let template = server
        .game_data
        .systems
        .skills
        .skill(skill_id)
        .expect("skill template")
        .clone();
    let skill = SkillRun::new(template, 1);
    let me = WorldObject::from(player);
    let mut target = SkillCastTarget::Unit(npc.obj_id);
    let (result, _) = use_skill(
        server,
        &skill,
        &me,
        SkillCaster::Unit(player.obj_id),
        &mut target,
        Some(SkillObject::None),
        true,
    );
    assert_eq!(result, skill_result::SUCCESS);
    skill
}

async fn wait_for_hp(npc: &NpcRef, expected: i32) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1500);
    while tokio::time::Instant::now() < deadline {
        if npc.data().unit.hp == expected {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    npc.data().unit.hp == expected
}

#[tokio::test]
async fn direct_cast_casting_use_fires_early_and_filters_effects_by_band() {
    let mut data = base_data();
    data.systems.skills.add_effect(
        EffectKind::DamageEffect,
        EffectTemplate::Damage(Box::new(damage_effect(EFFECT_A, 300))),
        EFFECT_A,
    );
    data.systems.skills.add_effect(
        EffectKind::DamageEffect,
        EffectTemplate::Damage(Box::new(damage_effect(EFFECT_B, 500))),
        EFFECT_B,
    );
    let mut skill = base_skill(DIRECT_SKILL);
    skill.casting_time = 6000;
    skill.casting_useable = true;
    skill.effects = vec![
        damage_effect_row(1, EFFECT_A, 1, 60),
        damage_effect_row(2, EFFECT_B, 85, 100),
    ];
    data.systems.skills.add_skill(skill);
    let server = server_with(data);
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    let npc = spawn_npc(&server);
    let run = start_player_skill(&server, &player, &npc, DIRECT_SKILL);
    let timeline = run.tl_id();
    assert_ne!(timeline, 0);
    // Drop the initial `SCSkillStarted` frame so the early fire's frames can be checked alone.
    client.drain();
    assert!(matches!(
        player
            .data()
            .unit
            .skill_state
            .skill_task
            .as_ref()
            .map(|t| t.kind.clone()),
        Some(SkillTaskKind::Cast)
    ));

    // `CastTask.TryFireEarly` refuses timelineId 0 (the wire's skillTlId is 0 for a plot cast).
    fire_casting(&server, &mut client, player.obj_id, 0, 0).await;
    assert_eq!(npc.data().unit.hp, 1000);
    assert!(player.data().unit.skill_state.skill_task.is_some());

    // ~10% of a 6 s cast: inside the first effect's [1, 60] band, outside [85, 100].
    tokio::time::sleep(Duration::from_millis(600)).await;
    fire_casting(&server, &mut client, player.obj_id, timeline, 0).await;
    assert_eq!(
        npc.data().unit.hp,
        700,
        "only the effect in the released band applies"
    );
    assert!(
        player.data().unit.skill_state.skill_task.is_none(),
        "the early fire cleared the cast task"
    );
    assert_eq!(run.tl_id(), 0);
    assert!(!run.cancelled());
    assert!(
        !client
            .drain()
            .iter()
            .any(|(op, _)| *op == aaemu_game::opcodes::sc::SCSkillStartedPacket),
        "the cast was already accepted, not restarted"
    );
    // The original completion timer was made stale and cannot apply the second effect later.
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(npc.data().unit.hp, 700);
}

#[tokio::test]
async fn direct_casting_use_requires_flag_and_effect_band() {
    let mut data = base_data();
    data.systems.skills.add_effect(
        EffectKind::DamageEffect,
        EffectTemplate::Damage(Box::new(damage_effect(EFFECT_A, 300))),
        EFFECT_A,
    );
    let mut no_flag = base_skill(NO_FLAG_SKILL);
    no_flag.casting_time = 1000;
    no_flag.casting_useable = false;
    no_flag.effects = vec![damage_effect_row(1, EFFECT_A, 1, 100)];
    data.systems.skills.add_skill(no_flag);
    let mut band = base_skill(BAND_SKILL);
    band.casting_time = 6000;
    band.casting_useable = true;
    band.effects = vec![damage_effect_row(1, EFFECT_A, 95, 100)];
    data.systems.skills.add_skill(band);
    let server = server_with(data);
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    let npc = spawn_npc(&server);

    // `skills.casting_useable = 0`: the client request is ignored even at a valid progress.
    let no_flag = start_player_skill(&server, &player, &npc, NO_FLAG_SKILL);
    tokio::time::sleep(Duration::from_millis(100)).await;
    fire_casting(&server, &mut client, player.obj_id, no_flag.tl_id(), 0).await;
    assert_eq!(npc.data().unit.hp, 1000);
    assert!(player.data().unit.skill_state.skill_task.is_some());
    stop(&server, &no_flag, &WorldObject::from(&player), 0);
    assert!(no_flag.cancelled());
    assert_eq!(no_flag.tl_id(), 0);

    // Progress 1..~2% is outside the authored [95, 100] band: the early fire is refused.
    let band = start_player_skill(&server, &player, &npc, BAND_SKILL);
    tokio::time::sleep(Duration::from_millis(100)).await;
    fire_casting(&server, &mut client, player.obj_id, band.tl_id(), 0).await;
    assert_eq!(npc.data().unit.hp, 1000);
    assert!(player.data().unit.skill_state.skill_task.is_some());
    stop(&server, &band, &WorldObject::from(&player), 0);
    assert!(band.cancelled());
    assert_eq!(band.tl_id(), 0);
}

#[tokio::test]
async fn plot_casting_use_releases_early_and_carries_released_percent_to_conditions() {
    let server = server_with(plot_data(true));
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    let npc = spawn_npc(&server);
    let run = start_player_skill(&server, &player, &npc, PLOT_SKILL);
    let timeline = run.tl_id();
    assert_ne!(timeline, 0);
    assert!(player.data().unit.skill_state.active_plot.is_some());

    // Let the root and its zero-delay child flush so event 3 is armed (`ArmCastingUse`).
    tokio::time::sleep(Duration::from_millis(200)).await;
    fire_casting(
        &server,
        &mut client,
        player.obj_id,
        0,
        timeline.wrapping_add(1),
    )
    .await;
    assert_eq!(npc.data().unit.hp, 1000, "another plot timeline is ignored");
    assert!(player.data().unit.skill_state.active_plot.is_some());

    // Total ~700 ms of the 4 s cast wait: released percent is inside [5, 90].
    tokio::time::sleep(Duration::from_millis(500)).await;
    let fired_at = tokio::time::Instant::now();
    fire_casting(&server, &mut client, player.obj_id, 0, timeline).await;
    assert!(wait_for_hp(&npc, 650).await);
    assert!(
        fired_at.elapsed() < Duration::from_millis(1500),
        "the released cast wait must not wait for the authored 4 s delay"
    );
    assert_eq!(
        npc.data().unit.hp,
        650,
        "event 3 passed condition 18 at the released percent; event 4's [90, 100] check failed"
    );
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1000);
    while player.data().unit.skill_state.active_plot.is_some()
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(player.data().unit.skill_state.active_plot.is_none());
    assert_eq!(run.tl_id(), 0);
}

#[tokio::test]
async fn plot_casting_use_requires_casting_useable_template() {
    let server = server_with(plot_data(false));
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    let npc = spawn_npc(&server);
    let run = start_player_skill(&server, &player, &npc, PLOT_SKILL);
    let timeline = run.tl_id();
    tokio::time::sleep(Duration::from_millis(200)).await;
    fire_casting(&server, &mut client, player.obj_id, 0, timeline).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(npc.data().unit.hp, 1000);
    assert!(player.data().unit.skill_state.active_plot.is_some());
    if let Some(plot) = player.data().unit.skill_state.active_plot.clone() {
        plot.0.request_cancellation();
    }
    let deadline = tokio::time::Instant::now() + Duration::from_millis(1000);
    while player.data().unit.skill_state.active_plot.is_some()
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(player.data().unit.skill_state.active_plot.is_none());
}
