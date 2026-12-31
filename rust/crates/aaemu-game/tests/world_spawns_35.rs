//! Real 3.5 data regression: every dungeon / system-instance entrance func must have an arrival
//! spawn in `app/Data/Worlds/world_spawns.json`. Without one, `dungeon::queue_player` refuses the
//! entrance with `NO_SERVER_INSTANCE_RESOURCE` (253) and the portal does nothing (e.g. the Mirage
//! Isle entrance doodad's `DoodadFuncEnterSysInstance`, zone id 183 / zone key 260).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use aaemu_game::data::world_templates::{parse_world_spawns, WorldSpawnPosition, WorldTemplate};

fn app_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("app").leak()
}

fn zone_rows(conn: &rusqlite::Connection) -> HashMap<u32, (u32, String)> {
    let mut out = HashMap::new();
    let mut stmt = conn
        .prepare("SELECT id, zone_key, name FROM zones")
        .expect("zones table");
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, u32>(0)?,
                r.get::<_, u32>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .expect("query zones");
    for row in rows {
        let (id, key, name) = row.expect("zone row");
        out.insert(id, (key, name));
    }
    out
}

fn entry_zones(conn: &rusqlite::Connection) -> Vec<(String, u32, u32)> {
    let zones = zone_rows(conn);
    let mut out = Vec::new();
    for table in [
        "doodad_func_enter_instances",
        "doodad_func_enter_sys_instances",
    ] {
        let sql = format!("SELECT id, zone_id FROM {table}");
        let mut stmt = conn.prepare(&sql).expect("entrance func table");
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?)))
            .expect("query entrance funcs");
        for row in rows {
            let (id, zone_id) = row.expect("entrance func row");
            if let Some((zone_key, _)) = zones.get(&zone_id) {
                out.push((table.to_string(), id, *zone_key));
            }
        }
    }
    out
}

fn world_zones() -> BTreeMap<u32, (String, String)> {
    let dir = app_dir().join("Data/Worlds");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for entry in entries.flatten() {
        let path = entry.path().join("world.xml");
        if !path.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read world.xml");
        let template = match WorldTemplate::from_xml(0, &text, path.to_str().unwrap_or_default()) {
            Ok(Some(t)) => t,
            Ok(None) | Err(_) => continue,
        };
        for (key, wz) in template.xml_world_zones() {
            out.insert(*key, (template.name.clone(), wz.name.clone()));
        }
    }
    out
}

fn spawn_positions() -> HashMap<String, WorldSpawnPosition> {
    let path = app_dir().join("Data/Worlds/world_spawns.json");
    let text = std::fs::read_to_string(&path).expect("read world_spawns.json");
    let entries = parse_world_spawns(&text).expect("parse world_spawns.json");
    entries
        .into_iter()
        .flatten()
        .filter_map(|l| Some((l.name?, l.spawn_position?)))
        .collect()
}

#[test]
fn every_dungeon_and_system_instance_entrance_has_an_arrival_spawn() {
    let db = app_dir().join("Data/compact.sqlite3");
    if !db.is_file() {
        return;
    }
    let conn =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open compact.sqlite3 read-only");
    let spawns = spawn_positions();
    let worlds = world_zones();
    assert!(
        !worlds.is_empty(),
        "no world.xml files found under app/Data/Worlds"
    );
    assert!(
        spawns.len() >= 20,
        "world_spawns.json has only {} entries; dungeon arrivals will fail",
        spawns.len()
    );

    let mut checked = 0;
    for (table, id, zone_key) in entry_zones(&conn) {
        if zone_key == 134 {
            // `instance_silent_colossus` has no world.xml in the 3.5 client data.
            continue;
        }
        let (world_name, zone_name) = worlds.get(&zone_key).unwrap_or_else(|| {
            panic!("{table} id {id} references zone key {zone_key} with no world.xml")
        });
        let spawn = spawns.get(zone_name).or_else(|| spawns.get(world_name));
        let spawn = spawn.unwrap_or_else(|| {
            panic!(
                "{table} id {id} (zone key {zone_key}) has no world_spawns.json entry for \
                 zone '{zone_name}' or template '{world_name}'"
            )
        });
        assert_eq!(spawn.zone_id, zone_key, "{table} id {id} spawn zone id");
        assert!(
            spawn.x.is_finite() && spawn.y.is_finite() && spawn.z.is_finite(),
            "{table} id {id} spawn coordinates are not finite"
        );
        checked += 1;
    }
    assert!(checked >= 25, "only {checked} entrance funcs were checked");

    // Mirage Isle's entrance doodad (template 4894) uses DoodadFuncEnterSysInstance zone_id 183
    // -> zone key 260 (arche_mall in arche_mall_world).
    let mirage = &spawns["arche_mall"];
    assert_eq!(mirage.zone_id, 260);
    assert!((mirage.x - 3680.518).abs() < 0.01);
    assert!((mirage.y - 4572.221).abs() < 0.01);
}
