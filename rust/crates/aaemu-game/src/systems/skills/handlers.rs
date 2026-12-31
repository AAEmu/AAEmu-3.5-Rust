//! C->S packets of the skills subsystem: `CSStartSkillPacket`, `CSStopCastingPacket`,
//! `CSFireCastingSkillPacket`, `CSRemoveBuffPacket`, `CSLearnSkillPacket`, `CSLearnBuffPacket`,
//! `CSResetSkillsPacket`, `CSSwapAbilityPacket`, `CSSkillControllerStatePacket`,
//! `CSCreateSkillControllerPacket`, `CSSetForceAttackPacket`, `CSChangeTargetPacket`,
//! `CSBuyPriestBuffPacket`.

use aaemu_commons::PacketStream;
use futures::future::BoxFuture;

use crate::error::Result;
use crate::net::connection::GameConnection;
use crate::net::registry::ClientPacket;
use crate::packets::world_objects::SCTargetChangedPacket;
use crate::server::GameServer;
use crate::world::WorldObject;

use super::packets::{
    SCPlotCastingStoppedPacket, SCPlotChannelingStoppedPacket, SCSkillStartedPacket,
};
use super::state::{SkillRef, SkillRun, SkillTaskKind};
use super::types::{skill_result, SkillCastTarget, SkillCaster, SkillObject};
use super::{ability_resource, broadcast, buffs, combat, progress, skill};

const TELEPORT_BOOK: u32 = 4_045;
const RECORD_TELEPORT_LOCATION: u32 = 11_215;
pub(super) const DROP_BACK_SKILL: u32 = 12_049;

/// `CSSelectHighAbilityPacket` (0x11B): `isNpcSwap bool, objId bc, oldKind u8, oldAbility u8,
/// newKind u8, newAbility u8`. The source must be the character itself (not as an NPC swap) or
/// a living ability-changer NPC within 25 m.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSSelectHighAbilityPacket {
    pub is_npc_swap: bool,
    pub obj_id: u32,
    pub old_kind: u8,
    pub old_ability: u8,
    pub new_kind: u8,
    pub new_ability: u8,
}

impl ClientPacket for CSSelectHighAbilityPacket {
    const NAME: &'static str = "CSSelectHighAbilityPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            is_npc_swap: s.read_bool()?,
            obj_id: s.read_bc()?,
            old_kind: s.read_u8()?,
            old_ability: s.read_u8()?,
            new_kind: s.read_u8()?,
            new_ability: s.read_u8()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(p) = conn.active_char.clone() else {
                return Ok(());
            };
            if ability_resource::valid_high_ability_source(
                server,
                &p,
                self.is_npc_swap,
                self.obj_id,
            ) {
                ability_resource::try_select_high_ability(
                    server,
                    &p,
                    self.old_kind,
                    self.old_ability,
                    self.new_kind,
                    self.new_ability,
                );
            }
            Ok(())
        })
    }
}

/// `CSStartSkillPacket`.
#[derive(Debug, Clone, PartialEq)]
pub struct CSStartSkillPacket {
    pub skill_id: u32,
    pub caster: SkillCaster,
    pub target: SkillCastTarget,
    pub flag: u8,
    pub skill_object: SkillObject,
}

impl ClientPacket for CSStartSkillPacket {
    const NAME: &'static str = "CSStartSkillPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        let skill_id = s.read_u32()?;
        let ct = s.read_u8()?;
        let caster = SkillCaster::read(ct, s)?;
        let tt = s.read_u8()?;
        let target = SkillCastTarget::read(tt, s)?;
        let flag = s.read_u8()?;
        let flag_type = flag & 0x3F;
        let skill_object = if flag_type > 0 {
            SkillObject::read(flag_type, s)?
        } else {
            SkillObject::None
        };
        Ok(Self {
            skill_id,
            caster,
            target,
            flag,
            skill_object,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(player) = conn.active_char.clone() else {
                return Ok(());
            };
            let start_delay_ms = server.config.world.skill_start_delay_ms.min(500);
            if start_delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(start_delay_ms)).await;
            }
            // `CSStartSkillPacket`: remember the ability-set slot carried by skill 32189 so the
            // `ActivateSavedAbilitySet` special effect (135) can activate it after the cast.
            if self.skill_id == super::ability_sets::ACTIVATE_SKILL_ID
                && super::ability_sets::enabled()
            {
                if let crate::systems::skills::types::SkillObject::AbilitySet(slot) =
                    self.skill_object
                {
                    player.data().ability_set_pending_slot = i32::from(slot);
                }
            }
            // Any new client skill press supersedes an earlier buffered skill (last-press-wins).
            server.systems.skills.clear_queued_skill(player.obj_id);
            let now = crate::world::now_ms();
            if let Some(wait_ms) = queue_wait_ms(server, &player, &self, now) {
                if enqueue_skill(server, &player, self.clone(), now.saturating_add(wait_ms)) {
                    return Ok(());
                }
            }
            start_skill_for_player(server, &player, self);
            Ok(())
        })
    }
}

/// Queue admission uses the same cooldown grace as a direct cast. Once buffered, the
/// press waits for all actual deadlines, including gates already within their grace.
struct QueueTiming {
    cast_wait_ms: i64,
    cooldown_wait_ms: i64,
    admission_wait_ms: i64,
}

impl QueueTiming {
    fn wait_ms(&self) -> i64 {
        self.cast_wait_ms.max(self.cooldown_wait_ms)
    }
}

fn queue_timing(
    character: &crate::models::character::Character,
    template: &super::data::SkillTemplate,
    now: i64,
) -> QueueTiming {
    let unit = &character.unit;
    let state = &unit.skill_state;
    let direct_cast_wait = state
        .skill_task
        .as_ref()
        .filter(|task| task.kind == SkillTaskKind::Cast)
        .map_or(0, |task| {
            task.skill
                .state()
                .cast_ends_at_ms
                .saturating_sub(now)
                .max(1)
        });
    let plot_cast_wait =
        super::plots::player_plot_cast_wait_ms(state, template.id, now).unwrap_or(0);
    let cast_wait_ms = direct_cast_wait
        .max(plot_cast_wait)
        .max(i64::from(state.finishing_casts > 0));

    let gcd_wait = if template.ignore_global_cooldown {
        0
    } else {
        unit.global_cooldown_ms.saturating_sub(now)
    };
    let min_delay = skill::skill_use_delay_ms(template.id, true);
    let last_used_wait = unit
        .skill_last_used_ms
        .saturating_add(min_delay)
        .saturating_sub(now);
    let gcd_or_throttle_wait = gcd_wait.max(last_used_wait);

    let cooldown_wait = if character.skill_char.ignore_skill_cooldowns {
        0
    } else {
        let tag = template.cooldown_tag_id.max(0) as u32;
        unit.cooldowns
            .cooldowns
            .get(&template.id)
            .into_iter()
            .chain(unit.cooldowns.tag_cooldowns.get(&tag).filter(|_| tag != 0))
            .map(|end| end.saturating_sub(now))
            .max()
            .unwrap_or(0)
    };

    QueueTiming {
        cast_wait_ms,
        cooldown_wait_ms: gcd_or_throttle_wait.max(cooldown_wait).max(0),
        admission_wait_ms: cast_wait_ms
            .max(gcd_or_throttle_wait.saturating_sub(skill::GCD_GRACE_MS))
            .max(cooldown_wait.saturating_sub(crate::models::unit::COOLDOWN_GRACE_MS)),
    }
}

/// Returns the full delay for a self-cast that arrives within the queue window.
pub(crate) fn queue_wait_ms(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    p: &CSStartSkillPacket,
    now: i64,
) -> Option<i64> {
    let window_ms = server.config.world.skill_queue_window_ms.min(500) as i64;
    if window_ms <= 0 || server.systems.skills.server().is_none() {
        return None;
    }
    match p.caster {
        SkillCaster::Unit(id) | SkillCaster::Unk1(id) if id == player.obj_id => {}
        SkillCaster::Item { obj_id, .. } if obj_id == player.obj_id => {}
        _ => return None,
    }
    let template = server.game_data.systems.skills.skill(p.skill_id)?;
    let character = player.data();
    if character.unit.is_dead() {
        return None;
    }
    let timing = queue_timing(&character, template, now);
    (1..=window_ms)
        .contains(&timing.admission_wait_ms)
        .then_some(timing.wait_ms())
}

