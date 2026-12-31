//! 3.5 `BuffTriggerTemplate` / `BuffTrigger.Fire` parity: source/target agent resolution,
//! owner/source/target buff-tag conditions and their `check_*_tag_src_*` selectors,
//! `use_stack_count`, `Any`, `Breaker`, `Damage*`/`Damaged*` event kinds and `RemoveOnDamage`.

use std::sync::Arc;
use std::time::Duration;

use crate::data::GameData;
use crate::models::npc::Npc;
use crate::opcodes::sc;
use crate::server::GameServer;
use crate::systems::skills::data::effects::{BuffEffect, HealEffect};
use crate::systems::skills::data::{BuffTemplate, BuffTriggerTemplate, EffectKind, EffectTemplate};
use crate::systems::skills::effects::{EffectArgs, EffectSource};
use crate::systems::skills::geometry::Target;
use crate::systems::skills::types::{
    BuffEventTriggerKind, CastAction, KillReason, SkillCastTarget, SkillCaster, SkillObject,
};
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{Entity, NpcRef, PlayerRef, WorldObject};

const PLAYER: u32 = 0x100;
const NPC: u32 = 0x200;

fn base_data() -> GameData {
    let mut data = GameData::empty();
    data.formulas = crate::systems::vehicles::stats::tests::formulas(
        &[(1, "1000", 14, 0), (2, "1000", 15, 0)],
        &[],
    );
    data
}

fn simple_buff(data: &mut GameData, id: u32) {
    data.systems.skills.add_buff(BuffTemplate {
        id,
        kind: 1,
        duration: 60_000,
        stack_rule: 1,
        ..BuffTemplate::default()
    });
}

fn buff_effect(data: &mut GameData, id: u32, buff_id: u32) {
    data.systems.skills.add_effect(
        EffectKind::BuffEffect,
        EffectTemplate::Buff(BuffEffect {
            id,
            buff_id: Some(buff_id),
            chance: 100,
            stack: 1,
            ab_level: 0,
        }),
        0,
    );
}

fn heal_effect(data: &mut GameData, id: u32, fixed: i32) {
    data.systems.skills.add_effect(
        EffectKind::HealEffect,
        EffectTemplate::Heal(HealEffect {
            id,
            use_fixed_heal: true,
            fixed_min: fixed,
            fixed_max: fixed,
            use_level_heal: false,
            level_md: 0.0,
            level_va_start: 0,
            level_va_end: 0,
            percent: false,
            use_charged_buff: false,
            charged_buff_id: 0,
            charged_mul: 0.0,
            slave_applicable: false,
            ignore_heal_aggro: true,
            dps_multiplier: 0.0,
            actability_group_id: 0,
            actability_step: 0,
            actability_mul: 0.0,
            actability_add: 0.0,
        }),
        0,
    );
}

fn tag_buff(data: &mut GameData, buff_id: u32, tag: u32) {
    data.systems
        .skills
        .buff_tags
        .entry(buff_id)
        .or_default()
        .push(tag);
    data.systems
        .skills
        .tagged_buffs
        .entry(tag)
        .or_default()
        .push(buff_id);
}

fn fixture(data: GameData) -> (Arc<GameServer>, TestClient, PlayerRef, NpcRef) {
    let server = Arc::new(test_server_with(data));
    server.set_self();
    super::super::bind(&server);
    let mut client = TestClient::new(&server, 1, 1001);
    let mut character = test_character(1, "Owner", 100.0, 100.0);
    character.unit.level = 20;
    character.unit.hp = 1000;
    character.unit.max_hp = 2000;
    character.unit.mp = 500;
    character.unit.max_mp = 2000;
    let player = spawn_player(&server, &client, character, PLAYER);
    client.conn.active_char = Some(player.clone());
    let mut npc = Npc::new(1);
    npc.unit.level = 20;
    npc.unit.hp = 1000;
    npc.unit.max_hp = 2000;
    npc.unit.transform.set_xyz(105.0, 100.0, 100.0);
    let npc = Entity::new(NPC, npc);
    server
        .world
        .world(0)
        .expect("world")
        .spawn(&npc, &server.view_ctx());
    client.drain_untagged();
    (server, client, player, npc)
}

fn has(obj: &WorldObject, id: u32) -> bool {
    obj.with_base_unit(|b| b.buffs().check_buff(id))
}

