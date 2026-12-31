//! Real 3.5 `compact.sqlite3` data-loader checks (skipped when the data file is absent).

use std::path::Path;

use aaemu_game::data::attribute_limits::{CharacterPStatLimits, UnitAttributeLimits};
use aaemu_game::data::experience::{load_heir_level_rows, load_level_rows};
use aaemu_game::data::formulas::FormulaManager;
use aaemu_game::data::items::TemplateKind;
use aaemu_game::data::skills::{
    BuffSwap, HighAbilityData, SkillAttributeWeight, SkillData, ABILITY_NONE,
};
use aaemu_game::data::world_data::{FactionData, Localization, PortalData, ZoneData};
use aaemu_game::data::{CharacterData, ContentConfigs, ExperienceTable, ItemData};

fn compact_db() -> Option<rusqlite::Connection> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app/Data/compact.sqlite3");
    if !path.is_file() {
        return None;
    }
    let conn =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open compact.sqlite3 read-only");
    Some(conn)
}

#[test]
fn experience_and_heir_levels_load_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    let levels = load_level_rows(&conn).expect("levels table");
    let mut table = ExperienceTable::from_templates(levels, 55).expect("levels validate");
    let heir = load_heir_level_rows(&conn).expect("heir_levels table");
    assert_eq!(heir.len(), 8, "3.5 compact has 8 heir level rows");
    table.load_heir_levels(heir);
    let first = table.heir_level_template(0).expect("heir level 0");
    assert_eq!(
        (
            first.id,
            first.req_item_count,
            first.req_item_id,
            first.req_total_exp,
            first.step
        ),
        (1, 8, 8_001_964, 3_777_158, 0)
    );
    assert_eq!(
        table.heir_level_template(7).map(|t| t.req_total_exp),
        Some(16_511_457)
    );
    assert_eq!(table.heir_level_from_exp(0), 0);
    assert_eq!(table.heir_level_from_exp(3_777_158), 1);
    assert_eq!(table.heir_level_from_exp(16_511_457), 7);
    assert_eq!(table.heir_level_template(8), None);
}

#[test]
fn skill_extra_loaders_load_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    let skills = SkillData::load(&conn).expect("skills load");
    // 3.5 `buffs.group_id` / `group_rank` reach the wire/persistence template.
    let buff = skills.buff(53).expect("buff 53");
    assert_eq!((buff.group_id, buff.group_rank), (2, 1));
    let buff = skills.buff(261).expect("buff 261");
    assert_eq!((buff.group_id, buff.group_rank), (5, 5));

    // `SkillAuthorityGameData.HeirSkills` (32 `heir_skills` rows, 62 joined successor rows).
    assert_eq!(skills.heir_skills.len(), 62);
    let heir = skills.heir_skill(36_446).expect("heir skill 36446");
    assert_eq!(
        *heir,
        aaemu_game::data::skills::HeirSkill {
            group_id: 2,
            origin_id: 12_026,
            successor_id: 36_446,
            step: 2,
            points: 1,
            ability: 1,
            high_ability: 0,
            required_ability_level: 35,
            level_step: 4,
        }
    );
    assert!(skills.heir_skill(18_132).is_none());

    // `SkillManager.LoadHighAbilityResources`.
    assert_eq!(skills.high_ability_capacities.len(), 10);
    assert_eq!(
        skills.try_get_high_ability(1, 1),
        Some(HighAbilityData {
            id: 1,
            capacity: 400,
            or_unit_reqs: false,
        })
    );
    assert_eq!(skills.try_get_high_ability(1, 2), None);
    assert_eq!(skills.try_get_high_ability_capacity(1, 2, 3), Some(1200));
    assert_eq!(skills.try_get_high_ability_capacity(1, 1, 2), Some(800));
    assert_eq!(
        skills.try_get_high_ability_capacity(ABILITY_NONE, ABILITY_NONE, 10),
        Some(400)
    );
    assert_eq!(
        skills.try_get_high_ability_capacity(ABILITY_NONE, ABILITY_NONE, ABILITY_NONE),
        Some(0)
    );

    // `passive_buffs` 3.5 columns.
    assert_eq!(skills.passive_buffs.len(), 244);
    let p1 = skills.passive_buff(1).expect("passive buff 1");
    assert_eq!(
        (
            p1.ability_id,
            p1.buff_id,
            p1.high_ability_id,
            p1.level,
            p1.req_points,
            p1.active,
            p1.skill_points
        ),
        (6, 479, 0, 1, 7, false, 1)
    );

    // `default_skills` + `character_default_skills` (3.5 `default_skills` columns).
    let ds22 = skills
        .default_skills
        .iter()
        .find(|d| d.id == 22)
        .expect("default skill 22");
    assert_eq!(
        (
            ds22.skill_id,
            ds22.slot,
            ds22.add_to_slot,
            ds22.skill_active_type_id,
            ds22.skill_book_category_id,
            ds22.character_specific
        ),
        (10594, 21, true, 1, 3, false)
    );
    assert!(skills.is_default_skill(10594));
    assert!(!skills.is_default_skill(999_999));
    assert_eq!(
        skills.character_action_skill_ids.get(&(8, 1)),
        Some(&vec![162, 170])
    );
    let defaults = skills.starting_action_defaults(8, 1);
    assert_eq!(defaults.len(), 11 + 2);
    assert_eq!(defaults[defaults.len() - 2].id, 162);
    assert_eq!(defaults[defaults.len() - 1].id, 170);
    assert!(defaults.iter().all(|d| d.add_to_slot));
    // Race/gender without authored defaults still gets the shared list.
    assert_eq!(skills.starting_action_defaults(99, 99).len(), 11);

    // `buff_swap_skills` (`SkillAuthorityGameData.GetBuffSwaps`).
    assert_eq!(skills.buff_swaps.len(), 33);
    assert_eq!(
        skills.buff_swaps(34275),
        &[
            BuffSwap {
                buff_id: 18369,
                origin_skill_id: 34091,
            },
            BuffSwap {
                buff_id: 18497,
                origin_skill_id: 34091,
            },
        ]
    );
    assert!(skills.buff_swaps(0).is_empty());

    // `skill_dynamic_effects`: selective items (Add semantics, unique skill ids) and
    // Bless Uthstin (TryAdd semantics, first row wins).
    assert_eq!(skills.dynamic_effects.selective_items.len(), 343);
    assert_eq!(skills.dynamic_effects.bless_uthstins.len(), 84);
    let sel = skills
        .dynamic_effects
        .selective_items
        .get(&33437)
        .expect("selective item 33437");
    assert_eq!(
        (sel.effect.as_str(), sel.select, sel.consume_item_count),
        ("selective_item", 1, 1)
    );
    assert_eq!(sel.item_selections.len(), 4);
    assert_eq!(
        (sel.item_selections[0].item, sel.item_selections[0].count),
        (40572, 1)
    );
    let bless = skills
        .dynamic_effects
        .bless_uthstins
        .get(&100_000)
        .expect("bless uthstin 100000");
    assert_eq!(
        (bless.item_function.as_str(), bless.rise, bless.drop),
        ("normal", 1, 1)
    );
    assert_eq!(
        bless.rise_weight,
        SkillAttributeWeight {
            str_weight: 100,
            ..Default::default()
        }
    );
    assert_eq!(
        bless.drop_weight,
        SkillAttributeWeight {
            dex: 100,
            ..Default::default()
        }
    );
}

#[test]
fn core_data_loaders_load_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    let configs = ContentConfigs::load(&conn).expect("content_configs");
    let mut items = ItemData::load(&conn).expect("items");
    // 3.5 `item_socket_chances.cost_ratio` is a percentage converted to the 0..10000 roll
    // scale and clamped; keyed by `id` (the next-socket number).
    assert_eq!(items.socket_chance(0), 10_000); // id 1, cost_ratio 100
    assert_eq!(items.socket_chance(2), 10_000); // id 3, cost_ratio 180 -> clamp
    assert_eq!(items.socket_chance(9_000_000), 7_000); // id 9000001, cost_ratio 70
    assert_eq!(items.socket_chance(6), 0); // id 7 absent
    let loc = Localization::load(&conn, "en_us").expect("localization");
    let _factions = FactionData::load(&conn, &loc).expect("factions");
    let _zones = ZoneData::load(&conn).expect("zones");
    let _formulas = FormulaManager::load(&conn).expect("formulas");
    let _attr = UnitAttributeLimits::load(&conn).expect("unit attribute limits");
    let _pstat = CharacterPStatLimits::load(&conn).expect("pstat limits");
    let app_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    let _portals = PortalData::load(&conn, &app_path, &loc).expect("portals");
    let mut characters = CharacterData::load(&conn, &app_path, |_, _| 0, 0).expect("characters");
    // 3.5 Actability multipliers come from the 31 `expert_limits` rows (step = row order).
    assert_eq!(characters.expert_limits.len(), 31);
    assert_eq!(characters.actability_exp_multiplier(4), 1.8);
    assert_eq!(characters.actability_labor_cost_multiplier(4), 0.85);
    assert_eq!(characters.actability_production_time_multiplier(4), 0.94);
    // 3.5 server tables live in `compact.server.table.sqlite3`.
    let server_path = app_path.join("Data").join("compact.server.table.sqlite3");
    if server_path.is_file() {
        let server = rusqlite::Connection::open_with_flags(
            &server_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .expect("open compact.server.table.sqlite3 read-only");
        items
            .load_server_tables(&server)
            .expect("item server tables");
        characters
            .load_server_tables(&server)
            .expect("character server tables");
        assert_eq!(items.loot_pack_dropping_npc.len(), 4407);
        assert_eq!(
            items
                .loot_pack_dropping_npc
                .values()
                .map(Vec::len)
                .sum::<usize>(),
            13835
        );
        assert_eq!(items.loot_pack_dropping_npc.get(&1).map(Vec::len), Some(1));
        assert_eq!(
            characters.default_action_bar_actions,
            vec![(18791, 10), (18792, 11), (4045, 12)]
        );
    }
    // 3.5 `item_grades` has no 1.2 grade-enchant ratios; 3.5 caps come from
    // `items.max_enchantable_grade`.
    let grade = items.full_grade(2).expect("item grade 2");
    assert_eq!(
        (
            grade.grade_order,
            grade.upgrade_ratio,
            grade.stat_multiplier,
            grade.refund_multiplier
        ),
        (2, 100_000, 108, 150)
    );
    assert!((grade.durability - 1.05).abs() < 1e-6);
    assert_eq!(grade.enchant_success_ratio, 0);
    let capped = items.template(9002040).expect("item 9002040");
    assert_eq!(
        (
            capped.max_enchantable_grade,
            capped.gradable,
            capped.fixed_grade,
            capped.disenchantable
        ),
        (-1, false, 4, true)
    );
    assert!(!capped.grade_enchantable);
    // 3.5 `characters` repeats race/gender rows: first wins (TryAdd), later rows ignored.
    let t = characters.template(2, 2).expect("race 2 gender 2");
    assert_eq!((t.model_id, t.creatable), (13, true));
    let t = characters.template(1, 1).expect("race 1 gender 1");
    assert_eq!(
        (
            t.model_id,
            t.faction_id,
            t.zone_id,
            t.return_district_id,
            t.resurrection_district_id,
            t.creatable
        ),
        (10, 101, 179, 342, 343, true)
    );
    assert_eq!(
        (
            t.default_custom_id,
            t.default_fx_voice_sound_pack_id,
            t.default_system_voice_sound_pack_id,
            t.face_item_id
        ),
        (301, 0, 86, 19838)
    );
    assert_eq!(
        (
            t.fight_preview_cloth_pack_id,
            t.fight_preview_weapon_pack_id,
            t.love_preview_cloth_pack_id,
            t.love_preview_weapon_pack_id
        ),
        (1954, 564, 1957, 567)
    );
    assert_eq!(
        (
            t.magic_preview_cloth_pack_id,
            t.magic_preview_weapon_pack_id,
            t.preview_cloth_pack_id,
            t.wild_preview_cloth_pack_id,
            t.wild_preview_weapon_pack_id
        ),
        (1955, 566, 183, 1956, 565)
    );

    // `Holdable` 3.5 columns.
    let h = items.holdables.get(&1).expect("holdable 1");
    assert_eq!(h.kind_id, 0);
    assert_eq!(h.name.chars().count(), 3);
    assert_eq!(
        (
            h.pose_id,
            h.sound_material_id,
            h.anim_l1_ratio,
            h.anim_l2_ratio,
            h.anim_r1_ratio,
            h.anim_r2_ratio,
            h.gear_score_multiplier
        ),
        (2, 16, 50, 50, 50, 50, 800)
    );
    // `WearableKind` / `WearableSlot` 3.5 columns.
    let k = items.wearable_kinds.get(&1).expect("wearable kind 1");
    assert_eq!(
        (k.full_buf_id, k.half_buf_id, k.sound_material_id),
        (714, 713, 1)
    );
    assert!((k.durability_ratio - 0.7).abs() < 1e-6);
    let s = items.wearable_slots.get(&1).expect("wearable slot 1");
    assert_eq!((s.id, s.coverage, s.gear_score_multiplier), (1, 15, 360));
    // `RuneTemplate` 3.5 columns.
    let r = items.runes.get(&43154).expect("rune 43154");
    assert_eq!(
        (
            r.eiset_id,
            r.equip_item_tag_id,
            r.equip_item_id,
            r.equip_slot_group_id,
            r.ignore_equip_item_tag
        ),
        (454, 9_000_030, 0, 36, false)
    );
    let r = items.runes.get(&24721).expect("rune 24721");
    assert_eq!(
        (r.equip_slot_group_id, r.gem_visual_effect_id, r.eiset_id),
        (1, 11, 0)
    );
    // `BackpackTemplate` 3.5 columns.
    let b = items.backpacks.get(&42952).expect("backpack 42952");
    assert_eq!(b.freshness_group_id, 1);
    assert_eq!(b.storage_visual.len(), 56);
    let b = items.backpacks.get(&14677).expect("backpack 14677");
    assert_eq!(
        (
            b.glider_anim_action_id,
            b.glider_fast_anim_action_id,
            b.glider_sliding_anim_action_id,
            b.glider_slow_anim_action_id
        ),
        (14, 15, 17, 16)
    );
    // `ItemTemplate` 3.5 fields (AuctionSettings charge, point prices, expedition level).
    let t = items.template(4740).expect("item 4740");
    assert_eq!(
        (
            t.disallow_coffer,
            t.contribution_point_price,
            t.expedition_level,
            t.auction_charge,
            t.auction_charge_default
        ),
        (false, 2, 2, 0, true)
    );
    let t = items.template(45124).expect("item 45124");
    assert!(t.disallow_coffer);
    let t = items.template(21270).expect("item 21270");
    assert_eq!((t.auction_charge, t.auction_charge_default), (100, true));
    let t = items.template(41241).expect("item 41241");
    assert_eq!((t.auction_charge, t.auction_charge_default), (100, false));

    // `EquipTemplate` 3.5 fields (armor / weapon / accessory).
    let armor = |id: u32| {
        items
            .template(id)
            .and_then(|t| t.equip())
            .unwrap_or_else(|| panic!("armor {id}"))
    };
    let a = armor(1177);
    assert_eq!(
        (
            a.asset_id,
            a.asset2_id,
            a.enhanced_item_material_id,
            a.skin_kind_id,
            a.use_as_stat,
            a.item_rnd_attr_category_id,
            a.or_unit_reqs
        ),
        (188, 0, 0, 3, true, 0, false)
    );
    let a = armor(28821);
    assert!(a.equip_only_has_armor_visual);
    assert_eq!(a.no_visual_error_message.len(), 57);
    let a = armor(41315);
    assert!(a.invisible_asset);
    assert_eq!((a.asset_id, a.asset2_id), (3981, 3981));
    let a = armor(8000924);
    assert!(a.invisible_asset);
    assert_eq!(
        (
            a.item_rnd_attr_category_id,
            a.recharge_rnd_attr_unit_modifier_restrict_item_id,
            a.rnd_attr_unit_modifier_lifetime,
            a.skin_kind_id
        ),
        (8_000_002, 8_000_961, 43_200, 1)
    );
    let a = armor(26871);
    assert_eq!(a.recharge_restrict_item_id, 35_027);

    let w = armor(5);
    assert_eq!(
        (
            w.asset_id,
            w.enhanced_item_material_id,
            w.fixed_visual_effect_id,
            w.skin_kind_id,
            w.use_as_stat,
            w.drawn_scale,
            w.worn_scale
        ),
        (5001, 0, 0, 3, true, 1.0, 1.0)
    );
    let w = armor(38919);
    assert_eq!(
        (
            w.asset_id,
            w.fixed_visual_effect_id,
            w.skin_kind_id,
            w.use_as_stat
        ),
        (455, 10, 1, false)
    );
    let w = armor(18661);
    assert_eq!(w.item_rnd_attr_category_id, 265);
    let w = armor(34259);
    assert!(w.or_unit_reqs);

    let ac = armor(2962);
    assert_eq!(ac.item_rnd_attr_category_id, 1);
    assert!(!ac.or_unit_reqs);
    assert_eq!(
        (
            ac.recharge_restrict_item_id,
            ac.recharge_rnd_attr_unit_modifier_restrict_item_id
        ),
        (0, 0)
    );
    let ac = armor(14336);
    assert!(ac.or_unit_reqs);
    assert_eq!(ac.rnd_attr_unit_modifier_lifetime, 0);

    // `ItemProcTemplate` 3.5 columns.
    assert_eq!(items.item_procs.len(), 250);
    let p = items.item_proc(1).expect("item proc 1");
    assert_eq!(
        (
            p.skill_id,
            p.chance_kind,
            p.chance_rate,
            p.chance_param,
            p.cooldown_sec,
            p.finisher,
            p.item_level_based_chance_bonus,
            p.description.chars().count(),
            p.description.len(),
            p.or_unit_reqs,
            p.trigger_skill_id,
            p.trigger_tag_id
        ),
        (14041, 2, 10, 0, 0, false, 0, 12, 30, false, 0, 0)
    );
    assert!(items.item_proc(158).expect("proc 158").or_unit_reqs);
    assert_eq!(
        items.item_proc(108).expect("proc 108").trigger_skill_id,
        10547
    );
    let _ = configs;
}

