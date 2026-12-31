//! The shared Two Crowns encounter started by Nobody's Perfect (quest `3991`):
//! swaps quest-giver Malcolm (`10560`) with enemy Malcolm (`10896`, spawner `72476`).

use std::sync::{Arc, Weak};

use super::{cleanup_event_npcs, NpcSpawner, SpawnManager};
use crate::server::GameServer;
use crate::systems::quests::{model::kind, state::QuestHandle};
use crate::world::{NpcRef, Player, PlayerRef};

pub(crate) const QUEST: u32 = 3991;
pub(crate) const START_COMPONENT: u32 = 17201;
pub(crate) const START_SKILL: u32 = 17740;
pub(crate) const HUNT_ACT: u32 = 477;
pub(in crate::systems::npcs) const GIVER: u32 = 10560;
const ENEMY: u32 = 10896;
const EVENT_SPAWNER: u32 = 72476;

#[derive(Debug)]
struct Participant {
    player: Weak<Player>,
    quest: QuestHandle,
}

#[derive(Debug)]
pub(super) struct Round {
    giver: Arc<NpcSpawner>,
    enemy_spawner: Arc<NpcSpawner>,
    enemy: NpcRef,
    participants: Vec<Participant>,
}

impl Round {
    fn includes(&self, player: &PlayerRef, quest: QuestHandle) -> bool {
        self.participants
            .iter()
            .any(|p| p.quest == quest && p.player.as_ptr() == Arc::as_ptr(player))
    }

    fn join(&mut self, player: &PlayerRef, quest: QuestHandle) {
        if !self.includes(player, quest) {
            self.participants.push(Participant {
                player: Arc::downgrade(player),
                quest,
            });
        }
    }
}

fn pair(manager: &SpawnManager) -> Option<(Arc<NpcSpawner>, Arc<NpcSpawner>)> {
    let inner = manager.inner();
    let giver = inner.npc_spawners.values().flatten().find(|s| {
        let p = s.position();
        s.unit_id == GIVER && (p.x, p.y) == (12383.14, 12165.6)
    })?;
    let enemy = inner.npc_event_spawners.values().flatten().find(|s| {
        let p = s.position();
        s.unit_id == ENEMY
            && s.npc_spawner_ids == [EVENT_SPAWNER]
            && (p.x, p.y) == (12383.311, 12165.49)
    })?;
    Some((giver.clone(), enemy.clone()))
}

pub(crate) fn start(server: &GameServer, world_id: u32, player: &PlayerRef, quest: QuestHandle) {
    let Some(manager) = server.systems.npcs.spawns.get(world_id) else {
        return;
    };
    if manager.world.template.name != "main_world" {
        return;
    }
    let _transition = server.systems.npcs.spawns.spawn_lock();
    {
        let character = player.data();
        let state = &character.quest_state;
        if character.unit.transform.instance_id != world_id
            || state.active_handle(QUEST) != Some(quest)
            || state.quest(quest).is_none_or(|q| q.step != kind::PROGRESS)
        {
            return;
        }
    }
    let current = manager.inner().malcolm.as_ref().map(|r| r.enemy.clone());
    if current.is_some_and(|enemy| {
        manager
            .world
            .npc(enemy.obj_id)
            .is_some_and(|n| Arc::ptr_eq(&n, &enemy))
    }) {
        if let Some(round) = manager.inner().malcolm.as_mut() {
            round.join(player, quest);
        }
        return;
    }
    let Some((giver, enemy)) = pair(&manager) else {
        tracing::warn!("Malcolm quest spawns are incomplete in Two Crowns");
        return;
    };
    let departed = manager.inner().malcolm.take();
    if let Some(round) = departed {
        round.enemy_spawner.clear_spawned_npcs();
        manager.cancel_npc_timers(&round.enemy);
    }
    let corpses = enemy
        .spawned_npcs()
        .into_values()
        .flatten()
        .filter(|npc| npc.data().unit.is_dead())
        .collect();
    cleanup_event_npcs(server, world_id, corpses, false);

    giver.set_automatic_spawn_suppressed(true);
    let respawn_time = giver.respawn_time();
    cleanup_event_npcs(
        server,
        world_id,
        giver.spawned_npcs().into_values().flatten().collect(),
        false,
    );
    giver.set_respawn_time(respawn_time);
    let Some(npc) = enemy.force_spawn(server, 0) else {
        restore_giver(server, &giver);
        tracing::warn!("Malcolm enemy did not spawn after quest 3991 began");
        return;
    };
    enemy.set_respawn_time(0);
    let mut round = Round {
        giver,
        enemy_spawner: enemy,
        enemy: npc,
        participants: Vec::new(),
    };
    round.join(player, quest);
    manager.inner().malcolm = Some(round);
}

pub(crate) fn finish_for_player(
    server: &GameServer,
    world_id: u32,
    player: &PlayerRef,
    quest: QuestHandle,
) {
    let Some(manager) = server.systems.npcs.spawns.get(world_id) else {
        return;
    };
    finish(server, &manager, |round| round.includes(player, quest));
}

pub(in crate::systems::npcs) fn is_enemy(template_id: u32, spawner_id: u32) -> bool {
    template_id == ENEMY && spawner_id == EVENT_SPAWNER
}

pub(in crate::systems::npcs) fn on_enemy_departed(server: &GameServer, npc: &NpcRef) {
    let world_id = {
        let d = npc.data();
        if !is_enemy(d.unit.template_id, d.spawner_id) {
            return;
        }
        d.unit.transform.instance_id
    };
    if let Some(manager) = server.systems.npcs.spawns.get(world_id) {
        finish(server, &manager, |round| Arc::ptr_eq(&round.enemy, npc));
    }
}

fn finish(server: &GameServer, manager: &SpawnManager, matches: impl FnOnce(&Round) -> bool) {
    let _transition = server.systems.npcs.spawns.spawn_lock();
    let round = {
        let mut inner = manager.inner();
        if !inner.malcolm.as_ref().is_some_and(matches) {
            return;
        }
        inner.malcolm.take().unwrap()
    };
    // The death path still owns the native corpse. A direct delete can leave the
    // active actor in its spawner's list even though it has left the world.
    if manager
        .world
        .npc(round.enemy.obj_id)
        .is_none_or(|npc| !Arc::ptr_eq(&npc, &round.enemy))
    {
        round.enemy_spawner.clear_spawned_npcs();
    }
    cleanup_event_npcs(server, manager.world.id, vec![round.enemy], true);
    restore_giver(server, &round.giver);
}

fn restore_giver(server: &GameServer, giver: &Arc<NpcSpawner>) {
    giver.set_automatic_spawn_suppressed(false);
    if giver.force_spawn(server, 0).is_none() {
        tracing::warn!("Malcolm quest giver could not return after the encounter");
    }
}

pub(super) fn unload(server: &GameServer, manager: &SpawnManager) {
    let _transition = server.systems.npcs.spawns.spawn_lock();
    let round = manager.inner().malcolm.take();
    if let Some(round) = round {
        cleanup_event_npcs(server, manager.world.id, vec![round.enemy], false);
        round.giver.set_automatic_spawn_suppressed(false);
    }
}