#[tokio::test]
async fn agent_resolution_picks_caster_and_event_target() {
    const TRIGGER: u32 = 7_001;
    const TRIGGER_DAMAGE: u32 = 7_002;
    const MARK_CASTER: u32 = 7_010;
    const MARK_TARGET: u32 = 7_011;
    let mut gd = base_data();
    for id in [TRIGGER, TRIGGER_DAMAGE, MARK_CASTER, MARK_TARGET] {
        simple_buff(&mut gd, id);
    }
    buff_effect(&mut gd, 1, MARK_CASTER);
    buff_effect(&mut gd, 2, MARK_TARGET);
    gd.systems.skills.buff_triggers.insert(
        TRIGGER,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::Started as u16,
            effect: (EffectKind::BuffEffect, 1),
            source_agent_id: 3,
            target_agent_id: 3,
            ..BuffTriggerTemplate::default()
        }],
    );
    gd.systems.skills.buff_triggers.insert(
        TRIGGER_DAMAGE,
        vec![BuffTriggerTemplate {
            id: 2,
            kind: BuffEventTriggerKind::Damage as u16,
            effect: (EffectKind::BuffEffect, 2),
            target_agent_id: 2,
            use_damage_amount: true,
            ..BuffTriggerTemplate::default()
        }],
    );
    let (server, _client, player, npc) = fixture(gd);
    let owner = WorldObject::from(&player);
    let caster = WorldObject::from(&npc);

    // Started on the player, cast by the NPC: target agent 3 is the original caster.
    super::add_buff_by_id(&server, &owner, TRIGGER, &caster, 0);
    assert!(has(&caster, MARK_CASTER));
    assert!(!has(&owner, MARK_CASTER));

    // Damage dealt by the player to the NPC: target agent 2 is the event target.
    super::add_buff_by_id(&server, &owner, TRIGGER_DAMAGE, &owner, 0);
    super::fire_unit_event_with(
        &server,
        owner.obj_id(),
        BuffEventTriggerKind::Damage,
        Some(&owner),
        Some(&caster),
        100,
    );
    assert!(has(&caster, MARK_TARGET));
    assert!(!has(&owner, MARK_TARGET));
}

#[tokio::test]
async fn owner_tag_conditions_gate_started_triggers() {
    const TAG_SOURCE: u32 = 7_100;
    const OWNER_TAG: u32 = 901;
    const OTHER_TAG: u32 = 902;
    const TRIGGER: u32 = 7_101;
    const MARKER: u32 = 7_102;
    for (required, forbidden, active_tag, expect) in [
        (OWNER_TAG, 0, OWNER_TAG, true),
        (OWNER_TAG, 0, OTHER_TAG, false),
        (0, OWNER_TAG, OTHER_TAG, true),
        (0, OWNER_TAG, OWNER_TAG, false),
    ] {
        let mut gd = base_data();
        for id in [TAG_SOURCE, TRIGGER, MARKER] {
            simple_buff(&mut gd, id);
        }
        tag_buff(&mut gd, TAG_SOURCE, active_tag);
        buff_effect(&mut gd, 1, MARKER);
        gd.systems.skills.buff_triggers.insert(
            TRIGGER,
            vec![BuffTriggerTemplate {
                id: 1,
                kind: BuffEventTriggerKind::Started as u16,
                effect: (EffectKind::BuffEffect, 1),
                owner_buff_tag_id: required,
                owner_no_buff_tag_id: forbidden,
                ..BuffTriggerTemplate::default()
            }],
        );
        let (server, _client, player, _npc) = fixture(gd);
        let owner = WorldObject::from(&player);
        super::add_buff_by_id(&server, &owner, TAG_SOURCE, &owner, 0);
        assert!(has(&owner, TAG_SOURCE), "tag source active");
        super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
        assert_eq!(
            has(&owner, MARKER),
            expect,
            "required={required}, forbidden={forbidden}, active={active_tag}"
        );
    }
}

#[tokio::test]
async fn source_tag_checks_honor_target_and_owner_selectors() {
    const TRIGGER: u32 = 7_110;
    const MARKER: u32 = 7_111;
    const TAG_A: u32 = 7_112;
    const TAG: u32 = 901;
    for (check_in_target, check_in_owner, forbidden, npc_tagged, owner_tagged, expect) in [
        (true, false, false, true, false, true),
        (false, false, false, true, false, false),
        (false, true, false, false, true, true),
        (true, false, true, true, false, false),
        (true, false, true, false, false, true),
    ] {
        let mut gd = base_data();
        for id in [TRIGGER, MARKER, TAG_A] {
            simple_buff(&mut gd, id);
        }
        tag_buff(&mut gd, TAG_A, TAG);
        buff_effect(&mut gd, 1, MARKER);
        gd.systems.skills.buff_triggers.insert(
            TRIGGER,
            vec![BuffTriggerTemplate {
                id: 1,
                kind: BuffEventTriggerKind::Damage as u16,
                effect: (EffectKind::BuffEffect, 1),
                target_agent_id: 2,
                source_buff_tag_id: if forbidden { 0 } else { TAG },
                source_no_buff_tag_id: if forbidden { TAG } else { 0 },
                check_tag_src_in_target: check_in_target,
                check_tag_src_in_owner: check_in_owner,
                check_no_tag_src_in_target: check_in_target && forbidden,
                check_no_tag_src_in_owner: check_in_owner && forbidden,
                ..BuffTriggerTemplate::default()
            }],
        );
        let (server, _client, player, npc) = fixture(gd);
        let owner = WorldObject::from(&player);
        let target = WorldObject::from(&npc);
        super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
        if npc_tagged {
            super::add_buff_by_id(&server, &target, TAG_A, &target, 0);
        }
        if owner_tagged {
            super::add_buff_by_id(&server, &owner, TAG_A, &owner, 0);
        }
        super::fire_unit_event_with(
            &server,
            owner.obj_id(),
            BuffEventTriggerKind::Damage,
            Some(&owner),
            Some(&target),
            100,
        );
        assert_eq!(
            has(&target, MARKER),
            expect,
            "in_target={check_in_target}, in_owner={check_in_owner}, forbidden={forbidden}, npc_tagged={npc_tagged}, owner_tagged={owner_tagged}"
        );
    }
}