#[test]
fn systems_skills_load_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    let app_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    let files = aaemu_game::data::client_files::ClientFileManager::from_sources(&[], &app_path);
    // `Data::load` opens `compact.server.table.sqlite3` next to `compact.sqlite3`.
    let ctx = aaemu_game::systems::DataLoadCtx {
        conn: &conn,
        app_path: &app_path,
        files: &files,
        language: "en_us",
    };
    let data = aaemu_game::systems::skills::data::Data::load(&ctx).expect("systems skills load");
    assert_eq!(data.skills.len(), 27334);
    // 3.5 top-level `skills.second_cooldown_tag_id` / `third_cooldown_tag_id` load (all 0).
    assert!(data
        .skills
        .values()
        .all(|s| s.second_cooldown_tag_id == 0 && s.third_cooldown_tag_id == 0));
    assert_eq!(data.buffs.len(), 22326);
    // 3.5 `SkillTargetType.Slave` (20) and `IgnoreProtected` (25) skills in the shipped data.
    assert_eq!(
        data.skills.values().filter(|s| s.target_type == 20).count(),
        222
    );
    assert_eq!(
        data.skills.values().filter(|s| s.target_type == 25).count(),
        5
    );
    assert_eq!(data.plots.plots.len(), 3091);
    assert_eq!(data.plots.events.len(), 22198);
    assert_eq!(data.anims.anims.len(), 914);
    assert_eq!(
        data.effects
            .get(&aaemu_game::systems::skills::data::EffectKind::NpcSpawnerSpawnEffect)
            .map(|m| m.len()),
        Some(7161)
    );
    // 3.5 `DoodadItemChangeEffect` (`doodad_item_change_effects`): 127 templates, used by the
    // item-change skills (`29236` -> effect `46426`, `idx = 0`).
    assert_eq!(
        data.effect(
            aaemu_game::systems::skills::data::EffectKind::DoodadItemChangeEffect,
            1
        ),
        Some(
            &aaemu_game::systems::skills::data::EffectTemplate::DoodadItemChange(
                aaemu_game::systems::skills::data::effects::DoodadItemChangeEffect {
                    id: 1,
                    idx: 0,
                }
            )
        )
    );
    assert_eq!(
        data.effects
            .get(&aaemu_game::systems::skills::data::EffectKind::DoodadItemChangeEffect)
            .map(|m| m.len()),
        Some(127)
    );
    assert_eq!(
        data.skill(29236)
            .and_then(|s| s.effects.first())
            .and_then(|e| e.template),
        Some((
            aaemu_game::systems::skills::data::EffectKind::DoodadItemChangeEffect,
            1
        ))
    );
    assert_eq!(data.combat_buffs.values().map(Vec::len).sum::<usize>(), 41);
    assert_eq!(data.buff_game_data.tolerances.len(), 18);
    assert_eq!(data.resurrection_waiting_times.len(), 10);
    assert!(!data.buff_breakers.is_empty());
    // 3.5 `BuffTriggerTemplate` fields: agents, tags and stack/delay flags load from the row.
    let trigger = data
        .buff_triggers_for(975)
        .iter()
        .find(|t| t.id == 8460)
        .expect("trigger 8460");
    assert_eq!(trigger.kind, 6);
    assert_eq!(trigger.delay_time, 2000);
    assert_eq!(trigger.source_agent_id, 3);
    assert_eq!(trigger.source_buff_tag_id, 3110);
    assert_eq!(trigger.target_agent_id, 3);
    let owner_tag = data
        .buff_triggers_for(182)
        .iter()
        .find(|t| t.id == 2945)
        .expect("trigger 2945");
    assert_eq!(owner_tag.owner_buff_tag_id, 116);
    assert_eq!(owner_tag.owner_no_buff_tag_id, 0);
    let stack = data
        .buff_triggers_for(17279)
        .iter()
        .find(|t| t.id == 7461)
        .expect("trigger 7461");
    assert!(stack.use_stack_count);
    assert_eq!(stack.kind, 16);
    let time = data
        .buff_triggers_for(20441)
        .iter()
        .find(|t| t.id == 8167)
        .expect("trigger 8167");
    assert_eq!(time.kind, 21);
    assert_eq!(time.delay_time, 1000);
    // 3.5 has no `need_learn`/`milestone_id`: derived from `ability_id` / 0.
    let class_skill = data.skills.get(&10399).expect("skill 10399");
    assert_eq!(class_skill.ability_id, 3);
    assert!(class_skill.need_learn);
    assert_eq!(class_skill.milestone_id, 0);
    let general = data.skills.get(&2).expect("skill 2");
    assert_eq!(general.ability_id, 0);
    assert!(!general.need_learn);

    // 3.5 `spawn_effects` min/max placement ranges (skill 16442's three Chained Souls and a
    // ranged spawn) and the effect rows of that skill.
    use aaemu_game::systems::skills::data::{EffectKind, EffectTemplate};
    let spawn = |id: u32| match data.effect(EffectKind::SpawnEffect, id) {
        Some(EffectTemplate::Spawn(e)) => e,
        other => panic!("spawn effect {id}: {other:?}"),
    };
    let first = spawn(1122);
    assert_eq!(
        (
            first.pos_angle_min,
            first.pos_angle_max,
            first.pos_distance_min,
            first.pos_distance_max
        ),
        (0.0, 0.0, 5.0, 5.0)
    );
    assert_eq!(spawn(1123).pos_angle_min, 30.0);
    assert_eq!(spawn(1124).pos_angle_min, 330.0);
    let ranged = spawn(2369);
    assert_eq!(
        (
            ranged.pos_angle_min,
            ranged.pos_angle_max,
            ranged.pos_distance_min,
            ranged.pos_distance_max
        ),
        (0.0, 359.0, 6.0, 12.0)
    );
    let tombstone = data.skill(16442).expect("skill 16442");
    assert_eq!(tombstone.effects.len(), 3);
    assert!(tombstone.effects.iter().all(|e| {
        e.weight == 1 && matches!(e.template, Some((EffectKind::SpawnEffect, 1122..=1124)))
    }));
    // 3.5 `CastingUse`: `skills.casting_useable` and `plot_next_events.casting_useable`.
    assert!(data.skill(34120).expect("skill 34120").casting_useable);
    assert!(!data.skill(2).expect("skill 2").casting_useable);
    // 3.5 high-ability resource data: skill cost/active high ability, buff tick charges,
    // `HighAbilityResourceEffect` table, and `plot_conditions.or_unit_reqs`.
    let high_skill = data.skill(34120).expect("skill 34120");
    assert_eq!(
        (
            high_skill.high_ability_id,
            high_skill.min_high_ability_resource,
            high_skill.max_high_ability_resource
        ),
        (1, 4, 6)
    );
    let high_buff = data.buff(18506).expect("buff 18506");
    assert_eq!(
        (
            high_buff.min_high_ability_resource,
            high_buff.max_high_ability_resource
        ),
        (1, 1)
    );
    assert_eq!(
        data.effects
            .get(&EffectKind::HighAbilityResourceEffect)
            .map(|m| m.len()),
        Some(39)
    );
    let high_effect = data.effect(EffectKind::HighAbilityResourceEffect, 1);
    assert_eq!(
        high_effect,
        Some(&EffectTemplate::HighAbilityResource(
            aaemu_game::systems::skills::data::effects::HighAbilityResourceEffect {
                id: 1,
                max_high_ability_resource: 300,
                min_high_ability_resource: 300,
            }
        ))
    );
    assert!(data
        .plots
        .conditions
        .values()
        .any(|c| c.or_unit_reqs && c.kind == 20));
    // 3.5 `buff_tick_effects.check_target_tag_src` / `check_no_target_tag_src`.
    let tick_buff = data.buff(20343).expect("buff 20343");
    let tagged_tick = tick_buff
        .tick_effects
        .iter()
        .find(|t| t.effect_id == 58823)
        .expect("tick effect 58823");
    assert_eq!(
        (
            tagged_tick.target_buff_tag_id,
            tagged_tick.target_no_buff_tag_id,
            tagged_tick.check_target_tag_src,
            tagged_tick.check_no_target_tag_src
        ),
        (2908, 0, true, false)
    );
    let no_tag_tick = tick_buff
        .tick_effects
        .iter()
        .find(|t| t.effect_id == 58825)
        .expect("tick effect 58825");
    assert_eq!(
        (
            no_tag_tick.target_buff_tag_id,
            no_tag_tick.target_no_buff_tag_id,
            no_tag_tick.check_target_tag_src,
            no_tag_tick.check_no_target_tag_src
        ),
        (0, 2908, false, true)
    );
    let casting_use_event = data
        .plots
        .events
        .get(&20894)
        .expect("plot event 20894")
        .next_events
        .iter()
        .find(|n| n.id == 24117)
        .expect("plot next event 24117");
    assert!(casting_use_event.casting && casting_use_event.casting_useable);
}

#[test]
fn systems_data_load_from_35_compact_db() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app/Data/compact.sqlite3");
    if !path.is_file() {
        return;
    }
    let conn = aaemu_game::data::open_compact_with_server(&path).expect("open compact db");
    let app_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    let files = aaemu_game::data::client_files::ClientFileManager::from_sources(&[], &app_path);
    let ctx = aaemu_game::systems::DataLoadCtx {
        conn: &conn,
        app_path: &app_path,
        files: &files,
        language: "en_us",
    };
    let data = aaemu_game::systems::SystemsData::load(&ctx).expect("systems load");
    assert_eq!(data.skills.skills.len(), 27334);
    assert!(!data.npcs.npc.templates.is_empty());
    // `NpcManager.Load` `merchant_price_ratios`: NPC 14231 has ratio 150 / tradegood 150;
    // a missing NPC keeps C#'s 1.0 factor (`ratio <= 0` also -> 1.0).
    assert_eq!(
        data.npcs.npc.merchant_price_ratios.get(&14231),
        Some(&aaemu_game::systems::npcs::npc::data::MerchantPriceRatio {
            ratio: 150.0,
            tradegood_sale_ratio: 150.0,
        })
    );
    assert_eq!(data.npcs.npc.merchant_price_ratio(14231), 1.5);
    assert_eq!(data.npcs.npc.merchant_price_ratio(999_999), 1.0);
    assert_eq!(data.social.family.levels().count(), 5);
    assert_eq!(data.social.expedition.levels().count(), 8);
    assert_eq!(data.social.hero.count_schedules(), 460);
    // Portal cosmetics-ucc c3-legacy-doodadfuncs-and-place-skins: 3.5 `doodad_place_skins`
    // (3170 rows, 972 doodads) is loaded for surface placement gates; the Insignia Stamp
    // doodad 2633 accepts kinds 1..4.
    let place_skins: usize = data.npcs.doodad.place_skins.values().map(Vec::len).sum();
    assert_eq!(place_skins, 3_170);
    assert_eq!(data.npcs.doodad.place_skins.len(), 972);
    assert_eq!(
        data.npcs.doodad.place_skins.get(&2633),
        Some(&vec![1, 2, 3, 4])
    );
    // Portal Heroes h5-heroes-festival-schedule: 3.5 festival doodads are authored in
    // `game_schedule_doodads` with 2015 windows, so schedule-gated spawning keeps them out of
    // the capitals outside the event window (9527 has no authored schedule row).
    for id in [9503, 9517, 9518, 9526, 9528, 9529, 9544, 9613, 9636] {
        assert!(
            data.npcs.schedule.check_doodad_in_game_schedules(id),
            "festival doodad {id} must be schedule-gated"
        );
    }
    assert_eq!(
        data.npcs.schedule.game_schedule_doodads_data(9503),
        vec![145]
    );
    assert_eq!(
        data.npcs.schedule.game_schedule_doodads_data(9544),
        vec![146]
    );
    assert!(!data.npcs.schedule.check_doodad_in_game_schedules(9527));
    // `AttendanceGameData`: `account_attendance_rewards` (3065 rows, 2713 distinct keys) and
    // the exact/highest-year fallback lookup.
    assert_eq!(data.services.attendance.len(), 2713);
    let reward = data
        .services
        .attendance
        .get_reward(2026, 12, 24, false)
        .expect("2026-12-24 attendance reward");
    assert_eq!(
        (reward.item_id, reward.item_count, reward.grade_id),
        (29_730, 30, 0)
    );
    assert!(data
        .services
        .attendance
        .get_reward(2026, 12, 24, true)
        .is_none());
    // `NationGameData`: `nation_member_limits` (7 rows, ordered by `dominion_count`).
    assert_eq!(data.social.nation_data.member_limits.len(), 7);
    assert_eq!(
        data.social
            .nation_data
            .member_limits
            .iter()
            .map(|l| l.dominion_count)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4, 5, 6]
    );
    assert_eq!(data.social.nation_data.max_members_for_dominions(0), 100);
    assert_eq!(data.social.nation_data.max_members_for_dominions(2), 150);
    assert_eq!(data.social.nation_data.max_members_for_dominions(6), 200);
    assert_eq!(data.social.nation_data.max_members_for_dominions(9), 200);
    assert_eq!(data.quests.today_quest.steps().len(), 17);
    // `QuestManager.Load` grouped tables.
    assert_eq!(data.quests.group_quest_contexts.rows(), 97);
    assert_eq!(
        data.quests.get_group_quest_contexts(1),
        &[7612, 7613, 7614, 7615, 7674, 7675]
    );
    assert!(data.quests.get_group_quest_contexts(999_999).is_empty());
    assert_eq!(data.quests.group_doodads.rows(), 52);
    assert!(data.quests.quest_doodad_belongs_to_group(1, 11000));
    assert!(!data.quests.quest_doodad_belongs_to_group(1, 10986));
    assert!(data.quests.quest_doodad_belongs_to_group(2, 10986));
    assert!(!data.quests.quest_doodad_belongs_to_group(999_999, 11000));
    assert_eq!(data.quests.act_obj_alias_names.len(), 4451);
    assert_eq!(data.quests.get_act_obj_alias_name(4832).chars().count(), 15);
    assert_eq!(data.quests.get_act_obj_alias_name(99_999_999), "");

    // 3.5 `quest_act_*` classes absent from the 1.2 port.
    use aaemu_game::systems::quests::templates::ActKind;
    for (class, expected) in [
        ("QuestActConAcceptNpcGroup", 22),
        ("QuestActConReportNpcGroup", 83),
        ("QuestActObjCompleteQuestGroup", 14),
        ("QuestActObjGainHonorPoint", 2),
        ("QuestActObjGainLivingPoint", 2),
        ("QuestActObjLaborPower", 98),
        ("QuestActSupplyActability", 569),
        ("QuestActSupplyExpeditionExp", 57),
        ("QuestActSupplyFamilyExp", 9),
        ("QuestActSupplyLeadershipPoint", 66),
        ("QuestActSupplyContributionPoint", 58),
    ] {
        let n = data.quests.acts_of_type(class).count();
        assert_eq!(n, expected, "{class} loaded count");
    }
    let act = |id: u32, class: &str| {
        data.quests
            .act_template(id, class)
            .unwrap_or_else(|| panic!("{class} {id}"))
    };
    let accept_group = act(1, "QuestActConAcceptNpcGroup");
    assert_eq!(accept_group.kind.class_name(), "QuestActConAcceptNpcGroup");
    assert!(!accept_group.kind.counts_as_objective());
    assert!(matches!(
        accept_group.kind,
        ActKind::ConAcceptNpcGroup {
            quest_monster_group_id: 698
        }
    ));
    let report_group = act(1, "QuestActConReportNpcGroup");
    assert_eq!(report_group.kind.class_name(), "QuestActConReportNpcGroup");
    assert!(!report_group.kind.counts_as_objective());
    assert!(matches!(
        report_group.kind,
        ActKind::ConReportNpcGroup {
            quest_monster_group_id: 702,
            use_alias: true,
            alias_id: 4832,
        }
    ));
    let complete_group = act(1, "QuestActObjCompleteQuestGroup");
    assert_eq!(complete_group.count, 1);
    assert!(complete_group.kind.counts_as_objective());
    assert!(matches!(
        complete_group.kind,
        ActKind::ObjCompleteQuestGroup {
            quest_context_group_id: 1,
            accept_with: false,
            use_alias: true,
            alias_id: 4821,
        }
    ));
    let gain_honor = act(2, "QuestActObjGainHonorPoint");
    assert_eq!(gain_honor.count, 2000);
    assert!(gain_honor.kind.counts_as_objective());
    assert!(matches!(gain_honor.kind, ActKind::ObjGainHonorPoint));
    let gain_living = act(3, "QuestActObjGainLivingPoint");
    assert_eq!(gain_living.count, 2000);
    assert!(gain_living.kind.counts_as_objective());
    assert!(matches!(gain_living.kind, ActKind::ObjGainLivingPoint));
    let labor = act(3, "QuestActObjLaborPower");
    assert_eq!(labor.count, 50);
    assert!(labor.kind.counts_as_objective());
    assert!(matches!(
        labor.kind,
        ActKind::ObjLaborPower {
            actability_group_id: 5,
            use_alias: true,
            alias_id: 3731,
        }
    ));
    let actability = act(2, "QuestActSupplyActability");
    assert!(!actability.kind.counts_as_objective());
    assert!(matches!(
        actability.kind,
        ActKind::SupplyActability {
            actability_group_id: 34,
            point: 50,
        }
    ));
    let exp = act(5, "QuestActSupplyExpeditionExp");
    assert!(matches!(
        exp.kind,
        ActKind::SupplyExpeditionExp { point: 4 }
    ));
    let family = act(1, "QuestActSupplyFamilyExp");
    assert!(matches!(
        family.kind,
        ActKind::SupplyFamilyExp { point: 200 }
    ));
    let leadership = act(2, "QuestActSupplyLeadershipPoint");
    assert!(matches!(
        leadership.kind,
        ActKind::SupplyLeadershipPoint { point: 30 }
    ));
    let contribution = act(6, "QuestActSupplyContributionPoint");
    assert_eq!(
        contribution.component_kind,
        aaemu_game::systems::quests::model::kind::REWARD
    );
    assert!(matches!(
        contribution.kind,
        ActKind::SupplyContributionPoint { point: 1 }
    ));
}

