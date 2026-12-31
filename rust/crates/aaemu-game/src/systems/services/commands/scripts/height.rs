//! `Scripts/Commands/Height.cs`.

use super::prelude::*;
use crate::systems::skills::controllers::Vec3;

/// `Height`.
pub struct Height;

impl Height {
    pub fn new(_env: &ScriptEnv) -> Self {
        Self
    }
}

impl Command for Height {
    fn command_names(&self) -> Vec<String> {
        names(&["height"])
    }

    fn execute(
        &self,
        ctx: &CommandContext<'_>,
        args: &[String],
        out: &mut dyn MessageOutput,
    ) -> anyhow::Result<()> {
        let server = ctx.server()?;
        let character = ctx.player()?;
        let mut target_player = character.clone();
        if let Some(a) = args.first() {
            target_player = get_target_or_self(server, &character, Some(a)).0;
        }

        let target = WorldObject::from(&target_player);
        let p = world_pos(server, &target);
        // `#98`: distinguish unloaded/out-of-bounds (`n/a`) from valid `0.0` sea-level surfaces.
        let floor_height = parent_world(server, &target_player).and_then(|w| {
            let h = server.systems.npcs.heightmaps.get()?;
            h.template(w.template.id)?
                .loaded_height(h.files(), p.x, p.y)
        });
        let nav_mesh_height = crate::systems::ai::geodata::geo_data_try_height(
            server,
            &target,
            Vec3::new(p.x, p.y, p.z),
        );
        let fmt_opt = |v: Option<f32>| v.map_or_else(|| "n/a".to_string(), f32s);
        CommandManager::send_normal_text(
            self,
            out,
            &format!(
                "{} Z-Pos: {} - Floor: {}, NavMeshHeight: {}",
                name_of(&target_player),
                f32s(p.z),
                fmt_opt(floor_height),
                fmt_opt(nav_mesh_height)
            ),
        );
        Ok(())
    }

    fn get_command_line_help(&self) -> String {
        "(target)".into()
    }

    fn get_command_help_text(&self) -> String {
        "Gets your or target's current height and that of the supposed floor (using heightmap data)"
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::super::harness;

    #[tokio::test]
    async fn height_reports_the_targets_z() {
        let server = harness::server();
        let gm = harness::pc(&server, 1, "Gm", 100.0, 100.0);
        let bob = harness::pc(&server, 2, "Bob", 10.0, 20.0);
        bob.p.data().unit.transform.z = 55.5;
        let (_, out) = harness::run(&server, &gm.p, "height").await;
        assert_eq!(
            out,
            [harness::normal(
                "height",
                "Gm Z-Pos: 100 - Floor: n/a, NavMeshHeight: n/a"
            )]
        );
        let (_, out) = harness::run(&server, &gm.p, "height Bob").await;
        assert_eq!(
            out,
            [harness::normal(
                "height",
                "Bob Z-Pos: 55.5 - Floor: n/a, NavMeshHeight: n/a"
            )]
        );
    }
}