fn enqueue_skill(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    packet: CSStartSkillPacket,
    ready_at_ms: i64,
) -> bool {
    let obj_id = player.obj_id;
    let generation = server.systems.skills.next_queue_generation();
    let cancel = super::state::CancelToken::new();
    let queued = super::QueuedSkill {
        packet,
        generation,
        cancel: cancel.clone(),
    };
    if let Some(prev) = server.systems.skills.queued_skills.insert(obj_id, queued) {
        prev.cancel.cancel();
    }
    let player_ref = player.clone();
    let wait_ms = ready_at_ms.saturating_sub(crate::world::now_ms());
    let scheduled = super::tasks::schedule(server, wait_ms.max(1), move |srv| {
        if cancel.is_cancelled() {
            return;
        }
        let retry_until = crate::world::now_ms().saturating_add(500);
        wake_queued_skill(&srv, &player_ref, generation, Some(retry_until));
    });
    if !scheduled {
        server
            .systems
            .skills
            .queued_skills
            .remove_if(&obj_id, |_, q| q.generation == generation);
        return false;
    }
    true
}

// A queue timer and cast timer can become runnable together. Recheck the cast phase
// and cooldowns published by completion before claiming the pending press.
fn wake_queued_skill(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    generation: u64,
    retry_until: Option<i64>,
) {
    let Some(entry) = server.systems.skills.queued_skills.get(&player.obj_id) else {
        return;
    };
    if entry.generation != generation || entry.cancel.is_cancelled() {
        return;
    }
    let skill_id = entry.packet.skill_id;
    drop(entry);

    let Some(template) = server.game_data.systems.skills.skill(skill_id) else {
        return;
    };
    let (now, timing) = {
        let character = player.data();
        let now = crate::world::now_ms();
        (now, queue_timing(&character, template, now))
    };
    let wait_ms = timing.wait_ms();
    if wait_ms == 0 {
        fire_queued_generation(server, player, generation, None);
        return;
    }
    // The completion callback can fire early if every deadline has cleared. The
    // queue timer remains responsible for retrying or refusing a still-blocked press.
    let Some(retry_until) = retry_until else {
        return;
    };
    if now < retry_until {
        let player = player.clone();
        if super::tasks::schedule(server, wait_ms.max(5).min(retry_until - now), move |srv| {
            wake_queued_skill(&srv, &player, generation, Some(retry_until));
        }) {
            return;
        }
    }
    let result = if timing.cast_wait_ms > 0 {
        super::unit_reqs::skill_result_for_key("skill_on_casting")
    } else {
        skill_result::COOLDOWN_TIME
    };
    fire_queued_generation(server, player, generation, Some(result));
}

fn fire_queued_generation(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    generation: u64,
    refusal: Option<u8>,
) {
    let Some((_, queued)) = server
        .systems
        .skills
        .queued_skills
        .remove_if(&player.obj_id, |_, q| {
            q.generation == generation && !q.cancel.is_cancelled()
        })
    else {
        return;
    };
    let still_online = server
        .world
        .character_by_obj_id(player.obj_id)
        .is_some_and(|live| std::sync::Arc::ptr_eq(&live, player));
    if !still_online || player.data().unit.is_dead() {
        return;
    }
    let packet = queued.packet;
    if let Some(result) = refusal {
        send_cast_failed(
            player,
            packet.skill_id,
            packet.caster,
            packet.target,
            packet.skill_object,
            result,
            0,
        );
    } else {
        start_skill_for_player(server, player, packet);
    }
}

/// Runs a buffered follow-up as soon as a timed cast publishes its cooldown state.
pub(crate) fn try_fire_queued_skill(server: &GameServer, caster: &WorldObject) {
    let Some(player) = caster.as_player() else {
        return;
    };
    let generation = server
        .systems
        .skills
        .queued_skills
        .get(&player.obj_id)
        .map(|entry| entry.generation);
    if let Some(generation) = generation {
        wake_queued_skill(server, player, generation, None);
    }
}

fn template_skill(server: &GameServer, id: u32, rank: u8) -> Option<SkillRef> {
    match server.game_data.systems.skills.skill(id).cloned() {
        Some(t) => Some(SkillRun::new(t, rank)),
        None => {
            tracing::error!("StartSkill: skill {id} has no template (NullReferenceException)");
            None
        }
    }
}

/// The learned base skill a variant (`IsVariantOfSkill`, the combo skills) mirrors: the
/// character's own skill with the same ability and ability level. A variant runs at that
/// learned rank, not at rank 1.
fn variant_skill_rank(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    skill_id: u32,
) -> Option<u8> {
    let data = &server.game_data.systems.skills;
    let variant = data.skill(skill_id)?;
    let character = player.data();
    character
        .skills
        .skills
        .iter()
        .find(|s| {
            data.skill(s.id).is_some_and(|base| {
                base.ability_id == variant.ability_id
                    && base.ability_level == variant.ability_level
                    && base.name == variant.name
            })
        })
        .map(|s| s.level)
}

/// The C# bind-on-pickup exception (`CSStartSkillPacket`, commit bfdc3268 / PR #615) was added
/// for the house fireplace's `SavePortal`: the client sends a bind-on-pickup item as the
/// `SkillItem` caster while the skill is the doodad's own `DoodadFuncUse`. Keep only that case:
/// the packet must target a doodad within the skill's range whose current func group has a
/// `DoodadFuncUse` for this skill. Any other mismatched skill id is refused.
fn bind_on_pickup_doodad_use(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    skill: &SkillRef,
    target: SkillCastTarget,
) -> bool {
    use super::geometry::Target;
    use crate::systems::npcs::doodad::templates::FuncTemplate;

    let SkillCastTarget::Doodad(obj_id) = target else {
        return false;
    };
    let me = WorldObject::from(player);
    let Some(world) = super::geometry::world_of(server, &me) else {
        return false;
    };
    let Some(doodad) = world.object(obj_id).and_then(|o| o.as_doodad().cloned()) else {
        return false;
    };
    let data = &server.game_data.systems.npcs.doodad;
    let group = doodad.data().func_group_id;
    let Some(func) = data.func_for_skill(group, skill.template.id) else {
        return false;
    };
    let is_use = func.skill_id == skill.template.id
        && matches!(
            data.func_template(func.func_id, &func.func_type),
            Some(FuncTemplate::Use(_))
        );
    if !is_use {
        return false;
    }
    let target = Target::Obj(WorldObject::from(&doodad));
    super::geometry::distance_to(server, &Target::Obj(me), &target, false)
        <= skill.template.max_range.max(0) as f32
}

/// Minimum time between two WARN lines for the same item-cast refusal of the same character
/// (`Ctx::log_refusal`'s window: a modded client can send bogus item ids in a loop).
const ITEM_CAST_REFUSAL_REPEAT_MS: i64 = 60_000;

