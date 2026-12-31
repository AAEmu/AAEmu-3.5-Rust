//! The quest subsystem's implementations of the other subsystems' hooks, and the
//! [`QuestHooks`] the quest code itself calls:
//!
//! * [`QuestsForSkills`]: `skills::ext::QuestSkillHooks` (item use / aggro / engage-combat
//!   quest events, quest state checks, quest area spheres, `AcceptQuestEffect`,
//!   `CinemaEffect`);
//! * [`QuestsForNpcs`]: `npcs::hooks::QuestsBridge` (kill credit + kill experience, doodad
//!   quests, quest sphere events);
//! * [`GameQuestHooks`]: the quest code's view of the world. The skills (`AddExp`,
//!   `ChangeGamePoints`, `ChangeLabor`, `UseSkill`, `SetFaction`, aggro ranking), social
//!   (`AddCrime`, team members) parts call those subsystems directly; the item / money / mail
//!   parts are forwarded to the economy subsystem's `QuestHooks` installed in
//!   `server.systems.quests.economy_hooks` (trait defaults until then).
//!
//! Installed by [`install`] from `System::start`.

use std::sync::Arc;

use crate::models::character::Character;
use crate::models::item::Item;
use crate::server::GameServer;
use crate::systems::instances::encounters::registry as encounters;
use crate::systems::npcs::hooks::QuestsBridge;
use crate::systems::npcs::sphere_quest::{QuestComponentInfo, SphereQuest as NpcSphereQuest};
use crate::systems::skills::data::{EffectKind, EffectTemplate};
use crate::systems::skills::effects::EffectArgs;
use crate::systems::skills::ext::QuestSkillHooks;
use crate::systems::skills::geometry::Target;
use crate::systems::skills::types::SkillCaster;

use crate::world::{NpcRef, PlayerRef, WorldObject};

use super::hooks::{DefaultQuestHooks, QuestHooks};
use super::model::ItemCreationDefinition;
use super::spheres::SphereQuest;

/// Installs this subsystem's hook implementations (keeps an already installed economy
/// forwarder).
pub fn install(server: &GameServer) {
    install_economy(server);
    server
        .systems
        .skills
        .ext
        .quests
        .install(Arc::new(QuestsForSkills));
    server
        .systems
        .npcs
        .hooks
        .quests
        .install(Arc::new(QuestsForNpcs));
    server
        .systems
        .quests
        .hooks
        .install(Arc::new(GameQuestHooks));
}

/// `Inventory.GetItemById(id)` of a character: (template id, count).
pub fn inventory_item(player: &PlayerRef, item_id: u64) -> Option<(u32, i32)> {
    let c = player.data();
    for st in crate::models::container::slot_type::ALL {
        let Some(container) = c.inventory.get(st) else {
            continue;
        };
        let g = container
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(i) = g.get_item_by_id(item_id) {
            return Some((i.template_id, i.count));
        }
    }
    None
}

/// `Character.ItemUse(itemId)`: `Events.OnItemUse` for an item with a positive count.
pub fn item_use(server: &GameServer, player: &PlayerRef, item_id: u64) {
    if let Some((template_id, count)) = inventory_item(player, item_id) {
        if count > 0 {
            super::events::on_item_use(server, player, template_id);
        }
    }
}

/// `skills::ext::QuestSkillHooks` of the quest subsystem.
pub struct QuestsForSkills;

impl QuestSkillHooks for QuestsForSkills {
    fn item_use(&self, server: &GameServer, player: &PlayerRef, item_id: u64) {
        item_use(server, player, item_id);
    }

    fn item_use_template(&self, server: &GameServer, player: &PlayerRef, template_id: u32) {
        super::events::on_item_use(server, player, template_id);
    }

    fn on_aggro(&self, server: &GameServer, player: &PlayerRef, npc: &NpcRef) {
        super::events::on_aggro(server, player, npc);
    }

    fn engage_combat_quest(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        quest_id: u32,
        npc_obj_id: u32,
    ) {
        let (completed, active) = {
            let c = player.data();
            (
                super::events::has_quest_completed_in(&c, quest_id),
                super::events::has_quest_in(&c, quest_id),
            )
        };
        if !completed && !active {
            super::events::add_quest_from_npc(server, player, quest_id, npc_obj_id);
        }
    }