#[tokio::test]
async fn quest_act_35_extra_acts_behavior() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app/Data/compact.sqlite3");
    if !path.is_file() {
        return;
    }
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use aaemu_game::config::AppConfig;
    use aaemu_game::data::world_data::SystemFaction;
    use aaemu_game::data::GameData;
    use aaemu_game::models::character::Character;
    use aaemu_game::net::connection::ConnectionHandle;
    use aaemu_game::server::GameServer;
    use aaemu_game::systems::quests::data::QuestData;
    use aaemu_game::systems::quests::engine::{QuestEnv, UnitSnapshot};
    use aaemu_game::systems::quests::events::{with_quests, QuestEvent};
    use aaemu_game::systems::quests::hooks::QuestHooks;
    use aaemu_game::systems::quests::model::{acceptor, kind};
    use aaemu_game::systems::quests::state::{ActPath, Quest};
    use aaemu_game::systems::quests::templates::ActKind;
    use aaemu_game::systems::social::expedition;
    use aaemu_game::systems::SystemsData;
    use aaemu_game::world::{Player, PlayerRef};

    #[derive(Default)]
    struct ProbeHooks {
        family_exp: AtomicI32,
        expedition_exp: AtomicI32,
    }
    impl QuestHooks for ProbeHooks {
        fn change_game_points(
            &self,
            _server: &GameServer,
            _player: Option<&PlayerRef>,
            c: &mut Character,
            kind: u8,
            amount: i32,
        ) {
            let _ =
                aaemu_game::systems::skills::progress::change_game_points_locked(c, kind, amount);
        }
        fn add_family_exp(
            &self,
            _server: &GameServer,
            _player: Option<&PlayerRef>,
            _c: &mut Character,
            point: i32,
        ) {
            self.family_exp.fetch_add(point, Ordering::SeqCst);
        }
        fn add_expedition_exp(
            &self,
            _server: &GameServer,
            _player: Option<&PlayerRef>,
            _c: &mut Character,
            point: i32,
        ) {
            self.expedition_exp.fetch_add(point, Ordering::SeqCst);
        }
    }

    fn find_act(data: &QuestData, quest_id: u32, class: &str) -> usize {
        data.acts_of_type(class)
            .find(|(_, a)| a.quest_id == quest_id)
            .map(|(index, _)| index)
            .unwrap_or_else(|| panic!("{class} on quest {quest_id}"))
    }

    fn act_path(quest: &Quest, act: usize) -> ActPath {
        for (si, step) in quest.steps.iter().enumerate() {
            for (ci, component) in step.components.iter().enumerate() {
                for (ai, state) in component.acts.iter().enumerate() {
                    if state.template == act {
                        return ActPath {
                            step: si,
                            component: ci,
                            act: ai,
                        };
                    }
                }
            }
        }
        panic!("act {act} not in quest {}", quest.template_id);
    }

    let conn_db = aaemu_game::data::open_compact_with_server(&path).expect("compact db");
    let app_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    let files = aaemu_game::data::client_files::ClientFileManager::from_sources(&[], &app_path);
    let quests = QuestData::load_from(&conn_db, &files).expect("quest data");
    let systems = SystemsData {
        quests,
        ..Default::default()
    };
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = GameServer::new(
        config,
        db,
        GameData {
            systems,
            ..Default::default()
        },
    );
    let probe = Arc::new(ProbeHooks::default());
    server.systems.quests.hooks.install(probe.clone());

    let mut character = Character::new(1, 1001, Default::default());
    character.unit.name = "QuestActTester".into();
    character.unit.level = 50;
    character.unit.expedition_id = 77;
    let conn = ConnectionHandle::detached(1, "127.0.0.1:50000".parse().expect("addr"), 1001);
    let player = Player::new(character, conn);
    server.expeditions.add(expedition::Expedition {
        faction: SystemFaction {
            id: 77,
            name: "Knights".into(),
            owner_id: 1,
            owner_name: "QuestActTester".into(),
            ..Default::default()
        },
        members: vec![expedition::member_from_character(
            &server, 77, &player, true,
        )],
        policies: Vec::new(),
        removed_members: Vec::new(),
        is_disbanded: false,
        level: 1,
        total_exp: 0,
        daily_exp: 0,
        daily_exp_date: 0,
    });

    let report_group_npc = *server
        .game_data
        .systems
        .quests
        .group_npcs
        .members(702)
        .first()
        .expect("group 702");
    let env = QuestEnv {
        target: Some(UnitSnapshot {
            npc_template_id: Some(report_group_npc),
            ..Default::default()
        }),
        ..Default::default()
    };

    with_quests(&server, &player, Some(env), |ctx| {
        // ---- ConAcceptNpcGroup + starter_accepts ----
        let valid_npc = *ctx.data.group_npcs.members(698).first().expect("group 698");
        assert!(!ctx.add_quest(7823, false, acceptor::NPC, 999_999));
        assert!(ctx.add_quest(7823, false, acceptor::NPC, valid_npc));
        assert!(ctx.has_quest(7823));
        assert_ne!(
            ctx.st.active_quest(7823).expect("started quest").step,
            kind::START,
            "ConAcceptNpcGroup RunAct lets the Start step finish"
        );
        ctx.drop_quest(7823, false, true);

        // ---- ObjGainHonorPoint / ObjGainLivingPoint (event objectives) ----
        let honor_act = find_act(ctx.data, 8534, "QuestActObjGainHonorPoint");
        let living_act = find_act(ctx.data, 8534, "QuestActObjGainLivingPoint");
        assert!(matches!(
            ctx.data.acts[honor_act].kind,
            ActKind::ObjGainHonorPoint
        ));
        assert!(matches!(
            ctx.data.acts[living_act].kind,
            ActKind::ObjGainLivingPoint
        ));
        let h = ctx.new_quest(8534, 9001);
        ctx.set_step(h, kind::PROGRESS);
        ctx.dispatch(&QuestEvent::GainHonorPoint { point: 1000 })
            .expect("honor event");
        assert_eq!(ctx.get_objective(h, honor_act), 1000);
        assert_eq!(ctx.get_objective(h, living_act), 0);
        ctx.dispatch(&QuestEvent::GainLivingPoint { point: 1000 })
            .expect("living event");
        assert_eq!(ctx.get_objective(h, living_act), 1000);
        assert_eq!(ctx.get_objective(h, honor_act), 1000);

        // ---- ObjLaborPower (actability filter + count) ----
        let labor_act = find_act(ctx.data, 7250, "QuestActObjLaborPower");
        let h = ctx.new_quest(7250, 9002);
        ctx.set_step(h, kind::PROGRESS);
        ctx.dispatch(&QuestEvent::LaborSpent {
            amount: 30,
            actability_id: 5,
        })
        .expect("labor event");
        assert_eq!(ctx.get_objective(h, labor_act), 30);
        ctx.dispatch(&QuestEvent::LaborSpent {
            amount: 30,
            actability_id: 6,
        })
        .expect("other actability event");
        assert_eq!(ctx.get_objective(h, labor_act), 30);
        ctx.dispatch(&QuestEvent::LaborSpent {
            amount: 20,
            actability_id: 5,
        })
        .expect("labor event 2");
        assert_eq!(ctx.get_objective(h, labor_act), 50);

        // ---- ObjCompleteQuestGroup (quest-complete event + initial state) ----
        let complete_group_act = find_act(ctx.data, 7739, "QuestActObjCompleteQuestGroup");
        let h = ctx.new_quest(7739, 9003);
        ctx.set_step(h, kind::PROGRESS);
        assert_eq!(ctx.get_objective(h, complete_group_act), 0);
        ctx.dispatch(&QuestEvent::QuestComplete { quest_id: 999_999 })
            .expect("unrelated completion");
        assert_eq!(ctx.get_objective(h, complete_group_act), 0);
        ctx.set_completed_quest_flag(7612, true);
        ctx.dispatch(&QuestEvent::QuestComplete { quest_id: 7612 })
            .expect("group completion");
        assert_eq!(ctx.get_objective(h, complete_group_act), 1);
        let h2 = ctx.new_quest(7739, 9004);
        ctx.set_step(h2, kind::PROGRESS);
        assert_eq!(ctx.get_objective(h2, complete_group_act), 1);

        // ---- ConReportNpcGroup (RunAct target + ReportNpc event override) ----
        let report_act = find_act(ctx.data, 7823, "QuestActConReportNpcGroup");
        assert!(matches!(
            ctx.data.acts[report_act].kind,
            ActKind::ConReportNpcGroup { .. }
        ));
        let h = ctx.new_quest(7823, 9005);
        ctx.set_step(h, kind::READY);
        let p = act_path(ctx.st.quest(h).expect("quest"), report_act);
        assert!(ctx.run_act(h, p), "RunAct matches the current target group");
        let h = ctx.new_quest(7823, 9006);
        ctx.set_step(h, kind::READY);
        let p = act_path(ctx.st.quest(h).expect("quest"), report_act);
        ctx.dispatch(&QuestEvent::ReportNpc {
            quest_id: 7823,
            npc_id: report_group_npc,
            selected: 0,
        })
        .expect("report group event");
        assert!(ctx.act_override(h, p));
        let h = ctx.new_quest(7823, 9007);
        ctx.set_step(h, kind::READY);
        let p = act_path(ctx.st.quest(h).expect("quest"), report_act);
        ctx.dispatch(&QuestEvent::ReportNpc {
            quest_id: 7823,
            npc_id: 999_999,
            selected: 0,
        })
        .expect("wrong report group event");
        assert!(!ctx.act_override(h, p));

        // ---- SupplyActability (AddPoint + cap) ----
        let actability_act = find_act(ctx.data, 4445, "QuestActSupplyActability");
        ctx.c
            .actability
            .actabilities
            .push(aaemu_game::models::char_data::Actability {
                id: 34,
                point: 10,
                step: 0,
            });
        let h = ctx.new_quest(4445, 9008);
        ctx.set_step(h, kind::REWARD);
        let p = act_path(ctx.st.quest(h).expect("quest"), actability_act);
        assert!(ctx.run_act(h, p));
        let actability = ctx
            .c
            .actability
            .actabilities
            .iter()
            .find(|a| a.id == 34)
            .expect("actability 34");
        assert_eq!(actability.point, 60);

        // ---- SupplyLeadershipPoint (GamePointKind.Leadership through the hook) ----
        let leadership_act = find_act(ctx.data, 2971, "QuestActSupplyLeadershipPoint");
        let h = ctx.new_quest(2971, 9009);
        ctx.set_step(h, kind::REWARD);
        let p = act_path(ctx.st.quest(h).expect("quest"), leadership_act);
        assert!(ctx.run_act(h, p));
        assert_eq!(ctx.c.leadership_point, 30);

        // ---- SupplyFamilyExp / SupplyExpeditionExp / SupplyContributionPoint ----
        let family_act = find_act(ctx.data, 8242, "QuestActSupplyFamilyExp");
        let h = ctx.new_quest(8242, 9010);
        ctx.set_step(h, kind::REWARD);
        let p = act_path(ctx.st.quest(h).expect("quest"), family_act);
        assert!(ctx.run_act(h, p));

        let contribution_act = find_act(ctx.data, 7579, "QuestActSupplyContributionPoint");
        let h = ctx.new_quest(7579, 9011);
        ctx.set_step(h, kind::REWARD);
        let p = act_path(ctx.st.quest(h).expect("quest"), contribution_act);
        assert!(ctx.run_act(h, p));
        assert_eq!(ctx.st.quest(h).expect("quest").reward_contribution_point, 1);

        // Complete the Reward step of 7579 (only the four supply acts): the
        // expedition member gets the contribution and the character field +
        // `SCGamePointChanged(Contribution)` are updated.
        let h = ctx.new_quest(7579, 9012);
        assert!(ctx.st.active.add(7579, h));
        ctx.set_step(h, kind::REWARD);
        assert!(ctx.run_current_step(h));
        assert_eq!(
            ctx.server
                .expeditions
                .get(77)
                .expect("expedition")
                .member(1)
                .expect("member")
                .contribution_point,
            1
        );
        assert_eq!(ctx.c.contribution_point, 1);
    });

    assert_eq!(
        probe.expedition_exp.load(Ordering::SeqCst),
        4,
        "Quest 7579 Reward SupplyExpeditionExp"
    );
    assert_eq!(
        probe.family_exp.load(Ordering::SeqCst),
        200,
        "Quest 8242 Reward SupplyFamilyExp"
    );
}

#[test]
fn game_data_load_from_35_compact_db() {
    let app_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    if !app_path.join("Data/compact.sqlite3").is_file() {
        return;
    }
    // Needs a client-data source with `game/worlds/*/world.xml` (e.g. a directory source
    // pointing at the unpacked `game` tree / a junction to `app/Data/Worlds`).
    let Ok(client_data) = std::env::var("AAEMU_CLIENT_DATA") else {
        return;
    };
    let data = aaemu_game::data::GameData::load(
        &app_path,
        &[client_data],
        "en_us",
        aaemu_game::config::ServerProfile::EuAuroria,
    )
    .expect("GameData::load");
    assert_eq!(data.experience.max_player_level(), 50);
    assert!(data.skills.skill(10399).is_some());
    assert_eq!(data.skills.skill(2).expect("skill 2").ability_id, 0);
    assert_eq!(data.skills.passive_buffs.len(), 244);
    assert_eq!(
        data.skills.try_get_high_ability_capacity(1, 2, 3),
        Some(1200)
    );
    assert!(data.items.template(18791).is_some());
    assert!(data.characters.template(1, 1).is_some());
    assert!(data.portals.recall_by_sub_zone(0).is_none());
}

