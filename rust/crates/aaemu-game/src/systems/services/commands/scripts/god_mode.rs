//! `Scripts/Commands/GodMode.cs`.

use super::prelude::*;

/// `Unit.SetGodMode(value)`: `AppConfiguration.Instance.World.GodMode = value` (and the copy
/// the skills subsystem reads in `ReduceCurrentHp`).
pub fn set_god_mode(server: &GameServer, value: bool) {
    server.config.update(|c| c.world.god_mode = value);
    let mut cfg = server.systems.skills.config();
    cfg.god_mode = value;
    server.systems.skills.set_config(cfg);
}

/// `GodMode`.
pub struct GodMode;

impl GodMode {
    pub fn new(_env: &ScriptEnv) -> Self {
        Self
    }
}

impl Command for GodMode {
    fn command_names(&self) -> Vec<String> {
        names(&["godmode"])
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
            ctx.player()?.data().unit.god_mode = value;
        }
        Ok(())
    }

    fn get_command_line_help(&self) -> String {
        "<true||false>".into()
    }

    fn get_command_help_text(&self) -> String {
        "Makes himself immortal to other players".into()
    }
}

#[cfg(test)]
mod tests {
    use super::super::harness;

    #[tokio::test]
    async fn godmode_toggles_only_the_invoking_character() {
        let server = harness::server();
        let gm = harness::pc(&server, 1, "Gm", 100.0, 100.0);
        let other = harness::pc(&server, 2, "Other", 100.0, 101.0);
        let (_, out) = harness::run(&server, &gm.p, "godmode true").await;
        assert!(out.is_empty());
        assert!(!server.config.world.god_mode);
        assert!(!server.systems.skills.config().god_mode);
        assert!(gm.p.data().unit.god_mode);
        assert!(!other.p.data().unit.god_mode);
        // Damage is ignored for gm only.
        harness::run(&server, &gm.p, "damage 100").await;
        harness::run(&server, &other.p, "damage 100").await;
        assert_eq!(gm.p.data().unit.hp, 5_000);
        assert_eq!(other.p.data().unit.hp, 4_900);
        harness::run(&server, &gm.p, "godmode nope").await;
        assert!(gm.p.data().unit.god_mode);
        harness::run(&server, &gm.p, "godmode False").await;
        assert!(!gm.p.data().unit.god_mode);
        harness::run(&server, &gm.p, "damage 100").await;
        assert_eq!(gm.p.data().unit.hp, 4_900);
        let (_, out) = harness::run(&server, &gm.p, "godmode").await;
        assert_eq!(
            out,
            ["Help for |cFFFFFFFF/godmode|r |cFFEEEEAA<true||false>|r\n|cFF888888Makes himself immortal to other players|r"]
        );
    }
}