#[tokio::test]
async fn use_stack_count_scales_the_trigger_event_amount() {
    const TRIGGER: u32 = 7_200;
    let mut gd = base_data();
    simple_buff(&mut gd, TRIGGER);
    heal_effect(&mut gd, 1, 1000);
    gd.systems.skills.buff_triggers.insert(
        TRIGGER,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::Damaged as u16,
            effect: (EffectKind::HealEffect, 1),
            use_damage_amount: true,
            use_stack_count: true,
            ..BuffTriggerTemplate::default()
        }],
    );
    let (server, _client, player, npc) = fixture(gd);
    let owner = WorldObject::from(&player);
    let attacker = WorldObject::from(&npc);
    super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
    {
        let mut p = player.data();
        for b in &mut p.unit.buffs.effects {
            if b.template.id == TRIGGER {
                b.stack = 2;
            }
        }
        p.unit.hp = 500;
    }
    super::fire_unit_event_with(
        &server,
        owner.obj_id(),
        BuffEventTriggerKind::Damaged,
        Some(&attacker),
        Some(&owner),
        100,
    );
    // amount = 100 damage * 2 stacks = 200; fixed heal 1000 is per-mille -> +200 HP.
    assert_eq!(player.data().unit.hp, 700);
}

#[tokio::test]
async fn any_trigger_fires_for_timeout_and_dispelled() {
    const TRIGGER: u32 = 7_300;
    const MARKER: u32 = 7_301;
    let make_data = || {
        let mut gd = base_data();
        for id in [TRIGGER, MARKER] {
            simple_buff(&mut gd, id);
        }
        buff_effect(&mut gd, 1, MARKER);
        gd.systems.skills.buff_triggers.insert(
            TRIGGER,
            vec![BuffTriggerTemplate {
                id: 1,
                kind: BuffEventTriggerKind::Any as u16,
                effect: (EffectKind::BuffEffect, 1),
                ..BuffTriggerTemplate::default()
            }],
        );
        gd
    };
    // Explicit removal dispatches Dispelled.
    {
        let (server, _client, player, _npc) = fixture(make_data());
        let owner = WorldObject::from(&player);
        super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
        super::remove_buff(&server, &owner, TRIGGER);
        assert!(has(&owner, MARKER), "Any must fire on Dispelled");
    }
    // A completed channel ends the buff with Timeout.
    let (server, _client, player, _npc) = fixture(make_data());
    let owner = WorldObject::from(&player);
    super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
    super::finish_effect_by_skill(&server, &owner, TRIGGER, 0);
    assert!(has(&owner, MARKER), "Any must fire on Timeout");
}

