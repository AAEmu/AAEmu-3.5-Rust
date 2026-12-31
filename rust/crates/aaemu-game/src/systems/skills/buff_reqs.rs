//! Authored `skill_reqs` / `skill_req_skills` / `skill_req_skill_tags` cast gates.
//! Mirrors the 3.5 `SkillRequirementRules`: row polarity, ignore-list for peace-zone notice
//! forbids, and require-row combination (at least one require row must carry its buff/tag).

use std::collections::HashMap;
use std::sync::Arc;

use rusqlite::Connection;

use crate::data::sqlite::for_each_row;
use crate::server::GameServer;
use crate::world::WorldObject;

use super::data::SkillTemplate;

/// One `skill_reqs` row attached to a skill.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillRequirement {
    pub id: u32,
    /// `target`: check the buff/tag on the cast target instead of the caster.
    pub target: bool,
    pub buff_id: u32,
    pub buff_tag_id: u32,
    /// True: the cast needs this buff/tag; false: carrying it forbids the cast.
    pub require: bool,
    pub message: String,
}

/// The failed row and its optional player-facing message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedRequirement {
    pub id: u32,
    pub message: String,
}

/// Rows that are require rows when `default_result` is false (gliding, downed mount,
/// restraint, fear); every other row is a forbid row.
fn is_row_forbidding(row_id: u32, default_result: bool) -> bool {
    default_result || !matches!(row_id, 15 | 37 | 58 | 59)
}

/// Peace-zone notice forbids are ignored because the client already controls availability.
fn is_ignored_peace_zone_forbid(requirement: &SkillRequirement) -> bool {
    !requirement.require && matches!(requirement.id, 25 | 115 | 232 | 286 | 371)
}

/// Adds one requirement to a skill's list when the skill is loaded and the row is not already
/// present (the C# loader's `List.Contains` deduplication).
fn add_requirement(
    requirements: &mut HashMap<u32, Vec<Arc<SkillRequirement>>>,
    skills: &HashMap<u32, Arc<SkillTemplate>>,
    skill_id: u32,
    requirement: &Arc<SkillRequirement>,
) {
    if skill_id == 0 || !skills.contains_key(&skill_id) {
        return;
    }
    let list = requirements.entry(skill_id).or_default();
    if !list.contains(requirement) {
        list.push(requirement.clone());
    }
}

/// `SkillManager.LoadSkillRequirements`: per-skill lists in binding order, with skill tags
/// expanded through `tagged_skills`.
pub fn load(
    conn: &Connection,
    skills: &HashMap<u32, Arc<SkillTemplate>>,
    tagged_skills: &HashMap<u32, Vec<u32>>,
) -> rusqlite::Result<HashMap<u32, Vec<Arc<SkillRequirement>>>> {
    let mut templates: HashMap<u32, Arc<SkillRequirement>> = HashMap::new();
    for_each_row(conn, "SELECT * FROM skill_reqs", [], |r| {
        let id = r.u32("id")?;
        let target = r.bool_str_or("target", false)?;
        let buff_id = if r.has("buff_id") {
            r.u32_or("buff_id", 0)?
        } else {
            0
        };
        let buff_tag_id = if r.has("buff_tag_id") {
            r.u32_or("buff_tag_id", 0)?
        } else {
            0
        };
        let default_result = r.bool_str_or("default_result", false)?;
        let message = if r.has("message") {
            r.string_or("message", "")?
        } else {
            String::new()
        };
        templates.insert(
            id,
            Arc::new(SkillRequirement {
                id,
                target,
                buff_id,
                buff_tag_id,
                require: !is_row_forbidding(id, default_result),
                message,
            }),
        );
        Ok(())
    })?;

    let mut requirements: HashMap<u32, Vec<Arc<SkillRequirement>>> = HashMap::new();
    for_each_row(conn, "SELECT * FROM skill_req_skills", [], |r| {
        let req_id = r.u32("skill_req_id")?;
        if let Some(requirement) = templates.get(&req_id) {
            add_requirement(&mut requirements, skills, r.u32("skill_id")?, requirement);
        }
        Ok(())
    })?;
    for_each_row(conn, "SELECT * FROM skill_req_skill_tags", [], |r| {
        let req_id = r.u32("skill_req_id")?;
        if let Some(requirement) = templates.get(&req_id) {
            let tag_id = r.u32("skill_tag_id")?;
            for &skill_id in tagged_skills.get(&tag_id).map_or(&[][..], Vec::as_slice) {
                add_requirement(&mut requirements, skills, skill_id, requirement);
            }
        }
        Ok(())
    })?;
    Ok(requirements)
}

fn buff_ids(unit: &WorldObject) -> std::collections::HashSet<u32> {
    unit.with_base_unit(|b| {
        b.buffs()
            .effects
            .iter()
            .map(|e| e.template.id)
            .filter(|id| *id != 0)
            .collect()
    })
}