/// Whether a refusal of `reason` for `character_id` should be logged now. Repeats inside
/// [`ITEM_CAST_REFUSAL_REPEAT_MS`] are dropped; like the quest layer's `refusal_log`, the map
/// stays bounded when many characters or reasons pass through.
fn should_log_item_cast_refusal(character_id: u32, reason: &'static str) -> bool {
    static LOGGED: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<(u32, &'static str), i64>>,
    > = std::sync::OnceLock::new();
    let mut logged = LOGGED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if logged.len() > 1024 {
        logged.clear();
    }
    let now = crate::world::now_ms();
    if logged
        .get(&(character_id, reason))
        .is_some_and(|&t| now.saturating_sub(t) < ITEM_CAST_REFUSAL_REPEAT_MS)
    {
        return false;
    }
    logged.insert((character_id, reason), now);
    true
}

/// The 1.2 linked-item rule (`FUN_393925c0`): a glider skill needs the equipped back-slot
/// glider (`item_backpacks.backpack_type_id = 2`), and an `Item` cast must be that item. The
/// client converts the default glider skill 14901 into the equipped item's use skill, so a unit
/// cast is only legitimate for the glider's own use skill or a linked glider UI skill.
fn glider_cast_refused(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    skill: &super::data::SkillTemplate,
    caster: SkillCaster,
) -> bool {
    use super::glider;
    use crate::data::items::backpack_type;
    if !glider::is_glider_skill(skill) {
        return false;
    }
    // A fold ends the current flight, so it stays legitimate when the glider item already
    // expired or was destroyed while the gliding buff is still active.
    if glider::is_glider_fold_skill(skill)
        && glider::has_gliding_buff(server, &crate::world::WorldObject::from(player))
    {
        return false;
    }
    let Some(glider) = glider::equipped_glider(server, player) else {
        return true;
    };
    match caster {
        SkillCaster::Item { item_id, .. } => item_id != glider.id,
        _ => {
            let own_skill = server
                .game_data
                .items
                .template(glider.template_id)
                .map(|t| t.use_skill_id);
            skill.link_backpack_type_id != backpack_type::GLIDER && own_skill != Some(skill.id)
        }
    }
}

/// `CSStartSkillPacket.Read` behaviour.
pub fn start_skill(server: &GameServer, conn: &mut GameConnection, p: CSStartSkillPacket) {
    let Some(player) = conn.active_char.clone() else {
        return;
    };
    start_skill_for_player(server, &player, p);
}

pub(crate) fn start_skill_for_player(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    mut p: CSStartSkillPacket,
) {
    let player = player.clone();
    let me = WorldObject::from(&player);
    let yata_dance = super::yata_costume::grant(p.skill_id);
    let costume_skill = yata_dance.is_some();
    if let Some(grant) = yata_dance {
        if !super::yata_costume::allows(&player, p.caster, grant) {
            player.send(super::packets::SCSkillStoppedPacket {
                obj_id: player.obj_id,
                skill_id: 0,
            });
            return;
        }
        p.caster = SkillCaster::Unit(player.obj_id);
    }
    let mut target = p.target;
    let skill_id = match (p.skill_id, target) {
        (DROP_BACK_SKILL, SkillCastTarget::Unit(_) | SkillCastTarget::Doodad(_)) => {
            // The client needs a unit self-target to perform the native movement impulse.
            target = SkillCastTarget::Unit(player.obj_id);
            DROP_BACK_SKILL
        }
        (
            crate::systems::npcs::doodad::interactions::GENERIC_INTERACTION_SKILL,
            SkillCastTarget::Unit(id) | SkillCastTarget::Doodad(id),
        ) if crate::systems::npcs::doodad::interactions::is_memory_tome_binding(
            server, &me, id,
        ) =>
        {
            crate::systems::npcs::doodad::interactions::MEMORY_TOME_BINDING_SKILL
        }
        (id, _) => id,
    };
    // Opening killstreak skill of a solo-round instant game (`UseOpeningSkill`):
    // refused (CooldownTime / InvalidSkill) unless the arena window is open and it is unused.
    if let Some(game) = server.systems.instances.instant_games.current(&player) {
        let opening = game.opening_skill_id();
        if opening != 0 && opening == skill_id && !game.begin_opening_skill(server, &player) {
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
    }
    tracing::debug!(
        "StartSkill: Id {skill_id}, flag {}, caster={}, target={}",
        p.flag,
        p.caster.obj_id(),
        target.obj_id()
    );
    let mut result;
    let mut result_ushort = 0u16;
    let mut value = 0u32;
    let data = &server.game_data;
    // A unit caster is the sender itself: `initial_target` resolves the caster field to a
    // unit and uses it as the target of self / party / pet / position skills, and the started /
    // fired packets echo it, so a forged field would run the skill on (and as) another unit.
    // Mount casters are checked below (`mount_authority`); item and doodad casters resolve
    // through their own validation. A mate named as a plain `Unit` caster is the battle pet
    // cast: it goes on to `cast_as_battle_pet`, which refuses a mate that is not the sender's.
    if let SkillCaster::Unit(obj_id) | SkillCaster::Unk1(obj_id) = p.caster {
        let battle_pet = matches!(p.caster, SkillCaster::Unit(_))
            && super::geometry::world_of(server, &me)
                .and_then(|w| w.object(obj_id))
                .is_some_and(|o| o.as_mate().is_some());
        if obj_id != player.obj_id && !battle_pet {
            tracing::warn!(
                character = %player.data().unit.name,
                skill_id,
                caster = obj_id,
                "Client cast naming another unit as the caster refused"
            );
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
    }
    // A skill reached only through an item use must come with that item: the plain unit cast
    // would otherwise run it (and consume nothing) anywhere. The Item caster branch below
    // validates the item's own use skill and consumes the reagent item.
    // 3.5 `SkillAuthority.CheckUnit` general-ability active type gate: an entry in
    // `skill_active_types` decides (`1` active; anything else refused). Without an entry a
    // default skill is refused unless its `default_skills` row is authored active (type 1).
    if matches!(p.caster, SkillCaster::Unit(id) if id == player.obj_id) {
        if let Some(denied) = general_skill_active_type_denial(server, &player, skill_id) {
            tracing::warn!(
                character = %player.data().unit.name,
                skill_id,
                result = denied,
                "Client cast refused by the skill active type gate"
            );
            send_cast_failed(
                &player,
                skill_id,
                p.caster,
                target,
                p.skill_object,
                denied,
                0,
            );
            return;
        }
    }
    if !p.caster.is_item() && data.skills.is_item_only_skill(skill_id) {
        tracing::warn!(
            character = %player.data().unit.name,
            skill_id,
            "Client cast of an item-only skill without its item refused"
        );
        send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
        return;
    }
    // 1.2 glider skills: the back slot must hold a glider, and an item cast must be that
    // equipped item (`FUN_393925c0`; failure raises `must_equip_proper_item` 326 client-side).
    // The client resolves the default glider skill 14901 into the equipped item's use skill.
    if data
        .systems
        .skills
        .skill(skill_id)
        .is_some_and(|t| glider_cast_refused(server, &player, t, p.caster))
    {
        tracing::warn!(
            character = %player.data().unit.name,
            skill_id,
            caster = p.caster.obj_id(),
            "Client glider cast refused: no matching glider in the backpack slot"
        );
        crate::systems::economy::inventory::send_error_message(
            &player,
            crate::systems::economy::error_message::MUST_EQUIP_PROPER_ITEM,
            0,
            true,
        );
        send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
        return;
    }
    // Reject invalid Flag of Declaration casts before the 20-second national cast begins.
    if skill_id == crate::systems::social::nation::DECLARE_INDEPENDENCE_SKILL {
        let nation_name = match &p.skill_object {
            SkillObject::Unk6(name) if !name.trim().is_empty() => name.clone(),
            _ => {
                let expedition_id = player.data().unit.expedition_id;
                (expedition_id != 0)
                    .then(|| server.expeditions.get(expedition_id))
                    .flatten()
                    .map(|expedition| expedition.faction.name.clone())
                    .unwrap_or_default()
            }
        };
        if let Err(failure) =
            crate::systems::social::nation::validate_create_nation(server, &player, &nation_name)
        {
            let error = failure.cast_error_message();
            tracing::debug!(
                character = %player.data().unit.name,
                skill_id,
                nation_name = %nation_name,
                error,
                "Client declaration cast refused before the national cast starts"
            );
            crate::systems::economy::inventory::send_error_message(&player, error, 0, true);
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
    }
    // 1.2 `doodad_almighties.once_one_man`: another unit's timed interaction with a held
    // doodad (or a held single seat) is refused before any cast work, with the in-use
    // `SCErrorMsg` only. No `SCSkillStarted` failure follows: NEED_REAGENT (the item gate's
    // code) reads "Not enough $1." (`ui_texts` 1751) and would show a second, nonsensical text
    // for item 0, and no other result has a text that fits. How the client resets a cast it
    // already started locally is not captured (`DOODAD-ONEUSER-1`). The classification uses the
    // caster's real skill level, not rank 1.
    if let (SkillCastTarget::Doodad(obj_id), Some(skill)) =
        (target, data.systems.skills.skill(skill_id))
    {
        if let Some(doodad) = super::geometry::world_of(server, &me)
            .and_then(|world| world.object(obj_id))
            .and_then(|object| object.as_doodad().cloned())
        {
            let doodad_data = &data.systems.npcs.doodad;
            if !matches!(p.caster, SkillCaster::Mount { .. })
                && player.core().is_climbing()
                && doodad_data
                    .func_for_skill(doodad.data().func_group_id, skill_id)
                    .is_some_and(|func| doodad_data.forbids_climbing(func.func_key))
            {
                send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
                return;
            }
            let run = super::skill::new_skill_for(server, skill.clone(), Some(&me));
            if crate::systems::npcs::doodad::occupancy::refuses_start(server, &doodad, &me, &run) {
                tracing::debug!(
                    character = %player.data().unit.name,
                    skill_id,
                    doodad = obj_id,
                    "Client doodad skill refused: another unit is using it"
                );
                crate::systems::npcs::doodad::occupancy::send_already_interacting(&me);
                return;
            }
        }
    }
    // 1.2 doodad-use skills: the func's item requirement must be met before the cast starts.
    // The client has no pre-check for these (`link_equip_slot_id` -1) and only stops the cast
    // when `SCSkillStarted` carries a non-zero result; it plays the bar and animation otherwise.
    // A Mount caster's effect caster is the slave, so only a player caster acting on its own
    // behalf is gated here. `allows_skill` runs first: a disallowed skill must keep its
    // INVALID_TARGET answer instead of turning into an item refusal.
    if !matches!(p.caster, SkillCaster::Mount { .. }) {
        if let (SkillCastTarget::Doodad(obj_id), Some(skill)) =
            (target, data.systems.skills.skill(skill_id))
        {
            let doodad = super::geometry::world_of(server, &me)
                .and_then(|world| world.object(obj_id))
                .and_then(|object| object.as_doodad().cloned());
            if let Some(doodad) = doodad.filter(|doodad| {
                crate::systems::npcs::doodad::gathering::allows_skill(server, doodad, skill, &me)
            }) {
                if let Some(refusal) = crate::systems::npcs::doodad::item_gate::skill_item_refusal(
                    server, &doodad, skill, &me,
                ) {
                    tracing::debug!(
                        character = %player.data().unit.name,
                        skill_id,
                        doodad = obj_id,
                        result = refusal.result,
                        "Client doodad cast refused: the func's item requirement is not met"
                    );
                    if let Some(error) = refusal.error {
                        crate::systems::economy::inventory::send_error_message(
                            &player, error, 0, true,
                        );
                    }
                    send_cast_failed(
                        &player,
                        skill_id,
                        p.caster,
                        target,
                        p.skill_object,
                        refusal.result,
                        refusal.value,
                    );
                    return;
                }
            }
        }
    }
    let is_default = data.skills.is_default_skill(skill_id);
    let is_common = data.skills.is_common_skill(skill_id);
    let auto = player.data().unit.skill_state.auto_attack.clone();
    let is_auto = player.data().unit.is_auto_attack;
    // The client's battle pet AI (follow, auto target, auto-cast) and the pet bar send the pet's
    // skills with the mate as a plain `Unit` caster, not as `Mount`. A mate of this player casts
    // as itself; it never takes the owner's range, angle, GCD or auto-attack.
    let pet_caster = match p.caster {
        SkillCaster::Unit(id) if id != player.obj_id => super::geometry::world_of(server, &me)
            .and_then(|w| w.object(id))
            .filter(|o| o.as_mate().is_some()),
        _ => None,
    };
    if let Some(mate) = pet_caster {
        let (result_pet, value_pet) = cast_as_battle_pet(
            server,
            &player,
            &mate,
            skill_id,
            p.caster,
            &mut target,
            &p.skill_object,
        );
        result = result_pet;
        value = value_pet;
    } else if let SkillCaster::Mount { obj_id, .. } = p.caster {
        // Mount / slave skill
        let Some(skill) = template_skill(server, skill_id, 1) else {
            return;
        };
        let Some(caster) = super::geometry::world_of(server, &me).and_then(|w| w.object(obj_id))
        else {
            return;
        };
        if !super::mount_authority::may_cast_as(server, &player, &caster) {
            // Mount / slave skills are cast as a mate the player may use or a slave the player
            // owns or is attached to; anything else is a forged packet.
            tracing::warn!(
                character = %player.data().unit.name,
                skill_id,
                caster = p.caster.obj_id(),
                "Client cast as an object it does not own or ride refused"
            );
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
        if !super::mount_authority::may_use_vehicle_skill(server, &caster, skill_id) {
            // A vehicle caster authorizes only the skills on its own bar (and those its buffs
            // grant); any other id, such as an NPC / boss / GM skill, is not a mount cast.
            tracing::warn!(
                character = %player.data().unit.name,
                skill_id,
                caster = p.caster.obj_id(),
                "Client cast of a skill outside the vehicle's bar refused"
            );
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
        // The client names the exact `mount_skills` row it pressed; using it keeps the 1.2
        // duplicate skill ids apart (59 '물 퍼올리기' vs 226 '물 퍼올리기(견본)', both 15546)
        // and picks that row's rider / operator skill.
        let mount_skill_id = match p.caster {
            SkillCaster::Mount {
                mount_skill_template_id,
                ..
            } => mount_skill_template_id,
            _ => 0,
        };
        if !super::mount_authority::may_use_vehicle_skill_row(
            server,
            &caster,
            mount_skill_id,
            skill_id,
        ) {
            tracing::warn!(
                character = %player.data().unit.name,
                skill_id,
                mount_skill_id,
                caster = p.caster.obj_id(),
                "Client mount cast names a mount skill row outside the vehicle's bar refused"
            );
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
        if !super::mount_authority::may_operate_bar_skill(
            server,
            &player,
            &caster,
            mount_skill_id,
            skill_id,
        ) {
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
        // The client only offers a pet skill once the mate's level reaches its `ability_level`.
        if caster.as_mate().is_some() && !mate_level_allows(&caster, &skill) {
            tracing::debug!(
                character = %player.data().unit.name,
                skill_id,
                caster = p.caster.obj_id(),
                "Client mount cast refused: the mate's level is below the skill's level"
            );
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
        // StormShipLogic.TryBlockMountOrSlaveSkill (vehicles + ai storm buff)
        if let Some(slave) = caster.as_slave() {
            if super::mount_authority::RIDERS_ESCAPE_SKILLS.contains(&skill_id)
                && !super::mount_authority::may_use_rider_escape(server, &player, slave)
            {
                send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
                return;
            }
            if crate::systems::vehicles::ship_physics::storm_blocks_slave_skill(
                server, slave, skill_id,
            ) {
                // Otherwise the skill press can feel like "nothing happens" client-side.
                player.send(crate::packets::world::SCErrorMsgPacket::new(
                    crate::systems::economy::error_message::NOT_READY,
                    0,
                    true,
                ));
                let mut pkt =
                    SCSkillStartedPacket::new(skill_id, 0, p.caster, target, p.skill_object);
                pkt.set_skill_result(skill_result::NO_PERM)
                    .set_result_uint(0);
                player.send(pkt);
                return;
            }
            skill.state().vehicle_operator = Some(player.clone());
        }
        // The vehicle bar skill can carry a rider / operator skill (`mount_attached_skills`).
        // Its full use check belongs to the press that fires it: run the same checks
        // `unit_use_skill` would run before the slave skill casts, so a refusal (missing
        // reagent, cooldown, requirement, ...) leaves neither the slave animation nor its buff
        // behind (the Farm Wagon's eco fuel, 20291 -> 20292). On success the rider still runs
        // and consumes the item after the mount skill, as before.
        let rider_skill = data
            .systems
            .vehicles
            .mount_attached_skill(mount_skill_id, player.data().attached_point);
        let rider_target = (rider_skill != 0).then(|| {
            let current = player.data().unit.current_target;
            super::geometry::world_of(server, &me)
                .and_then(|w| w.object(current))
                .filter(WorldObject::is_unit)
                .unwrap_or_else(|| me.clone())
        });
        if let (rider_skill, Some(rider_target)) = (rider_skill, rider_target.as_ref()) {
            let (result, value) =
                skill::unit_use_skill_check(server, &me, rider_skill, rider_target);
            if result != skill_result::SUCCESS {
                tracing::debug!(
                    character = %player.data().unit.name,
                    skill_id,
                    rider_skill,
                    result,
                    "Client mount cast refused: the attached rider skill's use check failed"
                );
                send_cast_failed(
                    &player,
                    skill_id,
                    p.caster,
                    target,
                    p.skill_object,
                    result,
                    value,
                );
                return;
            }
        }
        let (r, v) = skill::use_skill(
            server,
            &skill,
            &caster,
            p.caster,
            &mut target,
            Some(p.skill_object.clone()),
            false,
        );
        result = r;
        result_ushort = skill.state().result_ushort;
        value = v;
        // Harpoon rope controller + MateGameData.GetMountAttachedSkills (vehicles subsystem)
        let mount_attached_skill = crate::systems::vehicles::on_mount_skill_used(
            server,
            &player,
            &caster,
            skill_id,
            mount_skill_id,
            r == skill_result::SUCCESS,
            &target,
        );
        // If no rider/operator skill is linked, we can stop here
        if mount_attached_skill == 0 {
            return;
        }
        // The rider/operator skill belongs to a successful mount cast. A refused mount skill
        // (e.g. NO_TARGET for a unit target on a BallisticPos cannon skill) must keep its
        // result: running the rider anyway would overwrite it with its own result and hide
        // the refusal from the client.
        if r == skill_result::SUCCESS {
            // The rider target was resolved before the mount cast and the pre-check used it.
            let rider_target = rider_target.unwrap_or_else(|| me.clone());
            result = skill::unit_use_skill(server, &me, mount_attached_skill, &rider_target);
        }
    } else if is_auto
        && auto
            .as_ref()
            .is_some_and(|a| a.skill.template.id == skill_id)
    {
        result = skill_result::SUCCESS;
    } else if costume_skill
        || (!data.skills.is_item_only_skill(skill_id)
            && (is_default || is_common)
            // An item caster is client input: a default or common skill with one takes the item
            // branch below, which only accepts an owned item whose own use skill this is. Otherwise
            // a forged `SkillCaster::Item` on a default skill (Recall, Kick) would pass the item-use
            // rules (no level-scaled mana for ability-less item skills) without owning any item.
            && !p.caster.is_item())
    {
        let Some(skill) = template_skill(server, skill_id, 1) else {
            return;
        };
        let (r, v) = skill::use_skill(
            server,
            &skill,
            &me,
            p.caster,
            &mut target,
            Some(p.skill_object.clone()),
            false,
        );
        result = r;
        result_ushort = skill.state().result_ushort;
        value = v;
        if result == skill_result::SUCCESS && skill_id < 5000 && p.caster.obj_id() == player.obj_id
        {
            player.data().unit.is_auto_attack = true;
            skill::start_auto_skill(server, &me, &skill);
        }
    } else if let SkillCaster::Item {
        item_id,
        item_template_id: wire_template_id,
        ..
    } = p.caster
    {
        let items = server.systems.skills.ext.items();
        // Resolve the template from the owned item: the wire template id is a client hint and
        // must never decide the use skill, the reagent or the consumed template.
        let Some((template_id, _)) = items.owned_item(server, &player, item_id) else {
            // A stale item id (a stack the server already merged, consumed or destroyed) is
            // the usual cause; a real client sends the id of a stack it still owns.
            if should_log_item_cast_refusal(player.character_id, "not owned") {
                tracing::warn!(
                    character = %player.data().unit.name,
                    skill_id,
                    item_id,
                    wire_template_id,
                    "Client item cast refused: the item is not in the character's containers"
                );
            }
            return;
        };
        let Some((use_skill_id, bind_on_pickup)) = items.item_use_skill(server, template_id) else {
            if should_log_item_cast_refusal(player.character_id, "no use skill") {
                tracing::warn!(
                    character = %player.data().unit.name,
                    skill_id,
                    item_id,
                    item_template_id = template_id,
                    "Client item cast refused: the item template has no use skill"
                );
            }
            return;
        };
        // `siege_items` situations (WP-SD3): the 1.2 client pre-checks them and shows the
        // row's USAGE text for 431; this is the server's defence in depth for a forged cast.
        // The refusal runs before `skill::use_skill`, so the item is not consumed.
        if crate::systems::housing::dominion::siege_items::refused(server, &player, template_id) {
            tracing::info!(
                character = %player.data().unit.name,
                item_template_id = template_id,
                "Client item cast refused: the siege item is not usable in this situation"
            );
            crate::systems::economy::inventory::send_error_message(
                &player,
                crate::systems::economy::error_message::CANNOT_USE_SIEGE_ITEM,
                0,
                true,
            );
            return;
        }
        let Some(skill) = template_skill(server, skill_id, 1) else {
            return;
        };
        // The native Teleport Book's Record (`11215`) and Rename (`16841`) dialogs use the owned
        // book (`4045`) as the caster regardless of what unit the player currently has targeted
        // (`#188`, r208022 `0x3938f950`).
        const RENAME_TELEPORT_LOCATION: u32 = 16841;
        let uses_teleport_book_dialog = template_id == TELEPORT_BOOK
            && p.caster.obj_id() == player.obj_id
            && matches!(target, SkillCastTarget::Unit(_))
            && ((skill_id == RECORD_TELEPORT_LOCATION
                && matches!(p.skill_object, SkillObject::SavePortalInfo { id: 0, .. }))
                || (skill_id == RENAME_TELEPORT_LOCATION
                    && matches!(p.skill_object, SkillObject::SavePortalInfo { id, .. } if id > 0)));
        if skill_id != use_skill_id
            && !uses_teleport_book_dialog
            && !(bind_on_pickup && bind_on_pickup_doodad_use(server, &player, &skill, target))
        {
            // Other item skills require their own matching item or the legacy doodad path.
            if should_log_item_cast_refusal(player.character_id, "not the use skill") {
                tracing::warn!(
                    character = %player.data().unit.name,
                    skill_id,
                    use_skill_id,
                    item_id,
                    item_template_id = template_id,
                    "Client item cast refused: the skill is not the item template's use skill"
                );
            }
            if data.skills.is_item_only_skill(skill_id) {
                send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            }
            return;
        }
        // `items.actability_requirement` (fishing rods): the 1.2 client refuses the use action
        // below the actability points of `items.actability_group_id` (`FUN_394e1a90`, shown by
        // `FUN_39428370(0x1fc)` as `actability_not_enough_point` 508). A forged cast is refused
        // before the source item is taken, so the item stays with the character.
        if crate::systems::economy::inventory::refuse_item_actability(server, &player, template_id)
        {
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
        // Continue with the server-resolved template: `skill::use_skill` validates and consumes
        // through it (item id, template and count), never through the client's hint.
        p.caster = match p.caster {
            SkillCaster::Item {
                obj_id,
                item_id,
                type1,
                type2,
                ..
            } => SkillCaster::Item {
                obj_id,
                item_id,
                item_template_id: template_id,
                type1,
                type2,
            },
            caster => caster,
        };
        let (r, v) = skill::use_skill(
            server,
            &skill,
            &me,
            p.caster,
            &mut target,
            Some(p.skill_object.clone()),
            false,
        );
        result = r;
        result_ushort = skill.state().result_ushort;
        value = v;
    } else if let Some(denied) = class_skill_denial(server, &player, skill_id) {
        // Ability-tree skills of an inactive tree, or never learned: the 1.2 client refuses
        // these locally (`URK_TRAINED_SKILL`), so only another client can send them.
        tracing::warn!(
            character = %player.data().unit.name,
            skill_id,
            result = denied,
            "Client cast of an inactive or unlearned ability skill refused"
        );
        result = denied;
    } else if let Some(t) = server
        .game_data
        .systems
        .skills
        .skill(skill_id)
        .filter(|t| t.ability_id != 0)
        .filter(|_| player.data().skills.skills.iter().any(|s| s.id == skill_id))
        .cloned()
    {
        // Only class skills run from the learned list; an ability-less skill in it (never
        // learnable) takes the client-source check below like any other unlearned skill.
        let skill = skill::new_skill_for(server, t, Some(&me));
        let (r, v) = skill::use_skill(
            server,
            &skill,
            &me,
            p.caster,
            &mut target,
            Some(p.skill_object.clone()),
            false,
        );
        result = r;
        result_ushort = skill.state().result_ushort;
        value = v;
    } else if skill_id > 0 && has_alternative_skill(server, &player, skill_id) {
        let rank = variant_skill_rank(server, &player, skill_id).unwrap_or(1);
        let Some(skill) = template_skill(server, skill_id, rank) else {
            return;
        };
        let (r, v) = skill::use_skill(
            server,
            &skill,
            &me,
            p.caster,
            &mut target,
            Some(p.skill_object.clone()),
            false,
        );
        result = r;
        result_ushort = skill.state().result_ushort;
        value = v;
    } else {
        // Doodad / quest-interaction skills are neither learned nor item skills: the normal
        // path for them (a missing template is reported by `template_skill`). Only skills the
        // static data hands to players (doodad interactions, crafts, NPC interactions, slash
        // commands, buff-granted and quest skills, ...) are accepted: NPC / boss / GM skills
        // are never a client cast.
        tracing::debug!("StartSkill: Id {skill_id}, undefined use type");
        let Some(skill) = template_skill(server, skill_id, 1) else {
            return;
        };
        // The guard-tower engraving (20866) and house plaque demolition (12945, `#191`) have no
        // standard source table; admit them only on their exact contextual target shape.
        const HOUSE_DEMOLISH_SKILL: u32 = 12945;
        let engraving = crate::systems::housing::dominion::runtime::is_engraving_cast(
            server, skill_id, &me, &p.caster, &target,
        );
        let house_demolish = skill_id == HOUSE_DEMOLISH_SKILL
            && matches!(target, SkillCastTarget::Unit(house_obj_id) if {
                super::geometry::world_of(server, &me)
                    .and_then(|w| w.unit(house_obj_id))
                    .and_then(|o| o.as_house().cloned())
                    .is_some_and(|h| h.data().unit.owner_id == player.character_id)
            });
        if skill_id == HOUSE_DEMOLISH_SKILL && !house_demolish {
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
        let client_command =
            super::source_authority::is_client_command(player.obj_id, target, skill_id);
        // 3.5 `SkillAuthority.CheckUnit`: the live target may offer the skill (NPC menu /
        // interaction set, mate / slave action, house / shipyard step, doodad phase).
        let target_offers =
            super::source_authority::target_offers_skill(server, &player, &skill.template, target);
        // 3.5 `activatedGeneralSkill`: a general skill switched on through `skill_active_types`
        // is a held skill even without a data source table entry.
        let activated_general = data
            .systems
            .skills
            .skill(skill_id)
            .is_some_and(|t| t.ability_id == 0)
            && player.data().skill_active_types.get(skill_id) == Some(1);
        if !engraving
            && !house_demolish
            && !client_command
            && !activated_general
            && !target_offers
            && (!data.skills.is_client_sourced_skill(skill_id)
                || !super::source_authority::allows_start(server, &player, &skill.template, target))
        {
            tracing::debug!(
                character = player.character_id,
                skill_id,
                "Client cast without an authorized player source refused"
            );
            send_cast_refused(&player, skill_id, p.caster, target, p.skill_object);
            return;
        }
        let (r, v) = skill::use_skill(
            server,
            &skill,
            &me,
            p.caster,
            &mut target,
            Some(p.skill_object.clone()),
            false,
        );
        result = r;
        result_ushort = skill.state().result_ushort;
        value = v;
    }
    if result == skill_result::SUCCESS
        && data
            .systems
            .skills
            .skill(skill_id)
            .is_some_and(|t| super::glider::is_glider_fold_skill(t))
    {
        // A fold ends the flight. This also covers a glider that expired / was destroyed
        // mid-flight: the client falls cleanly instead of the fold being refused.
        super::glider::end_flight(server, &me);
    }
    if result != skill_result::SUCCESS {
        if matches!(target, SkillCastTarget::Doodad(_)) {
            // A refused doodad use (a dungeon door among them) shows up in the log as the
            // `StartSkill` line alone otherwise; the client only gets the result code.
            tracing::info!(
                character = %player.data().unit.name,
                skill_id,
                result,
                value,
                doodad = target.obj_id(),
                "Client doodad skill refused"
            );
        } else {
            tracing::debug!(skill_id, result, value, "Client skill failed");
        }
        send_cast_failed_with_ushort(
            &player,
            skill_id,
            p.caster,
            target,
            p.skill_object,
            result,
            result_ushort,
            value,
        );
    }
}

/// The pet skill level gate: a mate casts a skill only once its level reaches the skill's
/// `ability_level` (Berserk 17284 needs 30, Guard Dog 17704 needs 40), as the client enforces.
fn mate_level_allows(mate: &WorldObject, skill: &SkillRef) -> bool {
    let level = mate.with_unit(|u| u.unit().level).unwrap_or(0);
    i32::from(level) >= skill.template.ability_level
}

/// A client cast whose caster is a mate of the player (`SkillCaster::Unit(mate)`): the battle
/// pet's AI casts and its bar. The skill runs as the mate (its own range / angle / GCD /
/// cooldowns; kill credit still goes to the owner through the mate-caster code). Only the
/// mate's default / base skill and the skills on its own bar are accepted, and only once the
/// mate's level reaches the skill's `ability_level` (the client's own gate).
fn cast_as_battle_pet(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    mate: &WorldObject,
    skill_id: u32,
    wire_caster: SkillCaster,
    target: &mut SkillCastTarget,
    skill_object: &SkillObject,
) -> (u8, u32) {
    let refuse = |reason: &str| {
        // The pet AI casts several times a second; a refusal is not worth a WARN per cast.
        tracing::debug!(
            character = %player.data().unit.name,
            skill_id,
            caster = mate.obj_id(),
            reason,
            "Client cast as a battle pet refused"
        );
        // The caller answers with `NO_PERM` like every other refused client cast.
        (skill_result::NO_PERM, 0)
    };
    if !super::mount_authority::may_cast_as(server, player, mate) {
        return refuse("not the player's mate");
    }
    let data = &server.game_data;
    let template_id = mate.with_unit(|u| u.unit().template_id).unwrap_or(0);
    let base_skill = data
        .systems
        .npcs
        .npc
        .template(template_id)
        .map_or(0, |t| t.base_skill_id.max(0) as u32);
    let allowed = (skill_id != 0 && skill_id == base_skill)
        || data.skills.is_default_skill(skill_id)
        || super::mount_authority::may_use_vehicle_skill(server, mate, skill_id);
    if !allowed || data.skills.is_item_only_skill(skill_id) {
        return refuse("skill is not on the pet's bar");
    }
    let Some(skill) = template_skill(server, skill_id, 1) else {
        return (skill_result::NO_PERM, 0);
    };
    if mate.as_mate().is_some_and(|mate| {
        !super::mount_authority::mate_skill_has_rider(player, mate, skill_id)
            && !super::source_authority::allow_missing(server, player, skill_id, "mate rider")
    }) {
        return refuse("mounted skill requires a rider");
    }
    if !mate_level_allows(mate, &skill) {
        return refuse("pet level below the skill's level");
    }
    super::skill::use_skill(
        server,
        &skill,
        mate,
        wire_caster,
        target,
        Some(skill_object.clone()),
        false,
    )
}

/// Answers a refused client cast with the started-skill packet carrying `result` / `value`.
fn send_cast_failed(
    player: &crate::world::PlayerRef,
    skill_id: u32,
    caster: SkillCaster,
    target: SkillCastTarget,
    object: SkillObject,
    result: u8,
    value: u32,
) {
    send_cast_failed_with_ushort(player, skill_id, caster, target, object, result, 0, value);
}

#[allow(clippy::too_many_arguments)]
fn send_cast_failed_with_ushort(
    player: &crate::world::PlayerRef,
    skill_id: u32,
    caster: SkillCaster,
    target: SkillCastTarget,
    object: SkillObject,
    result: u8,
    result_ushort: u16,
    value: u32,
) {
    let mut pkt = SCSkillStartedPacket::new(skill_id, 0, caster, target, object);
    pkt.set_skill_result(result)
        .set_result_ushort(result_ushort)
        .set_result_uint(value);
    player.send(pkt);
}

/// Answers a refused client cast with the started-skill packet carrying `NO_PERM`.
fn send_cast_refused(
    player: &crate::world::PlayerRef,
    skill_id: u32,
    caster: SkillCaster,
    target: SkillCastTarget,
    object: SkillObject,
) {
    send_cast_failed(
        player,
        skill_id,
        caster,
        target,
        object,
        skill_result::NO_PERM,
        0,
    );
}

#[cfg(test)]
#[path = "class_skill_authority_tests.rs"]
mod class_skill_authority_tests;

#[cfg(test)]
#[path = "ucc_item_authority_tests.rs"]
mod ucc_item_authority_tests;

/// 3.5 `SkillAuthority.CheckUnit` general-ability active type gate (`INVALID_SKILL` when
/// refused): an explicit `skill_active_types` override wins; without one a `default_skills`
/// row must itself be authored active (`skill_active_type_id == 1`).
fn general_skill_active_type_denial(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    skill_id: u32,
) -> Option<u8> {
    let template = server.game_data.systems.skills.skill(skill_id)?;
    if template.ability_id != 0 {
        return None;
    }
    let denied = {
        let c = player.data();
        match c.skill_active_types.get(skill_id) {
            Some(active_type) => active_type != 1,
            None => server
                .game_data
                .skills
                .default_skill(skill_id)
                .is_some_and(|d| d.skill_active_type_id != 1),
        }
    };
    denied.then_some(skill_result::INVALID_SKILL)
}

/// Why a client `CSStartSkill` of an ability-tree skill is refused (`None` = allowed).
///
/// A skill that belongs to an ability (`ability_id != 0`) can only be cast while that ability
/// is one of the character's three active ones (`INACTIVE_ABILITY`), and a skill that must be
/// learned (`need_learn`) only after the character learned it or a skill of the same ability
/// level (`INVALID_SKILL`). Skills with no ability (doodad / quest / item-driven and
/// buff-granted ones) are not ability-tree skills and stay unrestricted; item, mount and
/// default / common skills never reach this check, and GM commands cast through the server
/// skill API instead of this handler.
pub(super) fn class_skill_denial(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    skill_id: u32,
) -> Option<u8> {
    let t = server.game_data.systems.skills.skill(skill_id)?;
    if t.ability_id == 0 {
        return None;
    }
    let special = super::special_ability::is_special_ability(t.ability_id);
    let (active, learned, special_allowed) = {
        let c = player.data();
        (
            [c.ability1, c.ability2, c.ability3].contains(&t.ability_id),
            c.skills.skills.iter().any(|s| s.id == skill_id),
            !special || super::special_ability::can_use_skill(server, &c, t),
        )
    };
    if special {
        if !special_allowed {
            return Some(skill_result::INVALID_SKILL);
        }
    } else if !active {
        return Some(skill_result::INACTIVE_ABILITY);
    }
    if t.need_learn && !learned && !has_alternative_skill(server, player, skill_id) {
        return Some(skill_result::INVALID_SKILL);
    }
    None
}

/// 3.5 `SkillAuthority.HasSkill` minus the exact learned skill (checked by callers): buff
/// swaps (`buff_swap_skills` with the origin skill learned and buff active), buff-granted
/// skills (`buff_skills`), combo follow-ups, and hidden same-name variants.
fn has_alternative_skill(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    skill_id: u32,
) -> bool {
    let now = crate::world::now_ms();
    let (learned, active_buffs, combo_active) = {
        let mut c = player.data();
        let learned: Vec<u32> = c.skills.skills.iter().map(|s| s.id).collect();
        let active_buffs: Vec<u32> = c
            .unit
            .buffs
            .effects
            .iter()
            .filter(|e| !e.is_ended())
            .map(|e| e.template.id)
            .collect();
        let combo_active = c.skills.has_combo_followup(skill_id, now);
        (learned, active_buffs, combo_active)
    };
    let learned_contains = |id: u32| learned.contains(&id);
    if server
        .game_data
        .skills
        .buff_swaps(skill_id)
        .iter()
        .any(|swap| learned_contains(swap.origin_skill_id) && active_buffs.contains(&swap.buff_id))
    {
        return true;
    }
    if server
        .game_data
        .skills
        .client_context(skill_id)
        .is_some_and(|sources| sources.buffs.iter().any(|buff| active_buffs.contains(buff)))
    {
        return true;
    }
    if server.game_data.skills.is_combo_target(skill_id) {
        return combo_active;
    }
    is_variant_of_skill(server, player, skill_id)
}

/// `CharacterSkills.HasNamedVariant(skill)` (3.5 hidden alternate forms).
fn is_variant_of_skill(
    server: &GameServer,
    player: &crate::world::PlayerRef,
    skill_id: u32,
) -> bool {
    let data = &server.game_data.systems.skills;
    let Some(t) = data.skill(skill_id) else {
        return false;
    };
    // 3.5 `CharacterSkills.HasNamedVariant`: the skill book groups hidden alternate forms
    // with the same name, tree and level. General (0) / None (13) have no tree; visible
    // skills and unnamed rows never qualify.
    if t.ability_id == 0 || t.ability_id == 13 || t.show || t.name.is_empty() {
        return false;
    }
    let learned: Vec<u32> = player.data().skills.skills.iter().map(|s| s.id).collect();
    learned.into_iter().any(|id| {
        data.skill(id).is_some_and(|s| {
            s.ability_id == t.ability_id && s.ability_level == t.ability_level && s.name == t.name
        })
    })
}

/// `CSFireCastingSkillPacket`: releases a `CastingUseable` plot cast wait early or fires a
/// `CastingUseable` direct cast early (`CastTask.TryFireEarly`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSFireCastingSkillPacket {
    pub unit_id: u32,
    pub skill_tl_id: u16,
    pub plot_tl_id: u16,
}

impl ClientPacket for CSFireCastingSkillPacket {
    const NAME: &'static str = "CSFireCastingSkillPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            unit_id: s.read_bc()?,
            skill_tl_id: s.read_u16()?,
            plot_tl_id: s.read_u16()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            fire_casting(server, conn, self);
            Ok(())
        })
    }
}

fn fire_casting(server: &GameServer, conn: &mut GameConnection, p: CSFireCastingSkillPacket) {
    let Some(player) = conn.active_char.clone() else {
        return;
    };
    if player.obj_id != p.unit_id {
        return;
    }
    let now = crate::world::now_ms();
    let active_plot = player.data().unit.skill_state.active_plot.clone();
    if let Some(plot) = active_plot {
        if plot.0.caster().obj_id() == player.obj_id
            && plot.0.try_request_casting_use(p.plot_tl_id, now)
        {
            return;
        }
    }
    let me = WorldObject::from(&player);
    skill::try_fire_early_cast(server, &me, p.skill_tl_id, now);
}

/// `CSStopCastingPacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSStopCastingPacket {
    pub tl_id: u16,
    pub plot_tl_id: u16,
    pub obj_id: u32,
}

impl ClientPacket for CSStopCastingPacket {
    const NAME: &'static str = "CSStopCastingPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            tl_id: s.read_u16()?,
            plot_tl_id: s.read_u16()?,
            obj_id: s.read_bc()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            stop_casting(server, conn, self);
            Ok(())
        })
    }
}

fn stop_casting(server: &GameServer, conn: &mut GameConnection, p: CSStopCastingPacket) {
    let Some(player) = conn.active_char.clone() else {
        tracing::error!("CSStopCastingPacket without an active character (NullReferenceException)");
        return;
    };
    if player.obj_id != p.obj_id {
        tracing::debug!(
            "Player (ObjId {}) is trying to stop casting a skill on object {} using TlId {} and plotTlId {}",
            player.obj_id,
            p.obj_id,
            p.tl_id,
            p.plot_tl_id
        );
        return;
    }
    server.systems.skills.clear_queued_skill(player.obj_id);
    let me = WorldObject::from(&player);
    let mut plot_cancel = false;
    if p.plot_tl_id != 0 {
        let c = player.data();
        let state = &c.unit.skill_state;
        let matched = state
            .player_plots
            .iter()
            .chain(state.active_plot.as_ref())
            .find(|plot| plot.0.skill.tl_id() == p.plot_tl_id);
        if let Some(matched) = matched {
            matched.0.request_cancellation();
            for plot in &state.player_plots {
                if plot.0.cast_wait_ms(crate::world::now_ms()).is_some() {
                    plot.0.request_cancellation();
                }
            }
            plot_cancel = true;
        } else if state.active_plot.is_some() {
            drop(c);
            conn.send(&SCPlotCastingStoppedPacket {
                tl: p.plot_tl_id,
                duration: 0,
                last_event: 1,
            });
            conn.send(&SCPlotChannelingStoppedPacket {
                tl: p.plot_tl_id,
                duration: 0,
                last_event: 1,
            });
        }
    }
    if p.tl_id == 0 && plot_cancel {
        return;
    }
    let mut character = player.data();
    let slot = &mut character.unit.skill_state.skill_task;
    let Some(task) = slot.as_ref() else {
        if !plot_cancel {
            if p.tl_id == 0 && p.plot_tl_id != 0 {
                // The client repeats a cancel for a plot that has already ended (a burst of
                // ~30 per plot); the C# warned for each of them.
                tracing::debug!(
                    "Stop requested for an ended plot. Pid: {}, objId: {}",
                    p.plot_tl_id,
                    p.obj_id
                );
            } else {
                tracing::debug!(
                    "Stop requested, but no skill active? Tl: {}, Pid: {}, objId: {}",
                    p.tl_id,
                    p.plot_tl_id,
                    p.obj_id
                );
            }
        }
        return;
    };
    let active = task.skill.tl_id();
    if p.tl_id == 0 || active != p.tl_id {
        if p.tl_id != 0 {
            tracing::debug!(
                "Stop requested for another skill? Tl: {}, Pid: {}, ActiveTl: {active}",
                p.tl_id,
                p.plot_tl_id
            );
        }
        return;
    }
    // A matching player stop always ends the direct stage. `casting_cancelable` /
    // `channeling_cancelable` are not a permission for it: the r208022 senders (x2game
    // 0x3a66d0 / 0x3a67c0, one per direct timeline slot, called from the movement, input and
    // target-change paths) send 0x054 and then end their own timeline (0x3a6000) without
    // reading either flag, so the cast bar is already gone. Only ~70 of ~6,900 timed 1.2
    // skills set the flag (not Meteor Strike 15117, Mine Vein 10199 or any craft/regrade),
    // and refusing the stop let those casts finish after the player had moved away.
    let channel_doodad = match task.kind {
        SkillTaskKind::Cast => 0,
        SkillTaskKind::EndChanneling { channel_doodad } => channel_doodad,
    };
    let task = slot.take().expect("matched the active skill task");
    task.cancel.cancel();
    for plot in &character.unit.skill_state.player_plots {
        if plot.0.cast_wait_ms(crate::world::now_ms()).is_some() {
            plot.0.request_cancellation();
        }
    }
    drop(character);
    skill::stop(server, &task.skill, &me, channel_doodad);
}

/// `CSRemoveBuffPacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSRemoveBuffPacket {
    pub obj_id: u32,
    pub buff_index: u32,
    pub reason: u8,
}

impl ClientPacket for CSRemoveBuffPacket {
    const NAME: &'static str = "CSRemoveBuffPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            obj_id: s.read_bc()?,
            buff_index: s.read_u32()?,
            reason: s.read_u8()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(player) = conn.active_char.clone() else {
                return Ok(());
            };
            let me = WorldObject::from(&player);
            let remove = |o: &WorldObject, is_self: bool| -> bool {
                match buffs::get_buff(o, self.buff_index) {
                    None => false,
                    Some(b) => {
                        let full = buffs::full_template(server, &b.template);
                        if full.kind == 1 {
                            // The r208022 client ends an automatic dry glider landing with reason 9:
                            // trigger the glider's Landing event (`GliderLanding` 1238 /
                            // `PreparingGlider` 4622) when near dry ground before closing the buff (`#374`).
                            if is_self
                                && self.reason == 9
                                && full.gliding
                                && full.remove_on_land
                                && full.gliding_land_height > 0.0
                            {
                                let tf = o.transform();
                                let in_water = crate::systems::ai::collision::is_water(
                                    server,
                                    tf.instance_id,
                                    tf.x,
                                    tf.y,
                                    tf.z,
                                );
                                if !in_water {
                                    let ground_gap =
                                        crate::systems::ai::collision::ground_height_probe(
                                            server,
                                            tf.instance_id,
                                            tf.x,
                                            tf.y,
                                            tf.z,
                                            1.0,
                                            32.0,
                                        )
                                        .flatten()
                                        .map(|g| (tf.z - g).max(0.0));
                                    let max_gap = full.gliding_land_height
                                        + full.gliding_fall_speed_fast * 0.25
                                        + 0.25;
                                    if ground_gap.is_none_or(|gap| gap <= max_gap) {
                                        buffs::fire_unit_event(
                                            server,
                                            o.obj_id(),
                                            super::types::BuffEventTriggerKind::Landing,
                                            0,
                                        );
                                    }
                                }
                            }
                            buffs::exit(server, o, b.index, false);
                        }
                        true
                    }
                }
            };
            if player.obj_id == self.obj_id && remove(&me, true) {
                return Ok(());
            }
            // Pets (`MateManager.GetActiveMates(...).FirstOrDefault(x => x.Id == objId)`) and
            // vehicles (`SlaveManager.GetSlaveByObjId`): owned mates / slaves in the world.
            if let Some(o) =
                super::geometry::world_of(server, &me).and_then(|w| w.object(self.obj_id))
            {
                if o.as_mate()
                    .is_some_and(|m| m.data().owner_obj_id == player.obj_id)
                    || o.as_slave()
                        .is_some_and(|s| s.data().summoner_id == player.character_id)
                {
                    remove(&o, false);
                }
            }
            Ok(())
        })
    }
}