#[tokio::test]
async fn damage_typed_triggers_fire_for_matching_damage_types() {
    const TRIGGER: u32 = 7_400;
    const MARKER: u32 = 7_401;
    for (kind, damage_type) in [
        (BuffEventTriggerKind::DamageMelee, 1),
        (BuffEventTriggerKind::DamageSpell, 2),
        (BuffEventTriggerKind::DamageRanged, 4),
        (BuffEventTriggerKind::DamageSiege, 3),
    ] {
        let mut gd = base_data();
        for id in [TRIGGER, MARKER] {
            simple_buff(&mut gd, id);
        }
        buff_effect(&mut gd, 1, MARKER);
        gd.systems.skills.buff_triggers.insert(
            TRIGGER,
            vec![BuffTriggerTemplate {
                id: 1,
                kind: kind as u16,
                effect: (EffectKind::BuffEffect, 1),
                target_agent_id: 2,
                use_damage_amount: true,
                ..BuffTriggerTemplate::default()
            }],
        );
        let (server, _client, player, npc) = fixture(gd);
        let caster = WorldObject::from(&player);
        let target = WorldObject::from(&npc);
        super::add_buff_by_id(&server, &caster, TRIGGER, &caster, 0);
        let mut effect = super::super::tests::damage_effect(1, 100);
        effect.damage_type = damage_type;
        super::super::effects::combat::damage(&server, &effect, &args(&caster, &target), None);
        assert!(has(&target, MARKER), "{kind:?} / damage type {damage_type}");
    }

    // A melee-dealt trigger does not fire for magic damage.
    let mut gd = base_data();
    for id in [TRIGGER, MARKER] {
        simple_buff(&mut gd, id);
    }
    buff_effect(&mut gd, 1, MARKER);
    gd.systems.skills.buff_triggers.insert(
        TRIGGER,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::DamageMelee as u16,
            effect: (EffectKind::BuffEffect, 1),
            target_agent_id: 2,
            use_damage_amount: true,
            ..BuffTriggerTemplate::default()
        }],
    );
    let (server, _client, player, npc) = fixture(gd);
    let caster = WorldObject::from(&player);
    let target = WorldObject::from(&npc);
    super::add_buff_by_id(&server, &caster, TRIGGER, &caster, 0);
    let mut effect = super::super::tests::damage_effect(1, 100);
    effect.damage_type = 2;
    super::super::effects::combat::damage(&server, &effect, &args(&caster, &target), None);
    assert!(!has(&target, MARKER));
}

#[tokio::test]
async fn remove_on_damage_trigger_fires_when_the_owner_is_damaged() {
    const TRIGGER: u32 = 7_500;
    const MARKER: u32 = 7_501;
    let mut gd = base_data();
    for id in [TRIGGER, MARKER] {
        simple_buff(&mut gd, id);
    }
    buff_effect(&mut gd, 1, MARKER);
    gd.systems.skills.buff_triggers.insert(
        TRIGGER,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::RemoveOnDamage as u16,
            effect: (EffectKind::BuffEffect, 1),
            ..BuffTriggerTemplate::default()
        }],
    );
    let (server, _client, player, npc) = fixture(gd);
    let owner = WorldObject::from(&player);
    let attacker = WorldObject::from(&npc);
    super::add_buff_by_id(&server, &owner, TRIGGER, &attacker, 0);
    super::fire_unit_event_with(
        &server,
        owner.obj_id(),
        BuffEventTriggerKind::Damaged,
        Some(&attacker),
        Some(&owner),
        50,
    );
    assert!(has(&owner, MARKER));
}

#[tokio::test]
async fn breaker_trigger_uses_the_arriving_caster_as_event_source() {
    const BREAKABLE: u32 = 7_600;
    const CC: u32 = 7_601;
    const MARKER: u32 = 7_602;
    const BREAK_TAG: u32 = 950;
    let mut gd = base_data();
    for id in [BREAKABLE, CC, MARKER] {
        simple_buff(&mut gd, id);
    }
    tag_buff(&mut gd, CC, BREAK_TAG);
    gd.systems
        .skills
        .buff_breakers
        .insert(BREAKABLE, vec![BREAK_TAG]);
    buff_effect(&mut gd, 1, MARKER);
    gd.systems.skills.buff_triggers.insert(
        BREAKABLE,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::Breaker as u16,
            effect: (EffectKind::BuffEffect, 1),
            target_agent_id: 1,
            ..BuffTriggerTemplate::default()
        }],
    );
    let (server, _client, player, npc) = fixture(gd);
    let owner = WorldObject::from(&player);
    let caster = WorldObject::from(&npc);
    super::add_buff_by_id(&server, &owner, BREAKABLE, &owner, 0);
    assert!(has(&owner, BREAKABLE));
    super::add_buff_by_id(&server, &owner, CC, &caster, 0);
    assert!(
        !has(&owner, BREAKABLE),
        "the breaker relation removes the buff"
    );
    assert!(has(&owner, CC));
    assert!(has(&caster, MARKER), "event source is the arriving caster");
    assert!(!has(&owner, MARKER));
}

#[tokio::test]
async fn time_trigger_waits_for_delay_and_cancels_when_the_buff_ends() {
    const TRIGGER: u32 = 7_700;
    const MARKER: u32 = 7_701;
    let make_data = || {
        let mut gd = base_data();
        for id in [TRIGGER, MARKER] {
            simple_buff(&mut gd, id);
        }
        buff_effect(&mut gd, 1, MARKER);
        gd.systems.skills.buff_triggers.insert(
            TRIGGER,
            vec![BuffTriggerTemplate {
                id: 1,
                kind: BuffEventTriggerKind::Time as u16,
                effect: (EffectKind::BuffEffect, 1),
                delay_time: 120,
                ..BuffTriggerTemplate::default()
            }],
        );
        gd
    };
    {
        let (server, _client, player, _npc) = fixture(make_data());
        let owner = WorldObject::from(&player);
        super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(
            !has(&owner, MARKER),
            "the Time trigger must wait for DelayTime"
        );
        tokio::time::sleep(Duration::from_millis(180)).await;
        assert!(
            has(&owner, MARKER),
            "the Time trigger fires after DelayTime"
        );
    }
    {
        let (server, _client, player, _npc) = fixture(make_data());
        let owner = WorldObject::from(&player);
        super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
        super::remove_buff(&server, &owner, TRIGGER);
        tokio::time::sleep(Duration::from_millis(180)).await;
        assert!(
            !has(&owner, MARKER),
            "ending the buff cancels its pending Time trigger"
        );
    }
}