#[test]
fn synthesis_data_loads_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    let data = aaemu_game::systems::economy::items_data::ItemsData::load(&conn, "en_us")
        .expect("items data");
    let s = &data.synthesis;
    assert_eq!(s.categories.len(), 508);
    assert_eq!(
        s.categories.get(&1).copied(),
        Some(aaemu_game::systems::economy::item_rnd::SynthesisCategory {
            currency_id: 0,
            material_grade_limit: 0,
            max_evolving_grade: 12,
        })
    );
    // Stone materials + the Cloak (13/19 armor) and Hasla emerald (weapon) special cases.
    assert_eq!(s.materials.len(), 40);
    assert_eq!(s.synthesis_targets.len(), 11);
    assert!(s.materials.contains(&(13, 19, 2)));
    assert!(s.materials.contains(&(8_000_002, 8_000_007, 0)));
    assert_eq!(s.grades.len(), 6599);
    assert_eq!(
        s.grades.get(&(1, 1)).copied(),
        Some(aaemu_game::systems::economy::item_rnd::SynthesisGrade {
            experience_threshold: 100,
            gain: 5,
            gold_multiplier: 0,
            attribute_count: 1,
        })
    );
    assert_eq!(
        s.grades.get(&(1, 0)).copied(),
        Some(aaemu_game::systems::economy::item_rnd::SynthesisGrade {
            experience_threshold: 200,
            gain: 10,
            gold_multiplier: 6000,
            attribute_count: 1,
        })
    );
    assert_eq!(s.groups.len(), 1334);
    assert_eq!(
        s.groups.get(&1).copied(),
        Some(
            aaemu_game::systems::economy::item_rnd::SynthesisAttributeGroup {
                id: 1,
                category_id: 1,
                unit_attribute_id: 0,
                unit_modifier_type_id: 0,
                weight: 10,
            }
        )
    );
    assert_eq!(
        s.groups_by_category.get(&1),
        Some(&vec![
            1, 2, 3, 4, 10, 549, 550, 551, 552, 553, 554, 555, 556
        ])
    );
    assert_eq!(
        s.groups_by_category.values().map(Vec::len).sum::<usize>(),
        1334
    );
    assert_eq!(s.attribute_ranges.len(), 17342);
    assert_eq!(s.attribute_ranges.get(&(1, 1)), Some(&(0, 0)));
    assert_eq!(s.attribute_ranges.get(&(1, 0)), Some(&(10, 20)));
}

#[test]
fn synthesis_plan_pick_and_attribute_match_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    use aaemu_game::models::item::Item;
    use aaemu_game::systems::economy::item_rnd::{
        has_active_random_attributes, SynthesisAttribute, SynthesisData, SynthesisPlan,
    };
    use aaemu_game::systems::economy::loot::ScriptedRng;

    let items = ItemData::load(&conn).expect("items");
    let s = SynthesisData::load(&conn).expect("synthesis");
    let item = |id: u64, template_id: u32, grade: u8| {
        let t = items.template(template_id).expect("template");
        Item::create(id, t, 1, grade, 0, &items, 0)
    };
    let mut target = item(1, 8000924, 2); // armor, synthesis category 8000002
    target.details.remaining_experience = 4000;
    target.details.gem_ids[3] = 4000;
    let first = item(2, 8000929, 0); // armor, material category 8000007, impl Misc (0)
    let second = item(3, 8000997, 0);

    // `TryPlanSynthesis`: grade 2 -> 5, exp 4000 + 2*100 = 4200, fee 200*1000/1000 = 200,
    // attribute count 1 -> 3 (`max_unit_modifier_num`), so two new evolved attributes.
    let plan = s
        .plan_synthesis(&items, &target, &first, &second)
        .expect("plan");
    assert_eq!(
        plan,
        SynthesisPlan {
            experience: 4200,
            grade: 5,
            copper: 200,
            new_attributes: 2,
        }
    );

    // `TryPickSynthesisAttributes`: rolls in `groups_by_category` order, skips an attribute
    // already present in any evolved slot and computes the value from the target grade range.
    let mut rng = ScriptedRng::new(&[0, 0], &[]);
    let added = s
        .pick_synthesis_attributes(&items, &target, plan, &mut rng)
        .expect("picked");
    // The second roll excludes the already-used MaxHealth group (weight 50): 604 - 50.
    assert_eq!(rng.int_calls, vec![(0, 604), (0, 554)]);
    assert_eq!(
        added,
        vec![
            (
                0,
                SynthesisAttribute {
                    group_id: 8000002,
                    unit_attribute_id: 6, // UnitAttribute.MaxHealth
                    unit_modifier_type_id: 0,
                    value: 585, // 575 + (675 - 575) * (4200 - 4000) / (6000 - 4000)
                }
            ),
            (
                1,
                SynthesisAttribute {
                    group_id: 8000003,
                    unit_attribute_id: 8, // UnitAttribute.Armor
                    unit_modifier_type_id: 0,
                    value: 408, // 400 + (480 - 400) * 0.1
                }
            ),
        ]
    );

    // Apply the plan + rolled attributes and resolve them back with `TryGetSynthesisAttribute`.
    target.grade = plan.grade;
    target.details.remaining_experience = plan.experience;
    target.details.gem_ids[3] = plan.experience;
    for (slot, attribute) in &added {
        target.details.gem_ids[13 + slot] = attribute.group_id;
    }
    for (_, attribute) in &added {
        assert_eq!(
            s.synthesis_attribute(&items, &target, attribute.group_id),
            Some(*attribute)
        );
    }
    assert_eq!(s.synthesis_attribute(&items, &target, 0), None);
    // A group from another category is rejected, as is a non-synthesis-target template.
    assert_eq!(s.synthesis_attribute(&items, &target, 1), None);
    assert_eq!(
        s.synthesis_attribute(&items, &first, added[0].1.group_id),
        None
    );

    // `HasActiveRandomAttributes`: template category > 0; lifetime 0 is always active, while
    // the 43200-minute lifetime of 8000924 counts from `ChargeTime` or `ChargeStartTime`.
    let now = 2_000_000_000i64;
    assert!(!has_active_random_attributes(&items, &target, now)); // unset -> epoch start
    target.details.charge_time = now - 43_200 * 60 + 1;
    assert!(has_active_random_attributes(&items, &target, now));
    target.details.charge_time = now - 43_200 * 60;
    assert!(!has_active_random_attributes(&items, &target, now));
    target.details.charge_time = 0;
    target.charge_start_time = now + 1;
    assert!(!has_active_random_attributes(&items, &target, now));
    target.charge_start_time = now - 60;
    assert!(has_active_random_attributes(&items, &target, now));
    assert!(has_active_random_attributes(&items, &first, now)); // category 8000007, lifetime 0
    let plain = item(6, 2688, 0); // armor with ItemRndAttrCategoryId 0
    assert!(!has_active_random_attributes(&items, &plain, now));

    // Failure gates: wrong material category / non-equip target.
    let mut wrong = item(4, 38679, 0); // armor, category 13 (not a material for 8000002)
    wrong.details.remaining_experience = 0;
    assert_eq!(s.plan_synthesis(&items, &target, &wrong, &second), None);
    assert_eq!(s.plan_synthesis(&items, &first, &first, &second), None);
    // Cloak category 13 takes armor category 19 (impl 2 -> half of the catalog gain) and
    // `material_grade_limit` 255 allows any material grade.
    let mut c13 = item(7, 38679, 2); // armor, category 13, grade 2
    c13.details.remaining_experience = 0;
    let mat0 = item(8, 39078, 0); // armor, category 19, grade 0 (gain 150 -> 75)
    let mat2 = item(9, 39078, 2); // armor, category 19, grade 2 (gain 224 -> 112)
    assert_eq!(
        s.plan_synthesis(&items, &c13, &mat0, &mat2),
        Some(SynthesisPlan {
            experience: 262, // before 0 -> 75 (floor), + 75 + 112
            grade: 2,
            copper: 2618, // (262 - 75) * 14000 / 1000
            new_attributes: 0,
        })
    );
    assert_eq!(
        s.plan_synthesis(&items, &c13, &mat2, &mat0),
        Some(SynthesisPlan {
            experience: 262,
            grade: 2,
            copper: 2618,
            new_attributes: 0,
        })
    );
    let plan13 = s
        .plan_synthesis(&items, &c13, &mat2, &mat2)
        .expect("grade-matched cloak materials");
    assert_eq!(
        plan13,
        SynthesisPlan {
            experience: 299, // before 0 -> 75 (floor), + 112 + 112
            grade: 2,
            copper: 3136, // (299 - 75) * 14000 / 1000
            new_attributes: 0,
        }
    );
}

#[test]
fn synthesis_oracle_cases_match_csharp_35_unit_tests() {
    let Some(conn) = compact_db() else {
        return;
    };
    use aaemu_game::models::item::Item;
    use aaemu_game::systems::economy::item_rnd::{SynthesisData, SynthesisPlan};
    use aaemu_game::systems::economy::loot::ScriptedRng;

    let data = ItemData::load(&conn).expect("items");
    let s = SynthesisData::load(&conn).expect("synthesis");
    let item = |id: u64, template_id: u32, grade: u8, exp: u32| {
        let mut it = Item::create(
            id,
            data.template(template_id).expect("template"),
            1,
            grade,
            0,
            &data,
            0,
        );
        it.details.remaining_experience = exp;
        it.details.gem_ids[3] = exp;
        it
    };

    // C# `StoneSynthesisMatchesCapturedExperiencePriceAndGrades`.
    for (grade, before, expected_experience, expected_grade, unlocked) in [
        (0u8, 0u32, 200u32, 0u8, 0i32),
        (0, 200, 400, 2, 1),
        (2, 1000, 1200, 3, 0),
    ] {
        let target = item(100, 8001856, grade, before);
        let first = item(1, 8000929, 0, 0);
        let second = item(2, 8000929, 0, 0);
        assert_eq!(
            s.plan_synthesis(&data, &target, &first, &second),
            Some(SynthesisPlan {
                experience: expected_experience,
                grade: expected_grade,
                copper: 200,
                new_attributes: unlocked,
            }),
            "stone synthesis grade {grade} before {before}"
        );
    }

    // C# `HaslaSynthesisCombinesTheHalfExperienceOfBothWeapons`.
    for (before, second_template, category, second_grade, expected_exp, expected_cost) in [
        (16000u32, 35522u32, 9000002i32, 3u8, 17600u32, 73600i32),
        (17600, 26060, 9000002, 3, 19200, 73600),
        (19200, 27334, 9000003, 4, 21800, 119600),
    ] {
        let _ = category;
        let target = item(100, 9000463, 7, before);
        let first = item(1, 26060, 3, 0);
        let second = item(2, second_template, second_grade, 0);
        let stone = item(3, 8000929, 0, 0);
        assert_eq!(s.plan_synthesis(&data, &target, &first, &stone), None);
        assert_eq!(
            s.plan_synthesis(&data, &target, &first, &second),
            Some(SynthesisPlan {
                experience: expected_exp,
                grade: 7,
                copper: expected_cost,
                new_attributes: 0,
            }),
            "hasla second {second_template}"
        );
    }

    // C# `CloakSynthesisAcceptsCapturedArmorMaterials`.
    for (
        grade,
        before,
        first_grade,
        second_template,
        second_grade,
        expected_grade,
        expected_exp,
        expected_cost,
        unlocked,
    ) in [
        (3u8, 393u32, 4u8, 39078u32, 3u8, 4u8, 813u32, 9240i32, 0i32),
        (4, 813, 6, 39079, 4, 5, 1632, 22932, 1),
    ] {
        let target = item(100, 38679, grade, before);
        let first = item(1, 39079, first_grade, 0);
        let second = item(2, second_template, second_grade, 0);
        assert_eq!(
            s.plan_synthesis(&data, &target, &first, &second),
            Some(SynthesisPlan {
                experience: expected_exp,
                grade: expected_grade,
                copper: expected_cost,
                new_attributes: unlocked,
            }),
            "cloak synthesis grade {grade}"
        );
    }

    // C# `CloakAttributeIsReconstructedFromSavedGradeExperienceAndGroup`.
    let mut cloak = item(100, 38679, 5, 1632);
    cloak.details.gem_ids[13] = 14;
    cloak.details.gem_ids[14] = 35;
    assert_eq!(
        s.synthesis_attribute(&data, &cloak, 14).map(|a| a.value),
        Some(26)
    );
    assert_eq!(
        s.synthesis_attribute(&data, &cloak, 35).map(|a| a.value),
        Some(14)
    );

    // C# `ExistingStoneAttributeGrowsWithinTheSameGrade`.
    let stone_target = item(100, 8001856, 2, 600);
    assert_eq!(
        s.synthesis_attribute(&data, &stone_target, 8000170)
            .map(|a| a.value),
        Some(77)
    );

    // C# `AddedAttributeMatchesCapturedResult`.
    let stone_target = item(100, 8001856, 2, 400);
    let added = s
        .synthesis_attribute(&data, &stone_target, 8000170)
        .expect("attribute 8000170");
    assert_eq!(added.unit_attribute_id, 64); // UnitAttribute.MagicResist
    assert_eq!(added.unit_modifier_type_id, 0);
    assert_eq!(added.value, 65);

    // C# `SavedAttributeGroupIsReadEvenWhenItsCurrentGradeIsInactive`.
    let mut stone = item(100, 8001856, 2, 400);
    stone.details.gem_ids[13] = 8000190;
    assert_eq!(
        s.synthesis_attribute(&data, &stone, 8000190)
            .map(|a| a.value),
        Some(0)
    );
    stone.grade = 10;
    stone.details.remaining_experience = 18000;
    assert_eq!(
        s.synthesis_attribute(&data, &stone, 8000190)
            .map(|a| a.value),
        Some(26)
    );

    // C# `EarlyCloakSynthesisOnlyOffersTheActiveAttributeGroup`.
    let mut early = item(100, 38679, 1, 0);
    let first = item(1, 39079, 0, 0);
    let second = item(2, 39078, 0, 0);
    let plan = s
        .plan_synthesis(&data, &early, &first, &second)
        .expect("early cloak plan");
    assert_eq!(
        plan,
        SynthesisPlan {
            experience: 150,
            grade: 2,
            copper: 0,
            new_attributes: 1,
        }
    );
    early.details.gem_ids[13] = 14;
    let mut rng = ScriptedRng::new(&[0], &[]);
    assert_eq!(
        s.pick_synthesis_attributes(&data, &early, plan, &mut rng),
        None
    );
    early.details.gem_ids[13] = 0;
    let added = s
        .pick_synthesis_attributes(&data, &early, plan, &mut rng)
        .expect("early cloak attribute");
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].0, 0);
    assert_eq!(added[0].1.group_id, 14);
    assert_eq!(added[0].1.value, 7);

    // C# `StoneSynthesisUnlocksAnAttributeAvailableAtTheNewGrade`.
    for (category, template_id) in [(8000012i32, 8001856u32), (8000002, 8001095)] {
        let _ = category;
        let target = item(100, template_id, 0, 200);
        let first = item(1, 8000929, 0, 0);
        let second = item(2, 8000929, 0, 0);
        let plan = s
            .plan_synthesis(&data, &target, &first, &second)
            .expect("plan");
        let mut rng = ScriptedRng::new(&[0], &[]);
        let added = s
            .pick_synthesis_attributes(&data, &target, plan, &mut rng)
            .expect("picked");
        assert_eq!(added.len(), 1);
        assert_ne!(added[0].1.value, 0, "template {template_id}");
    }

    // C# `MaterialMustMatchTheCategoryAndGradeLimit`.
    let target = item(100, 8001856, 3, 1200);
    let outdated = item(1, 8000929, 0, 0); // category 8000007, grade 0
    let suitable = item(2, 8000930, 3, 0); // category 8000008, grade 3
    let other_category = item(3, 39078, 3, 0); // category 19
    assert_eq!(s.plan_synthesis(&data, &target, &outdated, &suitable), None);
    assert_eq!(
        s.plan_synthesis(&data, &target, &other_category, &suitable),
        None
    );
    let suitable2 = item(4, 8000930, 3, 0);
    assert!(s
        .plan_synthesis(&data, &target, &suitable, &suitable2)
        .is_some());

    // C# `SelectedAttributeAndExperienceSurviveSavingEquipment`.
    let mut target = item(100, 8001856, 0, 200);
    let first = item(1, 8000929, 0, 0);
    let second = item(2, 8000929, 0, 0);
    let plan = s
        .plan_synthesis(&data, &target, &first, &second)
        .expect("plan");
    let mut rng = ScriptedRng::new(&[0], &[]);
    let added = s
        .pick_synthesis_attributes(&data, &target, plan, &mut rng)
        .expect("picked");
    assert_eq!(added.len(), 1);
    let (slot, attribute) = added[0];
    target.grade = plan.grade;
    target.details.remaining_experience = plan.experience;
    target.details.gem_ids[3] = plan.experience;
    target.details.gem_ids[13 + slot] = attribute.group_id;
    assert_eq!(target.details.remaining_experience, 400);
    assert_eq!(
        s.synthesis_attribute(&data, &target, target.details.gem_ids[13 + slot]),
        Some(attribute)
    );
}