    fn quest_completed(&self, _server: &GameServer, player: &PlayerRef, quest_id: u32) -> bool {
        super::events::has_quest_completed_in(&player.data(), quest_id)
    }

    fn quest_step(&self, _server: &GameServer, player: &PlayerRef, quest_id: u32) -> Option<u8> {
        player
            .data()
            .quests
            .active
            .iter()
            .find(|q| q.template_id == quest_id)
            .map(|q| q.step)
    }

    fn inside_area_sphere(
        &self,
        server: &GameServer,
        sphere_id: u32,
        value2: u32,
        pos: (f32, f32, f32),
    ) -> bool {
        server.systems.quests.spheres.inside_requirement_sphere(
            &server.game_data.systems.quests,
            sphere_id,
            value2,
            pos,
        )
    }

    fn inside_item_quest_sphere(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        item_template_id: u32,
        sphere_id: u32,
        value2: u32,
        pos: (f32, f32, f32),
    ) -> bool {
        let data = &server.game_data.systems.quests;
        let spheres = &server.systems.quests.spheres;
        if spheres.inside_requirement_sphere(data, sphere_id, value2, pos) {
            return true;
        }
        let components = {
            let c = player.data();
            super::events::active_components_with_use_item(&c, data, item_template_id)
        };
        components.into_iter().any(|component_id| {
            spheres
                .quest_spheres(component_id)
                .iter()
                .any(|sphere| sphere.contains(pos))
        })
    }

