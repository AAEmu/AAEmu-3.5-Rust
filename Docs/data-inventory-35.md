# Инвентаризация `compact.sqlite3` 3.5 против загрузчиков Rust (M4.1)

Сгенерировано `rust/tools/data_inventory/inventory.py` (только чтение БД).

- БД: `compact.sqlite3`
- Таблиц (без `sqlite_*`): **796**
- Упоминаются в `rust/crates/aaemu-game/src`: **496**
- Ещё не упоминаются (кандидаты на порт): **300**

Метод: имя таблицы ищется как отдельный идентификатор в исходниках Rust (SQL-строки,
имена констант и структур). Упоминание не гарантирует полный порт загрузчика — это
карта покрытия для M4.2; таблицы без упоминаний точно не загружаются.

## Не упомянутые таблицы по группам

| Группа | Кол-во | Строк (сумма) | Таблицы |
|---|---:|---:|---|
| `doodad_func` | 35 | 1426 | `doodad_func_activate_housing_areas`, `doodad_func_activate_spheres`, `doodad_func_auction_uis`, `doodad_func_build_condition_infos`, `doodad_func_build_condition_ui_opens`, `doodad_func_buy_fish_model_items`, `doodad_func_change_other_doodad_phases`, `doodad_func_craft_grade_ratios`, `doodad_func_devotes`, `doodad_func_dominion_tax_in_kinds`, `doodad_func_exchange_items`, `doodad_func_fx_group_callbacks`, `doodad_func_goods_values`, `doodad_func_hero_elections`, `doodad_func_issuance_of_mobilization_order_ui_opens`, `doodad_func_item_changer_ui_opens`, `doodad_func_item_changers`, `doodad_func_logic_displays`, `doodad_func_mould_items`, `doodad_func_moulds`, `doodad_func_navi_donations`, `doodad_func_npc_interaction_relays`, `doodad_func_nuons_arrow_ui_opens`, `doodad_func_one_shot_places`, `doodad_func_one_shot_takes`, `doodad_func_ownership_times`, `doodad_func_private_coffer_item_categories`, `doodad_func_private_coffers`, `doodad_func_purchase_siege_tickets`, `doodad_func_react_devotes`, `doodad_func_req_battle_fields`, `doodad_func_resident_balances`, `doodad_func_resident_townhall_ui_opens`, `doodad_func_siege_auctions`, `doodad_func_spawns` |
| `quest_act` | 16 | 5864 | `quest_act_con_accept_npc_groups`, `quest_act_con_accept_uis`, `quest_act_con_report_npc_groups`, `quest_act_obj_aliases`, `quest_act_obj_complete_quest_groups`, `quest_act_obj_conquest_wars`, `quest_act_obj_gain_honor_points`, `quest_act_obj_gain_living_points`, `quest_act_obj_invite_team_factions`, `quest_act_obj_labor_powers`, `quest_act_supply_actabilities`, `quest_act_supply_contribution_points`, `quest_act_supply_expedition_exps`, `quest_act_supply_family_exps`, `quest_act_supply_leadership_points`, `quest_act_supply_ranked_items` |
| `battle_field` | 6 | 106 | `battle_field_banned_tags`, `battle_field_permitted_tags`, `battle_field_pick_buffs`, `battle_field_rewards`, `battle_field_ship_equipments`, `battle_field_ships` |
| `item_rnd` | 6 | 28133 | `item_rnd_attr_categories`, `item_rnd_attr_category_materials`, `item_rnd_attr_category_properties`, `item_rnd_attr_unit_modifier_group_sets`, `item_rnd_attr_unit_modifier_groups`, `item_rnd_attr_unit_modifiers` |
| `today_quest` | 5 | 1577 | `today_quest_goal_items`, `today_quest_goals`, `today_quest_group_quests`, `today_quest_groups`, `today_quest_steps` |
| `enhanced_item` | 3 | 111 | `enhanced_item_material_armor_defaults`, `enhanced_item_material_weapon_defaults`, `enhanced_item_materials` |
| `housing_rebuilding` | 3 | 4529 | `housing_rebuilding_materials`, `housing_rebuilding_pack_rebuildings`, `housing_rebuilding_packs` |
| `item_conv` | 3 | 23394 | `item_conv_ppack_members`, `item_conv_rpack_members`, `item_conv_rpacks` |
| `item_enchant` | 3 | 2484 | `item_enchant_ratio_groups`, `item_enchant_ratio_items`, `item_enchant_ratios` |
| `quest_context` | 3 | 938 | `quest_context_group_members`, `quest_context_groups`, `quest_context_texts` |
| `actability_view` | 2 | 35 | `actability_view_group_elems`, `actability_view_groups` |
| `chat_spam` | 2 | 0 | `chat_spam_rule_details`, `chat_spam_rules` |
| `conflict_zone` | 2 | 314 | `conflict_zone_npc_kills`, `conflict_zone_quest_completions` |
| `customizing_item` | 2 | 13038 | `customizing_item_asset_colors`, `customizing_item_assets` |
| `default_inventory` | 2 | 14 | `default_inventory_tab_groups`, `default_inventory_tabs` |
| `expedition_level` | 2 | 15 | `expedition_level_buffs`, `expedition_level_reqs` |
| `gacha_loot` | 2 | 16 | `gacha_loot_pack_items`, `gacha_loot_packs` |
| `housing_ucc` | 2 | 0 | `housing_ucc_packs`, `housing_ucc_slots` |
| `item_slave` | 2 | 819 | `item_slave_equipment_grade_spawns`, `item_slave_equipment_slave_equipslot_packs` |
| `npc_move` | 2 | 0 | `npc_move_to_zone_effect_items`, `npc_move_to_zone_effects` |
| `quest_mail` | 2 | 0 | `quest_mail_attachment_items`, `quest_mail_sends` |
| `replace_chat` | 2 | 104 | `replace_chat_keys`, `replace_chat_texts` |
| `account_attendance` | 1 | 3065 | `account_attendance_rewards` |
| `ai_files` | 1 | 16 | `ai_files` |
| `anim_actions` | 1 | 396 | `anim_actions` |
| `anim_rules` | 1 | 16 | `anim_rules` |
| `armor_assets` | 1 | 3360 | `armor_assets` |
| `attach_anims` | 1 | 209 | `attach_anims` |
| `attachment_anims` | 1 | 2 | `attachment_anims` |
| `battle_coins` | 1 | 0 | `battle_coins` |
| `body_diffuse` | 1 | 2 | `body_diffuse_maps` |
| `body_normal` | 1 | 26 | `body_normal_maps` |
| `book_elems` | 1 | 2055 | `book_elems` |
| `book_page` | 1 | 4187 | `book_page_contents` |
| `book_pages` | 1 | 2393 | `book_pages` |
| `bubble_chats` | 1 | 209 | `bubble_chats` |
| `buff_passive` | 1 | 12 | `buff_passive_buffs` |
| `buff_swap` | 1 | 37 | `buff_swap_skills` |
| `buff_unit` | 1 | 118 | `buff_unit_modifiers` |
| `buff_visual` | 1 | 17 | `buff_visual_changes` |
| `change_equipment` | 1 | 28 | `change_equipment_buffs` |
| `character_default` | 1 | 24 | `character_default_skills` |
| `character_idle` | 1 | 0 | `character_idle_buffs` |
| `character_preview` | 1 | 72 | `character_preview_cloths` |
| `cinema_captions` | 1 | 204 | `cinema_captions` |
| `cinema_subtitles` | 1 | 3 | `cinema_subtitles` |
| `combat_sounds` | 1 | 392 | `combat_sounds` |
| `craft_packs` | 1 | 390 | `craft_packs` |
| `custom_dual` | 1 | 63 | `custom_dual_materials` |
| `custom_face` | 1 | 449 | `custom_face_presets` |
| `custom_font` | 1 | 10 | `custom_font_colors` |
| `custom_hair` | 1 | 5 | `custom_hair_textures` |
| `deco_actability` | 1 | 8 | `deco_actability_groups` |
| `demo_bag` | 1 | 0 | `demo_bag_items` |
| `demo_bags` | 1 | 0 | `demo_bags` |
| `demo_chars` | 1 | 0 | `demo_chars` |
| `demo_equip` | 1 | 0 | `demo_equip_items` |
| `demo_equips` | 1 | 0 | `demo_equips` |
| `demo_locs` | 1 | 0 | `demo_locs` |
| `demos` | 1 | 0 | `demos` |
| `doodad_bundle` | 1 | 9 | `doodad_bundle_doodads` |
| `doodad_bundles` | 1 | 9 | `doodad_bundles` |
| `doodad_harvests` | 1 | 0 | `doodad_harvests` |
| `doodad_item` | 1 | 127 | `doodad_item_change_effects` |
| `doodad_modifiers` | 1 | 4 | `doodad_modifiers` |
| `dyeing_colors` | 1 | 186 | `dyeing_colors` |
| `dynamic_funcs` | 1 | 9 | `dynamic_funcs` |
| `expedition_levels` | 1 | 100000 | `expedition_levels` |
| `face_decal` | 1 | 1594 | `face_decal_assets` |
| `face_diffuse` | 1 | 0 | `face_diffuse_maps` |
| `face_eyelash` | 1 | 0 | `face_eyelash_maps` |
| `face_normal` | 1 | 138 | `face_normal_maps` |
| `faction_chat` | 1 | 4 | `faction_chat_regions` |
| `family_levels` | 1 | 5 | `family_levels` |
| `family_member` | 1 | 8 | `family_member_limits` |
| `family_roles` | 1 | 7 | `family_roles` |
| `festival_zones` | 1 | 17 | `festival_zones` |
| `freshness_group` | 1 | 8 | `freshness_group_items` |
| `freshness_groups` | 1 | 2 | `freshness_groups` |
| `fx_cam` | 1 | 7 | `fx_cam_fovs` |
| `fx_cgas` | 1 | 0 | `fx_cgas` |
| `fx_cgfs` | 1 | 0 | `fx_cgfs` |
| `fx_chrs` | 1 | 23 | `fx_chrs` |
| `fx_decals` | 1 | 0 | `fx_decals` |
| `fx_group` | 1 | 6074 | `fx_group_fx_items` |
| `fx_items` | 1 | 5501 | `fx_items` |
| `fx_materials` | 1 | 4 | `fx_materials` |
| `fx_motion` | 1 | 1 | `fx_motion_blurs` |
| `fx_particles` | 1 | 3688 | `fx_particles` |
| `fx_ropes` | 1 | 4 | `fx_ropes` |
| `fx_shake` | 1 | 20 | `fx_shake_cameras` |
| `fx_sounds` | 1 | 1517 | `fx_sounds` |
| `fx_voices` | 1 | 143 | `fx_voices` |
| `gem_visual` | 1 | 26 | `gem_visual_effects` |
| `glider_transform` | 1 | 109 | `glider_transform_offsets` |
| `grammar_tag` | 1 | 6 | `grammar_tag_none_types` |
| `grammar_tags` | 1 | 29 | `grammar_tags` |
| `guard_tower` | 1 | 60 | `guard_tower_step_conds` |
| `hand_ik` | 1 | 21 | `hand_ik_offsets` |
| `hash_checkers` | 1 | 77 | `hash_checkers` |
| `heavy_taxes` | 1 | 10 | `heavy_taxes` |
| `heir_levels` | 1 | 8 | `heir_levels` |
| `heir_skill` | 1 | 62 | `heir_skill_details` |
| `heir_skills` | 1 | 32 | `heir_skills` |
| `hero_bonuses` | 1 | 3 | `hero_bonuses` |
| `hero_conditions` | 1 | 1 | `hero_conditions` |
| `hero_grades` | 1 | 4 | `hero_grades` |
| `hero_rewards` | 1 | 40 | `hero_rewards` |
| `hero_schedules` | 1 | 460 | `hero_schedules` |
| `heros` | 1 | 115 | `heros` |
| `high_abilities` | 1 | 10 | `high_abilities` |
| `high_ability` | 1 | 39 | `high_ability_resource_effects` |
| `housing_deco` | 1 | 16 | `housing_deco_limits` |
| `housing_pack` | 1 | 4 | `housing_pack_members` |
| `housing_packs` | 1 | 3 | `housing_packs` |
| `housing_rebuildings` | 1 | 193 | `housing_rebuildings` |
| `housing_sizes` | 1 | 17 | `housing_sizes` |
| `housing_view` | 1 | 5 | `housing_view_sizes` |
| `ignore_texts` | 1 | 8 | `ignore_texts` |
| `indestructible_items` | 1 | 3 | `indestructible_items` |
| `intensified_expert` | 1 | 8 | `intensified_expert_limits` |
| `item_armor` | 1 | 35445 | `item_armor_assets` |
| `item_asset` | 1 | 17 | `item_asset_transforms` |
| `item_assets` | 1 | 37443 | `item_assets` |
| `item_bags` | 1 | 6 | `item_bags` |
| `item_cap` | 1 | 2062 | `item_cap_scale_random_rates` |
| `item_dyeings` | 1 | 211 | `item_dyeings` |
| `item_groups` | 1 | 31 | `item_groups` |
| `item_guide` | 1 | 760 | `item_guide_icons` |
| `item_guides` | 1 | 294 | `item_guides` |
| `item_look` | 1 | 30 | `item_look_revert_required_items` |
| `item_open` | 1 | 619 | `item_open_papers` |
| `item_rank` | 1 | 26 | `item_rank_assignments` |
| `item_smelting` | 1 | 9 | `item_smelting_items` |
| `item_smeltings` | 1 | 3 | `item_smeltings` |
| `item_tools` | 1 | 172 | `item_tools` |
| `level_up` | 1 | 1 | `level_up_effects` |
| `local_developments` | 1 | 30 | `local_developments` |
| `merchant_price` | 1 | 1 | `merchant_price_ratios` |
| `mine_jewel` | 1 | 0 | `mine_jewel_rates` |
| `model_attach` | 1 | 84 | `model_attach_point_strings` |
| `model_mutations` | 1 | 1055 | `model_mutations` |
| `model_quest` | 1 | 113 | `model_quest_cameras` |
| `monitor_npcs` | 1 | 3 | `monitor_npcs` |
| `mould_pack` | 1 | 1 | `mould_pack_items` |
| `mould_packs` | 1 | 1 | `mould_packs` |
| `moulds` | 1 | 1 | `moulds` |
| `mount_poses` | 1 | 33 | `mount_poses` |
| `move_to` | 1 | 2 | `move_to_location_effects` |
| `nation_member` | 1 | 7 | `nation_member_limits` |
| `npc_ai` | 1 | 8 | `npc_ai_client_params` |
| `npc_doodad` | 1 | 28 | `npc_doodad_bindings` |
| `npc_interaction` | 1 | 150 | `npc_interaction_sets` |
| `npc_nick` | 1 | 62 | `npc_nick_buffs` |
| `npc_nicknames` | 1 | 127 | `npc_nicknames` |
| `npc_strafe` | 1 | 3 | `npc_strafe_params` |
| `pcbang_benefit` | 1 | 12 | `pcbang_benefit_lists` |
| `period_buffs` | 1 | 9 | `period_buffs` |
| `premium_benefit` | 1 | 16 | `premium_benefit_lists` |
| `quest_cameras` | 1 | 55 | `quest_cameras` |
| `quest_categories` | 1 | 148 | `quest_categories` |
| `quest_chat` | 1 | 19032 | `quest_chat_bubbles` |
| `quest_component` | 1 | 10572 | `quest_component_texts` |
| `quest_doodad` | 1 | 9 | `quest_doodad_groups` |
| `quest_doodads` | 1 | 52 | `quest_doodads` |
| `quest_item` | 1 | 44 | `quest_item_groups` |
| `quest_monster` | 1 | 799 | `quest_monster_groups` |
| `quest_task` | 1 | 0 | `quest_task_quests` |
| `quest_tasks` | 1 | 1 | `quest_tasks` |
| `race_track` | 1 | 14 | `race_track_shapes` |
| `ranking_rewards` | 1 | 110 | `ranking_rewards` |
| `ranking_tabs` | 1 | 4 | `ranking_tabs` |
| `replace_chats` | 1 | 17 | `replace_chats` |
| `reputation_resets` | 1 | 1 | `reputation_resets` |
| `reputation_rewards` | 1 | 9 | `reputation_rewards` |
| `resident_conditions` | 1 | 10 | `resident_conditions` |
| `siege_skills` | 1 | 2 | `siege_skills` |
| `siege_ticket` | 1 | 10 | `siege_ticket_offense_prices` |
| `skill_dynamic` | 1 | 433 | `skill_dynamic_effects` |
| `skill_synergy` | 1 | 308 | `skill_synergy_icons` |
| `skill_visual` | 1 | 24 | `skill_visual_groups` |
| `skin_colors` | 1 | 142 | `skin_colors` |
| `slash_functions` | 1 | 48 | `slash_functions` |
| `slave_collision` | 1 | 11 | `slave_collision_damages` |
| `slave_customizing` | 1 | 181 | `slave_customizing_equip_slots` |
| `slave_customizings` | 1 | 11 | `slave_customizings` |
| `slave_equipment` | 1 | 59 | `slave_equipment_equip_slot_packs` |
| `slave_initial` | 1 | 14 | `slave_initial_item_packs` |
| `slave_interaction` | 1 | 867 | `slave_interaction_skills` |
| `sound_pack` | 1 | 18293 | `sound_pack_items` |
| `sound_packs` | 1 | 672 | `sound_packs` |
| `specialty_bundles` | 1 | 72 | `specialty_bundles` |
| `specialty_event` | 1 | 13 | `specialty_event_triggers` |
| `specialty_events` | 1 | 13 | `specialty_events` |
| `sphere_quest` | 1 | 0 | `sphere_quest_mails` |
| `system_doodads` | 1 | 29 | `system_doodads` |
| `tagged_immune` | 1 | 1241 | `tagged_immune_buffs` |
| `tagged_require` | 1 | 8 | `tagged_require_buffs` |
| `tooltip_skill` | 1 | 358 | `tooltip_skill_effects` |
| `tradegood_categories` | 1 | 3 | `tradegood_categories` |
| `tradegood_materials` | 1 | 8 | `tradegood_materials` |
| `tradegood_priceindices` | 1 | 74 | `tradegood_priceindices` |
| `tradegoods` | 1 | 3 | `tradegoods` |
| `ucc_categories` | 1 | 0 | `ucc_categories` |
| `ucc_emblems` | 1 | 0 | `ucc_emblems` |
| `ucc_sub` | 1 | 0 | `ucc_sub_categories` |
| `ui_avi` | 1 | 28 | `ui_avi_subs` |
| `ui_avis` | 1 | 6 | `ui_avis` |
| `wi_details` | 1 | 60 | `wi_details` |
| `world_groups` | 1 | 6 | `world_groups` |
| `world_message` | 1 | 141 | `world_message_effects` |
| `world_spec` | 1 | 0 | `world_spec_configs` |
| `zone_climates` | 1 | 10 | `zone_climates` |
| `zone_waiting` | 1 | 7 | `zone_waiting_factions` |
| `zone_waitings` | 1 | 2 | `zone_waitings` |

