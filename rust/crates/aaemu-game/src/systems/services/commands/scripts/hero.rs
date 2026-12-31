//! Rust-only `/hero` GM command for Hero mobilization operator controls (portal Heroes
//! `h3-gm-commands-and-tests`). `settlebonus` and `termend` are registered as explicit
//! blocked diagnostics until P2-23 (authored bonus chest loot packs) and P2-24 (term-end
//! settlement rules) have authoritative data.

use super::prelude::*;
use crate::systems::social::mobilization::{IssueError, INTERACTION_RANGE};
use crate::systems::social::util;
use crate::world::WorldObject;

const USAGE: &str =
    "Usage: /hero status, roster, mobilize [table_template_id], revoke, settlebonus, termend";
const BLOCKED: &str = "Blocked: bonus chest loot packs (P2-23) and term-end settlement rules (P2-24) have no authoritative data";

pub struct Hero;

impl Hero {
    pub fn new(_env: &ScriptEnv) -> Self {
        Self
    }
}

impl Command for Hero {
    fn command_names(&self) -> Vec<String> {
        names(&["hero"])
    }

    fn execute(
        &self,
        ctx: &CommandContext<'_>,
        args: &[String],
        out: &mut dyn MessageOutput,
    ) -> anyhow::Result<()> {
        if args.is_empty() {
            CommandManager::send_normal_text(self, out, USAGE);
            return Ok(());
        }
        let result = self.run(ctx, args, out);
        if let Err(error) = result {
            CommandManager::send_error_text(self, out, &error.to_string());
        }
        Ok(())
    }

    fn get_command_line_help(&self) -> String {
        "status, roster, mobilize [table_template_id], revoke, settlebonus, termend".into()
    }

    fn get_command_help_text(&self) -> String {
        "Hero mobilization operator controls. settlebonus and termend require authored data.".into()
    }
}

impl Hero {
    fn run(
        &self,
        ctx: &CommandContext<'_>,
        args: &[String],
        out: &mut dyn MessageOutput,
    ) -> anyhow::Result<()> {
        let server = ctx.server()?;
        let player = ctx.player()?;
        let mgr = &server.systems.social.mobilization;
        let action = args[0].to_lowercase();
        let (character_id, faction_id) = {
            let c = player.data();
            (c.id, c.unit.faction_id)
        };
        let mother = util::alliance_id(server, faction_id);

        match action.as_str() {
            "status" => {
                if args.len() != 1 {
                    anyhow::bail!("{USAGE}");
                }
                CommandManager::send_normal_text(
                    self,
                    out,
                    &format!(
                        "Alliance {mother}, active hero {:?}",
                        mgr.active_hero(mother)
                    ),
                );
                match mgr.counter(character_id) {
                    Some(c) => CommandManager::send_normal_text(
                        self,
                        out,
                        &format!(
                            "Mobilization today {}, total {}, last {}",
                            c.today_count, c.total_count, c.last_mobilization_time
                        ),
                    ),
                    None => {
                        CommandManager::send_normal_text(self, out, "Mobilization today 0, total 0")
                    }
                }
                match mgr.active_order(mother, util::now_secs()) {
                    Some(o) => CommandManager::send_normal_text(
                        self,
                        out,
                        &format!(
                            "Order kind {}, accepted {}, expires {}",
                            o.kind, o.accepted, o.expires_at
                        ),
                    ),
                    None => CommandManager::send_normal_text(self, out, "No active order"),
                }
            }
            "roster" => {
                if args.len() != 1 {
                    anyhow::bail!("{USAGE}");
                }
                let roster = mgr.roster();
                if roster.is_empty() {
                    CommandManager::send_normal_text(self, out, "Active hero roster is empty");
                } else {
                    for (faction, hero_id) in roster {
                        CommandManager::send_normal_text(
                            self,
                            out,
                            &format!("Alliance {faction}: hero character {hero_id}"),
                        );
                    }
                }
            }
            "revoke" => {
                if args.len() != 1 {
                    anyhow::bail!("{USAGE}");
                }
                if mother == 0 {
                    anyhow::bail!("Caller has no faction alliance");
                }
                let had = mgr.active_hero(mother);
                mgr.set_active_hero(mother, None);
                CommandManager::send_normal_text(
                    self,
                    out,
                    &format!("Revoked active hero for alliance {mother}: {had:?}"),
                );
            }
            "mobilize" => {
                if args.len() > 2 {
                    anyhow::bail!("{USAGE}");
                }
                if mother == 0 {
                    anyhow::bail!("Caller has no faction alliance");
                }
                let filter = match args.get(1) {
                    None => None,
                    Some(s) => Some(s.parse::<u32>().map_err(|_| {
                        let safe: String = s.chars().filter(|c| !c.is_control()).take(32).collect();
                        anyhow::anyhow!("Invalid table template id {safe}")
                    })?),
                };
                let tables = &server.game_data.systems.social.mobilization;
                if let Some(id) = filter {
                    if tables.get(id).is_none() {
                        anyhow::bail!("Unknown mobilization table template {id}");
                    }
                }
                let doodad = nearest_table(server, &player, filter)?;
                let template_id = doodad.data().template_id;
                let previous = mgr.active_hero(mother);
                mgr.set_active_hero(mother, Some(character_id));
                match mgr.issue(server, &player, doodad.obj_id) {
                    Ok(order) => CommandManager::send_normal_text(
                        self,
                        out,
                        &format!(
                            "Issued mobilization order from table {template_id}, kind {}, expires {}",
                            order.kind, order.expires_at
                        ),
                    ),
                    Err(e) => {
                        mgr.set_active_hero(mother, previous);
                        let reason: &str = match e {
                            IssueError::InvalidTable => "invalid mobilization table",
                            IssueError::TooFar => "too far from the table",
                            IssueError::NotHero => "caller is not the active hero",
                            IssueError::WrongTable => "table belongs to another faction",
                            IssueError::DailyLimit => "daily mobilization limit reached",
                            IssueError::TotalLimit => "total mobilization limit reached",
                            IssueError::InvalidTime => "invalid server time",
                        };
                        anyhow::bail!("{reason} ({e})")
                    }
                }
            }
            "settlebonus" | "termend" => {
                if args.len() != 1 {
                    anyhow::bail!("{USAGE}");
                }
                anyhow::bail!("{BLOCKED}");
            }
            _ => anyhow::bail!("{USAGE}"),
        }
        Ok(())
    }
}