/// `SkillRequirementRules.AllowsCast`: forbid rows fail when their buff/tag is carried;
/// require rows need at least one match across all require rows.
pub fn allows_cast(
    requirements: &[Arc<SkillRequirement>],
    mut carries_buff: impl FnMut(&SkillRequirement) -> bool,
    mut carries_tag: impl FnMut(&SkillRequirement) -> bool,
) -> Result<(), FailedRequirement> {
    let mut saw_require_row = false;
    let mut any_require_passed = false;
    for requirement in requirements {
        if is_ignored_peace_zone_forbid(requirement) {
            continue;
        }
        let has_buff = carries_buff(requirement);
        let has_tag = carries_tag(requirement);
        if requirement.require {
            saw_require_row = true;
            if has_buff || has_tag {
                any_require_passed = true;
            }
            continue;
        }
        if has_buff || has_tag {
            return Err(FailedRequirement {
                id: requirement.id,
                message: requirement.message.clone(),
            });
        }
    }
    if saw_require_row && !any_require_passed {
        if let Some(requirement) = requirements.iter().find(|r| r.require) {
            return Err(FailedRequirement {
                id: requirement.id,
                message: requirement.message.clone(),
            });
        }
    }
    Ok(())
}

/// Evaluates the skill's attached rows against the caster/target buffs. Returns the failed row
/// (and its authored message) when the cast must be refused.
pub fn failed_requirement(
    server: &GameServer,
    template: &SkillTemplate,
    caster: &WorldObject,
    target: Option<&WorldObject>,
) -> Option<FailedRequirement> {
    let data = &server.game_data.systems.skills;
    let requirements = data.skill_requirements(template.id);
    if requirements.is_empty() {
        return None;
    }
    // Snapshot each unit separately; never hold object locks together or per requirement.
    let caster_buffs = buff_ids(caster);
    let target_buffs = target.filter(|o| o.is_unit()).map(buff_ids);
    // The portable cannon swaps a folded glider into the bag. Its old carry restrictions
    // (rows 13/35) also match the glider equipment buffs, so ignore them for the cannon while
    // it is equipped but not gliding.
    let portable_cannon = template.id == super::glider::CARRY_PORTABLE_HARPOON_CANNON
        && caster.as_player().is_some_and(|player| {
            super::glider::equipped_glider(server, player).is_some()
                && !super::glider::is_gliding(server, caster)
        });
    let ignored = |requirement: &SkillRequirement| {
        portable_cannon && !requirement.require && matches!(requirement.id, 13 | 35)
    };
    let carries_buff = |requirement: &SkillRequirement| {
        if ignored(requirement) || requirement.buff_id == 0 {
            return false;
        }
        let active = if requirement.target {
            target_buffs.as_ref()
        } else {
            Some(&caster_buffs)
        };
        active.is_some_and(|active| active.contains(&requirement.buff_id))
    };
    let carries_tag = |requirement: &SkillRequirement| {
        if ignored(requirement) || requirement.buff_tag_id == 0 {
            return false;
        }
        let active = if requirement.target {
            target_buffs.as_ref()
        } else {
            Some(&caster_buffs)
        };
        active.is_some_and(|active| {
            data.buffs_by_tag(requirement.buff_tag_id)
                .is_some_and(|ids| ids.iter().any(|id| active.contains(id)))
        })
    };
    allows_cast(requirements, carries_buff, carries_tag).err()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(
        id: u32,
        require: bool,
        buff_id: u32,
        buff_tag_id: u32,
        message: &str,
    ) -> Arc<SkillRequirement> {
        Arc::new(SkillRequirement {
            id,
            buff_id,
            buff_tag_id,
            require,
            message: message.into(),
            ..Default::default()
        })
    }

    #[test]
    fn loader_resolves_polarity_dedup_and_skill_tag_bindings() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE skill_reqs (id INT, target TEXT, buff_id INT, buff_tag_id INT,
                                      default_result TEXT, message TEXT);
             CREATE TABLE skill_req_skills (skill_req_id INT, skill_id INT);
             CREATE TABLE skill_req_skill_tags (skill_req_id INT, skill_tag_id INT);
             INSERT INTO skill_reqs VALUES
                (20,'t',NULL,77,'f','target forbid'),
                (10,'f',55,NULL,'t','deny'),
                (15,'f',NULL,294,'f','require focus'),
                (37,'t',0,371,'f','target require'),
                (30,'f',1,NULL,'t','first'),
                (30,'f',2,NULL,'t','last');
             INSERT INTO skill_req_skills VALUES
                (10,123),(15,123),(15,100),(15,0),(999,456),(30,123);
             INSERT INTO skill_req_skill_tags VALUES (20,88),(15,77),(37,88);",
        )
        .unwrap();
        let mut skills = HashMap::new();
        for id in [100u32, 123, 200] {
            skills.insert(
                id,
                Arc::new(SkillTemplate {
                    id,
                    ..SkillTemplate::default()
                }),
            );
        }
        let tagged_skills = HashMap::from([(77u32, vec![123u32, 999]), (88u32, vec![123u32, 200])]);
        let requirements = load(&conn, &skills, &tagged_skills).unwrap();
        let ids = |skill: u32| -> Vec<u32> {
            requirements
                .get(&skill)
                .map(|l| l.iter().map(|r| r.id).collect())
                .unwrap_or_default()
        };
        // Binding order: skill_req_skills first, then tag expansions; duplicates are kept once.
        assert_eq!(ids(123), vec![10, 15, 30, 20, 37]);
        assert_eq!(ids(200), vec![20, 37]);
        assert_eq!(ids(100), vec![15]);
        assert!(!requirements.contains_key(&0));
        assert!(!requirements.contains_key(&456));
        let skill_123 = &requirements[&123];
        let by_id = |id: u32| skill_123.iter().find(|r| r.id == id).unwrap();
        assert_eq!(by_id(10).message, "deny");
        assert!(!by_id(10).require && by_id(10).buff_id == 55);
        // Duplicate row id: the later row wins (dictionary indexer assignment).
        assert_eq!(by_id(30).message, "last");
        assert_eq!(by_id(30).buff_id, 2);
        // Only design rows with default_result=false become require rows.
        assert!(by_id(15).require && by_id(15).buff_tag_id == 294);
        assert!(by_id(37).require && by_id(37).target);
        assert!(!by_id(20).require && by_id(20).target);
    }

    #[test]
    fn rules_match_row_polarity_and_peace_zone_ignore_list() {
        for id in [15u32, 37, 58, 59] {
            assert!(!is_row_forbidding(id, false));
            assert!(is_row_forbidding(id, true));
        }
        for id in [10u32, 25, 35, 100, 232] {
            assert!(is_row_forbidding(id, false));
            assert!(is_row_forbidding(id, true));
        }
        for id in [25u32, 115, 232, 286, 371] {
            let forbid = req(id, false, 1, 0, "peace");
            assert!(is_ignored_peace_zone_forbid(&forbid));
            let require = req(id, true, 1, 0, "need");
            assert!(!is_ignored_peace_zone_forbid(&require));
        }
        let normal = req(20, false, 1, 0, "normal");
        assert!(!is_ignored_peace_zone_forbid(&normal));
    }

    #[test]
    fn allows_cast_combines_require_rows_and_reports_the_right_failure() {
        let require_a = req(58, true, 10, 0, "restrained");
        let require_b = req(59, true, 0, 20, "feared");
        let list = vec![require_a.clone(), require_b.clone()];
        // Neither require row carries its buff/tag: the first require row is reported.
        assert_eq!(
            allows_cast(&list, |_| false, |_| false),
            Err(FailedRequirement {
                id: 58,
                message: "restrained".into(),
            })
        );
        // Either require row passing is enough.
        assert_eq!(allows_cast(&list, |r| r.id == 58, |_| false), Ok(()));
        assert_eq!(allows_cast(&list, |_| false, |r| r.id == 59), Ok(()));

        let forbid = req(20, false, 10, 0, "forbidden");
        let list = vec![require_a.clone(), forbid];
        assert_eq!(
            allows_cast(&list, |_| true, |_| false),
            Err(FailedRequirement {
                id: 20,
                message: "forbidden".into(),
            })
        );
        // Peace-zone notice forbids are skipped even when their buff is carried.
        let notice = req(25, false, 10, 0, "peace");
        let list = vec![notice, require_a];
        assert_eq!(allows_cast(&list, |_| true, |_| false), Ok(()));
        // A require row with a peace-zone id is not ignored.
        let require_notice = req(25, true, 10, 0, "need");
        assert_eq!(
            allows_cast(&[require_notice], |_| false, |_| false),
            Err(FailedRequirement {
                id: 25,
                message: "need".into(),
            })
        );
    }

    #[test]
    #[ignore = "needs AAEMU_COMPACT_DB"]
    fn real_skill_requirements_load_the_35_bindings() {
        let Ok(path) = std::env::var("AAEMU_COMPACT_DB") else {
            return;
        };
        let conn =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut skills = HashMap::new();
        for_each_row(&conn, "SELECT id FROM skills", [], |r| {
            let id = r.u32("id")?;
            skills.insert(
                id,
                Arc::new(SkillTemplate {
                    id,
                    ..SkillTemplate::default()
                }),
            );
            Ok(())
        })
        .unwrap();
        let mut tagged_skills = HashMap::new();
        for_each_row(
            &conn,
            "SELECT tag_id, skill_id FROM tagged_skills",
            [],
            |r| {
                tagged_skills
                    .entry(r.u32("tag_id")?)
                    .or_insert_with(Vec::new)
                    .push(r.u32("skill_id")?);
                Ok(())
            },
        )
        .unwrap();
        let requirements = load(&conn, &skills, &tagged_skills).unwrap();
        assert!(requirements.len() > 1000);
        let all: Vec<_> = requirements.values().flatten().collect();
        assert!(all.iter().any(|r| r.require));
        assert!(all
            .iter()
            .filter(|r| r.require)
            .all(|r| matches!(r.id, 15 | 37 | 58 | 59)));
        assert!(all.iter().any(|r| r.target && !r.require));
        assert!(all.iter().all(|r| !r.message.is_empty()));
        let cannon = requirements.get(&15660).unwrap();
        assert!(cannon
            .iter()
            .any(|r| r.id == 35 && !r.require && r.buff_tag_id == 367));
    }
}