## Все таблицы БД

| Таблица | Строк | Колонок | В Rust |
|---|---:|---:|---|
| `accept_quest_effects` | 25 | 2 | да |
| `account_attendance_rewards` | 3065 | 10 | нет |
| `account_attribute_effects` | 24 | 7 | да |
| `achievement_objectives` | 7433 | 4 | да |
| `achievements` | 3569 | 17 | да |
| `actability_categories` | 786 | 5 | да |
| `actability_groups` | 38 | 6 | да |
| `actability_view_group_elems` | 31 | 3 | нет |
| `actability_view_groups` | 4 | 3 | нет |
| `actor_models` | 1377 | 85 | да |
| `aggro_effects` | 332 | 11 | да |
| `ai_events` | 2152 | 7 | да |
| `ai_files` | 16 | 3 | нет |
| `allow_to_equip_slaves` | 64 | 2 | да |
| `allow_to_equip_slots` | 190 | 4 | да |
| `allowed_name_chars` | 2352 | 3 | да |
| `anim_actions` | 396 | 14 | нет |
| `anim_rules` | 16 | 6 | нет |
| `anims` | 953 | 10 | да |
| `aoe_diminishings` | 10 | 2 | да |
| `aoe_shapes` | 10405 | 8 | да |
| `appellations` | 718 | 4 | да |
| `armor_assets` | 3360 | 3 | нет |
| `armor_grade_buffs` | 27 | 4 | да |
| `attach_anims` | 209 | 4 | нет |
| `attachment_anims` | 2 | 5 | нет |
| `attachments` | 1 | 2 | да |
| `bag_expands` | 20 | 7 | да |
| `battle_coins` | 0 | 11 | нет |
| `battle_field_banned_tags` | 51 | 3 | нет |
| `battle_field_honor_buffs` | 54 | 6 | да |
| `battle_field_permitted_tags` | 0 | 3 | нет |
| `battle_field_pick_buffs` | 24 | 3 | нет |
| `battle_field_rewards` | 10 | 6 | нет |
| `battle_field_ship_equipments` | 16 | 3 | нет |
| `battle_field_ships` | 5 | 7 | нет |
| `battle_fields` | 8 | 31 | да |
| `blocked_child_doodads` | 3 | 3 | да |
| `blocked_texts` | 312 | 6 | да |
| `body_diffuse_maps` | 2 | 4 | нет |
| `body_normal_maps` | 26 | 9 | нет |
| `book_elems` | 2055 | 3 | нет |
| `book_page_contents` | 4187 | 4 | нет |
| `book_pages` | 2393 | 2 | нет |
| `books` | 163 | 2 | да |
| `bubble_chats` | 209 | 15 | нет |
| `bubble_effects` | 3127 | 3 | да |
| `bubbles` | 134 | 1 | да |
| `buff_effects` | 19526 | 5 | да |
| `buff_modifiers` | 634 | 8 | да |
| `buff_mount_skills` | 527 | 2 | да |
| `buff_passive_buffs` | 12 | 3 | нет |
| `buff_skills` | 2655 | 2 | да |
| `buff_swap_skills` | 37 | 5 | нет |
| `buff_tick_effects` | 1969 | 7 | да |
| `buff_triggers` | 7443 | 22 | да |
| `buff_unit_modifiers` | 118 | 5 | нет |
| `buff_visual_changes` | 17 | 7 | нет |
| `buffs` | 22326 | 207 | да |
| `change_equipment_buffs` | 28 | 3 | нет |
| `char_records` | 5521 | 4 | да |
| `character_buffs` | 0 | 2 | да |
| `character_default_skills` | 24 | 2 | нет |
| `character_equip_packs` | 10 | 4 | да |
| `character_idle_buffs` | 0 | 2 | нет |
| `character_p_stat_limits` | 5 | 3 | да |
| `character_preview_cloths` | 72 | 5 | нет |
| `character_supplies` | 5 | 5 | да |
| `characters` | 15 | 22 | да |
| `chat_commands` | 17 | 8 | да |
| `chat_spam_rule_details` | 0 | 7 | нет |
| `chat_spam_rules` | 0 | 1 | нет |
| `cinema_captions` | 204 | 3 | нет |
| `cinema_subtitles` | 3 | 3 | нет |
| `cinemas` | 274 | 3 | да |
| `cleanup_ucc_effects` | 1 | 1 | да |
| `climates` | 6 | 2 | да |
| `combat_sounds` | 392 | 5 | нет |
| `common_farms` | 26 | 5 | да |
| `conflict_zone_npc_kills` | 286 | 3 | нет |
| `conflict_zone_quest_completions` | 28 | 3 | нет |
| `conflict_zones` | 27 | 50 | да |
| `constants` | 28 | 2 | да |
| `content_configs` | 192 | 2 | да |
| `conversion_effects` | 29 | 6 | да |
| `craft_effects` | 669 | 2 | да |
| `craft_materials` | 42555 | 7 | да |
| `craft_pack_crafts` | 14337 | 3 | да |
| `craft_packs` | 390 | 1 | нет |
| `craft_products` | 12345 | 8 | да |
| `crafts` | 11438 | 16 | да |
| `currency_configs` | 13 | 2 | да |
| `custom_dual_materials` | 63 | 2 | нет |
| `custom_face_presets` | 449 | 7 | нет |
| `custom_font_colors` | 10 | 3 | нет |
| `custom_hair_textures` | 5 | 5 | нет |
| `customizing_item_asset_colors` | 12677 | 14 | нет |
| `customizing_item_assets` | 361 | 7 | нет |
| `damage_effects` | 7133 | 53 | да |
| `deco_actability_groups` | 8 | 3 | нет |
| `default_inventory_tab_groups` | 10 | 3 | нет |
| `default_inventory_tabs` | 4 | 4 | нет |
| `default_skills` | 164 | 6 | да |
| `demo_bag_items` | 0 | 4 | нет |
| `demo_bags` | 0 | 1 | нет |
| `demo_chars` | 0 | 8 | нет |
| `demo_equip_items` | 0 | 3 | нет |
| `demo_equips` | 0 | 1 | нет |
| `demo_locs` | 0 | 5 | нет |
| `demos` | 0 | 2 | нет |
| `dispel_effects` | 2536 | 5 | да |
| `district_return_points` | 2911 | 4 | да |
| `districts` | 395 | 2 | да |
| `doodad_almighties` | 11680 | 41 | да |
| `doodad_bundle_doodads` | 9 | 3 | нет |
| `doodad_bundles` | 9 | 1 | нет |
| `doodad_func_activate_housing_areas` | 0 | 3 | нет |
| `doodad_func_activate_spheres` | 6 | 1 | нет |
| `doodad_func_animates` | 6044 | 3 | да |
| `doodad_func_area_triggers` | 74 | 3 | да |
| `doodad_func_attachments` | 508 | 5 | да |
| `doodad_func_auction_uis` | 2 | 1 | нет |
| `doodad_func_bank_uis` | 10 | 1 | да |
| `doodad_func_bindings` | 207 | 3 | да |
| `doodad_func_bubbles` | 144 | 2 | да |
| `doodad_func_buffs` | 53 | 6 | да |
| `doodad_func_build_condition_infos` | 142 | 6 | нет |
| `doodad_func_build_condition_ui_opens` | 142 | 1 | нет |
| `doodad_func_butchers` | 12 | 2 | да |
| `doodad_func_buy_fish_items` | 148 | 3 | да |
| `doodad_func_buy_fish_model_items` | 146 | 4 | нет |
| `doodad_func_buy_fish_models` | 7 | 1 | да |
| `doodad_func_buy_fishes` | 8 | 2 | да |
| `doodad_func_catches` | 2 | 1 | да |
| `doodad_func_cereal_harvests` | 3 | 1 | да |
| `doodad_func_change_other_doodad_phases` | 188 | 4 | нет |
| `doodad_func_cleanup_logic_links` | 16 | 1 | да |
| `doodad_func_climate_reacts` | 143 | 2 | да |
| `doodad_func_climbs` | 213 | 3 | да |
| `doodad_func_clout_effects` | 637 | 2 | да |
| `doodad_func_clouts` | 2734 | 16 | да |
| `doodad_func_coffer_perms` | 42 | 1 | да |
| `doodad_func_coffers` | 42 | 2 | да |
| `doodad_func_conditional_uses` | 12 | 7 | да |
| `doodad_func_consume_changer_models` | 46 | 2 | да |
| `doodad_func_consume_changers` | 47 | 4 | да |
| `doodad_func_consume_items` | 3 | 3 | да |
| `doodad_func_convert_fish_items` | 109 | 4 | да |
| `doodad_func_convert_fishes` | 7 | 1 | да |
| `doodad_func_craft_acts` | 27 | 5 | да |
| `doodad_func_craft_cancels` | 30 | 1 | да |
| `doodad_func_craft_directs` | 301 | 2 | да |
| `doodad_func_craft_get_items` | 27 | 1 | да |
| `doodad_func_craft_grade_ratios` | 0 | 3 | нет |
| `doodad_func_craft_infos` | 23 | 1 | да |
| `doodad_func_craft_packs` | 831 | 2 | да |
| `doodad_func_craft_start_crafts` | 1379 | 3 | да |
| `doodad_func_craft_starts` | 25 | 2 | да |
| `doodad_func_crop_harvests` | 44 | 1 | да |
| `doodad_func_crystal_collects` | 21 | 1 | да |
| `doodad_func_cutdownings` | 159 | 1 | да |
| `doodad_func_cutdowns` | 49 | 1 | да |
| `doodad_func_dairy_collects` | 4 | 1 | да |
| `doodad_func_declare_sieges` | 1 | 1 | да |
| `doodad_func_devotes` | 466 | 5 | нет |
| `doodad_func_dig_terrains` | 3 | 3 | да |
| `doodad_func_digs` | 4 | 1 | да |
| `doodad_func_dominion_tax_in_kinds` | 27 | 5 | нет |
| `doodad_func_dyeingredient_collects` | 1 | 1 | да |
| `doodad_func_enter_instances` | 47 | 3 | да |
| `doodad_func_enter_sys_instances` | 12 | 4 | да |
| `doodad_func_evidence_item_loots` | 19 | 4 | да |
| `doodad_func_exchange_items` | 1 | 4 | нет |
| `doodad_func_exchanges` | 0 | 1 | да |
| `doodad_func_exit_induns` | 47 | 2 | да |
| `doodad_func_fake_uses` | 2702 | 4 | да |
| `doodad_func_feeds` | 5 | 3 | да |
| `doodad_func_fiber_collects` | 2 | 1 | да |
| `doodad_func_finals` | 4177 | 8 | да |
| `doodad_func_fish_schools` | 31 | 2 | да |
| `doodad_func_fruit_picks` | 12 | 1 | да |
| `doodad_func_fx_group_callbacks` | 5 | 5 | нет |
| `doodad_func_gass_extracts` | 33 | 1 | да |
| `doodad_func_goods_values` | 4 | 7 | нет |
| `doodad_func_groups` | 35036 | 17 | да |
| `doodad_func_growths` | 2507 | 5 | да |
| `doodad_func_harvests` | 11 | 1 | да |
| `doodad_func_hero_elections` | 2 | 1 | нет |
| `doodad_func_house_farms` | 708 | 2 | да |
| `doodad_func_housing_areas` | 2 | 3 | да |
| `doodad_func_hungers` | 1 | 5 | да |
| `doodad_func_insert_counters` | 66 | 4 | да |
| `doodad_func_issuance_of_mobilization_order_ui_opens` | 4 | 1 | нет |
| `doodad_func_item_changer_ui_opens` | 21 | 1 | нет |
| `doodad_func_item_changers` | 151 | 5 | нет |
| `doodad_func_logic_displays` | 0 | 1 | нет |
| `doodad_func_logic_family_providers` | 723 | 2 | да |
| `doodad_func_logic_family_subscribers` | 178 | 2 | да |
| `doodad_func_logics` | 77 | 3 | да |
| `doodad_func_loot_items` | 2504 | 8 | да |
| `doodad_func_loot_packs` | 1499 | 2 | да |
| `doodad_func_machine_parts_collects` | 3 | 1 | да |
| `doodad_func_medicalingredient_mines` | 6 | 1 | да |
| `doodad_func_mould_items` | 2 | 3 | нет |
| `doodad_func_moulds` | 1 | 1 | нет |
| `doodad_func_mows` | 2 | 1 | да |
| `doodad_func_navi_donations` | 0 | 1 | нет |
| `doodad_func_navi_mark_pos_to_maps` | 6 | 4 | да |
| `doodad_func_navi_namings` | 4 | 1 | да |
| `doodad_func_navi_open_bounties` | 1 | 1 | да |
| `doodad_func_navi_open_mailboxes` | 18 | 2 | да |
| `doodad_func_navi_open_portals` | 2 | 1 | да |
| `doodad_func_navi_remove_timers` | 3 | 2 | да |
| `doodad_func_navi_removes` | 2 | 2 | да |
| `doodad_func_navi_teleports` | 3 | 1 | да |
| `doodad_func_npc_interaction_relays` | 3 | 3 | нет |
| `doodad_func_nuons_arrow_ui_opens` | 2 | 1 | нет |
| `doodad_func_one_shot_places` | 1 | 2 | нет |
| `doodad_func_one_shot_takes` | 0 | 1 | нет |
| `doodad_func_open_farm_infos` | 4 | 2 | да |
| `doodad_func_open_papers` | 197 | 3 | да |
| `doodad_func_ore_mines` | 55 | 1 | да |
| `doodad_func_ownership_times` | 1 | 2 | нет |
| `doodad_func_parent_infos` | 61 | 1 | да |
| `doodad_func_parrots` | 16 | 1 | да |
| `doodad_func_plant_collects` | 2 | 1 | да |
| `doodad_func_play_flow_graphs` | 410 | 3 | да |
| `doodad_func_private_coffer_item_categories` | 32 | 3 | нет |
| `doodad_func_private_coffers` | 11 | 2 | нет |
| `doodad_func_pulse_triggers` | 477 | 3 | да |
| `doodad_func_pulses` | 618 | 2 | да |
| `doodad_func_purchase_siege_tickets` | 0 | 22 | нет |
| `doodad_func_purchases` | 884 | 6 | да |
| `doodad_func_puzzle_ins` | 10 | 4 | да |
| `doodad_func_puzzle_outs` | 156 | 10 | да |
| `doodad_func_puzzle_rolls` | 5 | 3 | да |
| `doodad_func_quests` | 689 | 3 | да |
| `doodad_func_ratio_changes` | 2383 | 3 | да |
| `doodad_func_ratio_respawns` | 443 | 3 | да |
| `doodad_func_react_devotes` | 17 | 5 | нет |
| `doodad_func_recover_items` | 2593 | 1 | да |
| `doodad_func_remove_instances` | 38 | 2 | да |
| `doodad_func_remove_items` | 109 | 3 | да |
| `doodad_func_renew_items` | 1 | 2 | да |
| `doodad_func_req_battle_fields` | 0 | 3 | нет |
| `doodad_func_require_items` | 73 | 3 | да |
| `doodad_func_require_quests` | 1172 | 3 | да |
| `doodad_func_resident_balances` | 30 | 3 | нет |
| `doodad_func_resident_townhall_ui_opens` | 6 | 1 | нет |
| `doodad_func_rock_mines` | 12 | 1 | да |
| `doodad_func_seed_collects` | 1 | 1 | да |
| `doodad_func_shears` | 5 | 3 | да |
| `doodad_func_siege_auctions` | 1 | 1 | нет |
| `doodad_func_siege_periods` | 10 | 4 | да |
| `doodad_func_signs` | 519 | 3 | да |
| `doodad_func_skill_hits` | 4497 | 2 | да |
| `doodad_func_skin_offs` | 1 | 1 | да |
| `doodad_func_soil_collects` | 5 | 1 | да |
| `doodad_func_spawn_gimmicks` | 20 | 14 | да |
| `doodad_func_spawn_mgmts` | 6 | 4 | да |
| `doodad_func_spawns` | 12 | 15 | нет |
| `doodad_func_spice_collects` | 5 | 1 | да |
| `doodad_func_stamp_makers` | 4 | 7 | да |
| `doodad_func_store_uis` | 79 | 2 | да |
| `doodad_func_timers` | 13826 | 7 | да |
| `doodad_func_tods` | 584 | 3 | да |
| `doodad_func_tree_byproducts_collects` | 2 | 1 | да |
| `doodad_func_ucc_imprints` | 1 | 1 | да |
| `doodad_func_uses` | 8036 | 2 | да |
| `doodad_func_water_volumes` | 28 | 3 | да |
| `doodad_func_zone_reacts` | 480 | 3 | да |
| `doodad_funcs` | 28112 | 11 | да |
| `doodad_groups` | 104 | 4 | да |
| `doodad_harvests` | 0 | 2 | нет |
| `doodad_item_change_effects` | 127 | 2 | нет |
| `doodad_modifiers` | 4 | 7 | нет |
| `doodad_phase_funcs` | 39650 | 4 | да |
| `doodad_place_skins` | 3170 | 3 | да |
| `dyeable_items` | 589 | 2 | да |
| `dyeing_colors` | 186 | 2 | нет |
| `dynamic_funcs` | 9 | 3 | нет |
| `dynamic_unit_modifiers` | 346 | 6 | да |
| `effects` | 48999 | 3 | да |
| `emblem_patterns` | 57 | 5 | да |
| `enhanced_item_material_armor_defaults` | 1 | 6 | нет |
| `enhanced_item_material_weapon_defaults` | 91 | 5 | нет |
| `enhanced_item_materials` | 19 | 2 | нет |
| `equip_item_attr_modifiers` | 116 | 7 | да |
| `equip_item_set_bonuses` | 948 | 5 | да |
| `equip_item_sets` | 551 | 3 | да |
| `equip_pack_cloths` | 2086 | 29 | да |
| `equip_pack_weapons` | 577 | 9 | да |
| `equip_slot_enchanting_costs` | 21 | 2 | да |
| `equip_slot_group_maps` | 85 | 3 | да |
| `equip_slot_groups` | 38 | 2 | да |
| `expand_expert_limits` | 14 | 4 | да |
| `expedition_level_buffs` | 8 | 3 | нет |
| `expedition_level_reqs` | 7 | 4 | нет |
| `expedition_levels` | 100000 | 7 | нет |
| `expert_limits` | 31 | 15 | да |
| `express_texts` | 167 | 8 | да |
| `face_decal_assets` | 1594 | 14 | нет |
| `face_diffuse_maps` | 0 | 5 | нет |
| `face_eyelash_maps` | 0 | 5 | нет |
| `face_normal_maps` | 138 | 9 | нет |
| `faction_chat_regions` | 4 | 2 | нет |
| `family_levels` | 5 | 5 | нет |
| `family_member_limits` | 8 | 4 | нет |
| `family_roles` | 7 | 4 | нет |
| `farm_group_doodads` | 80 | 4 | да |
| `farm_groups` | 2 | 4 | да |
| `festival_zones` | 17 | 17 | нет |
| `fish_details` | 61 | 6 | да |
| `flying_state_change_effects` | 12 | 2 | да |
| `formulas` | 51 | 2 | да |
| `freshness_group_items` | 8 | 5 | нет |
| `freshness_groups` | 2 | 1 | нет |
| `fx_cam_fovs` | 7 | 5 | нет |
| `fx_cgas` | 0 | 1 | нет |
| `fx_cgfs` | 0 | 1 | нет |
| `fx_chrs` | 23 | 3 | нет |
| `fx_decals` | 0 | 2 | нет |
| `fx_group_fx_items` | 6074 | 2 | нет |
| `fx_groups` | 3282 | 1 | да |
| `fx_items` | 5501 | 13 | нет |
| `fx_materials` | 4 | 3 | нет |
| `fx_motion_blurs` | 1 | 1 | нет |
| `fx_particles` | 3688 | 5 | нет |
| `fx_ropes` | 4 | 13 | нет |
| `fx_shake_cameras` | 20 | 11 | нет |
| `fx_sounds` | 1517 | 2 | нет |
| `fx_voices` | 143 | 2 | нет |
| `gacha_loot_pack_items` | 12 | 3 | нет |
| `gacha_loot_packs` | 4 | 3 | нет |
| `gain_loot_pack_item_effects` | 4671 | 6 | да |
| `game_rule_events` | 34 | 6 | да |
| `game_rule_sets` | 10 | 65 | да |
| `game_schedule_doodads` | 1398 | 3 | да |
| `game_schedule_quests` | 400 | 3 | да |
| `game_schedule_spawners` | 823 | 3 | да |
| `game_schedules` | 608 | 17 | да |
| `game_score_rules` | 26 | 7 | да |
| `game_stances` | 12402 | 23 | да |
| `gem_visual_effects` | 26 | 2 | нет |
| `gimmicks` | 167 | 25 | да |
| `glider_transform_offsets` | 109 | 10 | нет |
| `grammar_tag_none_types` | 6 | 3 | нет |
| `grammar_tags` | 29 | 9 | нет |
| `guard_tower_settings` | 12 | 10 | да |
| `guard_tower_step_conds` | 60 | 5 | нет |
| `guard_tower_steps` | 60 | 6 | да |
| `hand_ik_offsets` | 21 | 6 | нет |
| `hash_checkers` | 77 | 4 | нет |
| `heal_effects` | 658 | 20 | да |
| `heavy_taxes` | 10 | 3 | нет |
| `heir_levels` | 8 | 6 | нет |
| `heir_skill_details` | 62 | 5 | нет |
| `heir_skills` | 32 | 3 | нет |
| `hero_bonuses` | 3 | 6 | нет |
| `hero_conditions` | 1 | 13 | нет |
| `hero_grades` | 4 | 2 | нет |
| `hero_rewards` | 40 | 7 | нет |
| `hero_schedules` | 460 | 5 | нет |
| `heros` | 115 | 2 | нет |
| `high_abilities` | 10 | 8 | нет |
| `high_ability_resource_effects` | 39 | 3 | нет |
| `holdables` | 35 | 34 | да |
| `housing_areas` | 816 | 14 | да |
| `housing_binding_doodads` | 4303 | 5 | да |
| `housing_build_steps` | 1088 | 6 | да |
| `housing_deco_limit_elems` | 61 | 4 | да |
| `housing_deco_limits` | 16 | 1 | нет |
| `housing_decorations` | 1734 | 11 | да |
| `housing_group_categories` | 81 | 4 | да |
| `housing_groups` | 22 | 8 | да |
| `housing_pack_members` | 4 | 3 | нет |
| `housing_packs` | 3 | 1 | нет |
| `housing_rebuilding_materials` | 1418 | 4 | нет |
| `housing_rebuilding_pack_rebuildings` | 2960 | 4 | нет |
| `housing_rebuilding_packs` | 151 | 1 | нет |
| `housing_rebuildings` | 193 | 7 | нет |
| `housing_sizes` | 17 | 3 | нет |
| `housing_ucc_packs` | 0 | 2 | нет |
| `housing_ucc_slots` | 0 | 4 | нет |
| `housing_view_sizes` | 5 | 2 | нет |
| `housings` | 698 | 36 | да |
| `icons` | 14659 | 2 | да |
| `ignore_texts` | 8 | 3 | нет |
| `imprint_ucc_effects` | 2 | 2 | да |
| `impulse_effects` | 229 | 13 | да |
| `indestructible_items` | 3 | 1 | нет |
| `indun_zones` | 28 | 15 | да |
| `instrument_sounds` | 246 | 5 | да |
| `intensified_expert_limits` | 8 | 3 | нет |
| `interaction_effects` | 5284 | 3 | да |
| `item_accept_quests` | 580 | 2 | да |
| `item_accessories` | 658 | 16 | да |
| `item_armor_assets` | 35445 | 3 | нет |
| `item_armors` | 11154 | 26 | да |
| `item_asset_transforms` | 17 | 4 | нет |
| `item_assets` | 37443 | 21 | нет |
| `item_backpacks` | 1001 | 16 | да |
| `item_bags` | 6 | 2 | нет |
| `item_body_parts` | 673 | 25 | да |
| `item_cap_scale_forbids` | 2889 | 1 | да |
| `item_cap_scale_random_rates` | 2062 | 4 | нет |
| `item_cap_scales` | 232 | 4 | да |
| `item_categories` | 171 | 12 | да |
| `item_configs` | 1 | 10 | да |
| `item_conv_ppack_members` | 7810 | 3 | нет |
| `item_conv_ppacks` | 7944 | 2 | да |
| `item_conv_products` | 7494 | 7 | да |
| `item_conv_reagent_filters` | 100 | 7 | да |
| `item_conv_reagents` | 36090 | 5 | да |
| `item_conv_rpack_members` | 7777 | 3 | нет |
| `item_conv_rpacks` | 7807 | 1 | нет |
| `item_conv_sets` | 108 | 3 | да |
| `item_convs` | 7800 | 2 | да |
| `item_dyeings` | 211 | 2 | нет |
| `item_enchant_ratio_groups` | 5 | 3 | нет |
| `item_enchant_ratio_items` | 2414 | 2 | нет |
| `item_enchant_ratios` | 65 | 10 | нет |
| `item_enchanting_gems` | 456 | 9 | да |
| `item_grade_buffs` | 9516 | 4 | да |
| `item_grade_distributions` | 41 | 14 | да |
| `item_grade_enchanting_supports` | 89 | 14 | да |
| `item_grade_skills` | 0 | 4 | да |
| `item_grades` | 13 | 16 | да |
| `item_groups` | 31 | 4 | нет |
| `item_guide_icons` | 760 | 6 | нет |
| `item_guides` | 294 | 10 | нет |
| `item_housing_decorations` | 1765 | 3 | да |
| `item_housings` | 439 | 2 | да |
| `item_look_convert_holdables` | 28 | 3 | да |
| `item_look_convert_required_items` | 29 | 4 | да |
| `item_look_convert_wearables` | 11 | 4 | да |
| `item_look_converts` | 30 | 3 | да |
| `item_look_revert_required_items` | 30 | 4 | нет |
| `item_open_papers` | 619 | 3 | нет |
| `item_proc_bindings` | 330 | 3 | да |
| `item_procs` | 250 | 12 | да |
| `item_rank_assignments` | 26 | 3 | нет |
| `item_recipes` | 2821 | 2 | да |
| `item_rnd_attr_categories` | 508 | 7 | нет |
| `item_rnd_attr_category_materials` | 2247 | 3 | нет |
| `item_rnd_attr_category_properties` | 6599 | 7 | нет |
| `item_rnd_attr_unit_modifier_group_sets` | 103 | 5 | нет |
| `item_rnd_attr_unit_modifier_groups` | 1334 | 5 | нет |
| `item_rnd_attr_unit_modifiers` | 17342 | 5 | нет |
| `item_secure_exceptions` | 1 | 1 | да |
| `item_set_items` | 100 | 4 | да |
| `item_sets` | 29 | 2 | да |
| `item_shipyards` | 14 | 2 | да |
| `item_slave_equipment_grade_spawns` | 519 | 6 | нет |
| `item_slave_equipment_slave_equipslot_packs` | 300 | 5 | нет |
| `item_slave_equipments` | 190 | 8 | да |
| `item_smelting_items` | 9 | 5 | нет |
| `item_smeltings` | 3 | 8 | нет |
| `item_socket_chances` | 7 | 3 | да |
| `item_socket_level_limits` | 321 | 2 | да |
| `item_socket_num_limits` | 403 | 3 | да |
| `item_sockets` | 333 | 8 | да |
| `item_spawn_doodads` | 500 | 2 | да |
| `item_summon_mates` | 779 | 2 | да |
| `item_summon_slaves` | 213 | 2 | да |
| `item_tools` | 172 | 2 | нет |
| `item_weapons` | 6655 | 24 | да |
| `items` | 34807 | 59 | да |
| `kill_npc_without_corpse_effects` | 1251 | 5 | да |
| `level_up_effects` | 1 | 2 | нет |
| `levels` | 101 | 7 | да |
| `linear_funcs` | 343 | 3 | да |
| `local_developments` | 30 | 13 | нет |
| `localized_texts` | 539809 | 4 | да |
| `mana_burn_effects` | 42 | 7 | да |
| `manual_funcs` | 3 | 2 | да |
| `mate_equip_pack_groups` | 17680 | 3 | да |
| `mate_equip_pack_items` | 17867 | 3 | да |
| `mate_equip_packs` | 17257 | 2 | да |
| `mate_equip_slot_packs` | 7 | 7 | да |
| `merchant_packs` | 3678 | 4 | да |
| `merchant_price_ratios` | 1 | 3 | нет |
| `merchants` | 91576 | 4 | да |
| `mine_jewel_rates` | 0 | 4 | нет |
| `model_attach_point_strings` | 84 | 3 | нет |
| `model_bindings` | 4563 | 9 | да |
| `model_mutations` | 1055 | 5 | нет |
| `model_quest_cameras` | 113 | 3 | нет |
| `models` | 2539 | 24 | да |
| `monitor_npcs` | 3 | 1 | нет |
| `mould_pack_items` | 1 | 3 | нет |
| `mould_packs` | 1 | 1 | нет |
| `moulds` | 1 | 3 | нет |
| `mount_attached_skills` | 1386 | 4 | да |
| `mount_poses` | 33 | 2 | нет |
| `mount_skills` | 1680 | 3 | да |
| `move_to_location_effects` | 2 | 2 | нет |
| `move_to_rez_point_effects` | 3 | 1 | да |
| `music_note_limits` | 12 | 2 | да |
| `nation_member_limits` | 7 | 3 | нет |
| `nation_relations` | 1 | 30 | да |
| `npc_ai_client_params` | 8 | 2 | нет |
| `npc_chat_bubbles` | 2974 | 4 | да |
| `npc_doodad_bindings` | 28 | 5 | нет |
| `npc_initial_buffs` | 3872 | 2 | да |
| `npc_interaction_sets` | 150 | 1 | нет |
| `npc_interactions` | 155 | 3 | да |
| `npc_mount_skills` | 5732 | 2 | да |
| `npc_move_to_zone_effect_items` | 0 | 5 | нет |
| `npc_move_to_zone_effects` | 0 | 1 | нет |
| `npc_nick_buffs` | 62 | 2 | нет |
| `npc_nicknames` | 127 | 2 | нет |
| `npc_posture_sets` | 284 | 2 | да |
| `npc_postures` | 301 | 5 | да |
| `npc_strafe_params` | 3 | 4 | нет |
| `npcs` | 16569 | 89 | да |
| `open_portal_effects` | 15 | 2 | да |
| `open_portal_inland_reagents` | 24 | 5 | да |
| `open_portal_outland_reagents` | 24 | 5 | да |
| `passive_buffs` | 244 | 8 | да |
| `pcbang_benefit_lists` | 12 | 6 | нет |
| `pcbang_buffs` | 1 | 5 | да |
| `period_buffs` | 9 | 9 | нет |
| `physical_explosion_effects` | 92 | 4 | да |
| `play_log_effects` | 22 | 2 | да |
| `plot_aoe_conditions` | 854 | 4 | да |
| `plot_conditions` | 8430 | 7 | да |
| `plot_effects` | 27517 | 7 | да |
| `plot_event_conditions` | 7554 | 7 | да |
| `plot_events` | 22198 | 23 | да |
| `plot_next_events` | 23325 | 19 | да |
| `plots` | 3091 | 3 | да |
| `pre_completed_achievements` | 1178 | 3 | да |
| `prefab_elements` | 4127 | 4 | да |
| `prefab_models` | 947 | 1 | да |
| `premium_benefit_lists` | 16 | 12 | нет |
| `premium_benefits` | 2 | 6 | да |
| `premium_configs` | 1 | 6 | да |
| `premium_grades` | 2 | 3 | да |
| `premium_points` | 0 | 7 | да |
| `priest_buffs` | 1 | 4 | да |
| `projectiles` | 909 | 7 | да |
| `put_down_backpack_effects` | 528 | 2 | да |
| `quest_act_check_complete_components` | 515 | 2 | да |
| `quest_act_check_distances` | 10 | 4 | да |
| `quest_act_check_guards` | 34 | 2 | да |
| `quest_act_check_spheres` | 13 | 2 | да |
| `quest_act_check_timers` | 73 | 11 | да |
| `quest_act_con_accept_buffs` | 7 | 2 | да |
| `quest_act_con_accept_components` | 450 | 2 | да |
| `quest_act_con_accept_doodads` | 435 | 4 | да |
| `quest_act_con_accept_item_equips` | 2 | 2 | да |
| `quest_act_con_accept_item_gains` | 86 | 3 | да |
| `quest_act_con_accept_items` | 681 | 5 | да |
| `quest_act_con_accept_level_ups` | 28 | 2 | да |
| `quest_act_con_accept_npc_emotions` | 1 | 3 | да |
| `quest_act_con_accept_npc_groups` | 22 | 2 | нет |
| `quest_act_con_accept_npc_kills` | 1112 | 2 | да |
| `quest_act_con_accept_npcs` | 4424 | 4 | да |
| `quest_act_con_accept_skills` | 2 | 2 | да |
| `quest_act_con_accept_spheres` | 707 | 2 | да |
| `quest_act_con_accept_uis` | 408 | 1 | нет |
| `quest_act_con_auto_completes` | 2541 | 1 | да |
| `quest_act_con_fails` | 27 | 2 | да |
| `quest_act_con_report_doodads` | 46 | 4 | да |
| `quest_act_con_report_journals` | 524 | 1 | да |
| `quest_act_con_report_npc_groups` | 85 | 4 | нет |
| `quest_act_con_report_npcs` | 6017 | 4 | да |
| `quest_act_etc_item_obtains` | 105 | 5 | да |
| `quest_act_obj_ability_levels` | 16 | 5 | да |
| `quest_act_obj_aggros` | 99 | 13 | да |
| `quest_act_obj_aliases` | 4451 | 2 | нет |
| `quest_act_obj_cinemas` | 22 | 4 | да |
| `quest_act_obj_complete_quest_groups` | 17 | 5 | нет |
| `quest_act_obj_complete_quests` | 250 | 5 | да |
| `quest_act_obj_conditions` | 12 | 5 | да |
| `quest_act_obj_conquest_wars` | 1 | 5 | нет |
| `quest_act_obj_crafts` | 560 | 7 | да |
| `quest_act_obj_distances` | 6 | 7 | да |
| `quest_act_obj_doodad_phase_checks` | 5 | 6 | да |
| `quest_act_obj_effect_fires` | 49 | 5 | да |
| `quest_act_obj_express_fires` | 86 | 6 | да |
| `quest_act_obj_gain_honor_points` | 3 | 2 | нет |
| `quest_act_obj_gain_living_points` | 3 | 2 | нет |
| `quest_act_obj_interactions` | 781 | 11 | да |
| `quest_act_obj_invite_team_factions` | 4 | 6 | нет |
| `quest_act_obj_item_gathers` | 3251 | 10 | да |
| `quest_act_obj_item_group_gathers` | 37 | 10 | да |
| `quest_act_obj_item_group_uses` | 7 | 8 | да |
| `quest_act_obj_item_uses` | 587 | 9 | да |
| `quest_act_obj_labor_powers` | 101 | 5 | нет |
| `quest_act_obj_levels` | 74 | 4 | да |
| `quest_act_obj_mate_levels` | 20 | 6 | да |
| `quest_act_obj_monster_group_hunts` | 786 | 8 | да |
| `quest_act_obj_monster_hunts` | 1072 | 8 | да |
| `quest_act_obj_send_mails` | 0 | 9 | да |
| `quest_act_obj_spheres` | 513 | 9 | да |
| `quest_act_obj_talk_npc_groups` | 12 | 4 | да |
| `quest_act_obj_talks` | 732 | 8 | да |
| `quest_act_obj_zone_kills` | 321 | 16 | да |
| `quest_act_obj_zone_monster_hunts` | 2 | 5 | да |
| `quest_act_obj_zone_npc_talks` | 1 | 4 | да |
| `quest_act_obj_zone_quest_completes` | 1 | 5 | да |
| `quest_act_supply_aa_points` | 0 | 2 | да |
| `quest_act_supply_actabilities` | 569 | 3 | нет |
| `quest_act_supply_appellations` | 374 | 2 | да |
| `quest_act_supply_contribution_points` | 61 | 2 | нет |
| `quest_act_supply_coppers` | 3256 | 2 | да |
| `quest_act_supply_crime_points` | 11 | 2 | да |
| `quest_act_supply_expedition_exps` | 60 | 2 | нет |
| `quest_act_supply_exps` | 3084 | 2 | да |
| `quest_act_supply_family_exps` | 9 | 2 | нет |
| `quest_act_supply_honor_points` | 169 | 2 | да |
| `quest_act_supply_interactions` | 1 | 2 | да |
| `quest_act_supply_items` | 5481 | 9 | да |
| `quest_act_supply_jury_points` | 4 | 2 | да |
| `quest_act_supply_leadership_points` | 66 | 2 | нет |
| `quest_act_supply_living_points` | 150 | 2 | да |
| `quest_act_supply_lps` | 21 | 2 | да |
| `quest_act_supply_ranked_items` | 4 | 5 | нет |
| `quest_act_supply_remove_items` | 65 | 3 | да |
| `quest_act_supply_selective_items` | 1399 | 4 | да |
| `quest_act_supply_skills` | 1 | 2 | да |
| `quest_acts` | 42611 | 4 | да |
| `quest_cameras` | 55 | 16 | нет |
| `quest_categories` | 148 | 3 | нет |
| `quest_chat_bubbles` | 19032 | 14 | нет |
| `quest_component_texts` | 10572 | 4 | нет |
| `quest_components` | 25462 | 19 | да |
| `quest_context_group_members` | 97 | 3 | нет |
| `quest_context_groups` | 20 | 2 | нет |
| `quest_context_texts` | 821 | 4 | нет |
| `quest_contexts` | 6919 | 23 | да |
| `quest_doodad_groups` | 9 | 2 | нет |
| `quest_doodads` | 52 | 3 | нет |
| `quest_item_group_items` | 695 | 3 | да |
| `quest_item_groups` | 44 | 2 | нет |
| `quest_mail_attachment_items` | 0 | 5 | нет |
| `quest_mail_attachments` | 2 | 1 | да |
| `quest_mail_sends` | 0 | 10 | нет |
| `quest_mails` | 2 | 8 | да |
| `quest_monster_groups` | 799 | 2 | нет |
| `quest_monster_npcs` | 3931 | 3 | да |
| `quest_names` | 956 | 4 | да |
| `quest_supplies` | 55 | 4 | да |
| `quest_task_quests` | 0 | 3 | нет |
| `quest_tasks` | 1 | 2 | нет |
| `race_track_shapes` | 14 | 4 | нет |
| `race_tracks` | 2 | 17 | да |
| `rank_reward_links` | 40 | 4 | да |
| `rank_rewards` | 45 | 7 | да |
| `rank_scope_links` | 50 | 3 | да |
| `rank_scopes` | 65 | 4 | да |
| `ranking_rewards` | 110 | 9 | нет |
| `ranking_tabs` | 4 | 4 | нет |
| `rankings` | 11 | 9 | да |
| `ranks` | 4 | 29 | да |
| `recover_exp_effects` | 2 | 5 | да |
| `repair_slave_effects` | 10 | 3 | да |
| `replace_chat_keys` | 37 | 3 | нет |
| `replace_chat_texts` | 67 | 3 | нет |
| `replace_chats` | 17 | 1 | нет |
| `report_crime_effects` | 5 | 3 | да |
| `reputation_resets` | 1 | 2 | нет |
| `reputation_rewards` | 9 | 3 | нет |
| `reset_aoe_diminishing_effects` | 24 | 1 | да |
| `resident_conditions` | 10 | 2 | нет |
| `restore_mana_effects` | 230 | 9 | да |
| `return_points` | 768 | 3 | да |
| `schedule_items` | 202 | 32 | да |
| `scoped_f_effects` | 6 | 4 | да |
| `ship_models` | 58 | 54 | да |
| `shipyard_rewards` | 10 | 6 | да |
| `shipyard_steps` | 94 | 7 | да |
| `shipyards` | 8 | 13 | да |
| `siege_items` | 34 | 14 | да |
| `siege_settings` | 11 | 3 | да |
| `siege_skills` | 2 | 14 | нет |
| `siege_ticket_offense_prices` | 10 | 3 | нет |
| `siege_zones` | 4 | 40 | да |
| `skill_controllers` | 1988 | 24 | да |
| `skill_dynamic_effects` | 433 | 4 | нет |
| `skill_effects` | 38164 | 32 | да |
| `skill_modifiers` | 1227 | 8 | да |
| `skill_products` | 951 | 4 | да |
| `skill_reagents` | 2245 | 4 | да |
| `skill_req_skill_tags` | 205 | 2 | да |
| `skill_req_skills` | 1036 | 2 | да |
| `skill_reqs` | 252 | 6 | да |
| `skill_synergy_icons` | 308 | 9 | нет |
| `skill_visual_groups` | 24 | 5 | нет |
| `skills` | 27334 | 161 | да |
| `skin_colors` | 142 | 21 | нет |
| `slash_commands` | 231 | 5 | да |
| `slash_functions` | 48 | 2 | нет |
| `slave_bindings` | 269 | 5 | да |
| `slave_collision_damages` | 11 | 5 | нет |
| `slave_customizing_equip_slots` | 181 | 4 | нет |
| `slave_customizings` | 11 | 1 | нет |
| `slave_doodad_bindings` | 1262 | 7 | да |
| `slave_drop_doodads` | 55 | 7 | да |
| `slave_equip_packs` | 17 | 2 | да |
| `slave_equip_slots` | 357 | 5 | да |
| `slave_equipment_equip_slot_packs` | 59 | 3 | нет |
| `slave_healing_point_doodads` | 164 | 4 | да |
| `slave_initial_buffs` | 296 | 2 | да |
| `slave_initial_item_packs` | 14 | 2 | нет |
| `slave_initial_items` | 237 | 4 | да |
| `slave_interaction_skills` | 867 | 2 | нет |
| `slave_mount_skills` | 1651 | 2 | да |
| `slave_passive_buffs` | 704 | 3 | да |
| `slaves` | 747 | 43 | да |
| `sound_pack_items` | 18293 | 4 | нет |
| `sound_packs` | 672 | 2 | нет |
| `sounds` | 6939 | 5 | да |
| `spawn_effects` | 1528 | 15 | да |
| `spawn_fish_effects` | 24 | 3 | да |
| `spawn_gimmick_effects` | 268 | 16 | да |
| `special_effects` | 22118 | 8 | да |
| `specialties` | 2297 | 6 | да |
| `specialty_bundle_items` | 6435 | 5 | да |
| `specialty_bundles` | 72 | 1 | нет |
| `specialty_event_triggers` | 13 | 12 | нет |
| `specialty_events` | 13 | 4 | нет |
| `specialty_npcs` | 101 | 2 | да |
| `sphere_accept_quest_quests` | 3 | 3 | да |
| `sphere_accept_quests` | 4 | 1 | да |
| `sphere_bubbles` | 562 | 1 | да |
| `sphere_buffs` | 36 | 4 | да |
| `sphere_chat_bubbles` | 1182 | 13 | да |
| `sphere_doodad_interacts` | 119 | 3 | да |
| `sphere_quest_mails` | 0 | 2 | нет |
| `sphere_quests` | 1362 | 3 | да |
| `sphere_skills` | 274 | 4 | да |
| `sphere_sounds` | 6 | 3 | да |
| `spheres` | 2354 | 12 | да |
| `sub_zones` | 1201 | 11 | да |
| `system_doodads` | 29 | 2 | нет |
| `system_faction_relations` | 1793 | 4 | да |
| `system_factions` | 97 | 12 | да |
| `tagged_buffs` | 33916 | 3 | да |
| `tagged_immune_buffs` | 1241 | 2 | нет |
| `tagged_items` | 9209 | 3 | да |
| `tagged_npcs` | 1934 | 3 | да |
| `tagged_require_buffs` | 8 | 2 | нет |
| `tagged_skills` | 26705 | 3 | да |
| `tags` | 3768 | 2 | да |
| `taxations` | 24 | 5 | да |
| `today_quest_goal_items` | 15 | 5 | нет |
| `today_quest_goals` | 7 | 3 | нет |
| `today_quest_group_quests` | 1438 | 2 | нет |
| `today_quest_groups` | 100 | 8 | нет |
| `today_quest_steps` | 17 | 14 | нет |
| `tooltip_skill_effects` | 358 | 3 | нет |
| `total_character_customs` | 1274 | 46 | да |
| `tower_def_prog_spawn_targets` | 329 | 5 | да |
| `tower_def_progs` | 325 | 5 | да |
| `tower_defs` | 99 | 20 | да |
| `tradegood_categories` | 3 | 2 | нет |
| `tradegood_materials` | 8 | 6 | нет |
| `tradegood_priceindices` | 74 | 3 | нет |
| `tradegoods` | 3 | 7 | нет |
| `train_craft_effects` | 132 | 2 | да |
| `train_craft_rank_effects` | 0 | 3 | да |
| `transfer_binding_doodads` | 55 | 4 | да |
| `transfer_bindings` | 69 | 4 | да |
| `transfer_paths` | 632 | 5 | да |
| `transfers` | 165 | 7 | да |
| `ucc_applicables` | 278 | 4 | да |
| `ucc_categories` | 0 | 2 | нет |
| `ucc_emblems` | 0 | 3 | нет |
| `ucc_sub_categories` | 0 | 5 | нет |
| `ui_avi_subs` | 28 | 5 | нет |
| `ui_avis` | 6 | 3 | нет |
| `ui_texts` | 8580 | 4 | да |
| `unit_attribute_limits` | 36 | 3 | да |
| `unit_formula_variables` | 3009 | 5 | да |
| `unit_formulas` | 357 | 4 | да |
| `unit_modifiers` | 34545 | 6 | да |
| `unit_reqs` | 17655 | 7 | да |
| `vehicle_models` | 171 | 69 | да |
| `wearable_formulas` | 2 | 2 | да |
| `wearable_kinds` | 5 | 8 | да |
| `wearable_slots` | 15 | 4 | да |
| `wearables` | 71 | 4 | да |
| `wi_details` | 60 | 4 | нет |
| `world_groups` | 6 | 13 | нет |
| `world_message_effects` | 141 | 8 | нет |
| `world_spec_configs` | 0 | 9 | нет |
| `zone_climate_elems` | 13 | 3 | да |
| `zone_climates` | 10 | 1 | нет |
| `zone_group_banned_tags` | 590 | 5 | да |
| `zone_groups` | 107 | 18 | да |
| `zone_waiting_factions` | 7 | 6 | нет |
| `zone_waitings` | 2 | 4 | нет |
| `zones` | 264 | 8 | да |