#[test]
fn synthesis_data_is_empty_without_all_six_tables() {
    use aaemu_game::systems::economy::item_rnd::SynthesisData;
    let conn = rusqlite::Connection::open_in_memory().expect("memory db");
    assert_eq!(
        SynthesisData::load(&conn).unwrap(),
        SynthesisData::default()
    );
    conn.execute_batch(
        "CREATE TABLE item_rnd_attr_categories (id, currency_id, material_grade_limit, max_evolving_grade);
         INSERT INTO item_rnd_attr_categories VALUES (1, 0, 0, 12);",
    )
    .unwrap();
    assert_eq!(
        SynthesisData::load(&conn).unwrap(),
        SynthesisData::default()
    );
}

#[test]
fn family_and_expedition_data_load_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    use aaemu_game::systems::social::expedition_data::{
        ExpeditionGameData, ExpeditionLevelReqData,
    };
    use aaemu_game::systems::social::family_data::{FamilyGameData, FamilyMemberLimitData};

    let fam = FamilyGameData::load(&conn).expect("family data");
    assert_eq!(fam.levels().count(), 5);
    let l1 = fam.get_level(1).expect("family level 1");
    assert_eq!((l1.level, l1.exp, l1.buff_id), (1, 0, 20311));
    let l5 = fam.get_level(5).expect("family level 5");
    assert_eq!((l5.buff_id, l5.exp), (9_000_098, 140_000));
    assert!(!l5.grade_name.is_empty());
    assert_eq!(fam.get_level(255).map(|l| l.level), Some(5)); // falls back to max
    assert_eq!(fam.get_level(0).map(|l| l.level), Some(5));
    assert_eq!((fam.max_level(), fam.get_next_level_exp(4)), (5, 140_000));
    assert_eq!(fam.get_next_level_exp(0), 0);
    assert_eq!(fam.get_next_level_exp(5), 0);
    assert_eq!(fam.get_next_level_exp(255), 0);
    assert_eq!(fam.member_limits().len(), 8);
    assert_eq!(
        fam.member_limits()[0],
        FamilyMemberLimitData {
            count: 9,
            item_id: 42_262,
            item_count: 1,
        }
    );
    assert_eq!(fam.member_limits()[7].count, 16);
    assert_eq!(fam.get_member_capacity(0), 8);
    assert_eq!(fam.get_member_capacity(-3), 8);
    assert_eq!(fam.get_member_capacity(1), 9);
    assert_eq!(fam.get_member_capacity(8), 16);
    assert_eq!(fam.get_member_capacity(99), 16);
    assert_eq!(fam.get_next_member_limit(-1), None);
    assert_eq!(fam.get_next_member_limit(0).map(|m| m.count), Some(9));
    assert_eq!(fam.get_next_member_limit(8), None);
    assert_eq!(fam.roles().count(), 7);
    let role = fam.get_role(4).expect("family role 4");
    assert_eq!((role.id, role.icon_id, role.role_count), (4, 14_509, 5));
    assert!(!role.role_name.is_empty());
    assert!(fam.get_role(99).is_none());

    let exp = ExpeditionGameData::load(&conn).expect("expedition data");
    assert_eq!(exp.levels().count(), 8);
    let e1 = exp.get_level(1).expect("expedition level 1");
    assert_eq!(
        (
            e1.level,
            e1.total_exp,
            e1.daily_exp,
            e1.member_limit,
            e1.need_money,
            e1.similar_buff_tag_id,
            e1.summon_limit,
            e1.buff_id
        ),
        (1, 0, 0, 100, 0, 2445, 10, 15_777)
    );
    let e5 = exp.get_level(5).expect("expedition level 5");
    assert_eq!(
        (e5.total_exp, e5.daily_exp, e5.summon_limit, e5.buff_id),
        (240_000, 80_000, 12, 15_781)
    );
    assert_eq!(exp.max_level(), 8);
    let e8 = exp.get_level(8).expect("expedition level 8");
    assert_eq!(
        (e8.total_exp, e8.summon_limit, e8.buff_id),
        (1_630_000, 15, 15_784)
    );
    assert_eq!(exp.get_level(9).map(|l| l.level), Some(8)); // past the last level
    assert_eq!(exp.get_level(0).map(|l| l.level), Some(8));
    assert_eq!(exp.get_next_level(7).map(|l| l.level), Some(8));
    assert!(exp.get_next_level(8).is_none());
    assert!(exp.get_next_level(255).is_none());
    assert!(exp.get_level_requirements(1).is_empty());
    assert_eq!(
        exp.get_level_requirements(2),
        &[ExpeditionLevelReqData {
            item_id: 38_658,
            amount: 1,
        }]
    );
    assert_eq!(
        exp.get_level_requirements(8),
        &[ExpeditionLevelReqData {
            item_id: 38_664,
            amount: 1,
        }]
    );
    assert!(exp.get_level_requirements(9).is_empty());

    // Empty tables: defaults keep the C# fallbacks without panicking.
    let empty = rusqlite::Connection::open_in_memory().expect("memory db");
    for t in [
        "family_levels",
        "family_member_limits",
        "family_roles",
        "expedition_levels",
        "expedition_level_buffs",
        "expedition_level_reqs",
    ] {
        empty
            .execute_batch(&format!(
                "CREATE TABLE {t} ({})",
                match t {
                    "family_levels" => "level INT, exp INT, buff_id INT, grade_name TEXT",
                    "family_member_limits" => "count INT, item_id INT, item_count INT",
                    "family_roles" => "id INT, icon_id INT, role_count INT, role_name TEXT",
                    "expedition_levels" => "id INT, total_exp INT, daily_exp INT, member_limit INT, need_money INT, similar_buff_tag_id INT, summon_limit INT",
                    "expedition_level_buffs" => "expedition_level_id INT, buff_id INT",
                    _ => "id INT, expedition_level_id INT, item_id INT, amount INT",
                }
            ))
            .unwrap();
    }
    let fam = FamilyGameData::load(&empty).expect("empty family data");
    assert_eq!((fam.max_level(), fam.get_member_capacity(3)), (1, 8));
    assert!(fam.get_level(1).is_none());
    assert!(fam.get_next_level_exp(1) == 0);
    let exp = ExpeditionGameData::load(&empty).expect("empty expedition data");
    assert_eq!(exp.max_level(), 1);
    assert!(exp.get_level(1).is_none());
    assert!(exp.get_level_requirements(1).is_empty());
}

#[test]
fn hero_data_loads_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    use aaemu_game::systems::social::hero_data::HeroGameData;

    let d = HeroGameData::load(&conn).expect("hero data");
    assert_eq!(
        (
            d.count_conditions(),
            d.count_grades(),
            d.count_rewards(),
            d.count_bonuses(),
            d.count_heroes(),
            d.count_schedules(),
            d.count_reputation_rewards(),
            d.count_reputation_resets()
        ),
        (1, 4, 40, 3, 115, 460, 9, 1)
    );
    let c = d.get_condition(1).expect("hero condition 1");
    assert_eq!(
        (
            c.hero_candidate_min_level,
            c.hero_candidate_min_point,
            c.hero_candidate_scope,
            c.leadership_ranking_scope,
            c.votable_leadership_point,
            c.votable_level
        ),
        (30, 500, 20, 50, 200, 30)
    );
    assert!(c.candidate_mail_body.chars().count() > 10);
    assert!(!c.voting_day_desc.is_empty());

    assert!(!d.get_grade(1).expect("hero grade 1").name.is_empty());
    let r = d.get_reward(1).expect("hero reward 1");
    assert_eq!(
        (
            r.hero_grade_id,
            r.item_count,
            r.item_grade_id,
            r.item_id,
            r.ranking,
            r.top_faction_id
        ),
        (4, 1, 0, 38_038, 1, 114)
    );
    let b = d.get_bonus(1).expect("hero bonus 1");
    assert_eq!(
        (
            b.item_count,
            b.item_grade_id,
            b.item_id,
            b.leadership_point,
            b.mobilization_order_count
        ),
        (1, 11, 8_001_645, 4000, 100)
    );
    assert_eq!(
        d.get_hero(8_000_038)
            .expect("hero 8000038")
            .hero_condition_id,
        1
    );
    let s = d.get_schedule(8_000_145).expect("hero schedule 8000145");
    assert_eq!(
        (s.start, s.end, s.event_id, s.hero_id),
        (1_511_982_600, 1_515_006_600, 1, 8_000_038)
    );
    let rr = d.get_reputation_reward(1).expect("reputation reward 1");
    assert_eq!(rr.leadership_point, 50);
    assert!((rr.percent - 0.03).abs() < 1e-12);
    assert_eq!(
        d.get_reputation_reset(1).expect("reputation reset 1").time,
        12
    );

    // Schedules: range, active ordering, current/next hero.
    let in_range = d.get_schedules_in_range(1, 1_511_982_600, 1_511_982_600);
    assert!(in_range.iter().any(|s| s.id == 8_000_145));
    let current = d
        .get_current_schedule(1, 1_513_000_000)
        .expect("current schedule");
    assert_eq!((current.id, current.hero_id), (8_000_145, 8_000_038));
    assert_eq!(
        d.get_current_hero(1, 1_513_000_000).map(|h| h.id),
        Some(8_000_038)
    );
    assert!(d
        .get_current_hero_condition(1, 1_513_000_000)
        .is_some_and(|c| c.id == 1));
    let next = d
        .get_next_schedule(2, 1_515_000_000)
        .expect("next schedule");
    assert_eq!((next.event_id, next.start), (2, 1_515_007_200));
    let active = d.get_active_schedules(1_513_000_000, Some(1));
    assert!(!active.is_empty());
    assert!(active
        .windows(2)
        .all(|w| (w[0].event_id, w[0].start) <= (w[1].event_id, w[1].start)));
    assert!(active
        .iter()
        .all(|s| s.start <= 1_513_000_000 && s.end >= 1_513_000_000));
    assert!(d.get_current_schedule(1, 0).is_none());
    assert!(d.get_schedule(1).is_none());

    // Rewards: ordered by (grade, ranking), player-created nations use template 166.
    let rewards = d.get_rewards_for_faction(114, None);
    assert_eq!(rewards.len(), 10);
    assert_eq!(
        rewards.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![7, 8, 9, 10, 4, 5, 6, 2, 3, 1]
    );
    let grade4 = d.get_rewards_for_faction(114, Some(4));
    assert_eq!(grade4.iter().map(|r| r.id).collect::<Vec<_>>(), vec![1]);
    let nation = d.get_rewards_for_faction(1234, Some(4));
    assert_eq!(nation.len(), 1);
    assert_eq!(nation[0].id, 31);
    assert_eq!(nation[0].top_faction_id, 166);
}

#[test]
fn battlefield_data_loads_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    let json = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("app/Data/battlefields.json"),
    )
    .expect("battlefields.json");
    let d = aaemu_game::systems::instances::data::BattlefieldData::load(&conn, Some(&json))
        .expect("battlefield data");
    assert_eq!(d.battlefields.len(), 8);
    let bf7 = d.battlefield(7).expect("battlefield 7");
    assert_eq!(bf7.zone_key, 302);
    assert!(bf7.spawns.is_some());
    assert_eq!(
        bf7.pick_buff_ids,
        vec![16456, 16455, 16454, 16453, 16516, 16517, 16518, 16519]
    );
    assert_eq!(bf7.participation_reward_item_id, 9_001_254);
    let rs7 = bf7.rule_set.expect("rule set 22");
    assert_eq!(
        (
            rs7.id,
            rs7.battlefield_id,
            rs7.corps_size,
            rs7.mode,
            rs7.play_round_count,
            rs7.round_win_all_kill_corps,
            rs7.victory_round_win_count,
            rs7.time_resurrection_delay,
            rs7.opening_killstreak_skill_id,
            rs7.reset_killstreak_after_round
        ),
        (22, 7, 1, 1, 3, true, 2, 5, 32450, true)
    );
    assert!(rs7.uses_solo_rounds());
    assert!(rs7.ends_solo_match(3, 0));
    assert!(rs7.ends_solo_match(0, 2));
    assert!(!rs7.ends_solo_match(2, 1));
    assert_eq!(rs7.solo_death_wait_milliseconds(0), 425_000);
    assert_eq!(rs7.solo_death_wait_milliseconds(-5), 425_000);
    assert_eq!(rs7.solo_death_wait_milliseconds(500_000), 0);
    assert_eq!(
        d.opening_doodad_phases(22),
        &std::collections::BTreeMap::from([(9472, 26509)])
    );

    // Battlefield 11's rule set 28 has CorpsSize 3, so UsesSoloRounds is false and the
    // participation reward / opening phases are not applied.
    let bf11 = d.battlefield(11).expect("battlefield 11");
    assert_eq!(bf11.pick_buff_ids.len(), 8);
    assert_eq!(bf11.participation_reward_item_id, 0);
    let rs11 = bf11.rule_set.expect("rule set 28");
    assert_eq!(
        (
            rs11.id,
            rs11.corps_size,
            rs11.mode,
            rs11.play_round_count,
            rs11.round_win_all_kill_corps,
            rs11.victory_round_win_count,
            rs11.reset_killstreak_after_round
        ),
        (28, 3, 1, 3, true, 2, true)
    );
    assert!(!rs11.uses_solo_rounds());
    assert!(d.opening_doodad_phases(28).is_empty());

    // A 1.2-style rule set without the 3.5 solo columns stays non-solo.
    let rs17 = d
        .battlefield(1)
        .expect("battlefield 1")
        .rule_set
        .expect("rule set 17");
    assert_eq!(
        (
            rs17.mode,
            rs17.play_round_count,
            rs17.round_win_all_kill_corps,
            rs17.victory_round_win_count,
            rs17.reset_killstreak_after_round,
            rs17.opening_killstreak_skill_id
        ),
        (1, 1, false, 0, false, 22331)
    );
    assert!(!rs17.uses_solo_rounds());
    // Battlefield 14 has ruleset 31 (corps size 5) -> not solo, no participation reward.
    let bf14 = d.battlefield(14).expect("battlefield 14");
    assert_eq!(bf14.participation_reward_item_id, 0);
    assert_eq!(bf14.pick_buff_ids.len(), 8);
    // Battlefield 13 has ruleset 30 (corps size 1, mode 1, 3 rounds/2 wins) -> solo.
    let bf13 = d.battlefield(13).expect("battlefield 13");
    assert_eq!(bf13.participation_reward_item_id, 9_001_254);
    assert_eq!(bf13.rule_set.expect("rule set 30").play_round_count, 3);
}

#[test]
fn today_quest_data_loads_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    use aaemu_game::systems::quests::today_quest::TodayQuestGameData;

    let d = TodayQuestGameData::load(&conn).expect("today quest data");
    assert_eq!(
        (d.steps().len(), d.groups().len(), d.goals().len()),
        (17, 100, 7)
    );
    let step_ids: Vec<u32> = d.steps().iter().map(|s| s.id).collect();
    assert_eq!(
        step_ids,
        vec![1, 2, 9, 8, 11, 12, 19, 14, 20, 15, 17, 18, 23, 26, 27, 8_000_001, 9_000_001]
    );
    let s1 = d.get_step(1).expect("step 1");
    assert_eq!(
        (
            s1.real_step,
            s1.icon_id,
            s1.item_id,
            s1.item_num,
            s1.expedition_only,
            s1.family_only,
            s1.or_unit_reqs
        ),
        (1, 12870, 0, 0, false, false, false)
    );
    assert!(!s1.name.is_empty() && !s1.description.is_empty());
    let exp_step = d.get_step(19).expect("step 19");
    assert_eq!(
        (
            exp_step.expedition_only,
            exp_step.expedition_level_min,
            exp_step.expedition_level_max
        ),
        (true, 1, 8)
    );
    let fam_step = d.get_step(23).expect("step 23");
    assert_eq!(
        (
            fam_step.family_only,
            fam_step.family_level_min,
            fam_step.family_level_max
        ),
        (true, 1, 5)
    );
    assert_eq!(d.get_step_by_real_step(3).map(|s| s.id), Some(9));
    assert!(d.get_step(99_999).is_none());

    let g1 = d.get_group(1).expect("group 1");
    assert_eq!(g1.step_id, 1);
    assert!(!g1.name.is_empty() && !g1.description.is_empty());
    assert_eq!(
        (
            g1.automatic_restart,
            g1.expedition_level_min,
            g1.expedition_level_max,
            g1.or_unit_reqs
        ),
        (false, 0, 0, false)
    );
    assert_eq!(g1.quest_ids, vec![6863, 6864, 6865]);
    assert_eq!(d.get_groups(1).len(), 36);
    assert!(d.get_groups(1).iter().all(|g| g.step_id == 1));
    assert!(d.get_groups(999_999).is_empty());
    assert!(d.get_group(999_999).is_none());

    let goal_ids: Vec<u32> = d.goals().iter().map(|g| g.id).collect();
    assert_eq!(goal_ids, vec![7, 1, 2, 3, 4, 5, 6]);
    let levels: Vec<i32> = d.goals().iter().map(|g| g.level).collect();
    assert_eq!(levels, vec![9, 17, 29, 49, 50, 54, 55]);
    assert_eq!(d.get_goal_for_level(5).map(|g| g.id), Some(7));
    assert_eq!(d.get_goal_for_level(17).map(|g| g.id), Some(1));
    assert_eq!(d.get_goal_for_level(18).map(|g| g.id), Some(2));
    assert_eq!(d.get_goal_for_level(55).map(|g| g.id), Some(6));
    assert_eq!(d.get_goal_for_level(100).map(|g| g.id), Some(6));
    let goal1 = d.get_goal(1).expect("goal 1");
    assert_eq!(goal1.comment.chars().count(), 7);
    assert_eq!(goal1.items.len(), 1);
    assert_eq!(
        (
            goal1.items[0].id,
            goal1.items[0].goal,
            goal1.items[0].item_id,
            goal1.items[0].item_num
        ),
        (1, 2, 36_007, 1)
    );
    assert!(d.get_goal(999).is_none());
}

