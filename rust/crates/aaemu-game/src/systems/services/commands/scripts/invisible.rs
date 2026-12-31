//! `Scripts/Commands/Invisible.cs`.

use super::prelude::*;
use crate::world::visibility::set_gm_invisible;

/// `Invisible`.
pub struct Invisible;

impl Invisible {
    pub fn new(_env: &ScriptEnv) -> Self {
        Self
    }
}

impl Command for Invisible {
    fn command_names(&self) -> Vec<String> {
        names(&["invisible"])
    }

    fn execute(
        &self,
        ctx: &CommandContext<'_>,
        args: &[String],
        out: &mut dyn MessageOutput,
    ) -> anyhow::Result<()> {
        if args.is_empty() {
            CommandManager::send_default_help_text(self, out);
            return Ok(());
        }
        if let Some(value) = parse_bool(&args[0]) {
            let character = ctx.player()?;
            set_gm_invisible(ctx.server()?, &character, value);
        }
        Ok(())
    }

    fn get_command_line_help(&self) -> String {
        "<true||false>".into()
    }

    fn get_command_help_text(&self) -> String {
        "Sets yourself as invisible to other players".into()
    }
}

#[cfg(test)]
mod tests {
    use super::super::harness;
    use crate::opcodes::sc;

    #[tokio::test]
    async fn invisible_only_withholds_the_gm_from_lower_access_viewers() {
        use crate::world::{broadcast, visibility, WorldObject};

        let server = harness::server();
        let mut gm = harness::pc(&server, 1, "Gm", 100.0, 100.0);
        let mut near = harness::pc(&server, 2, "Near", 105.0, 100.0);
        near.p.set_access_level(0);
        let mut peer = harness::pc(&server, 3, "Peer", 105.0, 100.0);
        near.packets();
        let obj = WorldObject::from(&gm.p);

        let (_, out) = harness::run(&server, &gm.p, "invisible true").await;
        assert!(out.is_empty());
        assert!(visibility::hidden_from_lookup(&gm.p, &near.p));
        assert!(!visibility::hidden_from_lookup(&gm.p, &peer.p));
        assert_eq!(near.packets()[0].0, sc::SCUnitsRemovedPacket);
        assert!(peer.packets().is_empty());

        let world = server.world.world(0).unwrap();
        let mut arrival = harness::pc(&server, 4, "Arrival", 500.0, 500.0);
        arrival.p.set_access_level(0);
        arrival.p.data().unit.transform.set_xyz(105.0, 100.0, 100.0);
        world.add_visible_object(&arrival.p, &server.view_ctx());
        assert!(!arrival
            .packets()
            .iter()
            .any(|(op, body)| { *op == sc::SCUnitStatePacket && body.starts_with(&[1, 1, 0]) }));
        near.packets();
        peer.packets();

        use crate::models::movement::{MoveKind, MoveType, UnitMove};
        crate::world::session::move_unit(
            &server,
            &mut gm.client.conn,
            gm.p.obj_id,
            MoveType::new(MoveKind::Unit(UnitMove {
                x: 101.0,
                y: 100.0,
                z: 100.0,
                ..Default::default()
            })),
        )
        .await;
        broadcast(
            &world,
            &obj,
            &crate::systems::skills::packets::SCSkillEndedPacket { tl: 1 },
            false,
        );
        broadcast(
            &world,
            &obj,
            &crate::systems::skills::packets_special::SCChatBubblePacket {
                bc: gm.p.obj_id,
                kind1: 1,
                kind2: 1,
                bubble_type: 0,
                text: "Visible to peers".into(),
            },
            false,
        );
        assert!(near.packets().is_empty());
        assert!(arrival.packets().is_empty());
        let seen: Vec<_> = peer.packets().into_iter().map(|(op, _)| op).collect();
        assert!(seen.contains(&sc::SCOneUnitMovementPacket));
        assert!(seen.contains(&sc::SCSkillEndedPacket));
        assert!(seen.contains(&sc::SCChatBubblePacket));

        harness::run(&server, &gm.p, "invisible false").await;
        assert_eq!(near.packets()[0].0, sc::SCUnitStatePacket);
        assert!(peer.packets().is_empty());

        crate::systems::skills::combat::set_invisible(&server, &obj, true);
        assert!(gm.p.data().unit.invisible);
        assert_eq!(near.packets()[0].0, sc::SCUnitInvisiblePacket);
    }
}