#[tokio::test]
async fn time_trigger_negative_delay_is_relative_to_duration_and_clamped() {
    const TRIGGER: u32 = 7_710;
    const MARKER: u32 = 7_711;
    let make_data = |duration: i32, delay: i32| {
        let mut gd = base_data();
        for id in [TRIGGER, MARKER] {
            simple_buff(&mut gd, id);
        }
        gd.systems.skills.add_buff(BuffTemplate {
            id: TRIGGER,
            kind: 1,
            duration,
            stack_rule: 1,
            ..BuffTemplate::default()
        });
        buff_effect(&mut gd, 1, MARKER);
        gd.systems.skills.buff_triggers.insert(
            TRIGGER,
            vec![BuffTriggerTemplate {
                id: 1,
                kind: BuffEventTriggerKind::Time as u16,
                effect: (EffectKind::BuffEffect, 1),
                delay_time: delay,
                ..BuffTriggerTemplate::default()
            }],
        );
        gd
    };
    // Duration 200 ms + (-80) = 120 ms.
    {
        let (server, _client, player, _npc) = fixture(make_data(200, -80));
        let owner = WorldObject::from(&player);
        super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert!(!has(&owner, MARKER));
        tokio::time::sleep(Duration::from_millis(160)).await;
        assert!(has(&owner, MARKER));
    }
    // Duration 60 ms + (-500) clamps to 0 and fires on the next scheduler turn.
    {
        let (server, _client, player, _npc) = fixture(make_data(60, -500));
        let owner = WorldObject::from(&player);
        super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(has(&owner, MARKER));
    }
}

#[tokio::test]
async fn refreshing_a_buff_rearms_and_invalidates_the_previous_time_trigger() {
    const TRIGGER: u32 = 7_720;
    let make_data = || {
        let mut gd = base_data();
        simple_buff(&mut gd, TRIGGER);
        heal_effect(&mut gd, 1, 1000);
        gd.systems.skills.buff_triggers.insert(
            TRIGGER,
            vec![BuffTriggerTemplate {
                id: 1,
                kind: BuffEventTriggerKind::Time as u16,
                effect: (EffectKind::HealEffect, 1),
                delay_time: 80,
                ..BuffTriggerTemplate::default()
            }],
        );
        gd
    };
    // Baseline: one timer fires once.
    let (server, _client, player, _npc) = fixture(make_data());
    let owner = WorldObject::from(&player);
    player.data().unit.max_hp = 5000;
    player.data().unit.hp = 500;
    super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
    tokio::time::sleep(Duration::from_millis(180)).await;
    let one_fire = player.data().unit.hp;
    assert!(one_fire > 500, "the Time trigger healed once");

    // Refresh immediately: the first scheduled timer is invalidated, only the re-armed timer
    // fires, so the HP gain matches the single-fire baseline (not twice).
    let (server, _client, player, _npc) = fixture(make_data());
    let owner = WorldObject::from(&player);
    player.data().unit.max_hp = 5000;
    player.data().unit.hp = 500;
    super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
    super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
    tokio::time::sleep(Duration::from_millis(180)).await;
    assert_eq!(player.data().unit.hp, one_fire);
}

#[tokio::test]
async fn delayed_event_trigger_waits_and_cancels_when_the_buff_ends() {
    const TRIGGER: u32 = 7_730;
    const MARKER: u32 = 7_731;
    let make_data = || {
        let mut gd = base_data();
        for id in [TRIGGER, MARKER] {
            simple_buff(&mut gd, id);
        }
        buff_effect(&mut gd, 1, MARKER);
        gd.systems.skills.buff_triggers.insert(
            TRIGGER,
            vec![BuffTriggerTemplate {
                id: 1,
                kind: BuffEventTriggerKind::Started as u16,
                effect: (EffectKind::BuffEffect, 1),
                delay_time: 60,
                ..BuffTriggerTemplate::default()
            }],
        );
        gd
    };
    {
        let (server, _client, player, _npc) = fixture(make_data());
        let owner = WorldObject::from(&player);
        super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
        assert!(
            !has(&owner, MARKER),
            "the delayed trigger is not synchronous"
        );
        tokio::time::sleep(Duration::from_millis(140)).await;
        assert!(has(&owner, MARKER));
    }
    {
        let (server, _client, player, _npc) = fixture(make_data());
        let owner = WorldObject::from(&player);
        super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
        super::remove_buff(&server, &owner, TRIGGER);
        tokio::time::sleep(Duration::from_millis(140)).await;
        assert!(
            !has(&owner, MARKER),
            "a pending delayed trigger needs a live buff"
        );
    }
}