#[test]
fn item_enchant_ratios_load_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    use aaemu_game::models::item::Item;
    use aaemu_game::systems::economy::item_enchant::ItemEnchantRatio;
    use aaemu_game::systems::economy::items_data::ItemsData;

    let items = ItemData::load(&conn).expect("item data");
    let data = ItemsData::load(&conn, "en_us").expect("items data");
    let e = &data.enchant_ratios;
    // `ItemGameData.LoadEnchantRatios`: 5 groups, 2414 item overrides, 65 grade ratios.
    assert_eq!(e.groups.len(), 5);
    assert_eq!(e.groups[&1].item_impl_id, 0);
    assert_eq!(e.groups[&1].item_enchant_ratio_kind_id, 1);
    assert_eq!(e.groups[&2].item_impl_id, 28);
    assert_eq!(e.groups[&2].item_enchant_ratio_kind_id, 2);
    assert_eq!(e.groups[&3].item_impl_id, 30);
    // The first group with `item_impl_id == 0` is the default; non-zero impls map by impl.
    assert_eq!(e.default_group_id, 1);
    assert_eq!(e.by_impl.len(), 2);
    assert_eq!(e.by_impl.get(&28), Some(&2));
    assert_eq!(e.by_impl.get(&30), Some(&3));
    assert_eq!(e.by_item.len(), 2414);
    assert_eq!(e.by_item.get(&34602), Some(&4));
    assert_eq!(e.ratios.len(), 65);

    // Default group grade 0 and grade 7 (break / downgrade / min / max fields).
    let r0 = data.get_item_enchant_ratio(0, 1);
    assert_eq!(
        r0,
        ItemEnchantRatio {
            impl_id: 0,
            item_enchant_ratio_group_id: 1,
            grade: 0,
            grade_enchant_success_ratio: 10000,
            grade_enchant_great_success_ratio: 2000,
            grade_enchant_break_ratio: 0,
            grade_enchant_downgrade_ratio: 0,
            grade_enchant_downgrade_min: -1,
            grade_enchant_downgrade_max: -1,
            grade_enchant_cost: 9,
            currency_id: 0,
            is_default: true,
        }
    );
    assert_eq!(
        data.get_item_enchant_ratio(7, 1),
        ItemEnchantRatio {
            impl_id: 0,
            item_enchant_ratio_group_id: 1,
            grade: 7,
            grade_enchant_success_ratio: 3000,
            grade_enchant_great_success_ratio: 2000,
            grade_enchant_break_ratio: 5000,
            grade_enchant_downgrade_ratio: 10000,
            grade_enchant_downgrade_min: 4,
            grade_enchant_downgrade_max: 4,
            grade_enchant_cost: 22,
            currency_id: 0,
            is_default: true,
        }
    );
    // Impl 28 group 2 carries its impl id and is not the default group.
    let r2 = data.get_item_enchant_ratio(2, 2);
    assert_eq!(
        (
            r2.impl_id,
            r2.item_enchant_ratio_group_id,
            r2.grade_enchant_success_ratio,
            r2.grade_enchant_great_success_ratio,
            r2.grade_enchant_cost,
            r2.is_default,
        ),
        (28, 2, 6000, 0, 20, false)
    );
    // Missing group row at a grade present in the default group -> default group's row.
    assert_eq!(data.get_item_enchant_ratio(0, 99), r0);
    // Missing everywhere -> zero ratio carrying the requested group / grade.
    let r_missing = data.get_item_enchant_ratio(13, 2);
    assert_eq!(
        r_missing,
        ItemEnchantRatio {
            item_enchant_ratio_group_id: 2,
            grade: 13,
            is_default: true,
            ..Default::default()
        }
    );

    // Group resolution: null -> default, per-item override -> group 4, implementation
    // 28 -> group 2, 30 -> group 3, other implementations -> default.
    assert_eq!(data.get_item_enchant_ratio_group_id(None, &items), 1);
    let override_item = Item::create(1, items.template(34602).expect("34602"), 1, 0, 0, &items, 0);
    assert_eq!(
        data.get_item_enchant_ratio_group_id(Some(&override_item), &items),
        4
    );
    let impl28 = Item::create(2, items.template(28854).expect("28854"), 1, 0, 0, &items, 0);
    assert_eq!(
        data.get_item_enchant_ratio_group_id(Some(&impl28), &items),
        2
    );
    let impl30 = Item::create(3, items.template(37563).expect("37563"), 1, 0, 0, &items, 0);
    assert_eq!(
        data.get_item_enchant_ratio_group_id(Some(&impl30), &items),
        3
    );
    assert!(!e.by_item.contains_key(&500));
    assert!(!e
        .by_impl
        .contains_key(&items.template(500).expect("500").impl_id));
    let coins = Item::create(4, items.template(500).expect("500"), 1, 0, 0, &items, 0);
    assert_eq!(
        data.get_item_enchant_ratio_group_id(Some(&coins), &items),
        1
    );
    // Unknown template id -> default group.
    assert_eq!(data.enchant_ratios.group_id_for(99_999_999, &items), 1);
}

#[test]
fn deterministic_socketing_plan_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    use aaemu_game::data::formulas::FormulaManager;
    use aaemu_game::models::item::Item;
    use aaemu_game::systems::economy::error_message;
    use aaemu_game::systems::economy::item_socketing::{SocketingMaterial, SocketingSlot};
    use aaemu_game::systems::economy::items_data::ItemsData;

    let items = ItemData::load(&conn).expect("item data");
    let formulas = FormulaManager::load(&conn).expect("formulas");
    let data = ItemsData::load(&conn, "en_us").expect("items data");
    let s = &data.socketing;
    assert_eq!(s.minimum_equipment_level, 20);
    assert_eq!(s.materials.len(), 17);
    assert_eq!(
        s.materials.get(&39059),
        Some(&SocketingMaterial {
            slot_group: 16,
            minimum_level: 40,
            cost_ratio: 180,
        })
    );
    assert_eq!(s.slots_by_group.len(), 85);
    assert!(s.slots_by_group.contains(&(16, 1)));
    assert_eq!(s.slots.len(), 273);
    assert_eq!(
        s.slots.get(&(1, 0)),
        Some(&SocketingSlot {
            capacity: 0,
            enchant_cost: 5,
        })
    );
    assert_eq!(
        s.slots.get(&(1, 2)),
        Some(&SocketingSlot {
            capacity: 1,
            enchant_cost: 5,
        })
    );
    assert_eq!(s.grade_costs.len(), 13);
    assert_eq!(s.grade_costs.get(&0), Some(&9));
    assert_eq!(s.grade_costs.get(&2), Some(&10));
    assert_eq!(s.grade_costs.get(&12), Some(&43));
    assert!(data.is_deterministic_socketing_material(39059));
    assert!(data.is_deterministic_socketing_material(39060));
    assert!(!data.is_deterministic_socketing_material(500));

    let target_template = items.template(18605).expect("armor 18605");
    let material_template = items.template(39059).expect("material 39059");
    let material = Item::create(2, material_template, 1, 0, 0, &items, 0);
    let target = Item::create(1, target_template, 1, 2, 0, &items, 0);
    assert_eq!(
        data.deterministic_socketing_plan(&items, &formulas, &target, &material),
        Ok((0, 1800))
    );

    // Grade 0 has capacity 0 for slot type 1 -> sockets full before the formula.
    let grade0 = Item::create(3, target_template, 1, 0, 0, &items, 0);
    assert_eq!(
        data.deterministic_socketing_plan(&items, &formulas, &grade0, &material),
        Err(error_message::ITEM_SOCKETS_FULL)
    );

    // Grade 2 has one socket; an occupied socket fills it.
    let mut occupied = Item::create(4, target_template, 1, 2, 0, &items, 0);
    occupied.details.gem_ids[4] = 39059;
    assert_eq!(
        data.deterministic_socketing_plan(&items, &formulas, &occupied, &material),
        Err(error_message::ITEM_SOCKETS_FULL)
    );

    // Material minimum level 40: a level-20 target fails (level 20 >= min equip level 20).
    let low_template = items.template(18795).expect("armor 18795");
    assert_eq!(
        (low_template.level, low_template.level_requirement),
        (20, 20)
    );
    let low = Item::create(5, low_template, 1, 2, 0, &items, 0);
    assert_eq!(
        data.deterministic_socketing_plan(&items, &formulas, &low, &material),
        Err(error_message::BAG_INVALID_ITEM)
    );

    // Material 39060 fits slot group 18, not the target's slot type 1 in group 16.
    let wrong_material = Item::create(
        6,
        items.template(39060).expect("material 39060"),
        1,
        0,
        0,
        &items,
        0,
    );
    assert_eq!(
        data.deterministic_socketing_plan(&items, &formulas, &target, &wrong_material),
        Err(error_message::BAG_INVALID_ITEM)
    );

    // A non-equipment target / non-deterministic material are invalid.
    let coin = Item::create(7, items.template(500).expect("coins"), 1, 0, 0, &items, 0);
    assert_eq!(
        data.deterministic_socketing_plan(&items, &formulas, &coin, &material),
        Err(error_message::BAG_INVALID_ITEM)
    );
    assert_eq!(
        data.deterministic_socketing_plan(&items, &formulas, &target, &coin),
        Err(error_message::BAG_INVALID_ITEM)
    );
}

#[test]
fn doodad_extra_funcs_load_from_35_compact_db() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app/Data/compact.sqlite3");
    if !path.is_file() {
        return;
    }
    let conn = aaemu_game::data::open_compact_with_server(&path).expect("open compact db");
    let d =
        aaemu_game::systems::npcs::doodad::data::DoodadData::load_from(&conn).expect("doodad data");
    use aaemu_game::systems::npcs::doodad::templates::{FuncTemplate, FUNC_TEMPLATE_CLASSES};
    use std::collections::HashSet;

    assert_eq!(FUNC_TEMPLATE_CLASSES.len(), 125);
    assert_eq!(FUNC_TEMPLATE_CLASSES.iter().filter(|c| c.1).count(), 43);

    // `doodad_func_item_changers` (phase func, 151 rows; one unused id 169).
    assert_eq!(d.phase_func_templates["DoodadFuncItemChanger"].len(), 151);
    assert_eq!(
        d.phase_func_template(1, "DoodadFuncItemChanger"),
        Some(&FuncTemplate::ItemChanger(
            aaemu_game::systems::npcs::doodad::templates::DoodadFuncItemChanger {
                id: 1,
                next_phase: 24994,
                item_id: 15659,
                item_count: 50,
                skill_id: 29236,
            }
        ))
    );
    // Phase rows keep the item-changer options last by row id; group 24993 lists 1..11.
    let phase_ids: Vec<u32> = d
        .phase_funcs(24993)
        .iter()
        .filter(|p| p.func_type == "DoodadFuncItemChanger")
        .map(|p| p.func_id)
        .collect();
    assert_eq!(phase_ids, (1..=11).collect::<Vec<_>>());

    // `doodad_func_consume_changers.tag_id` (14 of 47 rows nonzero in 3.5; nil on 1.2).
    match d.func_template(2, "DoodadFuncConsumeChanger") {
        Some(FuncTemplate::ConsumeChanger(f)) => {
            assert_eq!((f.slot_id, f.count, f.tag_id), (26, 1, 3124));
        }
        other => panic!("{other:?}"),
    }
    let tagged_changers = d.func_templates["DoodadFuncConsumeChanger"]
        .values()
        .filter(|t| matches!(t, FuncTemplate::ConsumeChanger(f) if f.tag_id > 0))
        .count();
    assert_eq!(tagged_changers, 14);

    // `doodad_func_devotes` (func templates, 466 rows).
    assert_eq!(d.func_templates["DoodadFuncDevote"].len(), 466);
    match d.func_template(5, "DoodadFuncDevote") {
        Some(FuncTemplate::Devote(f)) => {
            assert_eq!(
                (f.count, f.item_count, f.item_id, f.tooltip_text.as_str()),
                (100, 1, 38778, "남은 횟수:")
            );
        }
        other => panic!("{other:?}"),
    }

    // `doodad_func_react_devotes` (func templates per C#, 17 rows). The 3.5 compact keeps their
    // ids in `doodad_phase_funcs`, where C# `GetPhaseFuncTemplate` cannot resolve them.
    assert_eq!(d.func_templates["DoodadFuncReactDevote"].len(), 17);
    match d.func_template(1, "DoodadFuncReactDevote") {
        Some(FuncTemplate::ReactDevote(f)) => {
            assert_eq!((f.count, f.next_phase, f.skill_id), (1000, 27960, 30929));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        d.phase_funcs(27959)
            .iter()
            .filter(|p| p.func_type == "DoodadFuncReactDevote")
            .count(),
        1
    );
    assert!(d.phase_func_template(1, "DoodadFuncReactDevote").is_none());

    // `doodad_func_private_coffers` + categories (11 functions; 10 templates reach one).
    assert_eq!(d.func_templates["DoodadFuncPrivateCoffer"].len(), 11);
    match d.func_template(23, "DoodadFuncPrivateCoffer") {
        Some(FuncTemplate::PrivateCoffer(f)) => {
            assert_eq!((f.capacity, f.allowed_item_category_ids.len()), (100, 26));
            for category in [4, 15, 92, 175, 197] {
                assert!(f.allowed_item_category_ids.contains(&category));
            }
        }
        other => panic!("{other:?}"),
    }
    match d.func_template(9, "DoodadFuncPrivateCoffer") {
        Some(FuncTemplate::PrivateCoffer(f)) => {
            assert_eq!(f.allowed_item_category_ids, HashSet::from([150]));
        }
        other => panic!("{other:?}"),
    }
    let t8613 = d.template(8613).expect("coffer template 8613");
    assert_eq!(
        (t8613.coffer_capacity, t8613.is_private_coffer),
        (Some(100), true)
    );
    assert_eq!(t8613.allowed_item_category_ids, HashSet::from([150]));
    let t8698 = d.template(8698).expect("coffer template 8698");
    assert_eq!(
        (
            t8698.coffer_capacity,
            t8698.is_private_coffer,
            t8698.allowed_item_category_ids.len()
        ),
        (Some(100), true, 26)
    );
    let t8537 = d.template(8537).expect("coffer template 8537");
    assert_eq!(
        (
            t8537.coffer_capacity,
            t8537.is_private_coffer,
            t8537.allowed_item_category_ids.len()
        ),
        (Some(100), true, 0)
    );
    assert_eq!(d.is_coffer_template(8613), 100);
    let private_templates = d.templates.values().filter(|t| t.is_private_coffer).count();
    assert_eq!(private_templates, 10);

    // Child detail rows: `doodad_func_buy_fish_model_items` (146 rows) and
    // `doodad_func_exchange_items` (1 row; its parent exchange id 2 has no template row).
    assert_eq!(
        d.buy_fish_model_items.values().map(Vec::len).sum::<usize>(),
        146
    );
    let model1 = &d.buy_fish_model_items[&1];
    assert_eq!(
        (
            model1[0].id,
            model1[0].doodad_func_buy_fish_model_id,
            model1[0].item_id,
            model1[0].model.as_str()
        ),
        (
            1,
            1,
            27457,
            "prefab://prefabs/interaction_c.xml/tool.fish_scale_a_l"
        )
    );
    assert_eq!(d.exchange_items.values().map(Vec::len).sum::<usize>(), 1);
    let exchange = &d.exchange_items[&2][0];
    assert_eq!(
        (
            exchange.id,
            exchange.doodad_func_exchange_id,
            exchange.item_id,
            exchange.loot_pack_id
        ),
        (4, 2, 26794, 7857)
    );
}

