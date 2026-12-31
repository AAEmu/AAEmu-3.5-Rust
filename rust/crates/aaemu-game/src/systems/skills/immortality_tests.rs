//! 3.5 buff flags: `buffs.*_immortality` / `one_time_immortality` (lethal hits leave the owner
//! at 1 HP, one-time protections are consumed and fire the `Immortality` buff trigger) and
//! `buffs.no_exp_penalty` (`Character.ApplyDeathExperiencePenalty` skips the exp loss while death
//! durability still applies).

use std::sync::Arc;

use crate::data::GameData;
use crate::models::npc::Npc;
use crate::opcodes::sc;
use crate::server::GameServer;
use crate::systems::skills::data::effects::HealEffect;
use crate::systems::skills::data::{BuffTemplate, BuffTriggerTemplate, EffectKind, EffectTemplate};
use crate::systems::skills::types::{BuffEventTriggerKind, DamageType, KillReason};
use crate::systems::skills::{buffs, combat};
use crate::test_support::{
    spawn_player, test_character, test_experience, test_server_with, TestClient,
};
use crate::world::{Entity, NpcRef, PlayerRef, WorldObject};

const PLAYER: u32 = 0x100;
const NPC: u32 = 0x200;
const MELEE: u32 = 7001;
const RANGED: u32 = 7002;
const SPELL: u32 = 7003;
const SIEGE: u32 = 7004;
const FALL: u32 = 7005;
const ONE_TIME: u32 = 7006;
const PERMANENT: u32 = 7007;
const NO_EXP: u32 = 7008;
const HEAL_OWNER: u32 = 9001;
const HEAL_CASTER: u32 = 9002;

fn data() -> GameData {
    let mut data = GameData::empty();
    data.formulas = crate::systems::vehicles::stats::tests::formulas(
        &[(1, "1000", 14, 0), (2, "1000", 15, 0)],
        &[],
    );
    let mut buff = |id: u32, f: &dyn Fn(&mut BuffTemplate)| {
        let mut t = BuffTemplate {
            id,
            kind: 1,
            duration: 60_000,
            stack_rule: 1,
            ..BuffTemplate::default()
        };
        f(&mut t);
        data.systems.skills.add_buff(t);
    };
    buff(MELEE, &|t| t.melee_immortality = true);
    buff(RANGED, &|t| t.ranged_immortality = true);
    buff(SPELL, &|t| t.spell_immortality = true);
    buff(SIEGE, &|t| t.siege_immortality = true);
    buff(FALL, &|t| t.fall_damage_immortality = true);
    buff(ONE_TIME, &|t| {
        t.melee_immortality = true;
        t.ranged_immortality = true;
        t.spell_immortality = true;
        t.siege_immortality = true;
        t.fall_damage_immortality = true;
        t.one_time_immortality = true;
    });
    buff(PERMANENT, &|t| t.melee_immortality = true);
    buff(NO_EXP, &|t| {
        t.no_exp_penalty = true;
        t.remove_on_death = true;
    });
    data
}