/// The closest authored mobilization table doodad within [`INTERACTION_RANGE`].
fn nearest_table(
    server: &GameServer,
    player: &PlayerRef,
    template: Option<u32>,
) -> anyhow::Result<crate::world::DoodadRef> {
    let tables = &server.game_data.systems.social.mobilization;
    let world = server
        .world
        .world_of(&WorldObject::from(player))
        .ok_or_else(|| anyhow::anyhow!("Caller is not in a world instance"))?;
    let pos = util::world_position(server, player);
    world
        .doodads_within_radius(&WorldObject::from(player), INTERACTION_RANGE)
        .into_iter()
        .filter_map(|d| {
            let id = d.data().template_id;
            if tables.get(id).is_none() || template.is_some_and(|want| want != id) {
                return None;
            }
            let p = world.world_pos_rot(&WorldObject::from(&d));
            let dx = pos.0 - p.x;
            let dy = pos.1 - p.y;
            let dz = pos.2 - p.z;
            let dist2 = dx * dx + dy * dy + dz * dz;
            (dist2.is_finite() && dist2 <= INTERACTION_RANGE * INTERACTION_RANGE)
                .then_some((dist2, d))
        })
        .min_by(|(a, _), (b, _)| a.total_cmp(b))
        .map(|(_, d)| d)
        .ok_or_else(|| anyhow::anyhow!("No mobilization table within {INTERACTION_RANGE} m"))
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::super::harness;
    use crate::data::world_data::SystemFaction;
    use crate::data::GameData;
    use crate::models::doodad::Doodad;
    use crate::opcodes::sc;
    use crate::systems::social::mobilization::MobilizationTables;
    use crate::test_support::TEST_ZONE;
    use crate::world::Entity;

    const NUIA: u32 = 148;
    const HARANYA: u32 = 149;
    const TABLE_WEST: u32 = 9163;
    const TABLE_NATION: u32 = 9434;
    const DOODAD_OBJ: u32 = 0x500;

    fn fixture() -> std::sync::Arc<crate::server::GameServer> {
        let mut data = GameData::empty();
        for (id, name) in [(NUIA, "Nuia"), (HARANYA, "Haranya"), (114, "Pirates")] {
            data.factions.add(SystemFaction {
                id,
                name: name.into(),
                mother_id: id,
                ..SystemFaction::default()
            });
        }
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE doodad_funcs (actual_func_id INTEGER, actual_func_type TEXT, doodad_func_group_id INTEGER);
             CREATE TABLE doodad_func_groups (id INTEGER, doodad_almighty_id INTEGER);
             CREATE TABLE doodad_almighties (id INTEGER, faction_id INTEGER);
             CREATE TABLE hero_bonuses (mobilization_order_count INTEGER);",
        )
        .unwrap();
        for (kind, template, faction) in [
            (1, TABLE_WEST, NUIA),
            (2, 9432, HARANYA),
            (3, 9433, 114),
            (4, TABLE_NATION, 0),
        ] {
            let group = 25_000 + kind;
            c.execute(
                "INSERT INTO doodad_func_groups VALUES (?1, ?2)",
                (group, template),
            )
            .unwrap();
            c.execute(
                "INSERT INTO doodad_funcs VALUES (?1, 'DoodadFuncIssuanceOfMobilizationOrderUiOpen', ?2)",
                (kind, group),
            )
            .unwrap();
            c.execute(
                "INSERT INTO doodad_almighties VALUES (?1, ?2)",
                (template, faction),
            )
            .unwrap();
        }
        c.execute("INSERT INTO hero_bonuses VALUES (100)", [])
            .unwrap();
        data.systems.social.mobilization = MobilizationTables::load(&c).unwrap();
        harness::server_with(data)
    }

    fn spawn_table(server: &crate::server::GameServer, template: u32, obj_id: u32, x: f32) {
        let mut d = Doodad::new(template);
        d.transform.set_xyz(x, 100.0, 100.0);
        d.transform.zone_id = TEST_ZONE;
        let d = Entity::new(obj_id, d);
        server.world.world(0).unwrap().spawn(&d, &server.view_ctx());
    }

    fn is_error(lines: &[String]) -> bool {
        lines.iter().any(|l| l.contains("|cFFFF0000"))
    }

    #[tokio::test]
    async fn hero_command_status_roster_mobilize_revoke_flow() {
        let server = fixture();
        spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0);
        let mut gm = harness::pc(&server, 1, "Gm", 102.0, 100.0);
        let mut ally = harness::pc(&server, 2, "Ally", 150.0, 100.0);
        gm.p.data().unit.faction_id = NUIA;
        ally.p.data().unit.faction_id = NUIA;
        gm.chat();
        ally.chat();

        let (_, lines) = harness::run(&server, &gm.p, "hero").await;
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("Usage: /hero"));
        assert!(
            !lines[0].contains('|'),
            "help must not contain a pipe separator"
        );

        let (_, lines) = harness::run(&server, &gm.p, "hero status").await;
        assert!(lines
            .iter()
            .any(|l| l.contains("Alliance 148, active hero None")));
        assert!(lines
            .iter()
            .any(|l| l.contains("Mobilization today 0, total 0")));
        assert!(lines.iter().any(|l| l.contains("No active order")));

        let (_, lines) = harness::run(&server, &gm.p, "hero roster").await;
        assert!(lines
            .iter()
            .any(|l| l.contains("Active hero roster is empty")));

        let (handled, lines) = harness::run(&server, &gm.p, "hero mobilize").await;
        assert!(handled);
        assert!(!is_error(&lines), "unexpected error: {lines:?}");
        assert!(lines.iter().any(|l| l.contains("table 9163, kind 1")));
        let gm_frames = gm.packets();
        assert!(gm_frames
            .iter()
            .any(|(op, _)| *op == sc::SCHeroMobilizationOrderUpdatedPacket));
        assert!(gm_frames
            .iter()
            .any(|(op, _)| *op == sc::SCFactionMobilizationOrderPacket));
        assert!(ally
            .packets()
            .iter()
            .any(|(op, _)| *op == sc::SCFactionMobilizationOrderPacket));

        let (_, lines) = harness::run(&server, &gm.p, "hero status").await;
        assert!(lines.iter().any(|l| l.contains("active hero Some(1)")));
        assert!(lines
            .iter()
            .any(|l| l.contains("Mobilization today 1, total 1")));
        assert!(lines.iter().any(|l| l.contains("Order kind 1, accepted 0")));
        let (_, lines) = harness::run(&server, &gm.p, "hero roster").await;
        assert!(lines
            .iter()
            .any(|l| l.contains("Alliance 148: hero character 1")));

        // Daily cap is enforced by the same issuance manager.
        ally.packets();
        gm.packets();
        let (_, lines) = harness::run(&server, &gm.p, "hero mobilize").await;
        assert!(is_error(&lines));
        assert!(lines
            .iter()
            .any(|l| l.contains("daily mobilization limit reached")));
        assert!(gm.packets().is_empty() && ally.packets().is_empty());

        let (_, lines) = harness::run(&server, &gm.p, "hero revoke").await;
        assert!(lines.iter().any(|l| l.contains("Some(1)")));
        let (_, lines) = harness::run(&server, &gm.p, "hero roster").await;
        assert!(lines
            .iter()
            .any(|l| l.contains("Active hero roster is empty")));
    }

    #[tokio::test]
    async fn hero_command_rejects_bad_arguments_and_blocked_subcommands() {
        let server = fixture();
        spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0);
        let mut gm = harness::pc(&server, 1, "Gm", 102.0, 100.0);
        gm.p.data().unit.faction_id = NUIA;
        gm.chat();

        for command in [
            "hero Foo",
            "hero mobilize abc",
            "hero mobilize 9999",
            "hero mobilize 9432",
            "hero mobilize 1 2",
            "hero status extra",
            "hero roster extra",
            "hero revoke extra",
            "hero settlebonus extra",
            "hero termend extra",
            "hero settlebonus",
            "hero termend",
        ] {
            let (_, lines) = harness::run(&server, &gm.p, command).await;
            assert!(is_error(&lines), "{command} must be rejected: {lines:?}");
            assert!(gm.packets().is_empty(), "{command} must not send packets");
        }
        assert!(is_error(
            &harness::run_at(&server, &gm.p, "hero mobilize", 50).await.1
        ));
        assert_eq!(
            server.systems.social.mobilization.roster(),
            Vec::<(u32, u32)>::new()
        );
        assert_eq!(server.systems.social.mobilization.counter(1), None);
    }

    #[tokio::test]
    async fn hero_command_template_filter_and_wrong_faction_rollback() {
        let server = fixture();
        spawn_table(&server, TABLE_WEST, DOODAD_OBJ, 100.0);
        spawn_table(&server, TABLE_NATION, DOODAD_OBJ + 1, 102.0);
        let mut gm = harness::pc(&server, 1, "Gm", 102.0, 100.0);
        let mut rival = harness::pc(&server, 2, "Rival", 103.0, 100.0);
        gm.p.data().unit.faction_id = NUIA;
        rival.p.data().unit.faction_id = HARANYA;
        gm.chat();
        rival.chat();

        let (_, lines) = harness::run(&server, &gm.p, "hero mobilize 9434").await;
        assert!(!is_error(&lines), "nation table: {lines:?}");
        assert!(lines.iter().any(|l| l.contains("table 9434, kind 4")));
        assert_eq!(
            server
                .systems
                .social
                .mobilization
                .active_order(NUIA, crate::systems::social::util::now_secs())
                .unwrap()
                .kind,
            4
        );

        // Haranya using the Nuian table is refused and the roster is rolled back.
        let (_, lines) = harness::run(&server, &rival.p, "hero mobilize 9163").await;
        assert!(is_error(&lines));
        assert!(lines
            .iter()
            .any(|l| l.contains("table belongs to another faction")));
        assert_eq!(
            server.systems.social.mobilization.active_hero(HARANYA),
            None
        );
        assert_eq!(server.systems.social.mobilization.counter(2), None);
    }
}