/// 3.5 `ItemGameData.LoadDyeing` / `GetDyeColorRgb` (`2545f11` / `4cde7fe`): the 186
/// `dyeing_colors` and 211 `item_dyeings` rows load from the compact database, an item resolves
/// through its colour id to the authored RGB, and unknown items fall back to white.
#[test]
fn dyeing_colors_and_item_dyeings_load_from_35_compact_db() {
    let Some(conn) = compact_db() else {
        return;
    };
    let data = aaemu_game::systems::economy::items_data::ItemsData::load(&conn, "en_us")
        .expect("items data");
    assert_eq!(data.dyeing_colors.len(), 186);
    assert_eq!(data.item_dyeings.len(), 211);
    assert_eq!(data.dyeing_colors.get(&2), Some(&34_541));
    assert_eq!(data.item_dyeings.get(&28_552), Some(&2));
    assert_eq!(data.get_dye_color_rgb(28_552), 34_541);
    assert_ne!(data.get_dye_color_rgb(28_552), 0xFFFF_FFFF);
    assert_eq!(data.get_dye_color_rgb(u32::MAX), 0xFFFF_FFFF);
}

#[test]
fn siege_combat_and_territory_data_matches_35_compact_db() {
    // Portal auroria n2-siege-combat-walls-and-lord-coins / n2-territory-buildings-and-statues:
    // 3.5 compact authors the siege mark buff, Lord's Coin, the 6 territory statues and the
    // 66 Rising Star Stone Pack (27301) counter rows.
    let Some(conn) = compact_db() else { return };
    let mark: String = conn
        .query_row("SELECT name FROM buffs WHERE id = 5074", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mark, "각인 중...");
    for (id, name) in [(26_880, "영주의 주화"), (27_301, "별오름 석재 꾸러미")] {
        let item: String = conn
            .query_row("SELECT name FROM items WHERE id = ?1", [id], |r| r.get(0))
            .unwrap();
        assert_eq!(item, name, "item {id}");
    }
    let statues: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM doodad_almighties WHERE id BETWEEN 7229 AND 7234",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(statues, 6);
    let counters: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM doodad_func_insert_counters",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let pack_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM doodad_func_insert_counters WHERE item_id = 27301 AND item_count = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(counters, 66);
    assert_eq!(pack_rows, 66);
    // `SpecialEffectType.EngraveOnGuardTower = 85` (`SpecialEffectType.cs`), trace/TODO stub in C#.
    let engrave: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM special_effects WHERE special_effect_type_id = 85",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(engrave, 1);
}