#[tokio::test]
async fn delayed_damage_trigger_applies_with_the_amount_captured_at_event_time() {
    const TRIGGER: u32 = 7_740;
    let mut gd = base_data();
    simple_buff(&mut gd, TRIGGER);
    heal_effect(&mut gd, 1, 1000);
    gd.systems.skills.buff_triggers.insert(
        TRIGGER,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::Damage as u16,
            effect: (EffectKind::HealEffect, 1),
            use_damage_amount: true,
            delay_time: 60,
            ..BuffTriggerTemplate::default()
        }],
    );
    let (server, _client, player, _npc) = fixture(gd);
    let owner = WorldObject::from(&player);
    player.data().unit.hp = 500;
    super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
    super::fire_unit_event_with(
        &server,
        owner.obj_id(),
        BuffEventTriggerKind::Damage,
        Some(&owner),
        Some(&owner),
        100,
    );
    assert_eq!(player.data().unit.hp, 500, "the heal is delayed");
    tokio::time::sleep(Duration::from_millis(140)).await;
    assert_eq!(player.data().unit.hp, 600);
}

#[tokio::test]
async fn delayed_terminal_trigger_still_runs_after_the_buff_is_removed() {
    const TRIGGER: u32 = 7_750;
    const MARKER: u32 = 7_751;
    let mut gd = base_data();
    for id in [TRIGGER, MARKER] {
        simple_buff(&mut gd, id);
    }
    buff_effect(&mut gd, 1, MARKER);
    gd.systems.skills.buff_triggers.insert(
        TRIGGER,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::Dispelled as u16,
            effect: (EffectKind::BuffEffect, 1),
            delay_time: 60,
            ..BuffTriggerTemplate::default()
        }],
    );
    let (server, _client, player, _npc) = fixture(gd);
    let owner = WorldObject::from(&player);
    super::add_buff_by_id(&server, &owner, TRIGGER, &owner, 0);
    super::remove_buff(&server, &owner, TRIGGER);
    assert!(!has(&owner, MARKER), "the terminal trigger is delayed");
    tokio::time::sleep(Duration::from_millis(140)).await;
    assert!(
        has(&owner, MARKER),
        "terminal delayed triggers run for ended buffs"
    );
}

#[tokio::test]
async fn kill_triggers_fire_for_npc_victim_participants_with_killer_and_victim_args() {
    const TRIGGER_KILLER: u32 = 7_610;
    const TRIGGER_AGGRO: u32 = 7_611;
    const MARKER_VICTIM: u32 = 7_612;
    const MARKER_P1: u32 = 7_613;
    const MARKER_P2: u32 = 7_614;
    let mut gd = base_data();
    for id in [
        TRIGGER_KILLER,
        TRIGGER_AGGRO,
        MARKER_VICTIM,
        MARKER_P1,
        MARKER_P2,
    ] {
        simple_buff(&mut gd, id);
    }
    buff_effect(&mut gd, 1, MARKER_VICTIM);
    buff_effect(&mut gd, 2, MARKER_P1);
    buff_effect(&mut gd, 3, MARKER_P2);
    gd.systems.skills.buff_triggers.insert(
        TRIGGER_KILLER,
        vec![
            BuffTriggerTemplate {
                id: 1,
                kind: BuffEventTriggerKind::Kill as u16,
                effect: (EffectKind::BuffEffect, 1),
                target_agent_id: 2,
                ..BuffTriggerTemplate::default()
            },
            BuffTriggerTemplate {
                id: 2,
                kind: BuffEventTriggerKind::KillAny as u16,
                effect: (EffectKind::BuffEffect, 2),
                target_agent_id: 0,
                ..BuffTriggerTemplate::default()
            },
        ],
    );
    gd.systems.skills.buff_triggers.insert(
        TRIGGER_AGGRO,
        vec![BuffTriggerTemplate {
            id: 3,
            kind: BuffEventTriggerKind::Kill as u16,
            effect: (EffectKind::BuffEffect, 3),
            ..BuffTriggerTemplate::default()
        }],
    );
    let server = Arc::new(test_server_with(gd));
    server.set_self();
    super::super::bind(&server);
    let mut client1 = TestClient::new(&server, 1, 1001);
    let p1 = spawn_player(
        &server,
        &client1,
        test_character(1, "Killer", 100.0, 100.0),
        0x101,
    );
    client1.conn.active_char = Some(p1.clone());
    let mut client2 = TestClient::new(&server, 2, 1002);
    let p2 = spawn_player(
        &server,
        &client2,
        test_character(2, "AggroOwner", 101.0, 100.0),
        0x102,
    );
    client2.conn.active_char = Some(p2.clone());
    let mut npc = Npc::new(1);
    npc.unit.hp = 100;
    npc.unit.max_hp = 100;
    npc.unit.transform.set_xyz(102.0, 100.0, 100.0);
    let npc = Entity::new(0x201, npc);
    server
        .world
        .world(0)
        .expect("world")
        .spawn(&npc, &server.view_ctx());
    {
        let mut n = npc.data();
        n.unit.skill_state.aggro_table.insert(
            p2.obj_id,
            crate::systems::skills::state::Aggro {
                damage_aggro: 10,
                heal_aggro: 0,
                etc_aggro: 0,
                taunt_time: 0,
                combat_notice_pending: false,
            },
        );
    }
    let killer = WorldObject::from(&p1);
    let aggro_owner = WorldObject::from(&p2);
    let victim = WorldObject::from(&npc);
    super::add_buff_by_id(&server, &killer, TRIGGER_KILLER, &killer, 0);
    super::add_buff_by_id(&server, &aggro_owner, TRIGGER_AGGRO, &aggro_owner, 0);

    super::super::combat::do_die(&server, &victim, Some(&killer), KillReason::Damage);
    assert!(
        has(&victim, MARKER_VICTIM),
        "Kill target agent 2 is the victim"
    );
    assert!(
        has(&killer, MARKER_P1),
        "KillAny target agent 0 is the owner"
    );
    assert!(has(&aggro_owner, MARKER_P2), "aggro owners are notified");
}