macro_rules! simple_handler {
    ($(#[$m:meta])* $name:ident { $($field:ident : $ty:ty = $read:ident),* $(,)? } => |$server:ident, $conn:ident, $p:ident| $body:block) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct $name {
            $(pub $field: $ty,)*
        }
        impl ClientPacket for $name {
            const NAME: &'static str = stringify!($name);
            fn read(s: &mut PacketStream) -> Result<Self> {
                Ok(Self { $($field: s.$read()?,)* })
            }
            fn handle<'a>(self, $server: &'a GameServer, $conn: &'a mut GameConnection) -> BoxFuture<'a, Result<()>> {
                let $p = self;
                Box::pin(async move { $body Ok(()) })
            }
        }
    };
}

simple_handler!(
    /// `CSLearnSkillPacket`.
    CSLearnSkillPacket { skill_id: u32 = read_u32 } => |server, conn, p| {
        if let Some(c) = conn.active_char.clone() {
            progress::learn_skill(server, &c, p.skill_id);
        }
    }
);

simple_handler!(
    /// `CSLearnBuffPacket`.
    CSLearnBuffPacket { buff_id: u32 = read_u32 } => |server, conn, p| {
        if let Some(c) = conn.active_char.clone() {
            progress::learn_buff(server, &c, p.buff_id);
        }
    }
);