fn fixture_with(data: GameData) -> (Arc<GameServer>, TestClient, PlayerRef, NpcRef) {
    let server = Arc::new(test_server_with(data));
    server.set_self();
    super::bind(&server);
    let mut client = TestClient::new(&server, 1, 1001);
    let mut character = test_character(1, "Victim", 100.0, 100.0);
    character.unit.level = 20;
    character.unit.hp = 100;
    character.unit.max_hp = 1000;
    character.unit.mp = 50;
    character.unit.max_mp = 1000;
    character.experience = 20_500;
    let player = spawn_player(&server, &client, character, PLAYER);
    client.conn.active_char = Some(player.clone());
    let mut npc = Npc::new(1);
    npc.unit.level = 20;
    npc.unit.hp = 500;
    npc.unit.max_hp = 1000;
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

fn fixture() -> (Arc<GameServer>, TestClient, PlayerRef, NpcRef) {
    fixture_with(data())
}

fn hit(
    server: &GameServer,
    victim: &WorldObject,
    attacker: &WorldObject,
    value: i32,
    reason: KillReason,
    damage_type: Option<DamageType>,
) -> i32 {
    combat::reduce_current_hp_with_credit(
        server,
        victim,
        Some(attacker),
        value,
        reason,
        damage_type,
        None,
    )
}

fn has_buff(obj: &WorldObject, id: u32) -> bool {
    obj.with_base_unit(|b| b.buffs().check_buff(id))
}

#[tokio::test]
async fn matching_immortality_flags_leave_the_owner_at_one_hp() {
    for (buff_id, damage_type) in [
        (MELEE, DamageType::Melee),
        (RANGED, DamageType::Ranged),
        (SPELL, DamageType::Magic),
        (SIEGE, DamageType::Siege),
    ] {
        let (server, mut client, player, npc) = fixture();
        let victim = WorldObject::from(&player);
        let attacker = WorldObject::from(&npc);
        buffs::add_buff_by_id(&server, &victim, buff_id, &attacker, 0);
        assert!(has_buff(&victim, buff_id));
        client.drain_untagged();

        let dealt = hit(
            &server,
            &victim,
            &attacker,
            500,
            KillReason::Damage,
            Some(damage_type),
        );
        assert_eq!(dealt, 99, "{damage_type:?}");
        assert_eq!(player.data().unit.hp, 1, "{damage_type:?}");
        assert!(!player.data().unit.is_dead(), "{damage_type:?}");
        assert!(has_buff(&victim, buff_id), "a permanent protection stays");
        assert!(client
            .drain_untagged_ops()
            .contains(&sc::SCUnitPointsPacket));
    }
}

#[tokio::test]
async fn immortality_does_not_protect_against_another_damage_type() {
    let (server, _client, player, npc) = fixture();
    let victim = WorldObject::from(&player);
    let attacker = WorldObject::from(&npc);
    buffs::add_buff_by_id(&server, &victim, MELEE, &attacker, 0);
    hit(
        &server,
        &victim,
        &attacker,
        500,
        KillReason::Damage,
        Some(DamageType::Magic),
    );
    assert_eq!(player.data().unit.hp, 0);
    assert!(player.data().unit.is_dead());
}

#[tokio::test]
async fn fall_immortality_applies_only_to_fall_damage() {
    // Fall with no damage type: protected.
    let (server, _client, player, npc) = fixture();
    let victim = WorldObject::from(&player);
    let attacker = WorldObject::from(&npc);
    buffs::add_buff_by_id(&server, &victim, FALL, &attacker, 0);
    assert_eq!(
        hit(&server, &victim, &attacker, 500, KillReason::Fall, None),
        99
    );
    assert_eq!(player.data().unit.hp, 1);
    assert!(!player.data().unit.is_dead());

    // Other kill reasons without a damage type: not protected.
    for reason in [KillReason::Drowning, KillReason::Damage] {
        let (server, _client, player, npc) = fixture();
        let victim = WorldObject::from(&player);
        let attacker = WorldObject::from(&npc);
        buffs::add_buff_by_id(&server, &victim, FALL, &attacker, 0);
        hit(&server, &victim, &attacker, 500, reason, None);
        assert_eq!(player.data().unit.hp, 0, "{reason:?}");
    }

    // A typed hit uses its damage-type flag, not the fall flag.
    let (server, _client, player, npc) = fixture();
    let victim = WorldObject::from(&player);
    let attacker = WorldObject::from(&npc);
    buffs::add_buff_by_id(&server, &victim, FALL, &attacker, 0);
    hit(
        &server,
        &victim,
        &attacker,
        500,
        KillReason::Fall,
        Some(DamageType::Melee),
    );
    assert_eq!(player.data().unit.hp, 0);
}

#[tokio::test]
async fn one_time_immortality_is_consumed_and_the_next_lethal_hit_kills() {
    let (server, mut client, player, npc) = fixture();
    let victim = WorldObject::from(&player);
    let attacker = WorldObject::from(&npc);
    buffs::add_buff_by_id(&server, &victim, ONE_TIME, &attacker, 0);
    assert!(has_buff(&victim, ONE_TIME));
    client.drain_untagged();

    assert_eq!(
        hit(
            &server,
            &victim,
            &attacker,
            500,
            KillReason::Damage,
            Some(DamageType::Melee)
        ),
        99
    );
    assert_eq!(player.data().unit.hp, 1);
    assert!(!player.data().unit.is_dead());
    assert!(
        !has_buff(&victim, ONE_TIME),
        "one-time protection is dispelled"
    );
    assert!(client
        .drain_untagged_ops()
        .contains(&sc::SCBuffRemovedPacket));

    player.data().unit.hp = 100;
    hit(
        &server,
        &victim,
        &attacker,
        500,
        KillReason::Damage,
        Some(DamageType::Melee),
    );
    assert_eq!(player.data().unit.hp, 0);
    assert!(player.data().unit.is_dead());
}

#[tokio::test]
async fn a_regular_immortality_buff_wins_over_a_one_time_buff() {
    for reverse in [false, true] {
        let (server, _client, player, npc) = fixture();
        let victim = WorldObject::from(&player);
        let attacker = WorldObject::from(&npc);
        let order = if reverse {
            [PERMANENT, ONE_TIME]
        } else {
            [ONE_TIME, PERMANENT]
        };
        for id in order {
            buffs::add_buff_by_id(&server, &victim, id, &attacker, 0);
        }
        assert!(has_buff(&victim, ONE_TIME) && has_buff(&victim, PERMANENT));

        hit(
            &server,
            &victim,
            &attacker,
            500,
            KillReason::Damage,
            Some(DamageType::Melee),
        );
        assert_eq!(player.data().unit.hp, 1, "reverse={reverse}");
        assert!(!player.data().unit.is_dead(), "reverse={reverse}");
        assert!(
            has_buff(&victim, ONE_TIME),
            "one-time buff kept (reverse={reverse})"
        );
        assert!(
            has_buff(&victim, PERMANENT),
            "permanent buff kept (reverse={reverse})"
        );
    }
}

fn heal_effect(id: u32, fixed: i32) -> HealEffect {
    HealEffect {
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
    }
}

#[tokio::test]
async fn immortality_trigger_fires_after_the_one_time_buff_is_removed() {
    let mut gd = data();
    gd.systems.skills.add_effect(
        EffectKind::HealEffect,
        EffectTemplate::Heal(heal_effect(HEAL_OWNER, 400)),
        0,
    );
    gd.systems.skills.add_effect(
        EffectKind::HealEffect,
        EffectTemplate::Heal(heal_effect(HEAL_CASTER, 600)),
        0,
    );
    let trigger =
        |id: u32, effect_id: u32, source_agent_id: u32, target_agent_id: u32| BuffTriggerTemplate {
            id,
            kind: BuffEventTriggerKind::Immortality as u16,
            effect_on_source: false,
            effect: (EffectKind::HealEffect, effect_id),
            use_damage_amount: true,
            use_original_source: false,
            target_buff_tag_id: 0,
            target_no_buff_tag_id: 0,
            synergy: false,
            source_agent_id,
            target_agent_id,
            ..BuffTriggerTemplate::default()
        };
    gd.systems.skills.buff_triggers.insert(
        ONE_TIME,
        vec![trigger(1, HEAL_OWNER, 0, 0), trigger(2, HEAL_CASTER, 3, 3)],
    );
    let (server, _client, player, npc) = fixture_with(gd);
    let victim = WorldObject::from(&player);
    let attacker = WorldObject::from(&npc);
    buffs::add_buff_by_id(&server, &victim, ONE_TIME, &attacker, 0);

    // Survived damage amount 500: fixed 400 -> 400/1000*500 = 200 on the owner (1 -> 201);
    // fixed 600 -> 300 on the caster (the attacker NPC, 500 -> 800).
    hit(
        &server,
        &victim,
        &attacker,
        500,
        KillReason::Damage,
        Some(DamageType::Melee),
    );
    assert!(!has_buff(&victim, ONE_TIME));
    assert_eq!(player.data().unit.hp, 201);
    assert_eq!(npc.data().unit.hp, 800);
    assert!(!player.data().unit.is_dead());
}

#[tokio::test]
async fn no_exp_penalty_buff_suppresses_death_exp_but_not_durability() {
    let mut gd = data();
    gd.experience = test_experience(55);
    gd.items.config.death_durability_loss_ratio = 2;
    let (server, mut client, player, npc) = fixture_with(gd);
    let victim = WorldObject::from(&player);
    let attacker = WorldObject::from(&npc);
    buffs::add_buff_by_id(&server, &victim, NO_EXP, &victim, 0);
    assert!(has_buff(&victim, NO_EXP));
    assert!(buffs::has_no_exp_penalty(&server, &victim));

    // Direct helper: durability ratio 2 is still reported, exp loss is 0.
    assert_eq!(
        combat::character_death_losses(&server, &player, true, true),
        (0, 2)
    );
    assert_eq!(player.data().experience, 20_500);
    assert_eq!(player.data().recoverable_exp, 0);
    assert_eq!(player.data().last_exp_loss, 0);

    // Full death: the buff is snapshotted before RemoveEffectsOnDeath removes it.
    client.drain_untagged();
    combat::do_die(&server, &victim, Some(&attacker), KillReason::Damage);
    let ops = client.drain_untagged_ops();
    assert!(!ops.contains(&sc::SCExpChangedPacket), "{ops:x?}");
    assert!(!ops.contains(&sc::SCRecoverableExpPacket), "{ops:x?}");
    assert!(ops.contains(&sc::SCUnitDeathPacket), "{ops:x?}");
    assert!(
        !has_buff(&victim, NO_EXP),
        "remove_on_death still removes the buff"
    );
    assert_eq!(player.data().experience, 20_500);
    assert_eq!(player.data().recoverable_exp, 0);
    assert_eq!(player.data().last_exp_loss, 0);
}