#[tokio::test]
async fn kill_trigger_for_non_npc_victim_fires_on_the_killer_unit() {
    const TRIGGER: u32 = 7_620;
    const MARKER: u32 = 7_621;
    let mut gd = base_data();
    gd.experience = crate::test_support::test_experience(55);
    for id in [TRIGGER, MARKER] {
        simple_buff(&mut gd, id);
    }
    buff_effect(&mut gd, 1, MARKER);
    gd.systems.skills.buff_triggers.insert(
        TRIGGER,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::Kill as u16,
            effect: (EffectKind::BuffEffect, 1),
            ..BuffTriggerTemplate::default()
        }],
    );
    let server = Arc::new(test_server_with(gd));
    server.set_self();
    super::super::bind(&server);
    let mut client1 = TestClient::new(&server, 1, 1001);
    let p1 = spawn_player(
        &server,
        &client1,
        test_character(1, "Killer", 100.0, 100.0),
        0x111,
    );
    client1.conn.active_char = Some(p1.clone());
    let mut client2 = TestClient::new(&server, 2, 1002);
    let mut victim_char = test_character(2, "Victim", 101.0, 100.0);
    victim_char.unit.level = 20;
    victim_char.unit.hp = 100;
    victim_char.unit.max_hp = 100;
    victim_char.experience = 20_500;
    let p2 = spawn_player(&server, &client2, victim_char, 0x112);
    client2.conn.active_char = Some(p2.clone());
    let killer = WorldObject::from(&p1);
    let victim = WorldObject::from(&p2);
    super::add_buff_by_id(&server, &killer, TRIGGER, &killer, 0);

    super::super::combat::reduce_current_hp(
        &server,
        &victim,
        Some(&killer),
        500,
        KillReason::Damage,
    );
    assert_eq!(p2.data().unit.hp, 0);
    assert!(has(&killer, MARKER), "Kill fires on the killer unit");
    assert!(!has(&victim, MARKER));
}

fn marker_buff(data: &mut GameData, id: u32) {
    data.systems.skills.add_buff(BuffTemplate {
        id,
        kind: 1,
        duration: 60_000,
        stack_rule: 1,
        dead_applicable: true,
        ..BuffTemplate::default()
    });
}

fn created_order(client: &mut TestClient, ids: [u32; 2]) -> [usize; 2] {
    let frames = client.drain_untagged();
    let created: Vec<Vec<u8>> = frames
        .into_iter()
        .filter_map(|(op, body)| (op == sc::SCBuffCreatedPacket).then_some(body))
        .collect();
    ids.map(|id| {
        created
            .iter()
            .position(|body| body.windows(4).any(|w| w == id.to_le_bytes().as_slice()))
            .unwrap_or_else(|| panic!("marker {id} was not created: {created:?}"))
    })
}