    fn apply_effect(
        &self,
        server: &GameServer,
        _kind: EffectKind,
        template: &EffectTemplate,
        args: &EffectArgs<'_>,
    ) -> bool {
        match template {
            EffectTemplate::AcceptQuest { quest_id, .. } => {
                tracing::trace!("AcceptQuestEffect");
                // Only allow Characters to start quests
                let Target::Obj(target) = &args.target else {
                    tracing::debug!("No target character given");
                    return true;
                };
                let Some(character) = target.as_player() else {
                    tracing::debug!("No target character given");
                    return true;
                };
                // Quest-starter items use the explicit item/quest relation; other item
                // effects retain the effect's own quest id.
                let item = match args.caster_caster {
                    SkillCaster::Item {
                        item_template_id, ..
                    } => Some((
                        item_template_id,
                        server
                            .game_data
                            .items
                            .template(item_template_id)
                            .is_some_and(|t| {
                                t.impl_id == crate::data::items::item_impl::ACCEPT_QUEST
                            }),
                    )),
                    _ => None,
                };
                super::events::accept_quest_effect(server, character, *quest_id, item);
                true
            }
            EffectTemplate::Cinema { cinema_id, .. } => {
                tracing::trace!("CinemalEffect");
                if let Target::Obj(target) = &args.target {
                    if target.as_npc().is_some() && encounters::broadcasts_room_cinema(*cinema_id) {
                        // Sharpwind Mines and Howling Abyss cast their final-room cue on an NPC.
                        // Play it for characters in the same room on this instance.
                        if let Some(world) = server.world.world_of(target) {
                            let origin = world.world_pos_rot(target);
                            // Scan all characters on the instance (not only the 3x3 region grid):
                            // Sharpwind's Okape trigger sphere 1968 reaches ~69 m south of Okape
                            // (12188), two regions away from the boss's spawn.
                            for player in world.all_characters() {
                                let pos = world.world_pos_rot(&WorldObject::from(&player));
                                if (pos.x - origin.x).hypot(pos.y - origin.y) <= 100.0
                                    && (pos.z - origin.z).abs() <= 8.0
                                {
                                    super::events::play_cinema(server, &player, *cinema_id);
                                }
                            }
                        }
                    } else if let Some(character) = target.as_player() {
                        // Hieronimus, Akmit and Metamoze (Kroloal Cradle, `id_264_01`) reach the
                        // players of their room through area skills that need a playback cue.
                        if encounters::plays_cinema_directly(*cinema_id) {
                            super::events::play_cinema(server, character, *cinema_id);
                        } else {
                            super::events::request_cinema(server, character, *cinema_id);
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }
}

/// The quest subsystem's [`SphereQuest`] for the npcs subsystem's copy of the same area.
fn quest_sphere(s: &NpcSphereQuest) -> SphereQuest {
    SphereQuest {
        zone_id: s.zone_id,
        world_id: s.world_id.clone(),
        quest_id: s.quest_id,
        component_id: s.component_id,
        radius: s.radius,
        xyz: (s.xyz[0], s.xyz[1], s.xyz[2]),
        polygon: None,
    }
}

/// `npcs::hooks::QuestsBridge` of the quest subsystem.
pub struct QuestsForNpcs;

impl QuestsBridge for QuestsForNpcs {
    fn has_quest(&self, _server: &GameServer, player: &PlayerRef, quest_id: u32) -> bool {
        super::events::has_quest(player, quest_id)
    }

    fn is_quest_completed(&self, _server: &GameServer, player: &PlayerRef, quest_id: u32) -> bool {
        super::events::has_quest_completed_in(&player.data(), quest_id)
    }

    fn start_quest(&self, server: &GameServer, player: &PlayerRef, quest_id: u32) -> bool {
        super::events::add_quest(server, player, quest_id, false) == Some(true)
    }

    fn on_interaction(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        interaction: u32,
        target: &WorldObject,
    ) {
        let (template_id, phase) = target.as_doodad().map_or((0, 0), |doodad| {
            let d = doodad.data();
            (d.template_id, d.func_group_id)
        });
        super::events::on_world_interaction(
            server,
            player,
            player,
            template_id,
            interaction as i32,
            phase,
        );
    }

    fn on_npc_died(&self, server: &GameServer, npc: &NpcRef) {
        let npc_id = npc.data().unit.template_id;
        let instance = WorldObject::from(npc).transform().instance_id;
        super::events::on_guard_npc_removed(server, npc.obj_id, npc_id, instance);
    }

    fn on_npc_killed_by(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        npc: &NpcRef,
        killer: Option<&WorldObject>,
    ) {
        super::events::on_npc_killed_by(server, player, npc, killer);
    }

    fn on_npc_scripted_kill(&self, server: &GameServer, player: &PlayerRef, npc: &NpcRef) {
        super::events::on_npc_scripted_kill(server, player, npc);
    }

    fn add_exp(&self, server: &GameServer, player: &PlayerRef, exp: i32, _target_obj_id: u32) {
        crate::systems::skills::progress::add_exp(server, player, exp, true);
    }

    fn quest_component(
        &self,
        server: &GameServer,
        component_id: u32,
    ) -> Option<QuestComponentInfo> {
        let data = &server.game_data.systems.quests;
        let c = data.component(component_id)?;
        let accept_sphere = data.acts_in_component(component_id).iter().any(|&a| {
            matches!(
                data.acts[a].kind,
                super::templates::ActKind::ConAcceptSphere { .. }
            )
        });
        Some(QuestComponentInfo {
            quest_id: c.quest_id,
            accept_sphere,
        })
    }

    fn can_trigger_sphere(&self, server: &GameServer, sphere_id: u32, unit: &WorldObject) -> bool {
        let Some(p) = unit.as_player() else {
            return true;
        };
        let or_unit_reqs = server
            .game_data
            .systems
            .quests
            .spheres
            .get(&sphere_id)
            .is_some_and(|s| s.or_unit_reqs);
        super::events::with_quests(server, p, None, |ctx| {
            ctx.can_trigger_sphere(sphere_id, or_unit_reqs)
        })
        .unwrap_or(false)
    }

    fn on_enter_quest_starter_sphere(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        quest_template_id: u32,
        sphere_id: u32,
        _sphere: &NpcSphereQuest,
        _last_check: [f32; 3],
    ) {
        super::events::on_enter_quest_starter_sphere(server, player, quest_template_id, sphere_id);
    }

    fn on_enter_sphere(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        _quest_template_id: u32,
        sphere: &NpcSphereQuest,
        _last_check: [f32; 3],
    ) {
        super::events::on_enter_sphere(server, player, quest_sphere(sphere));
    }

    fn on_exit_sphere(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        _quest_template_id: u32,
        sphere: &NpcSphereQuest,
        _last_check: [f32; 3],
    ) {
        super::events::on_exit_sphere(server, player, quest_sphere(sphere));
    }

    fn do_report_events(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        quest_id: u32,
        npc_obj_id: u32,
        doodad_obj_id: u32,
        selective: i32,
    ) {
        super::events::on_server_report(
            server,
            player,
            quest_id,
            npc_obj_id,
            doodad_obj_id,
            selective,
        );
    }
}

/// `Npc.GetAggroRatingInPercent(objId)`: delegates to the skills combat implementation
/// (owner/mate aggregation, descending total, empty table -> 0, absent owner -> 100).
pub fn aggro_rating_percent(server: &GameServer, npc: &NpcRef, obj_id: u32) -> f32 {
    crate::systems::skills::combat::aggro_rating_in_percent(server, &WorldObject::from(npc), obj_id)
}

/// The [`QuestHooks`] of the running server. The item / money / mail methods forward to
/// `server.systems.quests.economy_hooks` (the economy subsystem installs its `QuestHooks`
/// there; the trait defaults until then).
pub struct GameQuestHooks;

fn economy(server: &GameServer) -> Arc<dyn QuestHooks> {
    server
        .systems
        .quests
        .economy_hooks
        .get()
        .unwrap_or_else(|| Arc::new(DefaultQuestHooks))
}

impl QuestHooks for GameQuestHooks {
    fn add_exp(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        exp: i32,
        should_add_ability_exp: bool,
    ) {
        use crate::systems::skills::progress;
        let Some(gain) = progress::add_exp_locked(server, c, exp, should_add_ability_exp) else {
            return;
        };
        if let Some(p) = player {
            progress::send_exp_changed(p, &gain);
            let p = p.clone();
            super::events::after_unlock(server, c.id, move |s| {
                progress::add_exp_world_tail(s, &p, &gain)
            });
        }
    }

    fn change_money(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        amount: i32,
    ) {
        economy(server).change_money(server, player, c, amount);
    }

    fn change_game_points(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        kind: u8,
        amount: i32,
    ) {
        use crate::systems::skills::progress;
        let packet = progress::change_game_points_locked(c, kind, amount);
        if let (Some(p), Some(packet)) = (player, packet) {
            let gained = packet.amount;
            p.send(packet);
            // Deferred by the achievement hooks until the quest operation's locks are released.
            progress::report_life_points_gained(server, p, kind, gained);
            if gained > 0 {
                match kind {
                    progress::GAME_POINT_HONOR => {
                        super::events::on_gain_honor_point(server, p, gained)
                    }
                    progress::GAME_POINT_VOCATION => {
                        super::events::on_gain_living_point(server, p, gained)
                    }
                    progress::GAME_POINT_LEADERSHIP => {
                        progress::report_leadership_gained(server, p, c.leadership_point)
                    }
                    _ => {}
                }
            }
        }
    }

    fn grant_quest_honor(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        amount: i32,
    ) {
        use crate::systems::skills::progress::{self, HonorSource};
        // `World.HonorRate`, the same rate `GiveHonorPoint` applies, then the Quest pair.
        let rate = server.config.get().world.honor_rate;
        let base = (rate * f64::from(amount)).round_ties_even() as i32;
        let packet = progress::grant_honor_locked(c, HonorSource::Quest, base);
        if let (Some(p), Some(packet)) = (player, packet) {
            let gained = packet.amount;
            p.send(packet);
            if gained > 0 {
                super::events::on_gain_honor_point(server, p, gained);
            }
        }
    }

    fn change_labor(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        amount: i16,
        actability_id: i32,
    ) {
        use crate::systems::skills::progress;
        let Some((packet, gain)) = progress::change_labor_locked(server, c, amount, actability_id)
        else {
            return;
        };
        let Some(p) = player else {
            return;
        };
        if let Some(gain) = gain {
            progress::send_exp_changed(p, &gain);
            let pc = p.clone();
            super::events::after_unlock(server, c.id, move |s| {
                progress::add_exp_world_tail(s, &pc, &gain)
            });
        }
        let actual = packet.amount;
        let action = packet.action;
        p.send(packet);
        progress::report_labor_spent(server, p, actual);
        if actual < 0 {
            super::events::on_labor_spent(server, p, -actual, action.max(0) as u32);
        }
    }

    fn add_crime(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        points: i16,
    ) {
        let (packet, change) = crate::systems::social::crime::add_crime(
            server,
            c,
            points,
            chrono::Utc::now().timestamp_millis(),
        );
        if let Some(p) = player {
            p.send(packet);
            // Wanted / crime buffs added by the crime point setter, then the faction change the
            // threshold asks for (`SetFaction(Pirate)` or the infamy-0 pardon; it needs the
            // world, so it runs after the lock is released).
            let p = p.clone();
            super::events::after_unlock(server, c.id, move |s| {
                crate::systems::social::faction::apply_crime_faction_change(s, &p, change);
                crate::systems::dispatch_buff_events(s, &WorldObject::from(&p))
            });
        }
        // Offline (a quest reward stored while the character is away): the crime points are
        // saved; the faction is left for `CSSelectCharacter` like the offline crime path
        // (`add_offline_crime_points`), so the conversion gets the live player, the broadcast
        // and the guild / party side effects.
    }

    fn acquire_default_item(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        task: u8,
        template_id: u32,
        count: i32,
        grade_id: u8,
    ) -> bool {
        economy(server).acquire_default_item(server, player, c, task, template_id, count, grade_id)
    }

    fn try_equip_new_backpack(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        task: u8,
        template_id: u32,
        count: i32,
        grade_id: u8,
    ) -> bool {
        economy(server).try_equip_new_backpack(
            server,
            player,
            c,
            task,
            template_id,
            count,
            grade_id,
        )
    }

    fn consume_item(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        task: u8,
        template_id: u32,
        count: i32,
        preferred_item_id: Option<u64>,
    ) -> i32 {
        economy(server).consume_item(
            server,
            player,
            c,
            task,
            template_id,
            count,
            preferred_item_id,
        )
    }

    fn send_quest_reward_mails(
        &self,
        server: &GameServer,
        player: Option<&PlayerRef>,
        c: &mut Character,
        quest_template_id: u32,
        items: &[ItemCreationDefinition],
        copper: i32,
    ) -> usize {
        economy(server).send_quest_reward_mails(server, player, c, quest_template_id, items, copper)
    }

    fn is_auto_equip_trade_pack(&self, server: &GameServer, template_id: u32) -> bool {
        economy(server).is_auto_equip_trade_pack(server, template_id)
    }

    fn can_replace_glider_in_backpack_slot(&self, server: &GameServer, c: &Character) -> bool {
        economy(server).can_replace_glider_in_backpack_slot(server, c)
    }

    fn summon_mate_level(&self, server: &GameServer, item: &Item) -> Option<u8> {
        economy(server).summon_mate_level(server, item)
    }

    fn use_skill(
        &self,
        server: &GameServer,
        caster: &WorldObject,
        skill_id: u32,
        target: &WorldObject,
    ) {
        crate::systems::skills::skill::unit_use_skill(server, caster, skill_id, target);
    }

    fn set_npc_faction(&self, server: &GameServer, npc: &NpcRef, faction_id: u32) {
        crate::systems::skills::combat::set_faction(server, &WorldObject::from(npc), faction_id);
    }

    fn team_members(&self, server: &GameServer, player: &PlayerRef) -> Vec<PlayerRef> {
        server
            .systems
            .social
            .teams
            .team_by_obj_id(player.obj_id)
            .map(|t| {
                t.members
                    .iter()
                    .flatten()
                    .map(|m| m.character.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn npc_aggro_rating_percent(&self, server: &GameServer, npc: &NpcRef, obj_id: u32) -> f32 {
        aggro_rating_percent(server, npc, obj_id)
    }

    fn daily_account_login(&self, server: &GameServer, account_id: u32, day: chrono::NaiveDate) {
        // TimedRewardsManager.DoDailyAccountLogin (systems::services; DB work as a task)
        let (Some(srv), Ok(rt)) = (server.self_arc(), tokio::runtime::Handle::try_current()) else {
            return;
        };
        rt.spawn(async move {
            crate::systems::services::timed_rewards::do_daily_account_login_on(
                &srv, account_id, day,
            )
            .await;
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Economy hooks (item quest events, loot / cash shop quest checks)
// ---------------------------------------------------------------------------------------------

/// The quest subsystem's implementations of the economy hooks: `QuestItemHooks`
/// (`Inventory.OnAcquiredItem` / `OnConsumedItem` / `OnItemManuallyDestroyed`,
/// `Character.ItemUse`), `LootQuestHooks` and `CashShopQuestHooks`.
pub struct QuestsForEconomy;

/// Installs the quest subsystem's implementations of the economy hooks.
pub fn install_economy(server: &GameServer) {
    let e = &server.systems.economy;
    let me = Arc::new(QuestsForEconomy);
    e.hooks.quests.install(me.clone());
    e.loot.hooks.quests.install(me.clone());
    e.cash_shop.quests.install(me);
}

impl crate::systems::economy::hooks::QuestItemHooks for QuestsForEconomy {
    fn on_items_acquired(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        template_id: u32,
        count: i32,
    ) {
        super::events::on_items_acquired(server, player, template_id, count);
    }

    fn on_items_consumed(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        template_id: u32,
        count: i32,
    ) {
        super::events::on_items_consumed(server, player, template_id, count);
    }

    fn on_quest_item_manually_destroyed(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        item: &Item,
        loot_quest_id: u32,
    ) {
        super::events::on_quest_item_manually_destroyed(
            server,
            player,
            item.template_id,
            loot_quest_id,
        );
    }

    fn on_item_use(&self, server: &GameServer, player: &PlayerRef, template_id: u32) {
        super::events::on_item_use(server, player, template_id);
    }
}

impl crate::systems::economy::looting::LootQuestHooks for QuestsForEconomy {
    fn has_quest(&self, _server: &GameServer, player: &PlayerRef, quest_id: u32) -> bool {
        super::events::has_quest(player, quest_id)
    }

    fn can_loot_quest_item(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        item_template_id: u32,
        quest_id: u32,
    ) -> bool {
        super::events::can_loot_quest_item(server, player, item_template_id, quest_id)
    }
}

impl crate::systems::economy::cash_shop::CashShopQuestHooks for QuestsForEconomy {
    fn has_quest_completed(&self, _server: &GameServer, player: &PlayerRef, quest_id: u32) -> bool {
        super::events::has_quest_completed_in(&player.data(), quest_id)
    }
}

/// Shipped escort guards whose `FollowPath` component uses a one-way + return-retrace
/// `QuestEscortPath` instead of a looping patrol (`#325`/`#326`).
pub(crate) fn uses_escort_path(component: &super::templates::QuestComponentTemplate) -> bool {
    component.npc_ai_id == super::model::npc_ai::FOLLOW_PATH
        && matches!(
            (
                component.quest_id,
                component.id,
                component.npc_id,
                component.ai_path_name.as_str(),
            ),
            (3656, 15273, 9846, "AIPath_141_clay02_580") | (1313, 6547, 3138, "q1313_anci")
        )
}

/// True when `component` claims exclusive quest follow/escort control over an NPC (`#162`/`#325`).
pub(crate) fn controls_escort(component: &super::templates::QuestComponentTemplate) -> bool {
    component.npc_ai_id == super::model::npc_ai::FOLLOW_UNIT || uses_escort_path(component)
}

/// Execute authored component NPC behavior after releasing the quest owner's lock.
/// Keep this on the deferred path: `with_quests` also drops ops before calling it, so
/// callback-bearing spawners can enter item scope -> spawn lock without character inversion.
pub(crate) fn run_npc_component(
    server: &GameServer,
    player: &PlayerRef,
    quest_handle: super::state::QuestHandle,
    component: &super::templates::QuestComponentTemplate,
) {
    use super::model::{acceptor, npc_ai};
    let me = WorldObject::from(player.clone());
    let Some(world) = server.world.world_of(&me) else {
        return;
    };
    if component.npc_spawner_id > 0 {
        let manager = server.systems.npcs.spawns.get_or_create(&world);
        for spawner in manager.get_npc_spawner(component.npc_spawner_id) {
            if spawner.spawned_npcs().values().all(|v| v.is_empty()) {
                spawner.force_spawn(server, 0);
            }
        }
    }
    if controls_escort(component) {
        let (preferred_obj_id, already_bound) = {
            let c = player.data();
            let q = c.quest_state.quest(quest_handle);
            let preferred = q
                .and_then(|q| {
                    q.component_npc_sources
                        .get(&component.id)
                        .copied()
                        .filter(|&id| id != 0)
                        .or_else(|| {
                            (q.acceptor_type == acceptor::NPC
                                && q.acceptor_id == component.npc_id
                                && q.accepted_npc_obj_id != 0)
                                .then_some(q.accepted_npc_obj_id)
                        })
                })
                .unwrap_or(0);
            let bound = q.and_then(|q| q.follow_npcs.get(&component.id).copied());
            (preferred, bound)
        };
        if let Some((bound_obj, _)) = already_bound {
            if server
                .systems
                .ai
                .ais
                .inspect(bound_obj, |ai| {
                    ai.owns_quest_follow(player.character_id, component.quest_id)
                })
                .unwrap_or(false)
            {
                return;
            }
        }
        let npc = if preferred_obj_id != 0 {
            world.npc(preferred_obj_id)
        } else {
            world.npc_by_template_id(component.npc_id)
        };
        let Some(npc) = npc else {
            return;
        };
        let escort_path = if uses_escort_path(component) {
            let pts = server
                .systems
                .ai
                .paths
                .load_ai_path_points(&component.ai_path_name);
            if pts.len() < 2 {
                if server
                    .systems
                    .ai
                    .first_missing_path(&component.ai_path_name)
                {
                    tracing::warn!(
                        "Quest escort path unavailable: {} for npc template {}",
                        component.ai_path_name,
                        component.npc_id
                    );
                }
                return;
            }
            Some((*pts).clone())
        } else {
            None
        };
        let owner_char_id = player.character_id;
        let quest_id = component.quest_id;
        let started = crate::systems::ai::manager::run_now(server, npc.obj_id, move |ctx| {
            ctx.try_start_quest_follow(owner_char_id, quest_id, me, escort_path)
        })
        .unwrap_or(false);
        if started {
            let mut c = player.data();
            if let Some(q) = c.quest_state.quest_mut(quest_handle) {
                q.follow_npcs
                    .insert(component.id, (npc.obj_id, component.npc_id));
            }
        }
        return;
    }
    let Some(npc) = world.npc_by_template_id(component.npc_id) else {
        return;
    };
    let kind = component.npc_ai_id;
    let path = component.ai_path_name.clone();
    let npc_template_id = component.npc_id;
    let commands = server
        .game_data
        .systems
        .ai
        .ai
        .ai_commands(component.ai_command_set_id)
        .unwrap_or(&[])
        .to_vec();
    crate::systems::ai::manager::post(server, npc.obj_id, move |ctx| match kind {
        npc_ai::FOLLOW_PATH => {
            if ctx.load_ai_path_points(&path, false) {
                ctx.go_to_follow_path();
            } else {
                // Only part of the retail quest routes is shipped (generated from the 10.x client
                // into `Data/Path`; the C# never used `AiPathName`), so for the others the NPC
                // just does not start the path; report each name once.
                if ctx.server.systems.ai.first_missing_path(&path) {
                    tracing::warn!("Quest NPC path unavailable: {path} for npc template {npc_template_id}, no route file Data/Path/{path}.path (or {path}@<zone>.path variant); the NPC does not start the path (reported once per file name)");
                } else {
                    tracing::debug!(
                        "Quest NPC path unavailable: {path} for npc template {npc_template_id}"
                    );
                }
            }
        }
        npc_ai::GO_AWAY => ctx.go_to_despawn(),
        npc_ai::RUN_COMMAND_SET => ctx.enqueue_ai_commands(&commands, false),
        _ => {}
    });
}
