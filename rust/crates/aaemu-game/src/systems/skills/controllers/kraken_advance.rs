use super::*;
use crate::systems::ai::npc;
use crate::world::kraken;

const CONTROLLER: u32 = 5892;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KrakenAdvance {
    deadline: Instant,
    speed: f32,
    clearance: f32,
}

fn destination(
    server: &GameServer,
    owner: &WorldObject,
    target: &WorldObject,
    clearance: f32,
) -> Vec3 {
    let start = npc::world_pos(server, owner);
    let end = npc::world_pos(server, target);
    let radii = npc::model_size(server, owner) + npc::model_size(server, target);
    if calculate_distance(start, end, true) <= radii + clearance {
        return start;
    }
    kraken::combat_destination(start, end, radii, clearance)
}

impl SkillControllerRef {
    pub(super) fn prepare_kraken_advance(&self, server: &GameServer) -> Option<KrakenAdvance> {
        let template = self.template.as_ref().filter(|t| t.id == CONTROLLER)?;
        if self.source_buff_id() != 0 || !kraken::is_kraken(&self.owner) {
            return None;
        }
        let duration = duration_sec(template.value[2]);
        let clearance = kraken::COMBAT_CLEARANCE.max((template.value[3] as f32 / 1000.0).abs());
        let initial = npc::world_unit(server, &self.owner, self.target_obj_id)
            .filter(|target| !target.same(&self.owner))
            .or_else(|| self.kraken_combat_target(server));
        let speed = initial.map_or(0.0, |target| {
            let start = self.local_pos();
            let destination = destination(server, &self.owner, &target, clearance);
            calculate_distance(start, destination, true) / duration
        });
        Some(KrakenAdvance {
            deadline: Instant::now() + Duration::from_secs_f32(duration),
            speed,
            clearance,
        })
    }

    fn kraken_combat_target(&self, server: &GameServer) -> Option<WorldObject> {
        let target = self.owner.with_unit(|unit| unit.unit().current_target)?;
        npc::world_unit(server, &self.owner, target).filter(|target| {
            !target.same(&self.owner)
                && !npc::is_dead(target)
                && npc::distance_to(server, &self.owner, target, true) <= kraken::AGGRO_LIMIT
        })
    }

