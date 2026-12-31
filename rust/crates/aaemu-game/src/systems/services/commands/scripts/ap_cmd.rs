//! `Scripts/Commands/AddActabilityPoints.cs`: `/ap <points> [actabilityId]`.
//!
//! Adds actability (profession) points clamped by `expert_limits.up_limit` for the current step.
//! Without `[actabilityId]` the points are applied to every actability. Finally sends
//! `SCActabilityPacket(true, actabilities)` (`CharacterActability.Send`).

use crate::models::char_data::Actability;
use crate::packets::world::SCActabilityPacket;

use super::prelude::*;

/// Applies `points` to the actability `id`, clamping to `up_limit`, and returns the delta.
fn add_point_clamped(
    actabilities: &mut [Actability],
    id: u32,
    points: i32,
    up_limit: Option<i32>,
) -> i32 {
    let Some(a) = actabilities.iter_mut().find(|a| a.id == id) else {
        return 0;
    };
    let prev = a.point;
    a.point = a.point.saturating_add(points);
    if let Some(limit) = up_limit {
        a.point = a.point.min(limit);
    }
    a.point - prev
}

/// `AddActabilityPoints`.
pub struct AddActabilityPoints;

impl AddActabilityPoints {
    pub fn new(_env: &ScriptEnv) -> Self {
        Self
    }
}

impl Command for AddActabilityPoints {
    fn command_names(&self) -> Vec<String> {
        names(&["ap", "addap", "add_ap"])
    }

    fn execute(
        &self,
        ctx: &CommandContext<'_>,
        args: &[String],
        out: &mut dyn MessageOutput,
    ) -> anyhow::Result<()> {
        let Some(points) = args
            .first()
            .and_then(|a| try_parse::<i32>(a))
            .filter(|p| *p > 0)
        else {
            CommandManager::send_default_help_text(self, out);
            return Ok(());
        };
        let server = ctx.server()?;
        let player = ctx.player()?;
        let up_limit_for = |step: u8| {
            server
                .game_data
                .characters
                .expert_limit(usize::from(step))
                .map(|l| l.up_limit)
        };

        if let Some(id_arg) = args.get(1) {
            let Some(id) = try_parse::<u32>(id_arg) else {
                CommandManager::send_error_text(
                    self,
                    out,
                    &format!("Actability {id_arg} not found"),
                );
                return Ok(());
            };
            if !player
                .data()
                .actability
                .actabilities
                .iter()
                .any(|a| a.id == id)
            {
                CommandManager::send_error_text(
                    self,
                    out,
                    &format!("Actability {id_arg} not found"),
                );
                return Ok(());
            }
            let up_limit = player
                .data()
                .actability
                .actabilities
                .iter()
                .find(|a| a.id == id)
                .and_then(|a| up_limit_for(a.step));
            let changed = {
                let mut d = player.data();
                add_point_clamped(&mut d.actability.actabilities, id, points, up_limit)
            };
            let point = player
                .data()
                .actability
                .actabilities
                .iter()
                .find(|a| a.id == id)
                .map_or(0, |a| a.point);
            CommandManager::send_normal_text(
                self,
                out,
                &format!("[ap] actability {id} +{changed} -> {point}"),
            );
        } else {
            let limit_at_step: Vec<(u32, Option<i32>)> = player
                .data()
                .actability
                .actabilities
                .iter()
                .map(|a| (a.id, up_limit_for(a.step)))
                .collect();
            let mut total = 0;
            {
                let mut d = player.data();
                for (id, limit) in limit_at_step {
                    total += add_point_clamped(&mut d.actability.actabilities, id, points, limit);
                }
            }
            let count = player.data().actability.actabilities.len();
            CommandManager::send_normal_text(
                self,
                out,
                &format!("[ap] +{total} points across {count} actabilities"),
            );
        }

        player.conn.send(SCActabilityPacket {
            last: true,
            actabilities: player.data().actability.actabilities.clone(),
        });
        Ok(())
    }

    fn get_command_line_help(&self) -> String {
        "<points> [actabilityId]".into()
    }

    fn get_command_help_text(&self) -> String {
        "Adds actability points (clamped by expert_limits.up_limit). Omit actabilityId to apply to all professions.".into()
    }
}

#[cfg(test)]
mod tests {
    use super::super::harness;
    use crate::data::{character_templates::ExpertLimit, GameData};
    use crate::models::char_data::{Actability, CharacterActability};
    use crate::opcodes::sc;

    fn setup() -> (std::sync::Arc<crate::GameServer>, harness::Pc) {
        let mut data = GameData::empty();
        data.characters.expert_limits = vec![ExpertLimit {
            up_limit: 100,
            ..Default::default()
        }];
        let server = harness::server_with(data);
        let mut gm = harness::pc(&server, 1, "Gm", 100.0, 100.0);
        gm.p.data().actability = CharacterActability {
            actabilities: vec![
                Actability {
                    id: 1,
                    point: 10,
                    step: 0,
                },
                Actability {
                    id: 2,
                    point: 95,
                    step: 0,
                },
            ],
        };
        (server, gm)
    }

    #[tokio::test]
    async fn ap_adds_points_to_one_actability_and_clamps_by_up_limit() {
        let (server, mut gm) = setup();
        let (_, out) = harness::run(&server, &gm.p, "ap 500 1").await;
        assert_eq!(out, ["[ap] [ap] actability 1 +90 -> 100"]);
        assert_eq!(gm.p.data().actability.actabilities[0].point, 100);
        assert_eq!(gm.p.data().actability.actabilities[1].point, 95);
        let frames = gm.frames();
        assert!(frames.iter().any(|(op, _)| *op == sc::SCActabilityPacket));
    }

    #[tokio::test]
    async fn ap_without_id_applies_to_all_actabilities_and_reports_total() {
        let (server, mut gm) = setup();
        let (_, out) = harness::run(&server, &gm.p, "ap 10").await;
        // actability 1: 10 -> 20 (+10), actability 2: 95 -> 100 (+5).
        assert_eq!(out, ["[ap] [ap] +15 points across 2 actabilities"]);
        assert_eq!(gm.p.data().actability.actabilities[0].point, 20);
        assert_eq!(gm.p.data().actability.actabilities[1].point, 100);
    }

    #[tokio::test]
    async fn ap_refuses_unknown_actability_and_non_positive_points() {
        let (server, mut gm) = setup();
        let (_, out) = harness::run(&server, &gm.p, "ap 10 77").await;
        assert_eq!(
            out,
            ["|cFFFFFFFF[ap]|r |cFFFF0000Actability 77 not found|r"]
        );
        let (_, out) = harness::run(&server, &gm.p, "ap 0").await;
        assert!(out[0].contains("Help for |cFFFFFFFF/ap|r"));
        let (_, out) = harness::run(&server, &gm.p, "ap abc 1").await;
        assert!(out[0].contains("Help for |cFFFFFFFF/ap|r"));
        assert_eq!(gm.p.data().actability.actabilities[0].point, 10);
        assert_eq!(gm.p.data().actability.actabilities[1].point, 95);
        assert!(!gm
            .frames()
            .iter()
            .any(|(op, _)| *op == sc::SCActabilityPacket));
    }
}