simple_handler!(
    /// `CSResetSkillsPacket`.
    CSResetSkillsPacket { ability_id: u8 = read_u8, ausp: bool = read_bool } => |server, conn, p| {
        if let Some(c) = conn.active_char.clone() {
            progress::reset_skills(server, &c, p.ability_id);
        }
    }
);

simple_handler!(
    /// `CSSwapAbilityPacket`.
    CSSwapAbilityPacket { obj_id: u32 = read_bc, old_ability: u8 = read_u8, ability: u8 = read_u8, auap: bool = read_bool } => |server, conn, p| {
        if let Some(c) = conn.active_char.clone() {
            progress::swap_ability(server, &c, p.old_ability, p.ability);
        }
    }
);

simple_handler!(
    /// `CSSetForceAttackPacket`.
    CSSetForceAttackPacket { on: bool = read_bool } => |server, conn, p| {
        if let Some(c) = conn.active_char.clone() {
            combat::set_force_attack(server, &WorldObject::from(&c), p.on);
        }
    }
);

simple_handler!(
    /// `CSCreateSkillControllerPacket` (logged only, as in the C#).
    CSCreateSkillControllerPacket { obj_id: u32 = read_bc, sc_type: u8 = read_u8, fall_damage_immune: bool = read_bool } => |_server, _conn, p| {
        tracing::debug!("CSCreateSkillController objId={} scType={} fallDamageImmune={}", p.obj_id, p.sc_type, p.fall_damage_immune);
    }
);