    pub(super) fn kraken_advance_tick(
        &self,
        server: &GameServer,
        advance: KrakenAdvance,
        dt: f32,
    ) -> Next {
        if Instant::now() >= advance.deadline
            || self.owner_dead()
            || npc::is_rooted(server, &self.owner)
            || npc::is_snared(server, &self.owner)
        {
            return Next::End;
        }
        let Some(target) = self.kraken_combat_target(server) else {
            return Next::End;
        };
        let current = self.local_pos();
        let end = destination(server, &self.owner, &target, advance.clearance);
        let distance = calculate_distance(current, end, false);
        let speed = (advance.speed * npc::move_speed_mul(&self.owner))
            .clamp(0.0, f32::from(i16::MAX) / 1000.0);
        let step = speed * dt.clamp(0.0, 0.25);
        if distance <= 1.0 || step < 0.01 {
            return Next::End;
        }
        let travel = step.min(distance);
        let next = add_distance_to_front_between(travel, distance, current, end);
        let next = npc::kraken_swim_step(server, &self.owner, current, next);
        let angle = calculate_angle_from(current, end).to_radians() as f32;
        let (vx, vy) = add_distance_to_front(speed * 1000.0, 0.0, 0.0, angle);
        let yaw = angle - std::f32::consts::FRAC_PI_2;
        self.owner.with_transform(|t| {
            t.set_xyz(next.x, next.y, next.z);
            t.rot_x = 0.0;
            t.rot_y = 0.0;
            t.rot_z = yaw;
        });
        let (rx, ry, rz) = roll_pitch_yaw_sbytes_movement(0.0, 0.0, yaw);
        self.send_move(
            server,
            UnitMove {
                x: next.x,
                y: next.y,
                z: next.z,
                vel_x: vx as i16,
                vel_y: vy as i16,
                rotation_x: rx,
                rotation_y: ry,
                rotation_z: rz,
                delta_movement: [0, 127, 0],
                alertness: MoveTypeAlertness::COMBAT,
                actor_flags: MoveTypeActorFlags(4),
                ..UnitMove::default()
            },
            self.floating_flags(MoveTypeFlags::MOVING),
        );
        if travel >= distance {
            Next::End
        } else {
            Next::Continue
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::GameData;
    use crate::opcodes::sc;
    use crate::systems::npcs::npc::manager;
    use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};

    #[tokio::test]
    #[ignore = "requires compact.sqlite3 and game_pak"]
    async fn real_compact_kraken_advance_tracks_target_and_stops_at_scaled_clearance() {
        let compact = std::path::PathBuf::from(std::env::var_os("AAEMU_COMPACT_DB").unwrap());
        let app = compact.parent().unwrap().parent().unwrap();
        let pak = std::env::var("AAEMU_GAME_PAK").unwrap();
        let server = test_server_with(
            GameData::load(
                app,
                &[pak],
                "en_us",
                crate::config::ServerProfile::EuAuroria,
            )
            .unwrap(),
        );
        let world = server.world.world(0).unwrap();
        let data = &server.game_data.systems.skills;
        assert_eq!(data.skill(13851).unwrap().skill_controller_id, CONTROLLER);
        let template = data.skill_controller(CONTROLLER).unwrap();
        assert_eq!(template.value[2], 6000);

        let mut client = TestClient::new(&server, 1, 1001);
        let target = spawn_player(
            &server,
            &client,
            test_character(1, "Sailor", 590.0, 500.0),
            123,
        );
        let target_obj = WorldObject::from(&target);
        let victim = Target::Obj(target_obj.clone());
        target.data().unit.hp = 1000;
        let boss = manager::create(&server, 7000, kraken::TEMPLATE).unwrap();
        let boss_obj = WorldObject::from(&boss);
        assert!((npc::model_size(&server, &boss_obj) - 15.4).abs() < 0.01);
        {
            let mut state = boss.data();
            state.unit.transform.set_xyz(500.0, 500.0, 80.0);
            state.unit.current_target = target.obj_id;
            state.unit.is_in_battle = true;
        }
        world.spawn(&boss, &server.view_ctx());
        client.drain();
        let advance = create(&server, template, &boss_obj, &victim, 0.0, 0.0, 0.0, 0.0).unwrap();
        activate(&server, &advance);
        let Behavior::KrakenAdvance(initial) = advance.behavior() else {
            panic!("native advance")
        };
        assert!(initial.speed > 9.0);
        let expected_speed = initial.speed * npc::move_speed_mul(&boss_obj);
        advance.tick(&server, Duration::from_millis(1500));
        let first = boss.data().unit.transform;
        assert!(
            (first.x - (500.0 + expected_speed * 0.25)).abs() < 0.02,
            "{first:?}, speed {expected_speed}"
        );
        assert_eq!((first.y, first.z), (500.0, 80.0));
        assert!(client.drain_ops().contains(&sc::SCOneUnitMovementPacket));

        target.data().unit.transform.set_xyz(555.0, 560.0, 96.0);
        advance.tick(&server, Duration::from_millis(100));
        assert!(boss.data().unit.transform.y > first.y);
        for _ in 0..40 {
            advance.tick(&server, Duration::from_millis(250));
            if advance.state() == ScState::Ended {
                break;
            }
        }
        let clearance = npc::distance_to(&server, &boss_obj, &target_obj, true);
        assert!((12.0..=13.0).contains(&clearance), "clearance {clearance}");
        assert_eq!(boss.data().unit.transform.z, 80.0);
        assert_eq!(boss.data().kraken_velocity, [0; 2]);
        assert!(active(&boss_obj).is_none());

        let far = create(&server, template, &boss_obj, &victim, 0.0, 0.0, 0.0, 0.0).unwrap();
        activate(&server, &far);
        target.data().unit.transform.x += 300.0;
        let before = boss.data().unit.transform;
        far.tick(&server, Duration::from_millis(100));
        assert_eq!(far.state(), ScState::Ended);
        assert_eq!(before, boss.data().unit.transform);

        let fake = manager::create(&server, 7001, 9061).unwrap();
        world.spawn(&fake, &server.view_ctx());
        let decoy = create(
            &server,
            template,
            &WorldObject::from(&fake),
            &victim,
            0.0,
            0.0,
            0.0,
            0.0,
        )
        .unwrap();
        activate(&server, &decoy);
        assert!(matches!(decoy.behavior(), Behavior::Leap(_)));
        let buff = create(&server, template, &boss_obj, &victim, 0.0, 0.0, 0.0, 0.0).unwrap();
        buff.set_source_buff_id(1);
        activate(&server, &buff);
        assert!(matches!(buff.behavior(), Behavior::Leap(_)));
    }
}