#[test]
fn siege_auction_and_dominion_data_matches_35_compact_db() {
    // Portal auroria n2-siege-auction-and-ticket / n2-dominion-nonpvp-duration:
    // 3.5 compact authors the prices, the doodad func and the two special effects,
    // but their C# 3.5 handlers are TODO stubs / absent.
    let Some(conn) = compact_db() else { return };
    let prices: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM siege_ticket_offense_prices",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let periods: i64 = conn
        .query_row("SELECT COUNT(*) FROM doodad_func_siege_periods", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(prices, 10);
    assert_eq!(periods, 10);
    let name: String = conn
        .query_row(
            "SELECT name FROM doodad_almighties WHERE id = 11103",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "원대륙의 정복자");
    let group_doodad: i32 = conn
        .query_row(
            "SELECT doodad_almighty_id FROM doodad_func_groups WHERE id = 31802",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(group_doodad, 11103);
    let auction_func: i32 = conn
        .query_row(
            "SELECT actual_func_id FROM doodad_funcs WHERE actual_func_type = 'DoodadFuncSiegeAuction'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(auction_func, 1);
    // `SpecialEffectType.GetSiegeTicket = 64`, `StartDominionNonPvpDuration = 110`
    // (`../AAC3500/.../SpecialEffectType.cs`).
    for (type_id, effect_id, value1) in [(64, 5583, 0), (110, 14465, 120)] {
        let row: (i32, i32) = conn
            .query_row(
                "SELECT id, value1 FROM special_effects WHERE special_effect_type_id = ?1",
                [type_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, (effect_id, value1), "special effect type {type_id}");
    }
}

#[test]
fn gimmick_and_harpoon_data_matches_35_compact_db() {
    // Portal naval n6-gimmick-weapons-and-harpoons: fire figures 82..92, watergun 98, mine 36,
    // and the harpoon cannon slave 48 with launch/cut skills 13749/13750 in 3.5 compact.
    let Some(conn) = compact_db() else { return };
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM gimmicks", [], |r| r.get(0))
        .unwrap();
    let with_collision: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM gimmicks WHERE collision_skill_id > 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(total, 167);
    assert_eq!(with_collision, 68);
    for id in 82..=92 {
        let collision_skill: i32 = conn
            .query_row(
                "SELECT collision_skill_id FROM gimmicks WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(collision_skill, 27_498 + (id - 82), "gimmick {id}");
    }
    for (id, skill) in [(36, 14_768), (98, 27_856)] {
        let collision_skill: i32 = conn
            .query_row(
                "SELECT collision_skill_id FROM gimmicks WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(collision_skill, skill, "gimmick {id}");
    }
    let slave_name: String = conn
        .query_row("SELECT name FROM slaves WHERE id = 48", [], |r| r.get(0))
        .unwrap();
    assert_eq!(slave_name, "작살포");
    for (id, target_type) in [(13_749, 13), (13_750, 0)] {
        let tt: i32 = conn
            .query_row(
                "SELECT target_type_id FROM skills WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tt, target_type, "harpoon skill {id}");
    }
}

#[test]
fn cannon_projectile_data_matches_35_compact_db() {
    // Portal naval n6-cannon-ballistics-and-module-hits: cannon projectiles 521..816 carry
    // `proj_physic_id = 1` for the physical (parabolic) flight path.
    let Some(conn) = compact_db() else { return };
    let in_range: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM projectiles WHERE id BETWEEN 521 AND 816",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let physical: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM projectiles WHERE id BETWEEN 521 AND 816 AND proj_physic_id = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(in_range, 293);
    assert_eq!(physical, 43);
    for id in [521, 522, 523, 524, 525] {
        let physic: i32 = conn
            .query_row(
                "SELECT proj_physic_id FROM projectiles WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(physic, 1);
    }
    // 3.5 cannon fire skills: grade progression changes the effect set (damage), not the
    // projectile FX — Basic..Eternal of the steel cannon all reference projectile 521.
    let cannon_skills: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM skills WHERE projectile_id BETWEEN 521 AND 816",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cannon_skills, 179);
    for id in 27_300..=27_304 {
        let projectile: i32 = conn
            .query_row(
                "SELECT projectile_id FROM skills WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(projectile, 521, "grade skill {id} projectile");
        let effects: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM skill_effects WHERE skill_id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(effects, 4, "grade skill {id} effects");
    }
}

#[test]
fn target_siege_skills_match_35_compact_db() {
    // Portal naval n4-non-siege-reduction-and-sea-mobs: skills that bypass the ship's
    // non-siege damage floor carry `target_siege = 1` in 3.5 compact.
    let Some(conn) = compact_db() else { return };
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM skills WHERE target_siege = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 863);
    for id in [21_895, 27_749, 22_729, 23_178] {
        let target_siege: i32 = conn
            .query_row("SELECT target_siege FROM skills WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(
            target_siege, 1,
            "skill {id} must bypass the ship damage floor"
        );
    }
}

#[test]
fn sinking_buff_14686_and_linear_func_401_match_35_compact_db() {
    // Portal naval n3-sinking-held-timeout-helm-escape: the 3.5 sinking buff and its mass ramp.
    let Some(conn) = compact_db() else { return };
    let name: String = conn
        .query_row("SELECT name FROM buffs WHERE id = 14686", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "침몰 중...");
    let (start, end): (i64, i64) = conn
        .query_row(
            "SELECT start_value, end_value FROM linear_funcs WHERE id = 401",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((start, end), (0, 3_000_000));
}

#[test]
fn gimmick_catalogue_and_created_packet_limit_match_35_compact_db() {
    // Portal naval n6-gimmick-weapons-and-harpoons: 3.5 gimmick catalogue and
    // `SCGimmicksCreatedPacket.MaxCountPerPacket = 30` (Rust wire is byte-tested).
    let Some(conn) = compact_db() else { return };
    use aaemu_game::packets::world_objects::SCGimmicksCreatedPacket;
    assert_eq!(SCGimmicksCreatedPacket::MAX_COUNT_PER_PACKET, 30);
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM gimmicks", [], |r| r.get(0))
        .unwrap();
    let with_collision: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM gimmicks WHERE collision_skill_id > 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!((total, with_collision), (167, 68));
    for (id, skill) in [(36, 14_768), (98, 27_856), (82, 27_498), (92, 27_508)] {
        let got: i32 = conn
            .query_row(
                "SELECT collision_skill_id FROM gimmicks WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(got, skill, "gimmick {id}");
    }
}

#[test]
fn hero_aura_and_throne_req_match_35_compact_db() {
    // Portal heroes h4-*: aura buffs 15099..15102 and Hero unit req 0x4F (79)
    // are authored in 3.5; cloak grade buffs and hero_statues are not.
    let Some(conn) = compact_db() else { return };
    let auras: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM buffs WHERE id BETWEEN 15099 AND 15102",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(auras, 4);
    let kind: i32 = conn
        .query_row(
            "SELECT kind_id FROM unit_reqs WHERE owner_type = 'Skill' AND owner_id = 29492",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kind, 0x4F, "Hero unit req gate already implemented in Rust");
    let cloak_buffs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM item_grade_buffs WHERE item_id BETWEEN 38038 AND 38053",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        cloak_buffs, 0,
        "no authored cloak grade buffs in 3.5 compact"
    );
}

#[test]
fn sail_furl_unfurl_skills_and_buff_match_35_compact_db() {
    // Portal naval n5-sail-furl-unfurl-and-destruction: 3.5 authors 220 mount
    // sail skills (target_type_id = 20) and the Foresails Lowered buff 592;
    // Rust `ShipGameView::foresails_lowered` -> `wind_speed_mul` applies the speed loss.
    let Some(conn) = compact_db() else { return };
    let name: String = conn
        .query_row("SELECT name FROM buffs WHERE id = 592", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "앞 돛 접힘");
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM skills WHERE target_type_id = 20",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 222);
    let sail_skills: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM skills WHERE target_type_id = 20 AND (name LIKE '%돛 접기%' OR name LIKE '%돛 펴기%')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sail_skills, 220);
    for id in [27_440, 27_443] {
        let tt: i32 = conn
            .query_row(
                "SELECT target_type_id FROM skills WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tt, 20, "sail skill {id}");
    }
    let effects: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM skill_effects WHERE skill_id IN (27440, 27443)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(effects, 4);
}

#[test]
fn siege_aoe_circle_hits_hull_matches_35_ship_models() {
    // Portal naval n6: C# `ShipSiegeAoEHit.CircleHitsHull` + `PivotQuerySlackMeters`
    // ported to `systems/ai/physics/siege_aoe.rs`.
    let Some(conn) = compact_db() else { return };
    use aaemu_game::systems::ai::physics::siege_aoe::{
        circle_hits_hull, pivot_query_radius, PIVOT_QUERY_SLACK_METERS,
    };
    assert_eq!(PIVOT_QUERY_SLACK_METERS, 100.0);
    assert_eq!(pivot_query_radius(12.5), 112.5);
    let (mcx, mcy, bx, by): (f32, f32, f32, f32) = conn
        .query_row(
            "SELECT mass_center_x, mass_center_y, mass_box_size_x, mass_box_size_y FROM ship_models WHERE id = 6",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!((mcx, mcy, bx, by), (0.0, 3.0, 6.5, 30.0));
    let north = std::f32::consts::FRAC_PI_2;
    // Mass box spans bow local [-12, 18] (centre +3, half-length 15).
    assert!(circle_hits_hull(
        1000.0, 1018.0, 1.0, 1000.0, 1000.0, north, mcx, mcy, bx, by, 1.0
    ));
    assert!(!circle_hits_hull(
        1000.0, 1020.0, 1.0, 1000.0, 1000.0, north, mcx, mcy, bx, by, 1.0
    ));
    // Doubling scale doubles the reach.
    assert!(circle_hits_hull(
        1000.0, 1036.0, 1.0, 1000.0, 1000.0, north, mcx, mcy, bx, by, 2.0
    ));
}

#[test]
fn slave_regen_and_repair_points_verify_35_compact_db() {
    // Portal naval n4-exact-regen-and-repair-points: C# 3.5 `Slave.cs` defines
    // HpTriggerPointsPercent = [0, 25, 50, 75, 100] (no 99) and loads
    // `buffs.slave_applicable` / `repair_slave_effects`, but never uses
    // `HealEffect.SlaveApplicable` or the portal's 50/250/0 and 36984 values.
    let Some(conn) = compact_db() else { return };
    let (not_applicable, applicable): (i64, i64) = conn
        .query_row(
            "SELECT SUM(slave_applicable = 0), SUM(slave_applicable = 1) FROM buffs",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((not_applicable, applicable), (20_837, 1_489));
    let repairs: i64 = conn
        .query_row("SELECT COUNT(*) FROM repair_slave_effects", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(repairs, 10);
    let hp99: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM slaves WHERE hp99_doodad_count > 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        hp99, 38,
        "authored column exists but C# trigger list omits 99"
    );
    let name: String = conn
        .query_row("SELECT name FROM skills WHERE id = 36984", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "시간을 거스르는 모래");
}

#[test]
fn revert_and_cleanup_look_special_effects_match_35_compact_db() {
    // Portal cosmetics-ucc c2-revert-and-bleach-edge-cases: C# 3.5
    // `RevertItemLook` (type 119) / `CleanupLookConvert` (type 103) are implemented
    // in Rust `item_effects::enhancement` and registered in special dispatch.
    let Some(conn) = compact_db() else { return };
    use aaemu_game::systems::skills::effects::special::special_type_name;
    assert_eq!(special_type_name(119), Some("RevertItemLook"));
    assert_eq!(special_type_name(103), Some("CleanupLookConvert"));
    for (type_id, effect_id) in [(119, 17_315), (103, 13_681)] {
        let row: (i32, i32) = conn
            .query_row(
                "SELECT id, special_effect_type_id FROM special_effects WHERE special_effect_type_id = ?1",
                [type_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, (effect_id, type_id));
    }
    for (item_id, name, skill_id, reagent) in [
        (35_117, "장비 외형복원 촉매제", 27_476, 1),
        (29_704, "곤의 회중시계", 23_457, 0),
    ] {
        let row: (String, i32, i32) = conn
            .query_row(
                "SELECT name, use_skill_id, use_skill_as_reagent FROM items WHERE id = ?1",
                [item_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (name.to_string(), skill_id, reagent));
    }
}

#[test]
fn fitted_hull_runtime_formula28_peace_and_hold_match_35_compact_db() {
    // Portal naval n3/n4: runtime Formula 28 absolute hull damage, 24 peaceful
    // zone groups and fitted hull model coefficients in 3.5 compact.
    let Some(conn) = compact_db() else { return };
    use aaemu_game::data::world_data::ZoneData;
    use aaemu_game::systems::ai::physics::fitted_hulls::{HullBody, HullModel};
    use aaemu_game::systems::ai::physics::hull_damage::{
        raw_damage, rounded_damage, HullDamageData,
    };

    let zones = ZoneData::load(&conn).expect("zones");
    let peaceful = zones
        .groups
        .values()
        .filter(|g| !g.enable_physics_collision_damage)
        .count();
    assert_eq!(peaceful, 24);

    let (mass, reverse): (f32, f32) = conn
        .query_row(
            "SELECT mass, reverse_velocity FROM ship_models WHERE id = 3",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let model = HullModel::for_ship(
        aaemu_game::systems::ai::physics::fitted_hulls::HullShipParams {
            model_id: 3,
            mass,
            reverse_velocity: reverse,
            water_resistance: 0.5,
            water_damping: 2.0,
            mass_box: (4.0, 8.0, 2.5),
        },
    );
    assert_eq!(
        (model.mass, model.draft, model.reverse_speed_limit),
        (15_000.0, 0.413, 5.0)
    );
    assert_eq!(model.thrust_at_rest, 5.7606);

    let data = HullDamageData::load(&conn).expect("hull damage data");
    let desc = data.desc(3).expect("collision damage desc 3");
    let expected = rounded_damage(raw_damage(
        6.0,
        f64::from(mass),
        f64::from(desc.front_gain),
        1.0,
        1.0,
    ));
    let got = data.impact_damage(Some(true), Some(3), 0, 6.0, mass, None, 100.0, 100.0);
    assert_eq!(got, expected, "Formula 28 runtime matches RawDamage");
    assert_eq!(
        data.impact_damage(Some(false), Some(3), 0, 6.0, mass, None, 100.0, 100.0),
        0
    );

    // Fitted heave and helm servo advance with finite, clamped state.
    let mut body = HullBody::new(0.0, 0.0, 100.0 - model.draft, 0.0, 100.0);
    body.helm_throttle = 1.0;
    for _ in 0..300 {
        body.step_fitted(&model, 0.78, HullModel::STEP_SECONDS, false);
    }
    assert!(body.is_finite() && body.y > 0.0);
}

#[test]
fn fitted_hull_swept_pipeline_matches_35_compact_db() {
    // Portal naval n3: swept OBB contact + ResolvePair + SetHeld + 500 ms report grid,
    // wired to the real 3.5 `slave_collision_damages` and formula 28 kernel.
    let Some(conn) = compact_db() else { return };
    use aaemu_game::systems::ai::physics::fitted_hulls::{centre, FittedHullPhysics, HullBody};
    use aaemu_game::systems::ai::physics::hull_damage::{
        HullDamageData, HullShape, PART_FRONT, REFERENCE_SIZE,
    };
    let damage_desc: u32 = conn
        .query_row(
            "SELECT slave_collision_damage_id FROM slaves WHERE id = 14",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(damage_desc, 3);
    let data = HullDamageData::load(&conn).expect("hull damage data");
    let desc = data.desc(damage_desc).expect("desc 3");
    assert_eq!(
        (
            desc.front_gain,
            desc.side_gain,
            desc.rear_gain,
            desc.bottom_gain
        ),
        (0.5, 1.0, 0.8, 25.0)
    );

    let shape = HullShape::from_authored_size(REFERENCE_SIZE.0, REFERENCE_SIZE.1);
    let mut engine = FittedHullPhysics::default();
    let mut a = HullBody::new(0.0, -40.0, 100.0, 0.0, 100.0);
    a.set_world_velocity(0.0, 6.0);
    engine.add(1, a, shape, 10_000.0, 0);
    engine.set_desc_id(1, Some(damage_desc));
    engine.add(
        2,
        HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0),
        shape,
        10_000.0,
        0,
    );
    let mut waiting = std::collections::HashSet::from([1]);
    engine.set_held(1, true, 0);
    engine.release_waiting_for_geometry(&mut waiting, 50, |id| id == 1);
    assert!(waiting.is_empty() && !engine.get(1).unwrap().held);
    engine.get_mut(1).unwrap().substep_start = Some(centre(&engine.get(1).unwrap().body, shape));
    engine.get_mut(1).unwrap().body.y = -12.0;
    engine.collide_pairs(Some(1));
    assert!(engine.contact_steps() > 0);
    let window = engine.take_collision_window(1).expect("collision window");
    assert_eq!(window.own_part, PART_FRONT);
    assert!(window.impact > 0.0);
    engine.get_mut(1).unwrap().window = Some(window);
    let mut in_contact = std::collections::HashSet::new();
    let mut out = Vec::new();
    engine.flush_damage(100, &data, |_| Some(true), &mut in_contact, &mut out);
    assert!(out.is_empty());
    engine.flush_damage(500, &data, |_| Some(true), &mut in_contact, &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, 1);
    let expected = data.impact_damage(
        Some(true),
        Some(damage_desc),
        PART_FRONT,
        6.0,
        10_000.0,
        None,
        100.0,
        100.0,
    );
    assert!(
        out[0].1 > 0 && out[0].1 <= expected * 2,
        "formula 28 magnitude"
    );

    // Peaceful zone group disables hull collision damage entirely.
    engine.get_mut(1).unwrap().window = Some(
        aaemu_game::systems::ai::physics::fitted_hulls::HullCollisionWindow {
            point: (0.0, -4.0),
            z: 100.0,
            own_part: PART_FRONT,
            source_bc_id: 2,
            source_part: 1,
            source_mass: 10_000.0,
            impact: 6.0,
            kind: aaemu_game::systems::ai::physics::fitted_hulls::HullContactKind::Hull,
            other_bc_id: 2,
        },
    );
    let mut peace = Vec::new();
    engine.flush_damage(1000, &data, |_| Some(false), &mut in_contact, &mut peace);
    assert!(peace.is_empty());
}

#[test]
fn slave_collision_damage_kernel_matches_35_compact_db() {
    // Portal naval n3: C# `SlaveCollisionDamage.ApplyFromImpact` + formula 28 +
    // `slave_collision_damages.gain_for(part)` ported to `physics::hull_damage`.
    let Some(conn) = compact_db() else { return };
    use aaemu_game::systems::ai::physics::hull_damage::{
        raw_damage, rounded_damage, HullDamageData, HullShape, PART_BOTTOM, PART_FRONT, PART_REAR,
        PART_SIDE, REFERENCE_SIZE,
    };
    let data = HullDamageData::load(&conn).expect("hull damage data");
    assert_eq!(data.desc_count(), 11);
    assert!(data.formula().is_some());
    let desc = data.desc(1).expect("collision damage desc 1");
    assert_eq!(
        (
            desc.front_gain,
            desc.side_gain,
            desc.rear_gain,
            desc.bottom_gain
        ),
        (0.5, 1.0, 0.8, 260.0)
    );

    // Formula 28 from the real DB agrees with the C# `RawDamage` fallback.
    let params = std::collections::HashMap::from([
        ("impact", 6.0f64),
        ("mass", 10_000.0),
        ("part_gain", 0.5),
        ("equip_gain", 1.3),
        ("armor_gain", 1.0),
    ]);
    let fall = raw_damage(6.0, 10_000.0, 0.5, 1.3, 1.0);
    assert!((data.formula().unwrap().evaluate(&params) - fall).abs() < 1e-6 * fall);

    // Same impact/mass on different struck faces: bottom (260x) >> side > rear > front.
    let front = data.impact_damage(
        Some(true),
        Some(1),
        PART_FRONT,
        6.0,
        10_000.0,
        None,
        130.0,
        100.0,
    );
    let side = data.impact_damage(
        Some(true),
        Some(1),
        PART_SIDE,
        6.0,
        10_000.0,
        None,
        130.0,
        100.0,
    );
    let rear = data.impact_damage(
        Some(true),
        Some(1),
        PART_REAR,
        6.0,
        10_000.0,
        None,
        130.0,
        100.0,
    );
    let bottom = data.impact_damage(
        Some(true),
        Some(1),
        PART_BOTTOM,
        6.0,
        10_000.0,
        None,
        130.0,
        100.0,
    );
    assert_eq!(front, rounded_damage(fall));
    assert_eq!(side, rounded_damage(fall * 2.0));
    assert_eq!(rear, rounded_damage(fall * 1.6));
    assert_eq!(bottom, rounded_damage(fall * 520.0));
    assert!(bottom > side && side > rear && rear > front);

    // Peaceful zone group, invalid impact/mass and unknown desc all behave as in C#.
    assert_eq!(
        data.impact_damage(
            Some(false),
            Some(1),
            PART_BOTTOM,
            6.0,
            10_000.0,
            None,
            130.0,
            100.0
        ),
        0
    );
    assert_eq!(
        data.impact_damage(
            None,
            Some(1),
            PART_BOTTOM,
            f32::NAN,
            10_000.0,
            None,
            130.0,
            100.0
        ),
        0
    );
    assert_eq!(
        data.impact_damage(
            None,
            None,
            PART_SIDE,
            6.0,
            0.0,
            Some(10_000.0),
            130.0,
            100.0
        ),
        side
    );
    assert_eq!(
        data.impact_damage(None, None, PART_SIDE, 1e20, 10_000.0, None, 100.0, 100.0),
        i32::MAX
    );

    // `HullContacts.Part` on the authored 3.5 Harpoon Clipper box.
    let shape = HullShape::from_authored_size(REFERENCE_SIZE.0, REFERENCE_SIZE.1);
    assert_eq!(shape.part(0.0, 0.0, 0.0, 0.0, 9.0, false), PART_FRONT);
    assert_eq!(shape.part(0.0, 0.0, 0.0, 0.0, 0.0, true), PART_BOTTOM);
}

#[test]
fn formula28_and_peace_zone_data_match_35_compact_db() {
    // Portal naval n3-formula28-impactmass-and-peace. C# 3.5 `SlaveCollisionDamage.RawDamage`
    // evaluates `formulas.id = 28`: 0.000002 * impact * mass^1.6 * part_gain * equip_gain
    // / armor_gain; zone groups with `enable_physics_collision_damage = 0` disable hull damage.
    let Some(conn) = compact_db() else { return };
    use aaemu_game::data::formulas::{FormulaKind, FormulaManager};
    let manager = FormulaManager::load(&conn).expect("formulas");
    let formula = manager
        .get_formula_by_kind(FormulaKind::PhysicsCollisionDamage)
        .expect("formula 28");
    let params = std::collections::HashMap::from([
        ("impact", 6.0f64),
        ("mass", 10_000.0), // StaticSourceMass for docks / shore
        ("part_gain", 1.0),
        ("equip_gain", 1.3), // Ezi +30% on the attacker's PhysicsCollisionDamageMul (187)
        ("armor_gain", 1.0),
    ]);
    let got = formula.evaluate(&params);
    let want = 0.000002 * 6.0f64 * 10_000f64.powf(1.6) * 1.3;
    assert!(
        (got - want).abs() < 1e-6 * want.max(1.0),
        "formula 28 mismatch: got {got}, want {want}"
    );
    let peaceful: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM zone_groups WHERE enable_physics_collision_damage = 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(peaceful, 24);
    let impact_masses: Vec<f64> = conn
        .prepare("SELECT impact_mass FROM ship_models")
        .unwrap()
        .query_map([], |r| r.get::<_, f64>(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!impact_masses.is_empty());
    assert!(impact_masses.iter().all(|m| m.is_finite() && *m > 0.0));
}

#[test]
fn look_convert_slots_4_and_8_have_no_authored_mapping_in_35_compact_db() {
    // Portal cosmetics-ucc c2-wrist-waist-slots-and-29703: 3.5 authors groups 23/24 with
    // Fusion Alembic Scroll (29703 x1), but intentionally leaves `item_look_convert_wearables`
    // without slots 4 (Wrist) / 8 (Waist). Rust's loader returns `None` for those slots
    // (no warning, no conversion), matching the shipped client data.
    let Some(conn) = compact_db() else { return };
    let items = ItemData::load(&conn).expect("items");
    assert!(!items.wearable_item_look_converts.contains_key(&4));
    assert!(!items.wearable_item_look_converts.contains_key(&8));
    for id in [23, 24] {
        let c = items.item_look_converts.get(&id).expect("convert group");
        assert_eq!((c.required_item_id, c.required_item_count), (29_703, 1));
    }
    for id in [39_207, 39_208, 39_221, 39_222, 9_002_486, 9_002_488] {
        let t = items.template(id).expect("armor template");
        match &t.kind {
            TemplateKind::Armor(eq) => {
                assert!(
                    eq.item_look_convert_id.is_none(),
                    "wrist/waist armor {id} must have no look-convert rule"
                );
            }
            _ => panic!("expected armor template {id}"),
        }
    }
}

#[test]
fn npc_do_not_translate_names_are_suppressed_in_unit_state() {
    use aaemu_game::data::GameData;
    use aaemu_game::models::npc::Npc;
    use aaemu_game::systems::npcs::npc::data::NpcData;
    use aaemu_game::world::unit_state::npc_unit_state;

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("app/Data/compact.sqlite3");
    if !path.is_file() {
        return;
    }
    let conn = aaemu_game::data::open_compact_with_server(&path).expect("open compact db");
    let npc_data = NpcData::load_conn(&conn, "en_us").expect("npc data");
    // Mirage Island idols: `localized_texts` stores `"455719 DO NOT TRANSLATE"` for 16567.
    assert!(npc_data.has_untranslated_name(16_567));
    assert_eq!(npc_data.localized_name(16_567, "x"), "x");
    assert!(!npc_data.has_untranslated_name(16_562));
    assert_eq!(npc_data.localized_name(16_562, "x"), "Blacksmith Hankson");

    let mut data = GameData::empty();
    data.systems.npcs.npc = npc_data;
    let mut npc = Npc::new(16_567);
    let p = npc_unit_state(1, &mut npc, &data, "", 0);
    let mut s = aaemu_commons::PacketStream::from_bytes(p.body);
    assert_eq!(s.read_bc().unwrap(), 1);
    assert_eq!(s.read_string().unwrap(), " ");

    let mut normal = Npc::new(16_562);
    let p = npc_unit_state(2, &mut normal, &data, "", 0);
    let mut s = aaemu_commons::PacketStream::from_bytes(p.body);
    assert_eq!(s.read_bc().unwrap(), 2);
    assert_eq!(s.read_string().unwrap(), "");
}

/// The 2026-12-31 supply-chest patch fills every daily supply chest loot pack with
/// deterministic contents (the shipped server table has no rows for them), and applying
/// it twice keeps the exact same rows.
#[test]
fn supply_chest_loot_packs_patch_is_complete_and_idempotent() {
    use aaemu_game::systems::economy::loot_data::LootData;

    let sql = include_str!(
        "../../../../SQL/patches/server/startup/2026-12-31-supply-chest-loot-packs.sql"
    );
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory sqlite");
    conn.execute_batch(
        "CREATE TABLE loot_packs (
            id INTEGER PRIMARY KEY, name TEXT, war_drop TEXT,
            extra_gain_act_group_id INTEGER
         );
         CREATE TABLE loots (
            id INTEGER PRIMARY KEY, `group` INTEGER, item_id INTEGER,
            drop_rate INTEGER, min_amount INTEGER, max_amount INTEGER,
            loot_pack_id INTEGER, grade_id INTEGER, always_drop TEXT,
            msg_to_world TEXT
         );
         CREATE TABLE loot_groups (
            id INTEGER PRIMARY KEY, pack_id INTEGER, group_no INTEGER,
            drop_rate INTEGER, item_grade_distribution_id INTEGER,
            zone_group_id INTEGER
         );
         CREATE TABLE loot_actability_groups (
            id INTEGER PRIMARY KEY, loot_pack_id INTEGER, loot_group_id INTEGER,
            max_dice INTEGER, min_dice INTEGER
         );",
    )
    .expect("schema");
    conn.execute_batch(sql).expect("apply patch once");
    let once: Vec<(i64, i64, i64, i64)> = conn
        .prepare("SELECT id, loot_pack_id, item_id, min_amount FROM loots ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    conn.execute_batch(sql).expect("apply patch twice");
    let twice: Vec<(i64, i64, i64, i64)> = conn
        .prepare("SELECT id, loot_pack_id, item_id, min_amount FROM loots ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(once, twice, "patch is idempotent");
    assert!(once.iter().any(|r| r.1 == 8_000_127 && r.2 == 25_531));
    assert!(once.iter().any(|r| r.1 == 8_000_127 && r.2 == 8_000_543));

    let loot = LootData::load(&conn).expect("loot data");
    let pack = loot.pack(8_000_127).expect("day 1 pack");
    let items: Vec<(u32, i32)> = pack
        .loots
        .iter()
        .map(|l| (l.item_id, l.min_amount))
        .collect();
    assert!(items.contains(&(25_531, 1)), "necklace");
    assert!(items.contains(&(8_000_543, 1)), "day 2 chest");
    assert!(items.contains(&(417, 10)), "assorted consumables");

    // With the real 3.5 compact present, every daily supply chest item's pack is filled.
    let Some(compact) = compact_db() else {
        return;
    };
    let mut stmt = compact
        .prepare(
            "SELECT i.id, i.name, g.loot_pack_id
             FROM items i
             JOIN skill_effects se ON se.skill_id = i.use_skill_id
             JOIN effects e ON e.id = se.effect_id
             JOIN gain_loot_pack_item_effects g
               ON e.actual_type = 'GainLootPackItemEffect' AND e.actual_id = g.id
             WHERE i.name LIKE '%보급품 상자(%일차)%'
             ORDER BY i.id",
        )
        .unwrap();
    let rows: Vec<(u32, String, u32)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows.len(), 84);
    for (item_id, name, pack_id) in rows {
        let pack = loot
            .pack(pack_id)
            .unwrap_or_else(|| panic!("pack {pack_id} missing for {item_id} {name}"));
        assert!(!pack.loots.is_empty(), "empty pack {pack_id} for {item_id}");
    }
}
