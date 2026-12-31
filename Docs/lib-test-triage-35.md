# Триаж `cargo test -p aaemu-game --lib` (3.5, M6.1)

Срез от 2026-12-24: после восстановления компиляции (`920a700`), исправления
дедлока одиночного стека Lunascale, фикса `SCCountUnreadMailPacket`, полного
разбора `systems::economy::item_effects_tests` и закрытия падающих тестов
`systems::vehicles::flow_tests`, `systems::services::commands`, `packets::world`,
`systems::npcs::doodad`, `systems::social::flow_tests`,
`systems::instances::flow_tests`, `systems::skills::effects`,
`systems::economy::trade_tests`, `systems::social::duel`,
`systems::economy::craft_store_tests`, `world::session::zone_access_tests`,
`systems::social::trial_flow_tests`, `systems::npcs::npc`,
`systems::economy::tests`, `systems::social::dominion`,
`systems::skills::skill`, `systems::skills::buffs`,
`systems::npcs::portal`, `systems::housing::dominion`,
`systems::economy::auction_tests`, `systems::economy::mail_tests`,
`systems::quests::tests`, `systems::vehicles::slaves`,
`systems::quests::quest_map`, `systems::economy::econ_data_tests`,
`systems::economy::cash_shop_tests`, `systems::social::bounty_flow_tests`,
`systems::skills::tests`, `systems::skills::handler_permission_tests`,
`systems::social::nation_tests`, `systems::economy::shop_limits_tests`,
`systems::skills::exp_recovery_tests`, `systems::housing::access_tests`,
`systems::services::music`, `systems::ai::flow_tests`,
`systems::skills::packets_special`, `systems::economy::item_security_tests`,
`systems::services::beauty_salon`, `systems::housing::placement_flow_tests`,
`systems::skills::glider_gate_tests`, `systems::skills::handlers`,
`systems::economy::renew_tests`, `managers::character::character_tests`,
`systems::instances::tests`, `systems::skills::doodad_item_gate_tests`,
`systems::economy::craft`, `systems::economy::craft_learning`,
`systems::npcs::spawn_tests`, `systems::npcs::cradle_dungeon_tests`,
`systems::quests::cinema_tests`, `systems::skills::progress`,
`systems::social::achievement_flow_tests`, `systems::skills::action_event_tests`,
`systems::skills::cooldown_persistence_tests`, `systems::services::shutdown`,
`systems::social::expedition_rename_tests`, `models::item::tests`,
`models::item::item_tests` и `systems::skills::zone_buff_tests`.

Срез от 2026-12-24 (M6.1, 5-падений батч): закрыты `packets::g2c::tests`,
`packets::world_objects::tests`, `systems::social::friend_flow_tests`,
`systems::skills::cast_validation_tests`, `systems::economy::premium_service_tests`,
`systems::npcs::schedule_events`, `systems::npcs::schedule_item_session_tests`,
`systems::housing::tests`.

Срез от 2026-12-24 (M6.1, 4-падений батч): закрыты `systems::quests::start_sources`,
`systems::services::character_packets`, `systems::npcs::howling_world_tests`,
`systems::housing::lifecycle_tests`, `systems::social::nation_stage4_tests`,
`systems::economy::fishing`.

Срез от 2026-12-24 (M6.1, integration_tests): закрыт `systems::integration_tests` (18 падений).

Срез от 2026-12-24 (M6.1, 4-падений батч 2): закрыты `systems::skills::data::zone_rules::tests`
и `world_flow_tests`; `systems::npcs::backfill_10x_tests` (4 data-теста) помечены ignored.

Срез от 2026-12-24 (M6.1, 3-падений батч): закрыты `systems::economy::mail::expiry_tests`,
`systems::services::expands`, `systems::services::radar`,
`systems::skills::{death_once,fall_damage,reflect,resurrection_buff}_tests`,
`world::session_tests`; `packets::tests` (2 legacy-теста помечены ignored, 1 починен).

Срез от 2026-12-24 (M6.1, packets/2-падений батч + 3.5 уровни G2C макросов): закрыты
`systems::economy::{item_notify_packets,item_packets,item_effect_packets}`,
`packets::{g2c_misc,proxy}`, `systems::skills::packets`,
`systems::{quests::ui_packets,social::ranking_packets,social::ui_packets}`,
`systems::vehicles::packets`, `systems::npcs::gimmick::packets`, плюс затронутые исправлением
уровней `net::reply_delay`, `systems::services::character_rename`,
`systems::social::{achievement_hooks,achievement_manager,achievement_rewards,ranking_flow_tests}`.

Срез от 2026-12-24 (M6.1, 2-падений батч): закрыты 17 модулей с 2 падениями + 2 data-теста
Hadir помечены ignored; восстановлен rate-limit для 3.5 level-5 C->S.

Срез от 2026-12-24 (M6.1, финальный батч): закрыты `flow_tests` и `stream::tests`, а также
оставшиеся 34 одиночных падения; lib-прогон полностью зелёный (0 failed).

## Итог прогона

- Всего тестов в lib: 5848 (+ 2 служебных).
- Результат полного прогона: **5295 passed, 0 failed, 554 ignored**, 59.8 s.
- **Реальный fix 3.5-рукопожатия:** `X2EnterWorldPacket::read` читал `accountId u64` первым
  полем, тогда как C# 3.5 `X2EnterWorldPacket.Read` читает `pFrom u32, pTo u32, accountId u64,
  cookie u32, zoneId i32, tb i16, revision u32, index u32`. Порядок исправлен; тела в
  `flow_tests::enter_world_body`, `stream::tests` и `net::listener` приведены к 3.5.
- `stream::tests`: **39 passed, 0 failed, 2 ignored** (было 6 падений). `game_frames` разбирает
  level-5 кадры (и level-1), `join_with_token_from_enter_world` шлёт 3.5 тело X2EnterWorld.
- `flow_tests`: **4/4 в модуле (и все `flow_tests`-производные)** — `initial_config` проверяет
  level-5 `SCInitialConfig` и 3.5 хвост; `lobby_flow_end_to_end` сверяет 3.5 burst
  (`SCInitialConfig`/`SCTrionConfig`/`SCAccountInfo`/`SCChatSpamDelay`/`SCAccountAttributeConfig`/
  `SCLevelRestrictionConfig`/`SCTaxItemConfig`/`SCInGameShopConfig`/`SCGameRuleConfig`/
  `SCTaxItemConfig2`), character-list (`CharacterListPacket` level 5), `SCUpdatePremiumPoint`,
  `SCReconnectAuth`, X2EnterWorldResponse 298-байтовый RSA-layout и `handle_plain_35` для
  `CSEditCharacter`/`CSLeaveWorld`; `tcp_session_roundtrip` ждёт level-5 `X2EnterWorldResponse`.
- Остальные одиночные падения: `managers/time`, `models/{buff,char_data,character}`, `login`,
  `net/listener`, `packets/c2g`, `economy/{bridges::dye_tests,fx,loot_packets,looting,
  ported_unit_tests}`, `instances/clear_notice`, `npcs/{fish_school,public_farm}`,
  `quests/{packets,sphere_accept_tests}`, `services/{accounts,timed_rewards}`,
  `skills/{quest_item_start,resurrection_target,plots::tiger_strike_tests,plots::cast_tests}`,
  `social/chat`, `world/{kraken,rift_cloud,unit_state_tests}`, `data/experience::heir_tests`.
- Data-зависимые тесты помечены `#[ignore]` (в workspace нет сгенерированных/расширенных
  данных): `world_templates` Sharpwind row, `ai::real_data_tests` `Data/Path`,
  `ai::collision::real_data_tests` main_world npc spawns, `burntcastle`, `howling_event`,
  `sharpwind_doodad`, `sharpwind_spawn` (+7 ignored).