## Не упомянутые таблицы: колонки

| Таблица | Колонки |
|---|---|
| `account_attendance_rewards` | id, additional_reward, comment, day_count, item_count, item_grade_id, item_id, month, name, year |
| `actability_view_group_elems` | actability_group_id, actability_view_group_id, visible_order |
| `actability_view_groups` | id, name, visible_order |
| `ai_files` | id, name, param_template |
| `anim_actions` | id, action_state_id, anim_name, mainhand_tool_id, model_angle, model_path, model_physic, model_pos_x, model_pos_y, model_pos_z, mount_pose_id, name, no_rotate, offhand_tool_id |
| `anim_rules` | id, before, before_operator_id, default_operator_id, first_category_id, second_category_id |
| `armor_assets` | id, default_asset_id, slot_type_id |
| `attach_anims` | owner_type, owner_id, anim_action_id, attach_point_id |
| `attachment_anims` | owner_type, owner_id, anim_id, attachment_id, kind_id |
| `battle_coins` | id, blue_npc_id, give_npc, give_pk, give_term, item_count, item_id, max_npc_count, name, red_npc_id, zone_group_id |
| `battle_field_banned_tags` | id, battle_field_id, tag_id |
| `battle_field_permitted_tags` | id, battle_field_id, tag_id |
| `battle_field_pick_buffs` | id, battle_field_id, buff_id |
| `battle_field_rewards` | id, battle_field_id, item_id, kind_id, rank_end, rank_start |
| `battle_field_ship_equipments` | id, enable, item_id |
| `battle_field_ships` | id, desc, inc_pick_count_enable, name, need_buff_id, ship_img, slave_id |
| `body_diffuse_maps` | id, diffuse, model_id, name |
| `body_normal_maps` | id, display_order, icon_path, is_new, model_id, name, normal, npc_only, specular |
| `book_elems` | id, book_page_id, book_id |
| `book_page_contents` | id, book_page_id, illust, text |
| `book_pages` | id, name |
| `bubble_chats` | id, angle, bubble_id, camera_id, change_speaker_name, doodad_id, facial, kind_id, next, npc_spawner_id, npc_id, sound_id, speech, start, voice_id |
| `buff_passive_buffs` | id, buff_id, passive_buff_id |
| `buff_swap_skills` | id, buff_id, new_skill_id, origin_skill_id, priority |
| `buff_unit_modifiers` | id, owner_type, owner_id, buff_id, tag_id |
| `buff_visual_changes` | id, apply_actual_id, apply_type_id, buff_tag_id, priority, visual_actual_id, visual_type_id |
| `change_equipment_buffs` | owner_type, owner_id, buff_id |
| `character_default_skills` | character_id, default_skill_id |
| `character_idle_buffs` | id, buff_id |
| `character_preview_cloths` | id, character_id, equip_pack_cloth_id, icon_id, ui_order |
| `chat_spam_rule_details` | id, chat_spam_rule_id, detected_case_next_detail_id, end_node, not_detected_case_next_detail_id, start_node, text |
| `chat_spam_rules` | id |
| `cinema_captions` | id, caption, cinema_id |
| `cinema_subtitles` | id, name, subtitle |
| `combat_sounds` | id, fx_group_id, sound_id, source_sound_material_id, target_sound_material_id |
| `conflict_zone_npc_kills` | id, conflict_zone_id, npc_id |
| `conflict_zone_quest_completions` | id, conflict_zone_id, context_id |
| `craft_packs` | id |
| `custom_dual_materials` | id, filename |
| `custom_face_presets` | id, display_order, face_morph_type_id, icon_path, model_id, modifier, name |
| `custom_font_colors` | id, color, name |
| `custom_hair_textures` | id, diffuse_texture, mask_texture, normal_texture, specular_texture |
| `customizing_item_asset_colors` | id, asset_id, category_id, default_hair_color, display_order, hair_base_color_r, hair_base_color_g, hair_base_color_b, icon_path, material, model_id, two_tone_first_width, two_tone_hair_color, two_tone_second_width |
| `customizing_item_assets` | item_id, category_id, display_order, is_new, model_id, two_tone, use_pallet |
| `deco_actability_groups` | id, count_rule, name |
| `default_inventory_tab_groups` | id, default_inventory_tab_id, item_group_id |
| `default_inventory_tabs` | id, icon_idx, name, tab_order |
| `demo_bag_items` | id, count, demo_bag_id, item_id |
| `demo_bags` | id |
| `demo_chars` | id, demo_bag_id, demo_equip_id, demo_start_loc_id, demo_id, faction_id, gender_id, race_id |
| `demo_equip_items` | id, demo_equip_id, item_id |
| `demo_equips` | id |
| `demo_locs` | id, x, y, z, zone_id |
| `demos` | id, add_exp |
| `doodad_bundle_doodads` | id, doodad_bundle_id, doodad_id |
| `doodad_bundles` | id |
| `doodad_func_activate_housing_areas` | id, activate, housing_area_id |
| `doodad_func_activate_spheres` | id |
| `doodad_func_auction_uis` | id |
| `doodad_func_build_condition_infos` | id, effect, explanation, isDevote, isEnd, tooltip |
| `doodad_func_build_condition_ui_opens` | id |
| `doodad_func_buy_fish_model_items` | id, doodad_func_buy_fish_model_id, item_id, model |
| `doodad_func_change_other_doodad_phases` | id, next_phase, target_doodad_id, target_phase |
| `doodad_func_craft_grade_ratios` | id, grade_id, ratio |
| `doodad_func_devotes` | id, count, item_count, item_id, tooltip_text |
| `doodad_func_dominion_tax_in_kinds` | id, count, item_id, next_phase, tooltip_text |
| `doodad_func_exchange_items` | id, doodad_func_exchange_id, item_id, loot_pack_id |
| `doodad_func_fx_group_callbacks` | id, callback_type_id, duration, fx_group_id, interactor_only |
| `doodad_func_goods_values` | id, jackpot_max, jackpot_min, jackpot_ratio, normal_max, normal_min, weight_scope |
| `doodad_func_hero_elections` | id |
| `doodad_func_issuance_of_mobilization_order_ui_opens` | id |
| `doodad_func_item_changer_ui_opens` | id |
| `doodad_func_item_changers` | id, item_count, item_id, next_phase, skill_id |
| `doodad_func_logic_displays` | id |
| `doodad_func_mould_items` | id, doodad_func_mould_id, mould_pack_id |
| `doodad_func_moulds` | id |
| `doodad_func_navi_donations` | id |
| `doodad_func_npc_interaction_relays` | id, range, tag_id |
| `doodad_func_nuons_arrow_ui_opens` | id |
| `doodad_func_one_shot_places` | id, item_set_id |
| `doodad_func_one_shot_takes` | id |
| `doodad_func_ownership_times` | id, delay |
| `doodad_func_private_coffer_item_categories` | id, doodad_func_private_coffer_id, item_category_id |
| `doodad_func_private_coffers` | id, capacity |
| `doodad_func_purchase_siege_tickets` | id, additional_cost0, additional_cost1, additional_cost2, additional_cost3, additional_cost4, additional_cost5, additional_cost6, additional_cost7, additional_cost8, additional_cost9, additional_cost10, additional_cost11, additional_cost12, additional_cost13, additional_cost14, additional_cost15, additional_cost16, additional_cost17, additional_cost18, additional_cost19, stack |
| `doodad_func_react_devotes` | id, count, next_phase, skill_id, tooltip_text |
| `doodad_func_req_battle_fields` | id, corp, field_id |
| `doodad_func_resident_balances` | id, next_phase, tooltip_text |
| `doodad_func_resident_townhall_ui_opens` | id |
| `doodad_func_siege_auctions` | id |
| `doodad_func_spawns` | id, despawn_on_creator_death, life_time, mate_state_id, ori_angle, ori_dir_id, owner_type_id, pos_angle_max, pos_angle_min, pos_dir_id, pos_distance_max, pos_distance_min, sub_type, use_summoner_aggro_target, use_summoner_faction |
| `doodad_harvests` | id, phase_id |
| `doodad_item_change_effects` | id, idx |
| `doodad_modifiers` | owner_type, owner_id, doodad_attribute_id, doodad_id, tag_id, unit_modifier_type_id, value |
| `dyeing_colors` | id, color_rgb |
| `dynamic_funcs` | id, attribute_id, value |
| `enhanced_item_material_armor_defaults` | id, category_id, enhanced_item_material_id, max_grade_id, min_grade_id, slot_type_id |
| `enhanced_item_material_weapon_defaults` | id, category_id, enhanced_item_material_id, max_grade_id, min_grade_id |
| `enhanced_item_materials` | id, filename |
| `expedition_level_buffs` | id, buff_id, expedition_level_id |
| `expedition_level_reqs` | id, amount, expedition_level_id, item_id |
| `expedition_levels` | id, daily_exp, member_limit, need_money, similar_buff_tag_id, summon_limit, total_exp |
| `face_decal_assets` | id, asset_path, category_id, defaultX, defaultY, display_order, icon_path, is_new, item_id, model_id, movable, name, npc_only, odd_eye_info |
| `face_diffuse_maps` | id, diffuse, model_id, name, npc_only |
| `face_eyelash_maps` | id, eyelash, model_id, name, npc_only |
| `face_normal_maps` | id, display_order, icon_path, is_new, model_id, name, normal, npc_only, specular |
| `faction_chat_regions` | id, name |
| `family_levels` | id, buff_id, exp, grade_name, level |
| `family_member_limits` | id, count, item_id, item_count |
| `family_roles` | id, icon_id, role_count, role_name |
| `festival_zones` | zone_group_id, closed, ed_day, ed_hour, ed_min, ed_month, ed_year, harihara_return_point_id, name, nation_return_point_id, nuia_return_point_id, pirate_return_point_id, st_day, st_hour, st_min, st_month, st_year |
| `freshness_group_items` | id, freshness_group_id, reward_rate, time, tooltip |
| `freshness_groups` | id |
| `fx_cam_fovs` | id, camFov, duration, fadeIn, fadeOut |
| `fx_cgas` | id |
| `fx_cgfs` | id |
| `fx_chrs` | id, bind_to_bone_after_end, scale |
| `fx_decals` | id, radius |
| `fx_group_fx_items` | fx_group_id, fx_item_id |
| `fx_items` | id, asset_name, bone_id, fx_detail_type, fx_detail_id, fx_event_end_id, fx_event_start_id, fx_location_id, fx_scale_id, offset_axis_id, offset_x, offset_y, offset_z |
| `fx_materials` | id, custom_dual_material_fade_time, custom_dual_material_id |
| `fx_motion_blurs` | id |
| `fx_particles` | id, in_water, scale, sound_id, sound_pack_id |
| `fx_ropes` | id, anchor_model_path, attachment_collision, collision, launcher_model_path, length, material, physcis_segment, segment, side_count, smooth, subdivide, thickness |
| `fx_shake_cameras` | id, ang_x, ang_y, ang_z, duration, frequency, randomness, range, shift_x, shift_y, shift_z |
| `fx_sounds` | id, sound_id |
| `fx_voices` | id, sound_pack_item_name |
| `gacha_loot_pack_items` | gacha_loot_pack_id, kind, item_id |
| `gacha_loot_packs` | id, loot_pack_id, active |
| `gem_visual_effects` | id, filename |
| `glider_transform_offsets` | owner_type, owner_id, model_id, pos_x, pos_y, pos_z, rot_x, rot_y, rot_z, scale |
| `grammar_tag_none_types` | id, locale, macrotag |
| `grammar_tags` | id, tagid, grammartag_g, grammartag_a, grammartag_i, grammartag_pl, grammartag_plg, grammartag_pld, grammartag_pla |
| `guard_tower_step_conds` | id, count, guard_tower_step_id, housing_pack_id, name |
| `hand_ik_offsets` | owner_type, owner_id, ik_offset_x, ik_offset_y, ik_offset_z, model_id |
| `hash_checkers` | id, hash1, hash2, path |
| `heavy_taxes` | id, count, multiplier |
| `heir_levels` | id, level, req_item_count, req_item_id, req_total_exp, step |
| `heir_skill_details` | id, heir_skill_id, point, pos, skill_id |
| `heir_skills` | id, skill_id, step |
| `hero_bonuses` | id, item_count, item_grade_id, item_id, leadership_point, mobilization_order_count |
| `hero_conditions` | id, candidate_mail_body, election_mail_body, hero_bonus_mail_body, hero_candidate_min_level, hero_candidate_min_point, hero_candidate_scope, hero_new_period_title, leadership_ranking_scope, votable_leadership_point, votable_level, voting_day_title, voting_dey_desc |
| `hero_grades` | id, name |
| `hero_rewards` | id, hero_grade_id, item_count, item_grade_id, item_id, ranking, top_faction_id |
| `hero_schedules` | id, end, event_id, hero_id, start |
| `heros` | id, hero_condition_id |
| `high_abilities` | id, ability_id, high_ability_id, high_ability_resource_regen, max_high_ability_resource, name, or_unit_reqs, persistent_high_ability_resource_regen |
| `high_ability_resource_effects` | id, max_high_ability_resource, min_high_ability_resource |
| `housing_deco_limits` | id |
| `housing_pack_members` | id, housing_pack_id, housing_id |
| `housing_packs` | id |
| `housing_rebuilding_materials` | id, count, housing_rebuilding_id, item_id |
| `housing_rebuilding_pack_rebuildings` | id, housing_rebuilding_id, housing_rebuilding_pack_id, position |
| `housing_rebuilding_packs` | id |
| `housing_rebuildings` | id, actability_group_id, change_point_desc, housing_id, labor_power, name, skill_id |
| `housing_sizes` | id, garden_radius, housing_view_size_id |
| `housing_ucc_packs` | id, name |
| `housing_ucc_slots` | id, housing_ucc_pack_id, preset, ucc_slot_id |
| `housing_view_sizes` | id, value |
| `ignore_texts` | id, bytes, utf8str |
| `indestructible_items` | item_id |
| `intensified_expert_limits` | expert_limit_id, actability_view_group_id, count |
| `item_armor_assets` | id, armor_asset_id, asset_id |
| `item_asset_transforms` | item_id, item_asset_id, start_fx_group_id, trigger_id |
| `item_assets` | id, allow_mirror, attachment_offset_pos_x, attachment_offset_pos_y, attachment_offset_pos_z, attachment_offset_rot_x, attachment_offset_rot_y, attachment_offset_rot_z, default_anim, detail, heel_offset_height, hide_horn, hide_tail, hinge_damping, hinge_idx, hinge_limit, model_id, more_asset_id, name_tag_offset_height, path, reset_eyes |
| `item_bags` | item_id, capacity |
| `item_cap_scale_random_rates` | id, cap_scale_id, cap_scale_value, scale_random_rate |
| `item_conv_ppack_members` | id, item_conv_ppack_id, item_conv_id |
| `item_conv_rpack_members` | id, item_conv_rpack_id, item_conv_id |
| `item_conv_rpacks` | id |
| `item_dyeings` | item_id, dyeing_color_id |
| `item_enchant_ratio_groups` | id, item_impl_id, item_enchant_ratio_kind_id |
| `item_enchant_ratio_items` | item_enchant_ratio_group_id, item_id |
| `item_enchant_ratios` | item_enchant_ratio_group_id, grade, grade_enchant_success_ratio, grade_enchant_great_success_ratio, grade_enchant_break_ratio, grade_enchant_downgrade_ratio, grade_enchant_cost, grade_enchant_downgrade_min, grade_enchant_downgrade_max, currency_id |
| `item_groups` | id, description, name, visible_ui |
| `item_guide_icons` | id, category_type, category_id, icon_id, item_guide_id, item_impl_id |
| `item_guides` | id, item_guide_category_id, level, loot_main_category_id, loot_sub_category_id, name, show, show_order, way_to_loot, zone_key |
| `item_look_revert_required_items` | id, item_count, item_look_convert_id, item_id |
| `item_open_papers` | item_id, book_page_id, book_id |
| `item_rank_assignments` | id, holdable_id, ranking_id |
| `item_rnd_attr_categories` | id, currency_id, desc, material_grade_limit, max_evolving_grade, name, re_roll_item_id |
| `item_rnd_attr_category_materials` | id, item_rnd_attr_category_id, material_id |
| `item_rnd_attr_category_properties` | id, gain_exp, gold_mul, grade_id, item_rnd_attr_category_id, max_unit_modifier_num, req_exp |
| `item_rnd_attr_unit_modifier_group_sets` | id, item_rnd_attr_category_id, name, pick_num, weight |
| `item_rnd_attr_unit_modifier_groups` | id, item_rnd_attr_unit_modifier_group_set_id, unit_attribute_id, unit_modifier_type_id, weight |
| `item_rnd_attr_unit_modifiers` | id, grade_id, group_id, max, min |
| `item_slave_equipment_grade_spawns` | id, desc, doodad_id, item_grade_id, item_id, slave_id |
| `item_slave_equipment_slave_equipslot_packs` | id, doodad_scale, item_id, slave_equip_pack_id, slot_pack_id |
| `item_smelting_items` | id, display_prob, item_grade_id, item_smelting_id, item_id |
| `item_smeltings` | id, actability_limit, amount, gold, item_set_id, item_smelting_prob_id, item_id, skill_id |
| `item_tools` | item_id, asset_id |
| `level_up_effects` | id, level |
| `local_developments` | id, doodad_almighty_id, doodad_phase_0, doodad_phase_1, doodad_phase_2, doodad_phase_3, zone_group_id, phase_effect_0, phase_effect_1, phase_effect_2, phase_effect_3, faction_id, balance_phase |
| `merchant_price_ratios` | npc_id, ratio, tradegood_sale_ratio |
| `mine_jewel_rates` | id, jewel_item_id, mine_item_id, rate |
| `model_attach_point_strings` | id, actor, prefab |
| `model_mutations` | id, base_model_id, buff_id, mutated_model_id, priority |
| `model_quest_cameras` | id, model_id, quest_camera_id |
| `monitor_npcs` | npc_id |
| `mould_pack_items` | id, mould_pack_id, mould_id |
| `mould_packs` | id |
| `moulds` | id, craft_id, delay |
| `mount_poses` | id, name |
| `move_to_location_effects` | id, own_house_only |
| `nation_member_limits` | id, dominion_count, member_count |
| `npc_ai_client_params` | id, ai_param |
| `npc_doodad_bindings` | owner_type, owner_id, attach_point_id, doodad_id, persist |
| `npc_interaction_sets` | id |
| `npc_move_to_zone_effect_items` | id, ai_anchor_id, npc_move_to_zone_effect_id, weight, zone_id |
| `npc_move_to_zone_effects` | id |
| `npc_nick_buffs` | npc_nickname_id, buff_id |
| `npc_nicknames` | id, name |
| `npc_strafe_params` | id, end_distance, start_distance, use_direct_distance |
| `pcbang_benefit_lists` | id, group_idx, kind, value1, value2, value3 |
| `period_buffs` | id, add_max_lp, add_speciality_ratio, buff_id, offline_laborpower, online_laborpower, replace_premium_offline_lp, replace_premium_online_lp, use_auction_config |
| `premium_benefit_lists` | id, grade1, grade10, grade2, grade3, grade4, grade5, grade6, grade7, grade8, grade9, menu_name |
| `quest_act_con_accept_npc_groups` | id, quest_monster_group_id |
| `quest_act_con_accept_uis` | id |
| `quest_act_con_report_npc_groups` | id, quest_act_obj_alias_id, quest_monster_group_id, use_alias |
| `quest_act_obj_aliases` | id, name |
| `quest_act_obj_complete_quest_groups` | id, accept_with, quest_act_obj_alias_id, quest_context_group_id, use_alias |
| `quest_act_obj_conquest_wars` | id, complete_rank, quest_act_obj_alias_id, use_alias, zone_group_id |
| `quest_act_obj_gain_honor_points` | id, point |
| `quest_act_obj_gain_living_points` | id, point |
| `quest_act_obj_invite_team_factions` | id, buff_id, count, quest_act_obj_alias_id, quest_act_obj_invite_id, use_alias |
| `quest_act_obj_labor_powers` | id, actability_group_id, count, quest_act_obj_alias_id, use_alias |
| `quest_act_supply_actabilities` | id, actability_group_id, point |
| `quest_act_supply_contribution_points` | id, point |
| `quest_act_supply_expedition_exps` | id, point |
| `quest_act_supply_family_exps` | id, point |
| `quest_act_supply_leadership_points` | id, point |
| `quest_act_supply_ranked_items` | id, count, grade_id, item_id, rank |
| `quest_cameras` | id, camera_offset_x, camera_offset_y, camera_offset_z, comment, dof, fov, interpolate, invisible, npc_offset_x, npc_offset_y, npc_offset_z, nv_bokeh_size, nv_dof, nv_intensity, nv_luminance |
| `quest_categories` | id, description, name |
| `quest_chat_bubbles` | id, angle, camera_id, change_speaker_name, chat_bubble_kind_id, facial, is_start, next_bubble, npc_group_id, npc_spawner_id, npc_id, quest_component_id, sound_id, speech |
| `quest_component_texts` | id, quest_component_text_kind_id, quest_component_id, text |
| `quest_context_group_members` | id, context_id, quest_context_group_id |
| `quest_context_groups` | id, name |
| `quest_context_texts` | id, quest_context_text_kind_id, quest_context_id, text |
| `quest_doodad_groups` | id, name |
| `quest_doodads` | id, doodad_id, quest_doodad_group_id |
| `quest_item_groups` | id, name |
| `quest_mail_attachment_items` | id, count, grade_id, item_id, quest_mail_attachment_id |
| `quest_mail_sends` | id, actability_group_id, actability_point, category_id, component_id, level, or_unit_reqs, quest_mail_id, quest_id, sphere_id |
| `quest_monster_groups` | id, name |
| `quest_task_quests` | id, quest_task_id, quest_id |
| `quest_tasks` | id, level |
| `race_track_shapes` | id, race_track_id, shape_order, v1 |
| `ranking_rewards` | id, begin, code, division, end, item_count, item_id, name, ranking |
| `ranking_tabs` | id, code, name, option |
| `replace_chat_keys` | id, key, replace_chat_id |
| `replace_chat_texts` | id, replace_chat_id, text |
| `replace_chats` | id |
| `reputation_resets` | id, time |
| `reputation_rewards` | id, leadership_point, percent |
| `resident_conditions` | id, category_id |
| `siege_skills` | id, during_declare, during_no_dominion, during_peace, siege_circle_during_siege, defense_hq_during_siege, offense_hq_during_siege, outside_siege_area_during_siege, siege_circle_during_warmup, defense_hq_during_warmup, offense_hq_during_warmup, outside_siege_area_during_warmup, outside_siege_zone, usage |
| `siege_ticket_offense_prices` | id, count, per_price |
| `skill_dynamic_effects` | id, code, effect, skill_id |
| `skill_synergy_icons` | id, buff_tag_id, condition_buffkind, condition_icon_id, desc, result_buffkind, result_icon_id, skill_id, unit_selection_id |
| `skill_visual_groups` | owner_type, owner_id, fx_group_id, level, projectile_id |
| `skin_colors` | id, bright_skin_color_r, bright_skin_color_g, bright_skin_color_b, comment, custom_postfix, diffuse_color_r, diffuse_color_g, diffuse_color_b, display_order, glossness, icon_path, middle_skin_color_r, middle_skin_color_g, middle_skin_color_b, model_id, npc_only, specular_color_r, specular_color_g, specular_color_b, specular_level |
| `slash_functions` | id, slash_func_id |
| `slave_collision_damages` | id, bottom_gain, front_gain, rear_gain, side_gain |
| `slave_customizing_equip_slots` | id, equip_slot_id, equip_slot_name, slave_customizing_id |
| `slave_customizings` | id |
| `slave_equipment_equip_slot_packs` | id, grade_enchant_cost, name |
| `slave_initial_item_packs` | id, name |
| `slave_interaction_skills` | slave_id, skill_id |
| `sound_pack_items` | id, name, sound_id, sound_pack_id |
| `sound_packs` | id, no_mood_no_sound |
| `specialty_bundles` | id |
| `specialty_event_triggers` | id, check_time, event_rate, event_time, item_id, msg_type, msg_end, msg_start, trigger_type, trigger_value_1, trigger_value_2, zone_group_id |
| `specialty_events` | id, event_type, event_value, specialty_event_trigger_id |
| `sphere_quest_mails` | id, mail_id |
| `system_doodads` | id, doodad_id |
| `tagged_immune_buffs` | buff_id, buff_tag_id |
| `tagged_require_buffs` | buff_id, buff_tag_id |
| `today_quest_goal_items` | id, goal, item_num, item_id, today_quest_goal_id |
| `today_quest_goals` | id, comment, level |
| `today_quest_group_quests` | today_quest_group_id, quest_context_id |
| `today_quest_groups` | id, automatic_restart, description, expedition_level_max, expedition_level_min, name, or_unit_reqs, step_id |
| `today_quest_steps` | id, description, expedition_level_max, expedition_level_min, expedition_only, family_level_max, family_level_min, family_only, icon_id, item_num, item_id, name, or_unit_reqs, real_step |
| `tooltip_skill_effects` | id, effect_id, skill_id |
| `tradegood_categories` | id, name |
| `tradegood_materials` | id, count, icon_id, tag_id, text, tradegood_id |
| `tradegood_priceindices` | stock, charge, price_index |
| `tradegoods` | id, count, disp_order, item_id, profit, ratio, tradegood_category_id |
| `ucc_categories` | id, name |
| `ucc_emblems` | id, emblem_id, ucc_sub_category_id |
| `ucc_sub_categories` | id, desc, is_main, name, ucc_category_id |
| `ui_avi_subs` | id, file_name, name, priority, ui_avi_id |
| `ui_avis` | id, name, priority |
| `wi_details` | wi_id, apply_expert, distance_sqrt, lp |
| `world_groups` | id, display_text, h, image_h, image_map, image_w, image_x, image_y, name, target_id, w, x, y |
| `world_message_effects` | id, faction_scope_id, icon_key, kill_hero, kill_streak_count, message, zone_group_only, zone_group_war_state |
| `world_spec_configs` | world_id, specialty_max, specialty_min, specialty_adjust_up, specialty_adjust_down, tradegoods_max, tradegoods_min, tradegoods_adjust_up, tradegoods_adjust_down |
| `zone_climates` | id |
| `zone_waiting_factions` | id, in_return_id, member_num, out_return_id, system_faction_id, zone_waiting_id |
| `zone_waitings` | id, display_text, name, zone_group_id |