simple_handler!(
    /// `CSBuyPriestBuffPacket` (logged only, as in the C#).
    CSBuyPriestBuffPacket { priest_buff_id: u32 = read_u32, npc_unit_id: u32 = read_bc } => |_server, _conn, p| {
        tracing::warn!("BuyPriestBuff, PriestBuffId: {}, NpcUnitId: {}", p.priest_buff_id, p.npc_unit_id);
    }
);

/// `CSSkillControllerStatePacket` (`scType == 0`: rope length / teared / cutouted).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CSSkillControllerStatePacket {
    pub obj_id: u32,
    pub sc_type: u8,
    pub rope: Option<(f32, bool, bool)>,
}

impl ClientPacket for CSSkillControllerStatePacket {
    const NAME: &'static str = "CSSkillControllerStatePacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        let obj_id = s.read_bc()?;
        let sc_type = s.read_u8()?;
        let rope = if sc_type == 0 {
            Some((s.read_f32()?, s.read_bool()?, s.read_bool()?))
        } else {
            None
        };
        Ok(Self {
            obj_id,
            sc_type,
            rope,
        })
    }

    fn handle<'a>(
        self,
        _server: &'a GameServer,
        _conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            tracing::debug!(
                "CSSkillControllerState objId={} scType={} {:?}",
                self.obj_id,
                self.sc_type,
                self.rope
            );
            // ShipHarpoonRopeController.TryApplySkillControllerState (vehicles subsystem)
            if let (Some((len, teared, cutouted)), Some(p)) = (self.rope, _conn.active_char.clone())
            {
                crate::systems::vehicles::harpoon::try_apply_skill_controller_state(
                    _server,
                    &p,
                    self.obj_id,
                    len,
                    teared,
                    cutouted,
                );
            }
            Ok(())
        })
    }
}

/// `CSChangeTargetPacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSChangeTargetPacket {
    pub target_id: u32,
}

impl ClientPacket for CSChangeTargetPacket {
    const NAME: &'static str = "CSChangeTargetPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            target_id: s.read_bc()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(c) = conn.active_char.clone() else {
                return Ok(());
            };
            let me = WorldObject::from(&c);
            let target = if self.target_id > 0 {
                super::geometry::world_of(server, &me)
                    .and_then(|w| w.unit(self.target_id))
                    .map_or(0, |u| u.obj_id())
            } else {
                0
            };
            c.data().unit.current_target = target;
            broadcast(
                server,
                &me,
                &SCTargetChangedPacket {
                    obj_id: c.obj_id,
                    target_obj_id: target,
                },
                true,
            );
            Ok(())
        })
    }
}