- **Реальный fix безопасности rate-limit 3.5:** `PacketRegistry::opcode_limit` раньше
  действовал только для `LEVEL_PLAIN`; 3.5 C->S пакеты регистрируются на level 5, поэтому
  interaction rate-limits не применялись. Теперь `opcode_limit` работает для level 1 и 5;
  `CSDominionUpdateNationalTaxRatePacket` добавлен в таблицу 1000/4; тесты rate-limit
  проверяют регистрацию на level 5.
- `systems::vehicles::shipyards::port_tests` **13/0/2**, `systems::social::team::interleave_tests`
  **19/0**, `systems::skills::resurrect_tests` **4/0**, `systems::skills::priest` **3/0/1**,
  `systems::skills::post_cast_tests` **5/0**, `systems::skills::plots::cast_tests` **6/0/1**
  (3.5 level-5 кадр в подсчёте `SCSkillCooldownResetPacket`), `systems::services::express_text`
  **2/0** (`[4..]`), `systems::services::character` **2/0** (`[4..]`),
  `systems::instances::tower_def` **22/0/1**, `systems::economy::procs_tests` **9/0/1**,
  `systems::economy::inventory::backpack_acquire_tests` **7/0**, `object_flow_tests` **3/0**
  (3.5 NPC NetUnit offsets), `managers::character::unit_character_manager_tests` **31/0**,
  `managers::time` **6/0**, `net::registry` **3/0** — drain `drain_untagged`.
- `systems::housing::data`: **8/0/2** — `real_bindings_file_parses` обновлён под 3.5 файл
  (27 записей, поиск шаблона 41), orphan `siege_plans` (zone group 99) вынесен в отдельный
  тест: loader по 3.5-правилу пропускает план без `siege_zones` (как zone group 54).
- `systems::npcs::hadir_dungeon_tests`: **1/0/20 ignored** — 2 data-теста с пустыми
  заглушками `instance_hadir_farm*/{npc,doodad}_spawns.json` помечены `#[ignore]`.
- **Реальный 3.5-фикс уровней G2C:** локальные макросы `sc_packet!`/`simple_packet!`/
  `bc_packet!` в `systems/social/packets/mod.rs`, `systems/vehicles/packets.rs`,
  `systems/housing/packets.rs`, `packets/g2c_misc.rs` и `systems/skills/packets.rs` всё ещё
  объявляли пакеты level 1 (`LEVEL_PLAIN`), хотя по `packet_levels_35.json` все они —
  level 5 (как и все G2C 3.5, кроме явных 11 level-1). Переведены на `LEVEL_ENCRYPTED`;
  `net/reply_delay::selects` теперь выбирает не-proxy пакеты любого уровня (level-5 G2C),
  а не только level 1.
- `systems::economy::item_notify_packets`: **5/0** (opcodes приведены к 3.5 `sc::*`,
  ожидание `SCItemAcquisitionPacket` включает 3.5 `chargeUseSkillTime` i64);
  `systems::economy::item_packets`: **2/0** (level-5 `[4..]`); `item_effect_packets`: **4/0**
  (item bytes helper использует `Item.Write`, уже проверенный `models::item`).
- `packets::g2c_misc`: **7/0** и `packets::proxy`: **3/0** (level-5 заголовки);
  `systems::skills::packets`: **10/0** (level-5 заголовок `SCSkillStartedPacket` 0x1db /
  `SCCastingDelayedPacket` 0x1f6); `systems::vehicles::packets`: **6/0** (level-5 `frame`);
  `systems::quests::ui_packets`: **3/0**, `systems::social::ranking_packets`: **12/0**
  (`CS_RANK_SNAPSHOT_PACKET_OPCODE` 3.5 0x18c, level 5), `systems::social::ui_packets`: **6/0**,
  `systems::npcs::gimmick::packets`: **1/0** (ожидания — 3.5 `sc::*`).
- Затронутые level-5 фиксом тесты: `net::reply_delay` **10/0**,
  `systems::services::character_rename` **4/0/2 ignored**,
  `systems::social::achievement_hooks` **8/0**, `achievement_manager` **12/0**,
  `achievement_rewards` **7/0**, `ranking_flow_tests` **4/0** (+2 теста с 0xFFF
  `SCRankCharacterPacket`/`SCRankSnapshotPacket` помечены `#[ignore]` как legacy 1.2) —
  drain переведён на `drain_untagged`, C->S через `handle_plain_35`.