#[tokio::test]
async fn npc_victim_kill_triggers_fire_before_the_death_event() {
    const VICTIM_DEATH: u32 = 7_630;
    const KILLER_KILL: u32 = 7_631;
    const MARK_DEATH: u32 = 7_640;
    const MARK_KILL: u32 = 7_641;
    let mut gd = base_data();
    for id in [VICTIM_DEATH, KILLER_KILL] {
        simple_buff(&mut gd, id);
    }
    marker_buff(&mut gd, MARK_DEATH);
    marker_buff(&mut gd, MARK_KILL);
    buff_effect(&mut gd, 1, MARK_DEATH);
    buff_effect(&mut gd, 2, MARK_KILL);
    gd.systems.skills.buff_triggers.insert(
        VICTIM_DEATH,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::Death as u16,
            effect: (EffectKind::BuffEffect, 1),
            target_agent_id: 1, // event source = killer
            ..BuffTriggerTemplate::default()
        }],
    );
    gd.systems.skills.buff_triggers.insert(
        KILLER_KILL,
        vec![BuffTriggerTemplate {
            id: 2,
            kind: BuffEventTriggerKind::Kill as u16,
            effect: (EffectKind::BuffEffect, 2),
            target_agent_id: 0, // killer itself
            ..BuffTriggerTemplate::default()
        }],
    );
    let (server, mut client, player, npc) = fixture(gd);
    let killer = WorldObject::from(&player);
    let victim = WorldObject::from(&npc);
    super::add_buff_by_id(&server, &killer, KILLER_KILL, &killer, 0);
    super::add_buff_by_id(&server, &victim, VICTIM_DEATH, &victim, 0);
    client.drain_untagged();
    npc.data().unit.hp = 0;
    super::super::combat::do_die(&server, &victim, Some(&killer), KillReason::Damage);
    let [death_at, kill_at] = created_order(&mut client, [MARK_DEATH, MARK_KILL]);
    assert!(
        kill_at < death_at,
        "Npc.NotifyAggroQuestsOnDeath runs before base.DoDie: death {death_at}, kill {kill_at}"
    );
}

#[tokio::test]
async fn non_npc_victim_death_event_fires_before_killer_kill_triggers() {
    const VICTIM_DEATH: u32 = 7_632;
    const KILLER_KILL: u32 = 7_633;
    const MARK_DEATH: u32 = 7_642;
    const MARK_KILL: u32 = 7_643;
    let mut gd = base_data();
    for id in [VICTIM_DEATH, KILLER_KILL] {
        simple_buff(&mut gd, id);
    }
    marker_buff(&mut gd, MARK_DEATH);
    marker_buff(&mut gd, MARK_KILL);
    buff_effect(&mut gd, 1, MARK_DEATH);
    buff_effect(&mut gd, 2, MARK_KILL);
    gd.systems.skills.buff_triggers.insert(
        VICTIM_DEATH,
        vec![BuffTriggerTemplate {
            id: 1,
            kind: BuffEventTriggerKind::Death as u16,
            effect: (EffectKind::BuffEffect, 1),
            target_agent_id: 0, // victim itself
            ..BuffTriggerTemplate::default()
        }],
    );
    gd.systems.skills.buff_triggers.insert(
        KILLER_KILL,
        vec![BuffTriggerTemplate {
            id: 2,
            kind: BuffEventTriggerKind::Kill as u16,
            effect: (EffectKind::BuffEffect, 2),
            target_agent_id: 2, // event target = victim
            ..BuffTriggerTemplate::default()
        }],
    );
    let (server, mut client, player, npc) = fixture(gd);
    let victim = WorldObject::from(&player);
    let killer = WorldObject::from(&npc);
    super::add_buff_by_id(&server, &victim, VICTIM_DEATH, &victim, 0);
    super::add_buff_by_id(&server, &killer, KILLER_KILL, &killer, 0);
    client.drain_untagged();
    player.data().unit.hp = 0;
    super::super::combat::do_die(&server, &victim, Some(&killer), KillReason::Damage);
    let [death_at, kill_at] = created_order(&mut client, [MARK_DEATH, MARK_KILL]);
    assert!(
        death_at < kill_at,
        "Unit.DoDie raises Death before killer.OnKill: death {death_at}, kill {kill_at}"
    );
}

#[tokio::test]
async fn change_target_special_effect_retargets_the_affected_unit() {
    let (server, mut client, player, npc) = fixture(base_data());
    let caster = WorldObject::from(&player);
    let affected = WorldObject::from(&npc);
    assert_eq!(npc.data().unit.current_target, 0);
    super::super::effects::special::execute(&server, 145, &args(&caster, &affected), [0; 4]);
    assert_eq!(npc.data().unit.current_target, caster.obj_id());
    assert!(client
        .drain_untagged_ops()
        .contains(&sc::SCTargetChangedPacket));
}

fn args(caster: &WorldObject, target: &WorldObject) -> EffectArgs<'static> {
    EffectArgs {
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
    }
}