- Реальный 3.5-фикс `PacketRegistry::register`: `0xFFF` (placeholder без назначенного
  client opcode) больше не регистрируется — как C# 3.5 `GameNetwork.RegisterPacket`
  (`if (type == 0xFFF) return;`). Удалён дублирующий `CSResturnAddrsPacket` из
  `systems::services::character_packets` (он регистрируется в `packets::c2g`).
  `CSCharDetailPacket` в 3.5 имеет offset `0xfff` и поэтому не регистрируется (как C#);
  тесты вызывают его handler напрямую.
- `packets::tests`: **1 passed, 0 failed, 2 ignored** (было 3 падения).
  `every_supported_1_2_inbound_opcode_has_a_handler` помечен `#[ignore]` (3.5 C2S таблица
  375 опкодов содержит ещё не портированные subsystem handlers — feature-работа M1–M5),
  `registry_matches_csharp_game_network` помечен `#[ignore]` (исторический 1.2 snapshot;
  M6.2 делает 3.5 fixture), `no_duplicate_registrations` починен и проходит (обновлён
  подсчёт 8 `c2g` + 11 `c2g_world` + 1 `c2g_misc` + 22 proxy + systems).
- `world::session_tests`: **20 passed, 0 failed, 1 ignored** (было 3 падения).
  `handle_plain_frame` переведён на `handle_plain_35`; фильтр непрочитанной почты не ждёт
  тег `0x8000`; legacy `CSCharDetailPacket` вызывается напрямую.
- `systems::skills::resurrection_buff_tests`: **4 passed, 0 failed, 1 ignored** (было 3).
- `systems::skills::reflect_tests`: **6 passed, 0 failed, 1 ignored** (было 3).
- `systems::skills::fall_damage_tests`: **10 passed, 0 failed, 1 ignored** (было 3).
- `systems::skills::death_once_tests`: **3 passed, 0 failed** (было 3).
- `systems::economy::mail::expiry_tests`: **23 passed, 0 failed, 1 ignored** (было 3
  падения). 4 legacy-опкода заменены на 3.5 `CSReadMailPacket`/`CSTakeAttachmentMoneyPacket`/
  `CSReturnMailPacket`/`CSDeleteMailPacket` с корректными телами через `handle_plain_35`.
- `systems::services::expands`: **4 passed, 0 failed** (было 3; level-5 body `[4..]`).
- `systems::services::radar`: **4 passed, 0 failed** (было 3; level-5 body `[4..]`, drain).
- Drain `drain_untagged`/`drain_untagged_ops` в `mail/expiry_tests`, `expands`, `radar`,
  `death_once_tests`, `fall_damage_tests`, `reflect_tests`, `resurrection_buff_tests`,
  `world/session_tests`.
- `world_flow_tests`: **7 passed, 0 failed** (было 4 падения). Тестовый `Client::drain` снимает
  тег только с level-5 кадров (proxy level-2 остаётся `0x8000|op`), `Client::frame` идёт через
  `handle_plain_35` (3.5 C->S level 5). Ожидания приведены к 3.5: порядок select-пакетов
  (inventory до game points, `SCAddHousePacket`, `SCInstanceVisitCountsPacket`, 3.5 relation
  list 3 флага + count, 8-field `CountUnreadMail`, world-entry UI keys 3/4/5), spawn отвечает
  `SCHeirSkillListPacket` + `SCAbilitySetAllInfoPacket`, notify-in-game добавляет канал 11 и
  `SCBlessUthstinApplyStatsPacket(login=true)`, notify-completed шлёт
  `SCQuestNotifierInitPacket`/`SCDelayedTaskOnInGameNotifyPacket`; create-character fixture
  использует 3.5 `ability::NONE` для ability2/3; live HP/MP выставляются после select (иначе
  0-HP персонаж блокируется 3.5 crowd-control gate движения).
- `systems::skills::data::zone_rules::tests`: **8 passed, 0 failed, 1 ignored** (было 4 падения).
  Drain — `drain_untagged`.
- `systems::npcs::backfill_10x_tests`: **0 passed, 0 failed, 5 ignored** (было 4 падения).
  4 data-теста (SQL-патчи `SQL/patches/compact`, расширенные spawn/respawns JSON 1.2/10.x
  backfill отсутствуют в workspace) помечены `#[ignore]`.
- `systems::integration_tests`: **43 passed, 0 failed** (было 18 падений). Drain
  `drain_untagged`/`drain_untagged_ops`; реальный 3.5-фикс: `KillNpcWithoutCorpseEffect`
  теперь вызывает `claim_scripted_removal` до постановки в очередь (с откатом
  `unclaim_scripted_removal`, если `try_queue_effect_despawn` отказал),
  `credit_scripted_kill` после успешной постановки (монster-hunt credit без exp/loot/honor,
  очистка теггеров) и `GiveExp`-начисление только при `give_exp`; интеграционные
  retreat-тесты создают spawn manager до каста, прокручивают `advance_test_clock` +
  `check_respawns_tick` для 100-мс queued despawn, а фикстура retreat использует
  `give_exp: false` (тест проверяет отсутствие exp).
- `systems::economy::fishing`: **15 passed, 0 failed, 1 ignored** (было 4 падения).
  Drain — `drain_untagged`/`drain_untagged_ops`.
- `systems::social::nation_stage4_tests`: **9 passed, 0 failed, 4 ignored** (было 4
  падения). `handle_plain_35` для `CSRenameExpeditionPacket`/3.5 national tax, drain —
  `drain_untagged`. Реальный 3.5-фикс: 1.2-only `CSUpdateNationalTaxRatePacket` (0xfff,
  сталкивался с `CSUnknownInstancePacket` при level-5 dispatch) заменён на 3.5
  `CSDominionUpdateNationalTaxRatePacket` (0x157, `{id u16, tax_rate i32}` как C#
  `CSDominionUpdateNationalTaxRatePacket.Read`); отрицательный rate трактуется как
  невалидный (684), запись убрана из `rust_only`-списка registry-теста.
- `systems::housing::lifecycle_tests`: **40 passed, 0 failed, 2 ignored** (было 4 падения).
  Drain — `drain_untagged`/`drain_untagged_ops`.
- `systems::npcs::howling_world_tests`: **0 passed, 0 failed, 11 ignored** (было 4 падения).
  4 data-теста (spawn/doodad JSON `instance_howling_abyss*` отсутствует или пустая
  заглушка в workspace) помечены `#[ignore]`.
- `systems::services::character_packets`: **8 passed, 0 failed** (было 4 падения). `body()`
  читает level-5 тело с `[4..]`; C->S запросы через `handle_plain_35`, drain —
  `drain_untagged`; refresh-in-character-list тело 9 нулей.
- `systems::quests::start_sources`: **4 passed, 0 failed** (было 4 падения). Drain —
  `drain_untagged`.
- `systems::housing::tests`: **21 passed, 0 failed** (было 5 падений). `drain_untagged`;
  ожидания `SCMyHousePacket` сверяются с 3.5 15-байтовым `my_house_packet`, layout
  `House.WriteHouseState` в lobby-тесте; реальный 3.5-фикс: `SCMyHouseRemovedPacket`
  (0xfff, отбрасывался соединением) заменён на `SCHouseRemovedPacket` (0x160, `u16 tl`)
  при демонтаже, продаже и смене владельца форта (C# 3.5 клиент вызывает `OnHouseRemoved`).
- `systems::npcs::schedule_item_session_tests`: **11 passed, 0 failed, 1 ignored**
  (было 5 падений). `CSTakeScheduleItemPacket` (0x13b) идёт через `handle_plain_35`.
- `systems::npcs::schedule_events`: **8 passed, 0 failed** (было 5 падений).
  `drain_untagged`; byte-exact кадры обновлены на level-5 с 3.5 opcodes
  `SCScheduledEventStartedPacket` 0x23d / `SCScheduledEventEndedPacket` 0x111.
- `systems::economy::premium_service_tests`: **11 passed, 0 failed, 1 ignored**
  (было 5 падений). Drain — `drain_untagged`.
- `systems::skills::cast_validation_tests`: **52 passed, 0 failed** (было 5 падений).
  Drain — `drain_untagged`.
- `systems::social::friend_flow_tests`: **5 passed, 0 failed** (было 5 падений).
  `send` переведён на `handle_plain_35`, drain — `drain_untagged`.
- `packets::world_objects::tests`: **5 passed, 0 failed** (было 5 падений). Тестовый
  `frame()` строит 4-байтовый level-5 заголовок, ожидаемые opcodes — 3.5
  (`0x178/0x0eb/0x210/0x202/0x294/0x10b/0x188/0x261/0x29e/0x065`).
- `packets::g2c::tests`: **7 passed, 0 failed** (было 5 падений). Hex-кадры переведены на
  `DD 05 op_lo op_hi`, refresh-in-character-list тело 9 нулей; NAT-порт в
  `X2EnterWorldResponse` — `37180 = 0x913C` (`3C 91`).
- `systems::skills::zone_buff_tests`: **8 passed, 0 failed, 1 ignored** (было 6 падений).
  `drain_untagged`; `body()` читает level-5 `[4..]`; `Pc::frame` через `handle_plain_35`.
- `models::item::item_tests`: **56 passed, 0 failed** (было 6+1 падений в `models::item::tests`
  и `item_tests`). Ожидания `Item.Write` обновлены под 3.5 (финальный
  `ChargeUseSkillTime` i64, 38-байтовый EquipItem blob с PISC-группами, 3.5 таблица
  длин detail body 0..12, 24-байтовый SummonMate DB blob, SummonSlave repair time при
  `slave_is_destroyed = 1`).
- `systems::social::expedition_rename_tests`: **8 passed, 0 failed, 1 ignored** (было 6
  падений). `send` переведён на `handle_plain_35`, drain — `drain_untagged`.
- `systems::services::shutdown`: **7 passed, 0 failed** (было 6 падений). `drain_untagged`
  (proxy `ChangeStatePacket` без тега `0x8000`), `notice_packet` `[4..]`.
- `systems::skills::cooldown_persistence_tests`: **9 passed, 0 failed, 1 ignored** (было 6
  падений). Drain — `drain_untagged`.
- `systems::skills::action_event_tests`: **38 passed, 0 failed** (было 6 падений). Drain —
  `drain_untagged`; `NpcDespawn` теперь проверяется через реальный 3.5 путь:
  `SpawnManager::try_queue_effect_despawn` (NPC как caster) + `check_respawns_tick`.
- `systems::social::achievement_flow_tests`: **18 passed, 0 failed** (было 2 падения).
  `drain_untagged`; entry snapshot тест идёт через 3.5 `CSNotifyInGameCompletedPacket`
  (`handle_plain_35`), а queued-refresh flush — через `CSNotifyInGamePacket`.
- `systems::skills::progress`: **13 passed, 0 failed** (было 7 падений). `drain_untagged`;
  `[6..]` → `[4..]`. Реальные 3.5-фиксы: `SCSkillLearnedPacket` теперь level-5 и пишет
  только `u32 skill_id` (как C# 3.5 `SCSkillLearnedPacket.Write`), убран мёртвый
  `SCSkillUpgradedPacket` (0xfff, соединение его дропало) и `ExpGain.upgraded_skills`;
  внутреннее обновление уровней навыков по ability level сохранено.
- `systems::quests::cinema_tests`: **20 passed, 0 failed, 1 ignored** (было 7 падений).
  Drain переведён на `drain_untagged`.
- `systems::npcs::cradle_dungeon_tests`: **0 passed, 0 failed, 25 ignored** (было
  8 падений). 8 тестов, читающих отсутствующие/пустые сгенерированные
  `instance_cradle_of_destruction` spawn/path-файлы, помечены `#[ignore]` (остальные 17
  уже были gated).
- `systems::npcs::spawn_tests`: **69 passed, 0 failed, 8 ignored** (было 8 падений).
  3 синтетических теста исправлены `drain_untagged`; 5 data-тестов помечены
  `#[ignore]` — в workspace нет `npc_spawns_10x.json`, а `main_world` spawn/doodad JSON
  являются пустыми заглушками.
- `systems::economy::craft_learning`: **9 passed, 0 failed, 2 ignored** (было 2
  падения). `error_pairs`/drain переведены на `drain_untagged`.
- `systems::economy::craft`: **bench_tests зелёные** (было 8 падений; drain на
  `drain_untagged`).
- `systems::skills::doodad_item_gate_tests`: **12 passed, 0 failed, 1 ignored** (было
  8 падений). `drain_untagged`; тест Red Dragon Egg строит синтетический
  `NpcSpawnerDef` (main-world босс 12411 → `EVENT_SPAWNER` 120194) вместо чтения
  пустого `main_world/npc_spawns.json`, покрытие механики сохранено.
- `systems::instances::tests`: **19 passed, 0 failed, 2 ignored** (было 8 падений).
  `body()` проверяет 4-байтовый level-5 заголовок и читает тело с `[4..]`.
- `managers::character::character_tests`: **23 passed, 0 failed, 13 ignored** (было 9
  падений). `drain_untagged`; `creation_request` использует 3.5 `ability::NONE` (13)
  для ability2/ability3; тест нового персонажа ожидает `(NONE, NONE)`.
- `systems::economy::renew_tests`: **14 passed, 0 failed, 1 ignored** (было 9 падений).
  Drain — `drain_untagged`.
- `systems::skills::handlers`: **19 passed, 0 failed, 1 ignored** (было 9 падений;
  `class_skill_authority_tests` и `ucc_item_authority_tests` переведены на
  `drain_untagged`).
- `systems::skills::glider_gate_tests`: **13 passed, 0 failed, 1 ignored** (было 9
  падений). Drain — `drain_untagged`.
- `systems::housing::placement_flow_tests`: **14 passed, 0 failed** (было 9 падений).
  Drain — `drain_untagged`.
- `systems::services::beauty_salon`: **9 passed, 0 failed, 1 ignored** (было 9 падений).
  Drain — `drain_untagged`; byte-exact тесты читают level-5 тело с `[4..]`.
- `systems::economy::item_security_tests`: **16 passed, 0 failed** (было 9 падений).
  Drain — `drain_untagged`.
- `systems::skills::packets_special`: **9 passed, 0 failed** (было 9 падений).
  `header()` обновлён на 4-байтовый level-5 заголовок `[0xdd,5,op_lo,op_hi]`.
- `systems::ai::flow_tests`: **68 passed, 0 failed, 1 ignored** (было 10 падений).
  `frame_ops` переведён на `drain_frames()` с разбором level-4 inflate и level-5
  `[2..4]`/`[4..]`; остальные drain — `drain_untagged`.
- `systems::services::music`: **21 passed, 0 failed, 2 ignored** (было 11 падений).
  `drain_untagged`; `note_loaded_packet` читает level-5 тело с `[4..]`.
- `systems::housing::access_tests`: **41 passed, 0 failed** (было 11 падений).
  Drain переведён на `drain_untagged`.
- `systems::skills::exp_recovery_tests`: **11 passed, 0 failed, 4 ignored** (было 11
  падений). In-memory compact-схема расширена 3.5-таблицами `SkillData::load`
  (`character_default_skills`, `characters`, `high_abilities`, `buff_swap_skills`,
  `skill_dynamic_effects` и колонки `default_skills`/`passive_buffs`/`buffs`).
- `systems::economy::shop_limits_tests`: **22 passed, 0 failed, 2 ignored** (было 11
  падений). Drain — `drain_untagged`.
- `systems::social::nation_tests`: **37 passed, 0 failed, 5 ignored** (было 11 падений).
  Реальный 3.5-фикс: `SCFactionSetRelationStatePacket` (0xfff) заменён на глобальный
  `SCFactionRelationListPacket` (0x148) broadcast при смене отношения и на
  `SCFactionRelationExpiredPacket` (0x28a) без broadcast-списка при истечении; тесты
  разбирают 3.5 relation-list строки.
- `systems::skills::handler_permission_tests`: **33 passed, 0 failed** (было 14
  падений). `drain_untagged`; in-memory схема `loaded_skill_sources` расширена
  3.5-таблицами/колонками `SkillData::load`.
- `systems::skills::tests`: **39 passed, 0 failed, 2 ignored** (было 16 падений).
  `frames()` переведён на `drain_frames()` с разбором level-4 `CompressedGamePackets`
  (inflate) и level-5 заголовка `[2..4]/[4..]`; остальные drain — `drain_untagged`.
- `systems::social::bounty_flow_tests`: **17 passed, 0 failed, 1 ignored** (было 16
  падений). `send` переведён на `handle_plain_35`, drain — `drain_untagged`.
- `systems::economy::cash_shop_tests`: **22 passed, 0 failed, 4 ignored** (было 16
  падений). `check` проверяет 4-байтовый level-5 заголовок; drain — `drain_untagged`.
- `systems::economy::econ_data_tests`: **40 passed, 0 failed, 3 ignored** (было 17 падений).
  `drain_untagged`; 3.5 `ItemTaskType::ChangeAutoUseAaPoint` = 115 (было 110),
  equipment detail blob в тесте собран в 3.5-раскладке (durability + PISC-группы).
- `systems::quests::quest_map`: **24 passed, 0 failed** (было 17 падений).
  `drain_untagged`; тестовая фикстура NPC копирует `spawner_id` заспавненного NPC
  (3.5 `NetUnit` PISC-поле spawner id).
- `systems::vehicles::slaves`: **52 passed, 0 failed** (было 18 падений).
  `summon_hull_overlap_tests` переведён на `drain_untagged`.
- `systems::quests::tests`: **102 passed, 0 failed, 24 ignored** (было 18 падений).
  `drain_untagged`; в byte-exact тестах обновлены 3.5 opcodes
  (`SCQuestContextFailedPacket` 0x0f0, `SCQuestRewardedByMailPacket` 0x01b,
  `SCQuestMailSentPacket` 0x012, `SCQuestUnitReqFailedPacket` 0x1d0,
  `SCDoodadCompleteQuestPacket` 0x11c) и уровень кадра 5.
- `systems::economy::mail_tests`: **41 passed, 0 failed, 2 ignored** (было 18 падений).
  `drain_untagged`; ожидания `CountUnreadMail` приведены к 3.5 (8 полей: totals +
  unread); `CSReturnMailPacket` зарегистрирован на 3.5 opcode 0x071 (был
  0x154/0xa3), native-return тест идёт через `handle_plain_35`.
- `systems::economy::auction_tests`: **47 passed, 0 failed** (было 19 падений).
  Drained untagged; `packets_layout` проверяет 3.5 opcodes; добавлен 3.5
  `AuctionLot.charge_percent` (1000, пишется после `PostDate`), `ClientAuctionLot`
  читает его, `WireItem::read` читает 3.5 `ChargeUseSkillTime` и 38-байтовые/переменные
  equipment PISC-детали; `Item.Write` ожидание в тесте обновлено, opcodes 3.5
  (`0x0e1/0x0bb/0x219/0x0ef/0x264/0x2b4`).
- `systems::housing::dominion`: **163 passed, 0 failed, 12 ignored** (было 19 падений).
  Drained untagged; реальный фикс: `SCDominionTaxBalanced` заменён на 3.5
  `SCDominionTaxChangedPacket` (0x079, +`balanced: bool`), тесты/нотификации обновлены.
- `systems::npcs::portal`: **26 passed, 0 failed, 5 ignored** (было 19 падений).
  `body`/packet tests — level-5 4-байтовый заголовок, drain untagged, `CSUsePortal`/
  `CSUseTeleport` через `handle_plain_35`; 3 теста `worldgates_tests` помечены
  `#[ignore = "legacy 1.2 data: ..."]` (в `app/Data/Portal/worldgates.json` только 24
  hand gates, сгенерированной секции 10.x в workspace нет).
- `systems::skills::skill`: **67 passed, 0 failed, 1 ignored** (было 22 падения).
  Drain нормализован до `drain_untagged`; `modifier_flow_tests::effects` читает
  `drain_frames()` и разбирает level-4 `CompressedGamePackets` (inflate) и level-5
  `SCUnitDamaged/HealedPacket`; `self_despawn_tests` проверяет hit в compressed/level-5.
- `systems::skills::buffs`: **36 passed, 0 failed, 6 ignored** (было 22 падения).
  Drain untagged; transform-at-max-stack сверяет `Buff.Stack` (а не число эффектов),
  срабатывает только на применении, достигшем капа, при переполнении без transform
  `OverwriteWith` обновляет тот же эффект; permanent refresh ранний возврат сохраняет
  timer generation; тесты переведены на стековую модель 3.5.
- `systems::social::dominion`: **48 passed, 0 failed** (было 23 падения). Drained
  `authority_tests.rs` переведён на `drain_untagged`; исправлен реальный дефект:
  `SCDominionNonPvPStartedPacket`/`StoppedPacket` отправлялись с opcode 0xFFF и
  отбрасывались — переведены на 3.5 `SCDominionNonPvpStartedPacket` 0x09B и
  `SCDominionNonPvpStoppedPacket` 0x2C4 (C# 3.5 `SCDominionNonPvpPackets.cs`), мёртвые
  константы `CDominionStartUnkPacket`/`SCDominionEndUnkPacket` удалены.
- `systems::economy::tests`: **39 passed, 0 failed, 1 ignored** (было 24 падения) —
  drain нормализован до `drain_untagged`/`drain_untagged_ops`.
- `systems::npcs::npc`: **102 passed, 0 failed, 8 ignored** (было 24 падения).
  В byte-exact тестах `packets.rs` `frame` строит 4-байтовый level-5 заголовок,
  ожидаемые opcode заменены на 3.5 `sc::*` константы; interaction-flow drain —
  `drain_untagged`; `death.rs` — untagged drain; synthetic `npcs` schema в `data.rs`
  получил 3.5 колонку `heir_level` (и значения в seed-строках).
- `systems::social::trial_flow_tests`: **42 passed, 0 failed, 1 ignored** (было 28
  падений). `send` переведён на `handle_plain_35`, все drain — на `drain_untagged`.
- `systems::economy::craft_store_tests`: **64 passed, 0 failed, 4 ignored** (было 29
  падений) — drain нормализован до `drain_untagged`/`drain_untagged_ops`.
- `world::session::zone_access_tests`: **40 passed, 0 failed** (было 29 падений).
  Drain нормализован до `drain_untagged` в `zone_access_tests.rs` и
  `zone_access_declarer_tests.rs` (warning_count/error frames), C->S
  `CSUsePortalPacket`/`CSUseTeleportPacket` диспатчатся через `handle_plain_35`.
- `systems::economy::trade_tests`: **39 passed, 0 failed** (было 37 падений). Drain
  нормализован до `drain_untagged`, `packets_layout` проверяет 4-байтовый level-5
  заголовок (`[0xDD,5,op_lo,op_hi]`, тело с `[4..]`), `SCTradeMadePacket` использует
  3.5 `task_type::TRADE` (47, не 48) и opcode 0x167 (0x16A — 1.2).
- `systems::social::duel`: **37 passed, 0 failed** (было 37 падений). Все C->S
  `CSChallengeDuelPacket`/`CSStartDuelPacket` диспатчатся через `handle_plain_35`,
  drain нормализован до `drain_untagged`.
- `systems::skills::effects`: **79 passed, 0 failed, 3 ignored** (было 38 падений).
  В `damage_pipeline_tests` и тестовых модулях `special::{misc,items,movement}` drain
  нормализован до `drain_untagged`/`drain_untagged_ops` (33 падения были из-за тега
  `0x8000` у `SCUnitDamagedPacket`/`SCUnitHealedPacket`/`SCErrorMsgPacket` и др.).
- `systems::instances::flow_tests`: **61 passed, 0 failed, 10 ignored** (было 49 падений).
  `body` переведён на 4-байтовый level-5 заголовок, `Pc::frame` — на `handle_plain_35`,
  drain — `drain_untagged`. Battlefield-тесты больше не ждут 1.2 `SCInstantGameStatePacket`
  и `SCInstantGameAddPointPacket` (в 3.5 их opcode 0xFFF, пакеты отбрасываются; C# 3.5
  `ApplyToBattlefield` отвечает только `SCAppliedToInstantGamePacket`). 6 тестов
  диалога каналов системных инстансов помечены `#[ignore = "legacy 1.2: ..."]`:
  `CSSelectSysInstanceChannelPacket`/`SC 0x206-0x207` не имеют 3.5 опкодов (0x13D занят
  `CSCancelTrialPacket`, C# 3.5 входит в канал 0 с TODO).
- `systems::social::flow_tests`: **70 passed, 0 failed, 4 ignored** (было 68 падений).
  В `GameServer` выделен общий `dispatch_raw` (тот же registry/rate-limit/reply-delay/flush
  путь), добавлен тестовый `handle_plain_35(conn, opcode, body)` — логический level-5
  C->S пакет без сборки шифрованного кадра. `Pc::send` и прямые вызовы в
  `social::flow_tests` переведены на него, `drain` нормализован до `drain_untagged`.
  Убрано устаревшее ожидание `SCFactionCreatedPacket` (в 3.5 opcode 0xFFF, пакет
  отбрасывается). Общие `flow_tests`-хелперы закрыли также `social::guild_flow_tests`
  (8) и `social::friend` (1) — всего 77 fixed.
- `systems::npcs::doodad`: **291 passed, 0 failed, 25 ignored** (было 78 падений).
  Во всех тестовых файлах doodad `drain` нормализован до `drain_untagged`;
  `packets::tests::body` переведён на 4-байтовый level-5 заголовок, ожидание
  `SCWorldInteractionSkillListPacket` обновлено на 3.5 0x1a8; `item_change::tests`
  переведены на `#[tokio::test]` (sqlx pool требует Tokio), фикстура эффекта получила
  3.5 `ApplicationMethod::Target`, добавлен cucumber-стек для option 1, тест
  `insufficient_materials` приведён к C# (проверяет неизменность фазы/сумки, а не
  результат `Skill.Use`); `CSCofferInteractionPacket` в тесте вызывается через
  зарегистрированный level-5 handler (пакет 3.5). `gather_tests`/`phase_tests`/
  `occupancy_tests`/`permission_tests`/`placement_tests`/`funcs::tests` закрылись
  нормализацией тега `0x8000`.
- `systems::services::commands`: **224 passed, 0 failed, 4 ignored** (было 79 падений).
  Нормализованы `drain` в harness/тестах (`drain_untagged`), `encode(...)[4..]` для
  level-5, 36-байтовый `SCAccountInfoPacket`; `/snow` переведён на 3.5
  `SCSnowingEverywherePacket` (0x032, было `SCOnOffSnowPacket` 0xFFF — пакет
  отбрасывался как invalid opcode), обновлены login-сессия и тесты; `packets::world`
  (2 падения) закрыт тем же `[4..]`-заголовком.
- `systems::vehicles::flow_tests`: **181 passed, 0 failed, 17 ignored** (было 83 падения).
  В `test_support.rs` добавлены `TestClient::drain_untagged`/`drain_untagged_ops`;
  `test_character` теперь задаёт `hp/max_hp/mp/max_mp = 1000` (смерть блокировала
  movement CC gate в 10+ тестах); ожидания действий переведены на 3.5 `ItemTaskType`
  (`RepairPets=57`, `MateDeath=58`, `Shipyard=59`, `RepairSlaves=75`; исправлены
  `vehicles::packets::item_task_type` и `shipyards::item_task`), обновлены 4-е поле
  `SCUnitPointsPacket`, 4-байтовые level-5 заголовки и тег drain. В `world/unit_state.rs`
  `NetUnitSpec` хранит `turret: Option<(f32, f32)>`: каждый 3.5 `Slave` — `TurretState`
  (как `Slave.ModelPostureType` в C#), причём late viewer получает сохранённый aim;
  `unit_state_35` обновлён под TurretState для всех slave.
- `systems::economy::item_effects_tests`: **102 passed, 0 failed, 1 ignored**
  (было 66 падений). Исправлено: нормализация тега `0x8000` в `TestClient::drain`
  для этого модуля; `read_wire_item` читает 3.5 `ChargeUseSkillTime` (i64) и разбирает
  PISC-группы деталей снаряжения (переменная длина, минимум 38 байт вместо слепого
  пропуска) — иначе `CSChangeMateEquipmentPacket`/`CSChangeSlaveEquipmentPacket`
  съезжали на 8 байт; фикстура `mate_pack_data` явно снимает FeatureSet bit 78 (в 3.5
  `DEFAULT_FSET` он включён); тест каста регейда использует 3.5 `ItemEnchantRatio`;
  ожидание ролла синтеза учитывает, что `NextInt64(1)` не делает бросок.
- `cargo_flow_tests::failed_recovery_keeps_glider_and_cargo_then_retries_with_the_same_ids`
  адаптирован к живому персонажу: после сдачи трейд-пака обратно надевается глидер
  (`reequip_previous_glider`), тест переносит его в сумку перед следующей одеждой.
- Зависание `deterministic_socketing_cast_consumes_a_single_unit_stack` устранено
  (self-deadlock `inv.holder_of_any` под локом сумки в `deterministic_socket_equipment`).
- Компиляция lib-тестов зелёная (`cargo test -p aaemu-game --lib --no-run`).

## Падающие модули

Нет: полный `cargo test -p aaemu-game --lib` — **5295 passed, 0 failed, 554 ignored**.
Ignored — это гейты по внешним данным (`AAEMU_COMPACT_DB`, `AAEMU_GAME_PAK`,
`AAEMU_TEST_MYSQL`, `AAEMU_CLIENT_DATA`), отсутствующим в workspace сгенерированным
spawn/doodad/JSON-файлам и помеченные legacy 1.2 тесты (`0xFFF` пакеты и т.п.).

## Классы причин (по выборке падений)

1. **Тег `0x8000` уровня-5 в `TestClient::drain`.** Ожидания старых тестов используют
   `sc::*`/числовые 3.5-опкоды без тега (например, `no 0x0fe in [80fe]`, `[32804]` vs
   `36`). Нужна локальная нормализация, как в `item_effects_tests`.
2. **Литеральные 1.2-опкоды/заголовки.** `packets::world`/`packets::world_objects`: старые
   4-байтовые заголовки `[221, 1, ...]` вместо `[221, 5, ...]`.
3. **3.5-структуры/поля в ожиданиях тестов.** Часть исправлена в `920a700` и этом срезе
   (`CountUnreadMail` 8 полей, `ExpeditionMember`, `FeatureSet` 26 байт, `gem_ids` 22,
   `Item.charge_use_skill_time`); в `item_effects_tests` — `ItemEnchantRatio`, bit 78.
4. **Поведение/фикстуры 3.5, ещё не адаптированные.** Например,
   `systems::vehicles::flow_tests::boat_summon_point_slightly_above_the_sea_surface_is_accepted`
   ожидает `INVALID_SUMMON_LOCATION`, `systems::npcs::doodad::funcs::tests` — старые
   формы пакетов, `systems::social::duel`/`flow_tests` — старые ожидания ответов/ошибок.
   Портировать под 3.5 или явно помечать `#[ignore = "legacy 1.2: ..."]` по одному тесту.
5. **Найденные реальные дефекты.** Дедлок одиночного стека (`deterministic_socket_equipment`,
   исправлен) и неполное чтение 3.5 `Item.Write` в `read_wire_item` (исправлено в этом срезе).

## Следующий шаг

M6.1 закрыта (lib-тесты зелёные). Далее по BACKLOG — M6.2 (3.5 packet-registry parity fixture
против `AAC3500 GameNetwork.cs`), M6.3 (ratchet покрытия опкодов), M6.4 (`cargo fmt --check`,
`cargo clippy -D warnings`), затем E2E M7.

## M6.2 — packet-registry parity (3.5)

- Генератор `rust/tools/opcode_coverage/gen_registry_fixture.py` снимает таблицу
  `RegisterPacket` из C# 3.5 (`GameNetwork.cs` + `CSOffsets.cs`) в
  `rust/crates/aaemu-game/tests/fixtures/csharp_game_network_registry_35.tsv`
  (291 регистрация: 264 level-5, 22 level-2 proxy, 5 level-1; `0xfff` пропущен как в C#).
- Тест `packets::tests::registry_matches_csharp_game_network_35` (заменил legacy-1.2 тест)
  сверяет каждую Rust-регистрацию по `(level, opcode, class)` и запрещает недокументированные
  расхождения. 7 native 3.5-client пакетов, которых нет в `GameNetwork()` C# 3.5, перечислены
  явно с причинами (0x021, 0x034, 0x0ee, 0x118, 0x18c, 0x18d, 0x19c).
- Найденные и исправленные реальные расхождения уровня: housing-пакеты
  (`CSConstructHouseTaxPacket`…`CSBuyHousePacket`), `services` (`CSRollDicePacket`,
  `CSExitBeautySalonPacket`, `CSBeautyshopDataPacket`, `CSExpressEmotionPacket`,
  музыкальные пакеты) и `CSResurrectCharacterPacket` регистрировались на level 1 вместо
  level 5 — 3.5-клиент шлёт их на level 5. `CSTeleportEndedPacket`/`CSHangPacket` получили
  канонические 3.5-имена C# (`CSSpawnCharacter2Packet`/`CSUnitAttachedPacket`, opcode 0x089/0x131).
- Полный lib: **5296 passed / 0 failed / 553 ignored**; интеграционные сьюты, `aaemu-login`
  и `aaemu-commons` зелёные.

## M6.3 — ratchet покрытия опкодов

- S->C ratchet `tools/opcode_coverage/sc_usage.py --check` (тот, что вызывает `cargo xtask ci`)
  переведён на 3.5-базу: `sc_baseline.json` обновлён до 3.5 (`sc_opcodes=815`, `typeless=279`,
  `never_sent=51`), отчёты `sc_sent.json`/`sc_sent.md` перегенерированы, заголовки скриптов
  обновлены с 1.2 на 3.5. `python -m unittest test_sc_usage` — 7/7.
- C->S ratchet для 3.5: `tools/opcode_coverage/cs_unported_35.tsv` перечисляет 31 регистрацию
  C# 3.5 `GameNetwork()`, ещё не портированную в Rust; `registry_matches_csharp_game_network_35`
  падает, если появилась новая непортированная регистрация вне baseline (список может только
  сокращаться по мере портирования). Parity-тест по-прежнему запрещает недокументированные
  расхождения `(level, opcode, class)`.
- Полный lib: **5296 passed / 0 failed / 553 ignored**; интеграционные сьюты, `aaemu-login`,
  `aaemu-commons` зелёные.

## M6.4 — fmt / clippy

- `cargo fmt --all` применён (221 файл; `cargo fmt --all -- --check` зелёный).
- `cargo clippy -p aaemu-login -p aaemu-game -- -D warnings` зелёный. Исправлено 80 замечаний:
  убраны неиспользуемые импорты `LEVEL_PLAIN`/`LEVEL_ENCRYPTED`/`DateTime`/`attach_point`,
  `?`-оператор в `aaemu-commons::mysql::parse_schema_grant` и `item_change`, `is_multiple_of`
  в `net::crypto`, `Entry` API в `character_templates`, `flatten`/`enumerate` в
  `Character::write` и `unit_state`, убраны лишние `mut`, `drop` не-Drop замыкания в
  `aaemu-physics::probe`, `too_many_arguments` помечены в `skills::ext`.
- Полный lib: **5296 passed / 0 failed / 553 ignored**; интеграционные сьюты, `aaemu-login`,
  `aaemu-commons`, `aaemu-physics` зелёные; S->C ratchet OK.

## M7.1b — headless 3.5 TCP client и реальный `aaemu-login`

- `aaemu-testclient/src/login.rs` переведён на 3.5 C2L/L2C (opcodes и тела `ACJoinResponse`/`ACAuthResponse`/`ACWorldList`/reconnect).
- Новый `aaemu-testclient/src/game35.rs`: `X2EnterWorld` (34-byte 3.5 body), StoC-декодер S->C level-5 с Crc8, разбор `X2EnterWorldResponse` (294 байта, RSA-1024 public key), `CSAesXorKey_05` с pre-key нулевым состоянием, AES-128-CBC + XOR level-5 C->S кадры.
- `aaemu-testclient/tests/login_game_tcp_35.rs`: реальный `aaemu-login` (mock `AuthBackend`), реальный `GameServer` login link + TCP listener, headless клиент проходит auth → world list → world cookie → `X2EnterWorld` → `X2EnterWorldResponse` → `CSAesXorKey_05`.
- **Реальный 3.5-фикс:** `net/listener.rs::write_frames` писал level-5 S->C кадры без `StoCEncrypt`/Crc8 на быстром пути (шифровался только `write_batch`); введён `encode_wire_frame` для обоих путей, обновлены `flow_tests::tcp_session_roundtrip` и `net::listener::tests`.
- 7 legacy 1.2 unit-тестов `aaemu-testclient` помечены `#[ignore]` (M7.1c).
- Проверки: `aaemu-game` lib 5297/0/553, все 32 интеграционных сьюта, `aaemu-login`, `aaemu-commons`, `aaemu-testclient --lib` 81/0/7 ignored, новый E2E 1/0, fmt/clippy, S->C ratchet OK.

## M7.1c — миграция 7 legacy unit-тестов `aaemu-testclient` на 3.5

- `game/state.rs::read_character`: разбор 3.5 `Character.Write` (`heir_exp`, `validFlags` + `Inventory_Equip`, packed `ItemFlags`, `ChargeUseSkillTime`, `LocalLaborPower`, `HighAbilityRsc`); `observe` для `X2EnterWorldResponse` без 1.2 `gm`.
- `scenario/portal.rs::read_portal`: читает 3.5 `isFavorite`.
- `game/batch.rs`: 3.5 тело `X2EnterWorldResponse` (294 байта: 28 + 256 ключевых + 10).
- `record.rs` и `compressed_batch_tests.rs`: 3.5 opcode `SCReconnectAuthPacket = 0x13a` и тело `X2EnterWorldResponse` 3.5.
- `scenario/script/tests.rs`, `scenario/music.rs`: 3.5-тела пакетов в level-1 кадрах legacy-harness'а.
- `scenario/control_character_tests.rs`: фикстура двух персонажей строится 3.5-писателем; добавлен тест `X2EnterWorldResponse` 3.5.
- `cargo test -p aaemu-testclient --lib`: **89 passed / 0 failed / 0 ignored**.
