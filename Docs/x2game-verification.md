# Сверка имён, опкодов и структур пакетов по `skills/x2game`

Источник — только `../skills/x2game`:
- `analysis/x2game.i64` (IDA Pro 9.4, 67 881 функция; копия открывалась batch-скриптами);
- `baseline/x2game.unpacked.dll` (клиент ArcheAge Classic 3.5, `aac35@16055`, `3.5.0.0`, binNext).

## Метод

1. Из IDA-базы извлечены RTTI-vftable всех классов `*Packet` — **1048 уникальных классов**.
2. Для каждого класса найден конструктор/фабрика, устанавливающая поле `opcode` по смещению
   `+8` объекта пакета (`*(_DWORD *)(this + 8) = N`), через Hex-Rays псевдокод. Уверенно
   извлечено **520 опкодов** (224 CS + 282 SC + 14 прочих).
3. Опкоды сверены с таблицами `opcodes.rs` (и `aaemu-login/src/packets/c2l.rs`).
4. Структуры ключевых лобби-пакетов сверены по сериализаторам из vftable (slot 2) и
   вызываемым ими функциям (`sub_3C41E210`, `sub_3C41DBD0`, `sub_3C41DC60`, `sub_3C48DF50`,
   `sub_3C48DE90`, `sub_3C48CEC0`, `sub_3C48E4A0`, `sub_3C4C7AB0`, `sub_3C417560` и др.).

## Исправленные опкоды (C# `AAC3500` → клиент `skills/x2game`)

### C2G

| Имя | C# 3.5 | x2game |
|---|---|---|
| `CSAllowRecoverPacket` | `0x01D` | **`0x16F`** |
| `CSHangPacket` | `0xFFF` | **`0x131`** |
| `CSListSpecialtyGoodsPacket` | `0xFFF` | **`0x19C`** |
| `CSRequestSecondPasswordKeyTablesPacket` | `0xFFF` | **`0x118`** |
| `CSTeleportEndedPacket` | `0xFFF` | **`0x089`** |

### G2C

| Имя (клиент) | C# 3.5 | x2game |
|---|---|---|
| `SCNotifyUIMessagePacket` | `0x214` (`SCNotifyUiMessagePacket`) | **`0x15D`** |
| `SCUiMessageNoticePacket` | — (0x15D числился как `SCResultRestrictCheckPacket`) | **`0x214`** |
| `SCMoneyAmountPacket` | — | **`0x03F`** |
| `SCOtherTradeMoneyPutupPacket` | `0x03F` | **`0x0A6`** |
| `SCQuestAcceptConditionalPacket` | `0xFFF` (`SCQuestContextAcceptConditionalPacket` = 0x139) | **`0x139`** |
| `SCQuestUnitReqFailedPacket` | `0xFFF` | **`0x1D0`** |
| `SCRacingResultPacket` | `0xFFF` (`SCRaceResultPacket` = 0x233) | **`0x233`** |
| `SCShowCommonFarmPacket` | `0xFFF` (`SCShowCommonFarmShapePacket` = 0x241) | **`0x241`** |
| `SCSpecialtyGoodsListPacket` | — | **`0x006`** |
| `SCSpecialtyGoodsPacket` | `0x006` | **`0x06E`** |
| `SCRepreSentCharacterPacket` | `0x192` (`SCRepresentCharacterPacket`) | **`0x259`** |
| `SCWorldInteractionCanceledPacket` | `0xFFF` (`SCCancelWorldInteractionPacket` = 0x08E) | **`0x08E`** |
| `SCChatSpamConfigPacket` (клиентское имя) | `SCChatSpamDelayPacket` = `0x2D6` | `0x2D6` (подтверждено) |
| `SCSiegeZoneConfigPacket` (клиентское имя) | `SCTaxItemConfig2Packet` = `0x229` | `0x229` (подтверждено) |

Также подтверждены клиентские имена без префикса `SC`:
`CharacterListPacket` (0x076), `CharacterStatePacket` (0x17E), `UnitStatePacket` (0x204),
`SkillStartedPacket`/`SkillEndedPacket`/`SkillStoppedPacket`.

### Логин (C2L, `aaemu-login`)

Проверено по конструкторам `CA*Packet` (поле `+8`):

| Опкод | Класс клиента | Было в Rust-порте |
|---|---|---|
| `0x001` | `CARequestAuthPacket` | `CA_REQUEST_AUTH` |
| `0x002` | `CARequestWebAuthPacket` | `CA_REQUEST_WEB_AUTH` (было ошибочно `CA_REQUEST_AUTH_TENCENT`) |
| `0x003` | `CARequestAuthTencentPacket` | `CA_REQUEST_AUTH_TENCENT` (было ошибочно `CA_REQUEST_AUTH_GAME_ON`) |
| `0x004` | `CARequestAuthGameOnPacket` | `CA_REQUEST_AUTH_GAME_ON` (было ошибочно `CA_REQUEST_AUTH_XML`) |
| `0x005` | `CARequestAuthTrionPacket` | `CA_REQUEST_AUTH_TRION` |
| `0x006` | `CARequestAuthMailRuPacket` | `CA_REQUEST_AUTH_MAIL_RU` |
| `0x007` / `0x008` | `CAChallengeResponsePacket` / `...2Packet` | верно |
| `0x009` | `CAOtpNumberPacket` | верно |
| `0x00b` | `CAPcCertNumberPacket` | верно |
| `0x00c` | `CAListWorldPacket` | верно |
| `0x00d` | `CAEnterWorldPacket` | верно |
| `0x00f` | `CARequestReconnectPacket` | верно |
| `0x010` | `CARequestAuthPlaywithPacket` | `CA_REQUEST_AUTH_PLAYWITH` (было не было) |

L2C-опкоды (`AC*`) подтверждены конструкторами: `ACJoinResponse` 0, `ACAuthResponse` 3,
`ACEnterOtp` 5, `ACShowArs` 6, `ACEnterPcCert` 7, `ACWorldList` 8, `ACWorldQueue` 9,
`ACWorldCookie` 10, `ACEnterWorldDenied` 11, `ACLoginDenied` 12, `ACAccountWarned` 13.

### Логин C2L — тела по `x2game` (M5.52)

Бинарный сериализатор пакета — слот 2 vtable пакета. Строки и массивы байт в нём пишутся
через `+448` с `u16`-префиксом длины (`u16 len` + байты); для строк длина — фактическая
(`XlStringSize`), для массивов — передаваемая константа. Сверено с C# 3.5:

- `0x001 CARequestAuthPacket` → `sub_3C039570`: `u32 pFrom, u32 pTo, u8 svc, bool dev,
  string account (≤74), bytes mac (8), bytes mac2 (8), u64 cpu` — совпадает с Rust/C#.
- `0x002 CARequestWebAuthPacket` → `sub_3C039C20`: то же тело, `string auth (≤2047)`.
  Rust: `CA_REQUEST_WEB_AUTH` + `CaRequestWebAuth`, обработчик запускает Korea-flow (C# 3.5
  регистрирует это же тело под именем `CARequestAuthTencentPacket` на 0x002).
- `0x003 CARequestAuthTencentPacket` → `sub_3C039830`: `u32 pFrom, u32 pTo, bool dev,
  u32 qqno, u16 len, bytes sig (128), bytes key (16), bytes mac (8), u8 worldId,
  string netbarSig`; все три массива с `u16`-префиксом длины. C# 3.5
  `CARequestAuthGameOnPacket` читает их фиксированными (128/16/8 без префикса) — расхождение
  C#-порта, его обработчик no-op. Rust: `CaRequestAuthTencent` (`l_bytes_sized`), обработчик no-op.
- `0x004 CARequestAuthGameOnPacket` → `sub_3C0392C0`: `u32 pFrom, u32 pTo, bool dev,
  bytes mac (8), string param (≤1023), string si (≤15)`; XML-тикет в `param`. C# 3.5
  `CARequestAuthPacket_0x004` читает `mac` как `ReadBytes()` (`u16`-префикс) и парсит XML.
  Rust: `CaRequestAuthGameOn` + `parse_auth_ticket`, обработчик `PasswordAuthFlow` с
  `Password::from_sha256_hex`.
- `0x010 CARequestAuthPlaywithPacket` → `sub_3C0396E0`: `u32 pFrom, u32 pTo, bool dev,
  bytes mac (8), u8 worldId, string id (≤15), bytes otp (16, NUL-паддинг)`. Rust:
  `CaRequestAuthPlaywith` (OTP скрыт в `Debug`, строки декодируются с trim NUL); обработчика
  в C# 3.5 нет — Rust логирует и игнорирует. `sub_3C039B50` (слот 6 vtable) — не бинарный
  вариант.

Тесты: `packets::c2l::tests::registered_packets_decode` (0x002/0x003/0x004/0x010),
`network::login::tests::factory_c2l_packet_table_has_unique_type_ids`;
`cargo test -p aaemu-login` — 272 lib + 2 bin + 13 network (18 MySQL ignored); clippy ok.

## Сверка структур

### `SCInitialConfigPacket` (0x03D) — сериализатор `sub_3C41E210`

Поля клиента: `host` (string), **`fset` — 26 байт**, `count: i32` (≤100) + `count × i32 code`,
`initLp: i32`, 7 булевых `canPlaceHouse/canPayTax/canUseAuction/canTrade/canSendMail/canUseBank/canUseCopper`,
`secondPasswordMaxFailCount: u8`, `idleKickTime: i32`, `enable: bool`, `pcbang: u8`,
`premium: u8`, `maxch: u8`, `honorPointDuringWarPercent: u16`, `uccver: u8`, `memberType: u8`.

Найдено и исправлено: `FeatureSet` в Rust был 11-байтовым от 1.2; в 3.5 — **26 байт**
(дефолт `7F 37 1E 32 79 09 7D CB 37 4C 03 D6 E4 C6 74 1E 02 E4 ED 4F BB DD 3E 00 03 00`,
`FeaturesManager.Initialize()` ставит `itemSecure=false`, `dwarfWarborn=true` и т.д.).
Остальные поля `SCInitialConfig` совпадают.

### `SCAccountInfoPacket` (0x1F9) — `sub_3C40E8D0`

`payMethod: i32`, `payLocation: i32`, `payStart: i64`, `payEnd: i64`, `realPayTime: i64`,
`buyPremiumCount: i32` — совпадает с Rust/C#.

### `SCTrionConfigPacket` (0x08A) — `sub_3C48CEC0`

Клиент: `activate: bool`, затем **4 строки**: `platformUrl`, `commerceUrl`, `wikiUrl`, `csUrl`.
C# 3.5 писал `authUrl`, `platformUrl`, `commerceUrl`, `csUrl` (без `wikiUrl`). Количество и
формат полей совпадали (bool + 4 string), но смысл/порядок URL отличался. В Rust поля
переименованы под клиент и добавлен `wiki_url` (в `TrionConfig` тоже).

### `SCChatSpamConfigPacket` (0x2D6) — `sub_3C48DF50` + `sub_3C48DE90`

`version: u8`, `reportDelay: u16`, 17 × `chatTypeGroup: u8`, 17 × `chatGroupDelay: f32`,
`whisperChatGroup: u8`, `applyConfig` (1 байт), `detectConfig` (19 байт) — совпадает с
исправленной 3.5-раскладкой Rust/C# (C# класс называется `SCChatSpamDelayPacket`).

### `SCLevelRestrictionConfigPacket` (0x263) — `sub_3C48E4A0`

5 × `u8` (`searchLevel`, `bidLevel`, `postLevel`, `trade`, `mail`) + **17** × `limitLevels: u8` —
совпадает.

### `SCAccountAttributeConfigPacket` (0x070) — `sub_3C41BD70`

3 × `bool` (`used`) — совпадает.

### `SCGetSlotCountPacket` (0x266), `SCGameRuleConfigPacket` (0x279),
`SCInGameShopConfigPacket` (0x14F), `SCTaxItemConfigPacket` (0x0B8),
`SCSiegeZoneConfigPacket` (0x229)

- `SCGetSlotCount`: `u8 sc` — совпадает.
- `SCGameRuleConfig`: `indunCount: i32` + `[type: u16, pvp: bool, duel: bool]`;
  `conflictCount: i32` + `[type: u16, peaceMin: i32]` — совпадает.
- `SCSiegeZoneConfig` (C# `SCTaxItemConfig2Packet`): `count: i32`, `count × [type: u16,
  declareDominion: bool]` — структура совпадает, но **имя класса в клиенте другое**.
- `SCTaxItemConfig`: `convertRatioToAAPoint: u64` — совпадает.
- `SCInGameShopConfig` (`sub_3C41A290`): `u8 ingameshopvers`, `u8 secondpricetyp`,
  `bool askbuylaborpow` (`vtable +240`); в Rust третье поле исправлено с `u8` на `bool`
  (`write_bool`), тест лобби обновлён.

### `SCEnsembleSuggestedPacket` (0x0B2) — `sub_3C410D40`

Один `BC unitId` (3 байта через `+408/+416`). В Rust добавлен в `packets/world.rs`,
байтовый тест — в `small_packets_are_byte_exact` (`0x010203` → `03 02 01`).

### `SCDiceBidRuleChangedPacket` (0x01C) — `sub_3C4136A0`

`u32 teamId, u32 type, u8 newKind`; опкод подтверждён functor helper offset `232`
(`(232 - 8) / 8 = 28 = 0x1C`). Константа в `opcodes.rs` переименована из
`SCDiceBidRuleChangePacket` в `SCDiceBidRuleChangedPacket`, структура добавлена в
`systems/social/packets/team.rs`; тест в `small_team_packets_are_byte_exact`.

### `SCToggleBeautyshopResponsePacket` (0x02D) — `sub_3C4D0520`

Один `bool isToggle` (`vtable +240`); опкод подтверждён конструктором `sub_3C46D390`
(`45`). В Rust добавлен в `packets/world.rs` под именем x2game; устаревшая константа
`SCToggleBeautyShopResponsePacket` удалена, тест в `small_packets_are_byte_exact`
(`true` → `01`, `false` → `00`).

### `SCIncreasedFavoritePortalLimitPacket` (0x205) — `sub_3C41A330`

Один `u32 amount` (`vtable +152`); структура `SCIncreasedFavoritePortalLimitPacket { amount: u32 }`
добавлена в `packets/world.rs`, байтовый тест в `small_packets_are_byte_exact`
(`0x11223344` → `44 33 22 11`).

### `SCCharBriefPacket` (0x168), `SCCharacterDeletedPacket` (0x2A7), `SCCancelCharacterDeleteResponsePacket` (0x183)

- `SCCharBriefPacket` (`sub_3C48B640`): `u32 charId` (опциональное поле `+40`, в 3.5 всегда
  присутствует), `string name` ≤128, `u8 race`; в Rust `g2c_misc.rs` уже совпадает.
- `SCCharacterDeletedPacket` (`sub_3C411180`): `u32 type, string name` ≤128; в Rust
  `packets/world.rs` уже совпадает, добавлен байтовый тест
  `character_id=0x11223344, name="N"` → `44 33 22 11 01 00 4E`.
- `SCCancelCharacterDeleteResponsePacket` (`sub_3C40DEA0`): `u32 type, u8 deleteStatus`;
  в Rust `packets/world.rs` уже совпадает.
- Удалены устаревшие алиасы `SCCharacterBriefPacket` и `SCCharacterDeleteCanceledPacket`;
  таблица `0x168` → `SCCharBriefPacket`, `0x183` → `SCCancelCharacterDeleteResponsePacket`.

### `SCNuonsArrowMsgPacket` (0x118) — `sub_3C4C23F0`

`u16 type`, `string shooter` (max 128), `u32 type2`; конструктор `sub_3C4680C0` задаёт
опкод `280 = 0x118`. Структура `SCNuonsArrowMsgPacket { type_: u16, shooter: String, type2: u32 }`
добавлена в `packets/world.rs`, байтовый тест в `small_packets_are_byte_exact`
(`0x1234, "A", 0x11223344` → `34 12 01 00 41 44 33 22 11`). Устаревший алиас
`SCTrialCancledPacket` удалён (рабочий `SCTrialCanceledPacket` и его тест уже есть).

### `SCFamilyExpChangeNotifyPacket` (0x091) — `sub_3C4167D0`

`u32 familyId`, `u32 type`, `u32 level`, `u32 exp`. Структура
`SCFamilyExpChangeNotifyPacket { family_id, type_, level, exp }` добавлена в
`systems/social/packets/family.rs`, байтовый тест в `family_packets_are_byte_exact`
(`1, 2, 3, 4` → четыре little-endian `u32`).

### `SCFamilyInfoSetPacket` (0x056) — `sub_3C416850`, `SCFamilyNameChangeNotifyPacket` (0x129) — `sub_3C416DA0`

- `SCFamilyInfoSetPacket`: `u32 familyId, u32 level, u32 exp, string name` ≤256,
  `string content1` ≤1024, `string content2` ≤1024, `u32 type, u32 incMemberCount,
  u64 changeNameTime`; добавлен в `family.rs`, тест в `family_packets_are_byte_exact`.
- `SCFamilyNameChangeNotifyPacket`: `string changeName` ≤256; добавлен в `family.rs`,
  тест в `family_packets_are_byte_exact`.

### `SCFamilyChangeMemberLevelPacket` (0x0D6) / `SCFamilyChangeMemberRolePacket` (0x09C)

- `SCFamilyChangeMemberLevelPacket` (`sub_3C4166E0`): `u32 familyId, u32 type, u8 level,
  u8 heirLevel`; в Rust добавлен в `family.rs` (имя константы обновлено с
  `SCFamilyMemberLevelChangePacket`).
- `SCFamilyChangeMemberRolePacket` (`sub_3C416760`): `u32 familyId, u32 type, u32 value`;
  в Rust добавлен в `family.rs` (имя константы обновлено с `SCFamilyMemberRoleChangePacket`).
- Тесты в `family_packets_are_byte_exact`.
- Удалён устаревший алиас `SCCharacterDeleteResponsePacket` (`0x2a2`); таблица →
  `SCDeleteCharacterResponsePacket` (структура и тест уже были).

### `SCFestivalZoneStatePacket` (0x040) / `SCWorldRayCastingResultPacket` (0x24E)

- `SCFestivalZoneStatePacket` (`sub_3C413960`): один `u16 type`; добавлен в
  `packets/world.rs`, тест в `small_packets_are_byte_exact` (`0x1234` → `34 12`).
- `SCWorldRayCastingResultPacket` (`sub_3C4D51F0`, конструктор `sub_3C46F670` → `590 =
  0x24E`): `i32 id`, затем `sub_3C48DA30` (`i64 x, i64 y, f32 z`), `string text` max 511;
  константа переименована из `SCWorldRaycastingResultPacket`, структура добавлена в
  `packets/world.rs`, тест в `small_packets_are_byte_exact`.
- Удалён устаревший алиас `SCNationShowRenameUiPacket` (`0x28c`); таблица →
  `SCNationShowRenameUIPacket` (структура и тест уже были).

### `SCWorldAimPointPacket` (0x174) — `sub_3C4C8370` → `sub_3C48DBE0`

Конструктор `sub_3C4BA3B0` задаёт `372 = 0x174`; константа переименована из
`SCWorldAimpointPacket`. Формат variant-зависимый по ведущему `u8 type`:
- `type == 0`: `i64 cx, i64 cy, f32 cz, f32 radius`;
- `type == 1`: `f32 bx, by, bz, bw`, `i64 cx, cy`, `f32 cz`, `f32 sx, sy, sz`;
- `type == 2` или `3`: `i64 cx, cy`, `f32 cz, ax, ay, az, radius, halfHeight`;
- иначе: только `u8 type`.
В Rust добавлены `WorldAimPointKind` и `SCWorldAimPointPacket { kind }` в
`packets/world.rs`; тесты всех ветвей в `small_packets_are_byte_exact`.

### `SCHouseRotatedPacket` (0x15B) / `SCHousingDecoLimitExpandedPacket` (0x0A4)

- `SCHouseRotatedPacket` (`sub_3C419AB0`): `BC objId` (3 байта) + `f32 zRot`; добавлен в
  `packets/world.rs`, тест в `small_packets_are_byte_exact`.
- `SCHousingDecoLimitExpandedPacket` (`sub_3C419F30`): опциональный `u16 houseId` через
  `+40` (в 3.5 всегда присутствует) + `u32 count`; добавлен в `packets/world.rs`, тест в
  `small_packets_are_byte_exact`.

### `SCAntibotPunishPacket` (0x10D) — `sub_3C41BFE0`

`u16 size` (максимум буфера клиента, `+128`), затем `data` как length-prefixed строка через
`+440/+448` (`u16 dataLen` + байты; на клиенте `dataLen <= size`). В Rust добавлен
`SCAntibotPunishPacket { size: u16, data: Vec<u8> }` в `packets/g2c_misc.rs`; writer пишет
`size`, затем `u16 dataLen` + `data`; тест `antibot_punish_is_size_and_sized_data`.

### `SCIndunDirectTelPacket` (0x23F) — `sub_3C41A350`

`string invitorName` (max 128), `u32 type`, `BC id` (3 байта), `u32 indunZoneKey`,
`u32 portalZoneKey`. Добавлен в `packets/world.rs` (`SCIndunDirectTelPacket`), байтовый тест
в `small_packets_are_byte_exact`.

### `SCExpdWarHistoriesPacket` (0x02A) — `sub_3C41C8E0`

`i32 count` (кламп 30), затем `sub_3C86ED30` строки [`ExpeditionWarHistory`] (тот же
row-сериализатор, что у `SCExpeditionWarHistoriesPacket` 0x03B, но count здесь `i32`, а не
`u8`). Добавлен в `systems/social/packets/expedition.rs`, тест в
`expedition_packets_are_byte_exact` (2 строки и кламп 31 → 30).

### `SCAuctionSoldRecordSearchedPacket` (0x075) — `sub_3C40F8D0`

`u32 type`, `u8 kind`, затем ровно 14 фиксированных строк `sub_3C488970`: `u32 field1,
u32 field2, u64 bidMoney, u64 minCopper, u64 maxCopper, u32 count, u8 flags, u64 avgCopper`
(45 байт). Константа переименована из `SCAuctionSoldRecordPacket`; структуры
`AuctionSoldRecord` и `SCAuctionSoldRecordSearchedPacket` добавлены в `auction_packets.rs`,
тест `auction_sold_record_searched_matches_x2game`.

### Sensitive / Resident / Protect (M5.83)

- `SCProtectSensitiveOperationResultPacket` (`0x17D`, `sub_3C4C3470`, init `381`):
  `u8 protectSensitive, u32 remainTime`; константа переименована из
  `SCProtectSensitiveOperationPacket`.
- `SCResidentBalanceInfoPacket` (`0x239`, `sub_3C4C4DB0`, init `569`):
  `u16 type1, u32 type2, u32 memberCount, u32 point, u32 zonePoint, u64 charge`.
- `SCResidentMapPacket` (`0x1C6`, `sub_3C4C4E70`, init `454`): `u16 type, u8 option`.
- `SCSensitiveOperationVerifyUrlPacket` (`0x1BE`, `sub_3C4CC0D0`, init `446`):
  `u32 seqNum, string url` ≤4095.
- `SCSensitiveOperationVerifySuccessPacket` (`0x140`, init `320`): пустое тело (`slot 2 =
  nullsub`).
- Все добавлены в `packets/g2c_misc.rs`, тест
  `sensitive_resident_and_protect_packets_match_x2game`.
- `SCResidentInfoListPacket` (`0x0C9`, `sub_3C4C75E0`, init `201`): `i32 total`, `i32 count`
  (кламп 100), `bool final`, затем `count ×` строк `sub_3C4C75E0`: `u16 type1, u32 point,
  u64 charge, u32 type2`; добавлен в `packets/g2c_misc.rs`, тест
  `sensitive_resident_and_protect_packets_match_x2game`.
- `SCInstantGameUnearnedWinPacket` (`0x171`, `sub_3C41AB80`): `u32 remainTime`;
  `SCInstantGamePickShipCountPacket` (`0x2B8`, `sub_3C41A9B0`): `u32 pickShipCount`;
  оба добавлены в `packets/g2c_misc.rs`, байтовые проверки в том же тесте.

### `SCRebuildHouseTaxInfo` (0x0D0) — `sub_3C4C4820`

`u16 tl`, `u32 dr`, `u32 count` (кламп 100), затем `count ×` запись `sub_3C4C4820`:
`u32 bt, bool vt, u64 pd, u32 wp, u32 dtr` (21 байт). Константа переименована из
`SCRebuildHouseTaxInfoPacket`; структуры `RebuildHouseTaxEntry` и `SCRebuildHouseTaxInfo`
добавлены в `packets/world.rs`, тест в `small_packets_are_byte_exact` (1 запись и кламп
101 → 100).

### `SCNotifyExpeditionWarResultPacket` (0x0E2) / `SCHighAbilityOrderChangedPacket` (0x2B9)

- `SCNotifyExpeditionWarResultPacket` (`sub_3C4C1EC0`, init `sub_3C467A10` → `226`):
  `u32 type, u32 type2, u8 result`; константа переименована из
  `SCExpeditionWarResultPacket`, добавлен в `systems/social/packets/expedition.rs`, тест в
  `expedition_packets_are_byte_exact`.
- `SCHighAbilityOrderChangedPacket` (`sub_3C4194C0`): `BC id` (3 байта), `u8 highAbility`,
  `u8 ability`, `u8 order`; константа переименована из `SCHighAbilityOrderChangePacket`,
  добавлен в `packets/world.rs`, тест в `small_packets_are_byte_exact`.

### `SCQuestListPacket` (0x27C) — `sub_3C4D6020`

`string name` (max 128), `i32 count` (кламп 100), затем `count ×` строки `sub_3C48E580`:
`u32 type, u8 status, u32 objs[5]` (25 байт). Добавлен `QuestListEntry` и
`SCQuestListPacket` в `packets/world.rs`, тест `quest_list_matches_x2game` (1 строка и
кламп 101 → 100, длина `3 + 4 + 100×25`).

### Report count / indun portals / event count / account attr / house trade (M5.101)

- `SCCountTotalReportBadUser` (`0x215`, offset `0x10B0`, `sub_3C412500`): 3 × `u8`
  (`totalCount, dailyCount, dailyMaxCount`); заменил placeholder `off_39D15F20`.
- `SCIndunPortalSpawnPacket` (`0x0C2`, offset `0x618`, `sub_3C41A480`): `u8 show,
  u32 indunZoneKey, u32 portalZoneKey, u32[3] portalPosVec`; заменил `off_39D177A4`.
- `SCIndunPortalsPacket` (`0x0BF`, offset `0x600`, `sub_3C41D860`): `u32 count` (кламп
  128) + строки `u32 indunZoneKey, u32 portalZoneKey, u32[3] portalPosVec`; заменил
  `off_39D17798`.
- `SCEventInfoCountPacket` (`0x1B2`, offset `0xD98`, `sub_3C414640`): `u32 count,
  u64 loadedTime`; заменил `off_39D15F80`.
- `SCAccountAttributeUpdatedPacket` (`0x2BE`, offset `0x15F8`, `sub_3C40E8C0` →
  `sub_3C4883F0`): `u8 accountAttribute, u32 extraKind, u8 worldId, u32 count,
  u64 startDate, u64 endDate`; заменил `SCAccountAttribute2Packet`.
- `SCMouldTakenPacket` (`0x182`, offset `0xC18`, `sub_3C086CC0`): `u32 type`; переименован
  из `SCMouldTanekPacket`.
- `SCHouseTradeListPacket` (`0x2C8`, offset `0x1648`, `sub_3C41D5C0`): `u32 count` (кламп
  50), `u8 first`, `u8 final` + строки `u32 decoLimit, u32 expandedDecoLimit,
  string name≤128, u16 test, u32 type, u64 price, u32[3] pos, u32 zoneId,
  u32 category`; переименован из `SCHousingTradeListPacket`.
- `SCICSSyncGoods` (`0x22E`, offset `0x1178`, `sub_3C41A240`): `u32 cashShopId,
  u32 remainCount`; переименован из `SCICSSyncGoodPacket` (обновлён cash shop).
- `SCGmDumpBuyCodePacket` (`0x292`, offset `0x1498`): переименование регистра из
  `SCGmDumpBuycodePacket`.
- Тест `report_count_indun_event_account_attr_mould_and_housetrade_match_x2game`.

### Legacy opcodes from dispatch getters + attendance/gameguard/stubs (M5.100)

Функции-геттеры legacy `PacketFunctor` в `x2game` пишут functor в `[rbx + 8 + 8*opcode]`,
что дало точные опкоды для остатка `missing_vt` (см. таблицу ниже в M5.100).
Синхронизированы/добавлены:
- `SCAbilitySetSlotCountUpdatedPacket` (`0x13B`, offset `0x9E0`): `u8 usableCount`;
  переименован из `SCAbilitySetUsableSlotCountUpdatedPacket`.
- `SCCountTotalMailPacket` (`0x26F`, offset `0x1380`): `CountUnreadMail` (8 × `i32`);
  переименован из `SCCountUnreadMailPacket`.
- `SCGmDumpPStatPacket` (`0x29A`, offset `0x14D8`): существующая раскладка
  `string name` + 6 × `i32`, переименование регистра из `SCGmDumpPstatPacket`.
- `SCAccountAttendanceRewardedPacket` (`0x09F`, offset `0x500`): `u32 type, u8 byMail`;
  заменил `SCUiTextsKeyPacket`.
- `SCGameGuardRequestPacket` (`0x05E`, offset `0x2F8`, `sub_3C41CF00`): `u32 len` + байты;
  заменил `SCSetGgArgsPacket`.
- `SCInstantTimePacket` (`0x077`, offset `0x3C0`): `u32 type, u64 time`; заменил
  `SCSetInstantTimePacket`.
- `SCEventEmptyPacket` (`0x249`, offset `0x1250`): пустое тело; заменил placeholder
  `off_39D15F98`.
- `SCTenProtectStubCallPacket2..5` (`0x045/0x14E/0x24D/0x05A`, offsets
  `0x230/0xA78/0x1270/0x2D8`): пустые тела; заменили `SCTenprotectStubCall1..4Packet`.
- Тест `attendance_rewarded_gameguard_instant_time_and_stubs_match_x2game`; обновлены
  все ссылки (mail, ability_sets, gm_dump, session, testclient, `tests/social_35.rs`).

### 0x8F/0x131 collision resolved (M5.99)

- По диспетчеру `sub_3C4E3390`: `SCItemSmeltingResultPacket` = `0x131` (offset `0x990`),
  `SCScaleEnchantBroadcastPacket` = `0x8F` (offset `0x480`, init `143`).
- Старый C#-пакет `SCItemEvolvingPacket` (0x131) в `x2game` отсутствует; его wire-раскладка
  (bool true, `u64 itemId`, `u8 afterGrade`, 2 × `NoAttribute(219,0,0)`, `u8 beforeGrade`,
  bool false, `u8 addedCount` + атрибуты) побайтово совпадает с
  `SCItemSmeltingResultPacket` (`is_evolving=true, item_type=afterGrade,
  evolving_type=beforeGrade, change_attr=false`). Производство `item_evolving.rs` и тесты
  переведены на `SCItemSmeltingResultPacket`; `SCItemEvolvingPacket` удалён вместе с
  константой.
- Добавлен `SCScaleEnchantBroadcastPacket` (`u8 result, u8 resultItemByMagic, u64 itemId,
  u32 type`) в `packets/g2c_misc.rs`, байтовый тест в
  `tencent_gacha_log_and_expedition_del_packets_match_x2game`.
- Таблица имён: `0x8F → SCScaleEnchantBroadcastPacket`, `0x131 → SCItemSmeltingResultPacket`.

### Dispatcher opcodes / collision resolution (M5.98)

Диспетчер `sub_3C4E3390` пишет functor в `[rbx + 8 + 8*opcode]`; из смещений получены:
- `SCScaleEnchantBroadcastPacket` = `0x8F` (offset `0x480`), а legacy
  `SCItemSmeltingResultPacket` = `0x131` (offset `0x990`), не `0x8F`.
- `SCGachaLootPackItemLogPacket` = `0x16B` (offset `0xB60`),
  `SCGachaLootLogListPacket` = `0x2C2` (offset `0x1618`, init `706`).
- `SCAntibotPunishPacket` = `0x142` (offset `0xA18`), `SCTencentHealthCareMsgPacket` =
  `0x10D` (init `269`).
- `SCExpeditionApplicantDelPacket` = `0x186` (offset `0xC38`, `u32 type`),
  `SCExpeditionRecruitmentDelPacket` = `0x21E` (offset `0x10F8`, пустое тело),
  `SCDepartureServerGrantedPacket` = `0x223` (offset `0x1120`, пустое тело).

Исправлено:
- `SCAntibotPunishPacket` перенесён `0x10D → 0x142` (заменён неиспользуемый
  `SCAntibotDataPacket`), `SCTencentHealthCareMsgPacket` (`u8 mode, string message ≤1023`)
  добавлен на `0x10D`.
- `SCGachaLootPackItemLogPacket` перенесён `0x2C2 → 0x16B` (заменён placeholder
  `off_39D15FC8`), `SCGachaLootLogListPacket` (`u8 count` + строки `u32,u8,u32`) добавлен
  на `0x2C2`.
- Добавлены `SCExpeditionApplicantDelPacket`, `SCExpeditionRecruitmentDelPacket`,
  `SCDepartureServerGrantedPacket`; старые `SCExpedition*DeletePacket` переименованы.
- Коллизия `0x8F`/`0x131` требует решения по существующему `SCItemEvolvingPacket`
  (в `x2game` такого vtable нет, а `0x131` по диспетчеру принадлежит
  `SCItemSmeltingResultPacket`); пока оставлена без переноса.
- Тест `tencent_gacha_log_and_expedition_del_packets_match_x2game`.

### Attendance / skill-active-type renames (M5.97)

- `SCAccountAttendanceAddedPacket` (`0x252`, init `594`, `sub_3C4C6700`): `bool result`,
  `u64 dbAttendanceTime`; существующий `SCDbAttendanceTimePacket` переименован (раскладка
  и тест `db_attendance_time_and_calendar_packets_are_byte_exact` совпали).
- `SCSkillActiveTypeChangedPacket` (`0x034`, init `52`, `sub_3C4C0B40`): `u32 type`,
  `u8 activeType`; существующий `SCUpdateSkillActiveTypePacket` переименован (обновлены
  `misc.rs`, `models/char_data.rs`, `tests/social_35.rs`).
- Коллизии с legacy-классами `PacketsA` (`SCItemSmeltingResultPacket` vs
  `SCScaleEnchantBroadcastPacket` 0x8F, `SCGachaLootPackItemLogPacket` vs
  `SCGachaLootLogListPacket` 0x2C2, `SCAntibotPunishPacket` vs `SCTencentHealthCareMsgPacket`
  0x10D) оставлены для отдельного разбора: у legacy-классов конструктор берёт опкод из
  параметра `a3`, а новые `x2pk_mz`-классы задают его явно.

### Battlefield / enter-messages / report / ranker / ICS detail (M5.96)

- `SCBattleFieldRecordUpdatedPacket` (`0x207`, init `519`, `sub_3C4C6880` → `sub_3C4C8380`):
  `u32 count` + `count ×` (`u32 key`, `u32 score, rating, win, lose, draw, play, kill,
  death, assist` из `sub_3C488A60`).
- `SCInstantGameEnterMessagesPacket` (`0x286`, init `646`, `sub_3C4C6E90`): `u32 count`
  (кламп 50), `u8 isCharInit`, `u64 consumedItemId`, затем `count ×` (`u32 type, u8 kind`,
  `u32 count`).
- `SCReportBadUserDataPacket` (`0x1FF`, init `511`, `sub_3C4C7420` → `sub_3C28E790`):
  `u8 count` (кламп 150) + `count ×` (`u8 reasonType`, `string name` ≤128, `u64 time`).
- `SCRankerAppearance` (`0x276`, init `630`, `sub_3C4C72D0` → `sub_3C48E8D0`):
  `u32 type`, `u8 race`, `u8[3] ability`, `u32 health, mana`, `u8 lvl`,
  `u32 gearScore, leadership, pvpHonorPoint, pvpKillCount`, `string expeditionName` ≤128.
- `SCICSGoodsDetail` (`0x0FF`, init `255`, `sub_3C4C6E10` → `sub_3C488F70`): существующий
  `SCICSGoodDetailPacket` переименован и дополнен обязательным хвостом `u32 payItemType`
  (`IcsSku.pay_item_type`, из БД = 0); остальные поля совпали: `u8 pageEnd`, 4 × `u32`,
  3 × `u8`, `u64 eventDate`, `u8 priceType`, 5 × `u32`.
- Байтовый тест `battlefield_enter_report_ranker_and_ics_packets_match_x2game`, обновлён
  `cash_shop_tests` (хвост `u32 0`).

### UCC / AABB / trial stats / instant-game members (M5.95)

- `SCUccCharacterNameLoadedPacket` (`0x18E`, init `398`, `sub_3C411180`): `u32 type`,
  `string name` ≤128; переименован из `SCUccNameLoadedPacket`.
- `SCUccCheckecPacket` (`0x009`, init `9`, `sub_3C4D21E0` → `sub_3C48D080`): 5 × `u64`
  (`+144` offsets 20,36,28,44 и `+112` offset 52) + `u32 type` (`+120` offset 60);
  константа `SCUccCheckedPacket` переименована.
- `SCWorldAABBPacket` (`0x24A`, init `586`, `sub_3C4D63D0` → `sub_3C48DA30`):
  `u64 x, u64 y, f32 z`, `u32[3] v`, `f32 w`, `f32 scale`, `u32[3] aabbMin`,
  `u32[3] aabbMax`; заменил placeholder `off_39D173C8`.
- `SCInstantGameMemberValuesPacket` (`0x0A8`, init `168`, `sub_3C4D5E70`): `u32 count`
  (кламп 50) + строки `u32 type, u8 slot, u32 type2, u8 kind`; заменил placeholder
  `off_39D15FE0`.
- `SCCrimeTrialStatsPacket` (`0x206`, init `518`, `sub_3C4C02C0`): `u32 type` + 10 × `u32`
  (`crimePoint, arrest, acceptGuilty, acceptTrial, notGuilty, guilty, total, cur,
  crimeRecord, botReport`); переименован из `SCTrialInfoPacket` (обновлены trial/court/тесты).
- Байтовый тест `ucc_aabb_and_instant_game_member_values_match_x2game`.

### New-day / specialty / fog / empty packets (M5.94)

- `SCNewDayStartPacket` (`0x85`, init `133`, `sub_3C4C1D30`): `u64 curTime`; заменяет
  `SCCurServerTimePacket`.
- `SCSpecialAbilityLearnedPacket` (`0x179`, init `377`, `sub_3C4CD050`): `u8 activeAbility`;
  переименован из `SCSpecialAbilityActivedPacket` (обновлены `misc.rs`, тесты).
- `SCSpecialtyEventMsgPacket` (`0x281`, init `641`, `sub_3C4CD0C0`): `string msg` ≤255;
  заменяет placeholder `off_39D14930`.
- `SCTrialCancledPacket` (`0x06D`, init `109`, `sub_3C4D09A0`): `u32 trialId`; переименован
  из `SCTrialCanceledPacket` (обновлены `trial`, тесты).
- `SCUpdatedSlaveSourceItemPacket` (`0x03E`, init `62`, `sub_3C4D3150`): `BC unitId`,
  `u64 itemId`, `u32 health`; переименован из `SCUpdateSlaveSourceItemPacket`.
- `SCRacingConditionPacket` (`0x24B`, init `587`, `sub_3C4C7000`): `u8 rc, u32 type,
  u32 after`; переименован из `SCRaceCondPacket`.
- `SCRacingStatePacket` (`0x0ED`, init `237`, `sub_3C4C7090`): `u8 rc, u32 record, u32 v1`;
  переименован из `SCRacingPacket`.
- `SCFogExploredBitsPacket` (`0x1ED`, init `493`, `sub_3C4C6B20`): `u8 allClearForDebug,
  u16 type, u32 flag`; заменяет `SCExploredRegionUpdatedPacket`.
- `SCRevenueSanctionPacket` (`0x1F0`, init `496`), `SCSpamMailReportedPacket` (`0xC4`,
  init `196`), `SCTowerDefActiveInfoListPacket` (`0x127`, init `295`): пустое тело
  (`slot 2 = nullsub_1`).
- Байтовые проверки — `new_day_specialty_slave_fog_and_empty_packets_match_x2game` и
  существующие тесты racing/trial/special-ability.

### Simple notice/misc packets (M5.93)

- `SCRequestQuizPacket` (`0x226`, init `sub_3C469BF0` → `550`): пустое тело
  (`slot 2 = nullsub_1`); константа переименована из `SCRequestQuitPacket`.
- `SCPlayTimeNoticePacket` (`0x1D4`, init `sub_3C4B9BC0` → `468`, `sub_3C4C0970`):
  `u32 playTime`; переименован из `SCPlaytimePacket`, удалена старая `SCShowPlaytimePacket`.
- `SCLeftTimeNoticePacket` (`0x20F`, init `sub_3C4B97F0` → `527`, `sub_3C4C0930`):
  `u32 leftTime`; заменяет C#-имя `SCSetBreathPacket` (обновлены `regen.rs`/`water.rs`).
- `SCAuctionMoneyPacket` (`0x1DC`, init `sub_3C47C5C0` → `476`, `sub_3C4C6810`):
  `u16 type, u64 baseMoney, u64 auctionMoney`; заменяет placeholder `off_39D15E84`.
- `SCResidentServicePointPacket` (`0x225`, init `sub_3C4B9F30` → `549`, `sub_3C4C0AD0`):
  `u16 type1, u32 type2, u32 point`; константа переименована из `SCResidentInfoPacket`.
- `SCZoneFogMasksPacket` (`0x1C3`, init `sub_3C4BBC70` → `451`, `sub_3C4C0D00`):
  `i32 count` (кламп 1024) + `count ×` (`u16 type, u32 flag`); константа переименована из
  `SCExploredRegionsPacket`.
- Все добавлены в `packets/g2c_misc.rs` / `systems/skills/packets.rs`, тесты
  `quiz_auction_money_resident_and_fog_packets_match_x2game`,
  `buff_state_packet_is_empty`, `small_misc_packet_layouts`.

### `SCBuffStatePacket` (0x04E) — пустое тело

Init в `x2game` задаёт опкод `78 = 0x4E`, slot 2 (`0x3CC2BEF8 + 16`) = `nullsub_1`,
то есть тело пакета пустое. Добавлен `SCBuffStatePacket` в `packets/g2c_misc.rs` с тестом
`buff_state_packet_is_empty`.

### `SCInstantGameScorePacket` (0x190) / `SCInstantGameShipStatusPacket` (0x058) — `sub_3C44F440`

Обе структуры используют общий slot-2 сериализатор `sub_3C44F440`:
`u64 zId`, `u8 mode`, `u16 packetSize = innerSize + 4`, затем `+448` блочные данные:
`u16 blockLen = innerSize + 4` + `blockLen` байт буфера (первые два байта блока —
`u16 innerSize`). `+440` при чтении читает `u16 len` (≤ `packetSize`) и `len` байт.
Rust: `SCInstantGameScorePacket` и `SCInstantGameShipStatusPacket` в
`packets/g2c_misc.rs` с общим `write_instant_game_wrapped`, тест
`instant_game_wrapped_packets_match_x2game`.

### `SCChatSpamConfigPacket` (0x2D6) — `sub_3C4C6B10` → `sub_3C48DF50`

Init `sub_3C47CA10` → `726 = 0x2D6`. Slot 2: `u8 version`, `u16 reportDelay`,
`sub_3C48DE90` = `[u8;17] chatTypeGroup`, `[f32;17] chatGroupDelay`, `u8 whisperChatGroup`,
затем `+448` с фиксированными длинами: `u16 1 + [u8;1] applyConfig`,
`u16 19 + [u8;19] detectConfig`. Rust-структура переименована из `SCChatSpamDelayPacket`
в `SCChatSpamConfigPacket`, поля `apply_config`/`detect_config` стали фиксированными массивами
`[u8;1]`/`[u8;19]`, удалён дубль-константа `SCChatSpamDelayPacket`, тест
`chat_spam_config_layout`.

### `SCMailForceOpenPacket` (0x130) — `sub_3C4BD420`

`u64 type`, затем `CountUnreadMail` (reader `sub_3C48CCD0`, 8 × `i32`: totalSent,
totalReceived, totalMiaReceived, totalCommercialReceived, unreadSent, unreadReceived,
unreadMiaReceived, unreadCommercialReceived). Добавлен в
`systems/economy/mail_packets.rs`, тест в `server_packets_are_byte_exact`.

### `CharacterListPacket` (0x076)

Клиентский класс — `CharacterListPacket` (не `SCCharacterListPacket`), сериализатор
`sub_3C41DD50`: `last: bool`, `count: u8`, затем `count` × `Character` (`sub_3C4DFE10`).
Rust-структура пока называется `SCCharacterListPacket` (алиас опкода исправлен).

## Дополнительно сверенные структуры login-последовательности (второй проход)

| Пакет | x2game | Что сделано |
|---|---|---|
| `SCActionSlotsPacket` | `sub_3C41BF00`: цикл ровно **133** слота; типы 1/2/5/6 → `u32 actionId`, тип 4 → `u64 itemId`, остальные без id | `MAX_ACTION_SLOTS` 85→133; `BattlePetSpell=6`; пакет дополняет список до 133 |
| `SCCompletedQuestsPacket` | `sub_3C4121E0`: `count i32`, запись `idx u16` + 8 байт body | уже совпадало с Rust |
| `SCJoinedChatChannelPacket` | `sub_3C41B330`: один `i64 chat` (type | subType<<16 | faction<<32), затем строка `name` | исправлено (было три поля) |
| `SCFactionRelationListPacket` | `sub_3C4160E0`: `bool uiRequest, bool relationRequest, bool relationVotePeriod, u8 count`, строки отношений 3.5 | исправлено |
| `SCCharacterGamePointsPacket` | 14 × `i32`: honor, vocation, contribution, 9 нулей, leadership, lastSeasonLeadership (C# 3.5) | исправлено (было 10 полей) |
| `SCAbilitySetAllInfoPacket` | `sub_3C44E4C0`: `u8 freeActivation`, 3 набора `[i32 typeCount, 3×(u8 saved, u8 savedHigh), u32×typeCount, i32 extraCount, u32×extra]` | портирован в `packets/world.rs` |
| `SCInstanceVisitCountsPacket` | `sub_3C41A520`: `count i32` (≤50), элементы `[zoneId i32, data u32, count i32]` | портирован |
| `SCAccountAttendancePacket` | 31 × `i64` Unix-времени | портирован |
| `SCProtectFactionPacket` | `u8`, `i64 time`, `i32 year/month/day/hour/min` | портирован |
| `SCQuestsPacket` | `count i32`, затем `Quest.Write` | не менялся (модель квестов 3.5 — отдельная задача) |
| `SCResponseUIDataPacket` | `sub_3C4C5010` (vtable slot 2 `SCResponseUIDataPacket`): `type u32`, `u16 uiDataType`, строка через `XlNetInputSerialize::+440` (`u16 len` + байты, буфер 0x1FFF, NUL ставится клиентом после чтения), затем `size i32`. Вариант C# 3.5 с `u32 len+1` + байты + NUL — расхождение C#-порта | раскладка Rust совпадает с клиентом; `size = bytes.len()+1`; M2.5: world-entry шлёт только key 3/4/5 (`SendWorldOptions`), `SaveUIData` режет хвостовые NUL (`TrimEnd`), `RequestUIData` отдаёт option без синтеза |

## Уровни пакетов 3.5

`rust/tools/opcode_coverage/gen_packet_levels.py` извлекает таблицу «класс пакета → уровень»
из `AAC3500`: `GameNetwork.cs` (C2G `RegisterPacket`, 304 записи) + базовые вызовы
`GamePacket(SCOffsets.X, N)` в `G2C`/`Proxy`; результат — `packet_levels_35.json`
(777 классов: level 5 — 744, level 2 — 22 (Proxy), level 1 — 11).
`apply_packet_levels.py --write` проставляет уровни в `packet_def!`/`register`
(521 изменение). В Rust 3.5 почти все C2G/G2C-пакеты — level 5, level 1 остаётся только
у handshake-пакетов (`X2EnterWorld`, `CSAesXorKey`, `CSResturnAddrs`, `CSHgResponse` и др.).

## `CSListCharacterPacket = 0xFFF` (M2.4)

- В C# 3.5 `CSOffsets.CSListCharacterPacket = 0xfff`, но `GameNetwork()` вызывает
  `RegisterPacket(CSOffsets.CSListCharacterPacket, 5, typeof(CSListCharacterPacket))`, а
  `GameNetwork.RegisterPacket` (строки 390-397) **сразу возвращается для `type == 0xFFF`**
  (заглушка «опкод ещё не назначен»). Т.е. C# 3.5 этот пакет никогда не диспетчеризует
  и его `Read` (`i32 size`, sized bytes, `ChangeStatePacket(0)`) недостижим.
- Реальный список персонажей 3.5-клиент получает в ответ на обмен ключами:
  `CSAesXorKeyPacket` (level 1, 0x094) и `CSAesXorKey_05_Packet` (level 5, 0x094) отправляют
  `SCGetSlotCount`, `SCAccountInfo`, `SCAccountAttendance`, `Connection.LoadAccount()`
  (персонажи + дома в память, без пакетов), `CharacterListPacket` чанками по 2 (пустой
  список — один `last=true`), `SCRaceCongestion`, `SendAuctionPostingAccess`. Дома
  (`SCLoginCharInfoHousePacket`) в C# 3.5 не отправляются нигде.
- `CSRefreshInCharacterListPacket` (level 5, 0x18F) — отдельный реальный запрос: отвечает
  только `SCRefreshInCharacterListPacket` (9 нулевых байт) и уже портирован в
  `systems/services/character_packets.rs`.
- Rust: регистрация `0xFFF` убрана из `packets::c2g::register` (как C#
  `RegisterPacket`), `CSListCharacterPacket` оставлен нерегистрируемым с C#-раскладкой;
  из `after_key_exchange` убран лишний `send_login_houses`; `send_character_list` пишет
  чанки и затем `SCRaceCongestion` (порядок key-exchange). Тест:
  `tests/protocol_35.rs::list_character_placeholder_0xfff_is_not_registered_35`.

## `SCResponseUIData` и реальные UI-типы 3.5 (M2.5)

- Дизассемблирование `sub_3C4C5010` (vtable slot 2 `SCResponseUIDataPacket`, база
  `0x3C000000`) и `XlNetInputSerialize` (`??_7XlNetInputSerialize@@6B@`, `0x3cb751c8`):
  `type` читается/пишется 4 байтами (`sub_3C301DE0`), `uiDataType` — 2 байтами
  (`sub_3C301E00`), `uiData` — `sub_3C301C40`: сначала `u16 len`, при `len == 0` пустая
  строка, при `len > 0x1FFF` отказ, затем `len` байт (NUL в потоке не пишется, клиент сам
  ставит NUL в конце буфера), `size` — 4 байта (`sub_3C301DE0`). Т.е. раскладка
  `u32 type, u16 uiDataType, u16 len + bytes, i32 size` (Rust) совпадает с клиентом;
  C# 3.5 (`u32 len+1 + bytes + NUL`) — расхождение C#-порта, не переносить.
- UI-типы 3.5 (`Models/StaticValues/UiDataType.cs`): `GameOption=1`, `KeyBinding=2`,
  `UiBound=3`, `ChatTab=4`, `UiState=5`. `Character.SendWorldOptions` при выборе персонажа
  пушит только 3, 4, 5; `GameOption` и `KeyBinding` клиент запрашивает
  `CSRequestUIDataPacket` (отдаётся `GetOption` как есть, без 1.2-синтеза).
- `CSSaveUIDataPacket` 3.5: `u16 uiDataType, u32 id, [если осталось >=2] u16 dataLen`
  (обрезается по остатку пакета), байты декодируются как UTF-8 с удалением хвостовых
  NUL (`Encoding.UTF8.GetString(bytes).TrimEnd('\0')`). Rust теперь снимает хвостовые NUL
  в `ui_data::try_decode` (раньше отвергал любой NUL и терял реальные сохранения 3.5).
- Тест: `tests/protocol_35.rs::sc_response_ui_data_layout_and_real_35_ui_types` (все 5
  типов, пустой option, UTF-8/кириллица, 4708-байтовый KeyBinding, хвостовые NUL).
- `ui_data::prepare_response_ui_data` (синтез `checkBoxStates` для 1.2 r208022) больше не
  вызывается из `CSRequestUIDataPacket`/`SendWorldOptions`.

## Соцпакеты 3.5: `SCJoinedChatChannel`, `SCLeavedChatChannel`,
`SCFactionRelationList`, `SCExpeditionRolePolicyList`, `SCConflictZoneState` (M2.6)

Сверено по vtable slot 2 классов `skills/x2game` и C# 3.5 `Write`:

| Пакет | x2game сериализатор | Сверка |
|---|---|---|
| `SCJoinedChatChannelPacket` | `sub_3C41B330`: i64 `chat` (type i16 | subType i16<<16 | faction u32<<32) + строка `name` (≤48) | Rust пишет `chat` + `""`; байты совпадают с C# 3.5 |
| `SCLeavedChatChannelPacket` | `sub_3C41B630`: тот же i64 `chat` (8 байт) | C# 3.5 пишет `i16 type, i16 subType, u32 faction` — little-endian байты идентичны; Rust совпадает |
| `SCFactionRelationListPacket` | `sub_3C4160E0` + `sub_3C86EEA0`: 3× bool, count u8 (clamp ≤200), строка: `u32 id, u32 id2, u8 state, u8 0, i64 0, i64 updateTime, i64 changeTime, u32 id, string updaterName, i32 updaterItemCount, string memo, bool votePossible` | Rust `write_relations` совпадает по полям и порядку; пустой вариант раньше был на `LEVEL_PLAIN` — исправлен на level 5 |
| `SCExpeditionRolePolicyListPacket` | `sub_3C415530` + `sub_3C48A160`: count u8 (clamp ≤20), строка: `u32 expeditionId, u8 role, string name (≤128), 9× bool` | `ExpeditionRolePolicy::write` совпадает; пустой список — 1 байт 0 на level 5 |
| `SCConflictZoneStatePacket` | `sub_3C412340`: `u16 zoneGroupId, u8 hpws, i64 endTime` (Unix time) | Rust `write_u16/write_u8/write_i64` совпадает; C# `Write(DateTime)` = Unix time |

Исправлено: `SCFactionListEmptyPacket` (`SCSystemFactionListPacket`, 0x296) и
`SCFactionRelationListEmptyPacket` (0x148) были `LEVEL_PLAIN` (1) — переведены на
`LEVEL_ENCRYPTED` (5), как и заполненные пакеты; `NAME` faction-list = `SCSystemFactionListPacket`.
Тесты `tests/social_35.rs` (4/4): frame level 5/opcode, байт-точные тела с ненулевыми
значениями, пустые списки, граничные u16/u8/i64.

## `CSSelectCharacterPacket` → стартовый набор 3.5 (M3.1)

Сверено с `AAC3500/AAEmu.Game/Core/Packets/C2G/CSSelectCharacterPacket.cs`: `Read` — `u32
characterId, bool gm, u8 unk` (6 байт, уровень 5, 0x03D). Порядок ответа:
`CharacterStatePacket` → `SkillActiveTypes.SendOnLogin` → `Inventory.Send` →
`SCCharacterGamePoints` → `Portals.Send` → `SCActionSlots` → `SCQuests` → `SCCompletedQuests` →
`SCActability` → `SCCountUnreadMail` → `SCAppellations` → `SCFriends` → `SCBlockedUsers` →
`SCAddHousePacket(houses)` → `SCConflictZoneState` → `SCInstanceVisitCounts` →
`SCSystemFactionList` → `SCFactionRelationList` → экспедиции (`SCSystemFactionList` чанками +
пустой `SCExpeditionRolePolicyList`, затем `SCExpeditionRolePolicyList`/`SCExpeditionMemberList`
своей экспедиции) → `SCResponseUIData` (3/4/5).

Портировано/исправлено:
- `skill_active_types`: модель `CharacterSkillActiveTypes`, загрузка (skill>0, type 1..3) в
  `load_character_details`, сохранение `INSERT ... ON DUPLICATE KEY UPDATE`, пакеты
  `SCListSkillActiveTypePacket` (0x1FC, ≤100) и `SCUpdateSkillActiveTypePacket` (0x034).
- `Character.ArenaVisits`: загрузка сегодняшних `character_arena_visits`
  (`visit_day = UTC_DATE()`) и `SCInstanceVisitCounts` в select; `SCDailyResetPacket` (1 байт 3).
- `SCAddHousePacket` 0x07F level 5: `u8 count` (≤20) + `House.WriteAddHouse` (`tl, template,
  bc obj, account, ownerName, i64 X, i64 Y, f32 Z, ownerId, permission, name`); в select вместо
  `SCMyHousePacket` шлётся по домам персонажа.
- `SCExpeditionMemberListPacket` 3.5: было `u32 total, u8 count, u32 id` — стало `u8 count,
  u32 id, members`; `ExpeditionMember.Write` дополнен полями 3.5 `heir_level`, `nation_join_time`,
  `contribution_point`, `gear_score` (после `transfer_requested_time`/`heir_level` согласно
  `Models/Game/Expeditions/ExpeditionMember.cs`); `contribution_point` читается и сохраняется.
- Убран лишний дублирующий `nation::send_login_lists` в select (фракции/отношения уже посланы).
- Тесты: `tests/protocol_35.rs::cs_select_character_reads_id_gm_and_unknown_byte_35`,
  `tests/social_35.rs` (`expedition_member_list_35_bytes`, `skill_active_type_and_arena_visit_packets_35_bytes`,
  `add_house_packet_and_write_add_house_35_bytes`), всего 8/8.

## `CSSpawnCharacterPacket` / `CSNotifyInGame*` 3.5 (M3.2)

- `CSSpawnCharacterPacket` (0x12C, level 5): ответ `SCUnitStatePacket` → `SCHeirSkillListPacket`
  → `SCAbilitySetAllInfoPacket` (пустые наборы: `u8 freeActivation`, 3×(`i32 typeCount=0`, 6×u8,
  `i32 extraCount=0`) = 43 байта) → подписка `TimeManager` (существующая).
  `SCHeirSkillListPacket` 0x0A3: `u32 count` (0 без выбранных наследных скиллов), запись —
  `u16 group, u16 origin, u16 successor, u32 level, u8 ability, u8 highAbility, bool active`.
- `CSNotifyInGamePacket` (0x108, level 5): `IsOnline=true`, `Spawn`, вход в чаты: zone
  (shout/trade/lfg), nation, **`SCJoinedChatChannelPacket(ChatType.Judge=11, 0, faction.MotherId)`**
  (добавлено), faction; team/expedition, `UpdateGearBonuses`, `SCBlessUthstinApplyStatsPacket`
  (`login=true`: `bc objId, bool result, 5×i32 stats, i32 specialApplyCount, i32 normalApplyCount,
  bool login` — special перед normal), затем `SCCooldownsPacket` (перенесён после spawn/gear/bless,
  как требует 3.5.0.3), `ScheduleItemManager.OnEnterWorld`, dominion/trial-хук,
  `GameScheduleManager.SendScheduledEvents`, повторная публикация
  `SCQuestContextUpdatedPacket(quest, 0)` для всех активных квестов.
- `CSNotifyInGameCompletedPacket` (0x045, level 5): `PlayerSync` (`in_game_initial_sync_sent` на
  соединении, сбрасывается на select); при первом вызове — achievements snapshot,
  `SCQuestNotifierInitPacket(true)` (0x0DA, `u8 1`), `SCDelayedTaskOnInGameNotifyPacket` (0x01A,
  пустое тело); затем `quests::on_in_game_completed`.
- Тест: `tests/social_35.rs::spawn_and_notify_packets_35_bytes`.

## Сверка по `AAC3500/Docs/Packets/AAC3500_LoginSequence_Sync.md` (M3.3)

Документ лежит в C#-оракуле (`AAC3500/Docs`); его таблицы относятся к 3.5.0.3/10.0
дампу и местами расходятся с `skills/x2game` (3.5.0.0) и C# 3.5. Сверено по нашим
оракулам:

- Опкоды Rust уже совпадают с 3.5-списком: `SCAccountInfo 0x1F9`, `SCAccountAttributeConfig
  0x070`, `SCAccountAttributeList 0x0CA`, `CharacterList 0x076`, `CharacterState 0x17E`,
  `SCRaceCongestion 0x05C`, `SCGetSlotCount 0x266`, `SCAbilitySetAllInfo 0x043`,
  `SCCharacterGamePoints 0x1BA`, `SCActionSlots 0x0D8`, `SCQuests 0x1EB`, `SCCompletedQuests
  0x01F`, `SCActability 0x113`, `SCCountUnreadMail 0x26F`, `SCAppellations 0x2C5`,
  `SCCharacterPortals 0x1C4`, `SCFriends 0x0E8`, `SCBlockedUsers 0x21D`, `SCMyHouse 0x2D1`,
  `SCConflictZoneState 0x283`, `SCInstanceVisitCounts 0x007`, `SCFactionRelationList 0x148`,
  `SCExpeditionRolePolicyList 0x1AA`, `SCResponseUIData 0x258`, `SCUnitState 0x204`,
  `SCJoinedChatChannel 0x222`, `SCSystemFactionList 0x296`.
- `SCGameRuleConfigPacket`: `indunCount u32, [type u16, pvp bool, duel bool]×n,
  conflictCount u32, [type u16, peaceMin i32]×n` — совпадает (Rust, `packets/g2c.rs`).
- `SCTaxItemConfig2Packet`/`SCSiegeZoneConfig`: `count i32, [type u16, declareDominion bool]×n`
  — совпадает.
- `Portal.Write`: клиент 3.5 читает `isFavorite:bool` после `zRot` (C# 3.5 `Portal` +
  doc `sub_397F3F40`). Добавлено поле `Portal::is_favorite` и хвостовой bool в `PortalWire`
  (SCCharacterPortals/SCCharacterReturnDistricts/SCPortalInfoSaved).
- `SCHouseStatePacket`/`SCLoginCharInfoHouse`: C# 3.5 `House.WriteHouseState` — `tl u16,
  id u32, bc obj, PISC(template, allAction, currentAction, payMoneyAmount),
  ht i32, coOwner u32, owner u32, ownerName, account u32, permission u8, x i64, y i64, z f32,
  name, allowRecover bool, sellPrice u32, sellToName, expandedDecoLimit i32, sellToPlayerId u32,
  isPublic bool` — реализовано `House::write_house_state` (добавлены `ht`,
  `expanded_deco_limit`, `pay_money_amount`, `is_public`), используется `house_body`/видимостью.
- `SCMyHousePacket(house)`: C# 3.5 пишет `u32 tlId`, `u8 action(Invalid=0)`, `u8 taskCount=0`,
  `u8 forceRemoveCount=0`, `u32 targetType=0`, `i32 lockItemSlotKey=0` (15 байт) — исправлено
  `ops::my_house_packet` (раньше писал старый `House.Write`).
- `SCAbilitySetUsableSlotCountUpdatedPacket` добавлен (`u8 usableCount`).
- Расхождения документа, которые НЕ переносим (подтверждено нашими оракулами):
  `SCResultRestrictCheck` — C# 3.5 и текущий клиент читают `characterId u32, code u8,
  result u8` (Rust оставлен); `SCCompletedQuests idx` = `u16`; `SCActionSlots` = 133;
  `SCConflictZoneState` без `lock`; `SCResponseUIData.type` = `u32`.
- Тесты: `tests/social_35.rs::portal_wire_writes_is_favorite_after_zrot_35`,
  `ability_set_usable_slot_count_updated_35_bytes`; `House` unit-тест обновлён.

## 3.5 GUI-вход и релог (сверено с официальным дампом 2026-02-14 и AAC3500)

- `UnitCustomModelParams` (3.5 `CustomModel_0600`): после kind идут hair-блок (6 полей:
  `hair_color_id, horn_color_id, default_hair_color, two_tone_hair, two_tone_first_width,
  two_tone_second_width`), skin-блок (`skin_color_id, model_id, body_normal_map_id,
  body_normal_map_weight`) и `FaceModel` с 6 fixed decals (pisc 4 + pisc 2), 3 map id в
  pisc, 6 весов decal, normal weight, цвета, 128-байтный modifier. Эталон: 253-байтовый blob
  из официального `SCCharacterState (0x17E)`, тест
  `models/unit_model.rs::official_35_model_params_roundtrip_is_byte_exact`.
- `SCChatMessagePacket (0x07C)` 3.5: `chatType i16, subType i16 (0), chatFactionId u32
  (= sender faction), objId bc, charId u32, lang u8, race u8, type/faction u32, name, msg,
  4 linkType-байта (0 = нет ссылки), ability i32, option u8`. Подтверждено дампом 0x07C;
  `channel_message` по-прежнему перезаписывает `subType`/`faction` канала в байтах 2..8.
- `SCCheckRaceCongestionResponse (0x2A4)`: 9 байт `RACE_CONGESTION.LOW (0)` + `result bool
  true`; ответ на `CSCharacterConnectionRestrict (0x170)` (официальный порядок:
  `CSRestrictCheck → SCRefreshInCharacterList → CSCharacterConnectionRestrict → 0x2A4 →
  CSSelectCharacter`). Без 0x2A4 GUI-клиент не отправляет `CSSelectCharacter`.
- `TCDoodadStreamPacket (0x002)` 3.5: на один doodad только `objId bc, templateId u32,
  position, roll/pitch/yaw i16, scale f32, funcGroupId u32`; полей 1.2 `timeLeft u32` и
  `plantTime i64` нет (30 doodads = 916-байтовый payload в официальном дампе).
- Релог (`LeaveWorldTargetType.CharacterSelect`): `EnterWorldManager.LeaveWorldTask` в
  AAC3500 вызывает `GameConnection.CloseStream(abort: true)` до `SCLeaveWorldGranted` +
  `ChangeState(0)`: шлёт `TCJoinResponsePacket(1)`, закрывает стрим с RST (`SO_LINGER 0`) и
  ждёт 150 мс для LAN/loopback (4500 мс для WAN/VPN). Билет `StreamManager` остаётся, новый
  `CTJoin` в лобби принимается на том же game connection. Живой GUI-клиент 3.5 после фикса
  возвращается к выбору персонажа без падения.

## 3.5 packet layouts from the x2game reader sweep (2026-12-26)

Сверка S->C/C->S сериализаторов 3.5-клиента по `skills/x2game` (`analysis/x2game.i64`)
выявила и исправила следующие раскладки (байтовые тесты в `tests/loot_35.rs`,
`models/movement.rs`, `systems/skills/packets.rs`, `systems/npcs/doodad/packets.rs`,
`models/doodad.rs`, `models/item_task.rs`, `systems/economy/cash_shop/packets.rs`,
`stream/tests.rs`, плюс обновлённые байтовые ожидания в тестах модулей):

- **`ItemTask` и task-пакеты** (`sub_3C861300`, `sub_3C866060`): после `action` (`_type`)
  идёт байт `_tLogt` (`ItemTaskLogType`; `0` UpdateOnly, `1` GainItem, `2` RemoveItem,
  `3` MoveItem, `4` SwapItem, `5` Place; вычисляется по kind/слотам/знаку count).
  `ItemRemove` пишет `slotType, slot, itemId u64, count i32, reservationTime i64,
  type u32, dbSlaveId u32, templateId u32`; `ItemUpdate` пишет `prevBits u8` после `bits`.
  `SCItemTaskSuccessPacket` ограничивает `tasks`/`force_remove` числом 30 и
  заканчивается тремя `u32`: `type(id)`, `lockItemSlotKey`, `flags`; у
  `SCItemTaskNotifyPacket` (`sub_3C41B280`) ведущий `u32` идёт перед телом
  `sub_3C866060`, а после `force_remove` только два `u32` (`type(id)`,
  `lockItemSlotKey`, без `flags`). Добавлен `SCItemSmeltingResultPacket`
  (`sub_3C41D990`: `bool isEvolving, u64 itemId, u8 type`, две записи
  `u16 attr/u8 type/i32 value` через `sub_3C41BCB0`, затем при `isEvolving`
  `u8 evolvingType, bool changeAttr, u8 count≤5` и ещё до 5 таких записей).
  Реализованы и байтово закреплены wire-тела ещё четырёх классов из
  `packet_serializers.txt` (без opcode-констант в текущей таблице):
  `SCItemEvolvingResultPacket` (`sub_3C41AF00`: `u8 result, Item, u8 type1, u8 type2,
  u32 typeId, i32 breakRewardItem, bool breakRewardByM`),
  `SCItemReRollEvolvingResultPacket` (`sub_3C41B000`: `u8 result, u64 itemId,
  u32 type, u8 kind, bool success`), `SCItemRefurbishmentResultPacket`
  (`sub_3C41B0F0`: `bool result, u64 itemId, u32 type`; отличается от старого
  `SCRefurbishmentResultPacket` 0x1f1) и `SCItemTaskConfirmAskPacket`
  (`sub_3C41B160`: `string charName, u8 result, Item, u8 type1, u8 type2`).
- **Уведомления о предметах и `Item.Write` в `ItemTask`** (`sub_3C41AE80`,
  `sub_3C44F580`, `sub_3C412680`, `sub_3C41B280`, `sub_3C4EDE50`, `sub_3C89C130`,
  `sub_3C861B90`, `sub_3C48A8E0`): `SCItemDetailUpdatedPacket` (`u64 id, u8 type,
  u8 index`, затем `sub_3C4EDE50`), `SCItemAcquisitionPacket` (`u8 type, string
  charName ≤128, u8 count ≤15`, затем `count × Item.Write`), `SCCraftItemUnlockPacket`
  (`u8 type, u8 index`), `SCItemTaskNotifyPacket` (`u32 type` + тело `sub_3C866060`,
  без хвостового `flags`). `ItemDetail` использует 3.5-клиентское тело
  (`sub_3C4EDE50`: equip 38, slave 29, mate 20 в клиентской форме без `MateDbId`,
  ucc 9, treasure/location 24, bigfish/decoration 16, music 8, glider 4,
  slave equipment 12, unk12 11). `ItemTask::ItemAdd/ItemAddNew/ItemBuyback` пишут
  полный `Item.Write` (`sub_3C89C130`/`sub_3C48A8E0`, включая `chargeUseSkillTime`),
  `ItemUpdate` — `i16 128` + тип + `WriteAdditionalDetails` (equip 87 байт, mate 20,
  slave 10) + паддинг до 128, `ItemUpdateBits` — `chargeTime i64`. Парсеры
  тест-клиента (`parse_item_task`, `questitem::skip_task_item`) обновлены под
  полный `Item.Write`.
- **Флаги экипировки питомца** (`SCMateEquipmentFlagsChangedPacket`, `0x0BC`,
  `sub_3C4BD8A0`): `u16 tl` (`+128`, тег `"tl"`), затем `u8 type, u8 index, u8 flags`
  (`+136`); нулевые байты структуры `+20/+22` в провод не попадают. В Rust добавлен
  `SCMateEquipmentFlagsChangedPacket` в `item_effect_packets.rs`, тест
  `mate_equipment_flags_changed_layout`.
- **Экипировка раба** (`SCSlaveEquipmentExpiredPacket`, `0x25C`, `sub_3C4BD810`:
  `u16 tl, u8 type, u8 index`; `SCSlaveEquipmentFlagsChangedPacket`, `0x2D3`,
  `sub_3C4BD8A0`: `u16 tl, u8 type, u8 index, u8 flags`): опкоды подтверждены
  конструкторами (`604`/`723`); оба пакета добавлены в `item_effect_packets.rs`, тест
  `slave_equipment_expired_and_flags_layout`.
- **Лут** (`sub_3C41BA70`, `sub_3C41B990`, `sub_3C41BAE0`, `sub_3C8661D0`,
  `CSLootItemPacket` `sub_3C458D00`): 3.5 использует упакованный `iid: u64 =
  (ownerObjId << 32) | (ownerType << 16) | itemIndex`. `SCLootItemTook`: `type u32 (item
  template), iid u64, count i32` (16 байт). `SCLootItemFailed`: `errorMessage i16,
  iid u64, type u32 (owner type), ownerObjId bc` (17 байт; поля `item_template_id` у
  ошибки нет). `SCLootableState`: `iid u64` (index 0), `hasLoot bool`. `SCLootDiceSummary`:
  `iid u64, count i32`, затем пары `type u32, dice i8` (`sub_3C8661D0`).
  `CSLootItemPacket` читает `iid u64, count u32` и восстанавливает index/owner type/owner id.
- **`SCSkillFiredPacket`** (`sub_3C4CEC90`): без ведущего `skillId` — сначала `tl u16`,
  затем `caster`, `target`, `skill_object`, два `u16` задержек (`ms/10+10`), `u8` extra
  (0 = нет данных), `PISC[skillId i64, fireAnimId i64]`, хвостовой `u8` flag.
  `SkillCastTarget::Position` 3.5 читает третий `objId3 bc`; `SkillObject::PortalInfo`
  имеет хвостовой `indunZoneKey i32`; `SkillObject::ItemGradeEnchantingSupport` не имеет
  ведущего `id` (`supportItemId u64, autoUseAaPoint bool`). `SCUnitHealedPacket` пишет
  `bool c` перед `result`.
- **Дудеды** (`Doodad.Write`, `sub_3C8A3210`/`BondDoodad`): `Doodad.Write` начинается с
  `bc objId`, затем PISC из `(TemplateId, FuncGroupId, ItemTemplateId, QuestGlow)`,
  `Flag u8`, owner/parent/attach, позиция/поворот/scale, owner/ucc/item, `timeLeft`,
  `plantTime i64`, family, puzzle, owner type/db id, `data`, хвост
  `FreshnessTime i64` + `crafterType u32`. `SCDoodadPhaseChangedPacket` имеет тот же
  хвост `FreshnessTime i64 + crafterType u32`. `BondDoodad` 3.5: `attachPoint u8,
  owner bc, space i32, spot i32, kind u32` (kind — `u32` в конце, а не `u8` перед space).
- **Cash shop**: `SCICSCashPointPacket` 3.5 — `point i32, bpoint i32, reload bool`
  (раньше писался только `point`).
- **Стрим**: `CTJoinPacket` 3.5 читает `accountId u64, cookie u32` (тест-клиент/тесты
  обновлены; `account_id` внутри остаётся `u32` с проверкой переполнения).
- **`SCUnitDeathPacket`** (`sub_3C4D32F0` → `sub_3C4893A0`, `sub_3C4ECFA0`):
  `bc objId, killReason u8, resurrectWait u32, autoResurrectWait u32, lostExp i32,
  durabilityLoss u8, killerObjId bc`; the killer suffix (GameType u8, killStreak u16, three
  param u8, name string) is read/expected only when `killerObjId != 0`. Rust was missing the
  second wait (`auto_resurrection_wait_time`); the arena constructor sets both waits to
  `waitMs`, characters use `CharacterCombat.AutoResurrectionWaitMs = 300_000`, generic
  unit/portal/slave deaths use the 3.5 constructor defaults `15_000`/`75_000`.
- **Mail** (`sub_3C4BD670`, `sub_3C4BD620`, `sub_3C41C1A0`): `SCMailSentPacket` and
  `SCMailReturnedPacket` carry an 8-field `CountUnreadMail` after the mail header (3.5 client
  reads it; C# 3.5 omitted it from these two packets). `SCMailSentPacket` ends with exactly
  10 `(slotType, slot)` pairs (zero-padded/truncated), `SCAttachmentTakenPacket` clamps its
  count byte to 10 and reads `count` u64 ids followed by 10 location pairs. `SCMailDeleted`,
  `SCMailRemoved`, `SCMailStatusUpdated`, `SCMailReceiverOpened`, `SCMailListEnd` and
  `SCMailList` match the client serializers.
- **UI-уведомление** (`SCUiMessageNoticePacket`, `0x214`, `sub_3C4C0BE0`, конструктор
  `sub_3C4BA170` задаёт `532`): `u32 msgType, u32 argc, string argv0` ≤255, `string argv1`
  ≤255. Добавлен в `systems/social/ui_packets.rs`, тест
  `ui_message_notice_is_two_u32_and_two_strings`; устаревший алиас `SCNotifyUiMessagePacket`
  удалён, таблица `0x214` → `SCUiMessageNoticePacket` (`SCNotifyUIMessagePacket` 0x15D —
  отдельный пакет).
- **Инвентарь/накопление предметов** (`sub_3C411240`, `sub_3C879AB0`, `sub_3C44F580`):
  `SCCharacterInvenContentsPacket` — это `u8 type, u8 numChunks (кламп ≤5), u8
  startChunkIdx`, затем ровно `numChunks` чанков по 10 слотов `sub_3C879AB0` (пустой слот =
  `u32 0`, заполненный — `Item.Write`). Rust писал `items.len()` подряд без паддинга чанка;
  теперь пишет фиксированные чанки по 10. `SCItemAcquisitionPacket` клампит count до 15
  (`sub_3C44F580`). `SCCharacterInvenInit` (`u32, u32`),
  `SCInvenExpandedPacket` (`0x051`, `sub_3C41AC70`: `u8 slotType, u8 numSlots`),
  `SCSyncItemLifespan` (`bool, i64 itemId, u32 type, i64 expire`) совпали с клиентом.
  `SCLpManagedPacket` (`0x1E8`, `sub_3C086CC0`: `u32 type`) также совпадает с Rust
  (`character_id u32`); устаревшие алиасы `SCCharacterInvenExpandedPacket` и
  `SCCharacterLpManagedPacket` удалены из `opcodes.rs` (в таблице имена
  `SCInvenExpandedPacket`/`SCLpManagedPacket`).
- **Квесты** (`sub_3C4ED960`, `sub_3C4EDAB0`): `SCQuestContextUpdatedPacket` пишет
  `[componentId, para1..4]` через `WritePiscW` (блок PISC 4 значения + 1 значение), а не
  пять сырых `i32`; `SCQuestsPacket` клампит число квестов до 20 (`sub_3C4EDAB0`).
  `SCQuestContextStarted/Completed/Reset/Failed`, `SCQuestNotifierInit`,
  `SCExpeditionInvitation/OwnerChanged/RoleChanged` (`sub_3C4149E0/4D50/4F50`) совпали.
- **Друзья/блокировки и торговля** (`sub_3C48B760`, `sub_3C417350`, `sub_3C41C390`,
  `sub_3C4D0700`): `FriendInfo`/`SCFriends`/`SCFriendStatusChanged`/`SCAddFriend` —
  3.5 `Friend.HeirLevel u8` между `level` и `health`; `SCFriends` клампит count ≤200,
  `SCBlockedUsers` — ≤500; `SCTradeLockUpdatePacket` содержит третий bool `myWill` после
  `myLock/otherLock`. Сверенные без изменений: `SCAddBlockedUser`, `SCDeleteFriend`,
  `SCDeleteBlockedUser`, `SCTeamAckRiskyAction`, `SCTeamMemberDisconnected/Moved/
  RoleChanged`, `SCTradeStarted/ItemPutup/MoneyPutup/Canceled`, `SCSlaveBound`,
  `SCSnowingEverywhere`, `SCSummonDefendant`, `SCChangeTrialState`, `SCCombatText`,
  `SCUnitFlyingStateChanged`, `SCUnitInvisible`, `SCNpcInteractionStatusChanged/
  EndedByZone`, `SCQuestRewardedByMail`, `SCSendUserMusic`.
- **Осады и трибунал** (`sub_3C4CC590`, `sub_3C4CC5D0`, `sub_3C4CC650`,
  `sub_3C4C7AB0`, `sub_3C4D07D0/08C0/09A0/09C0`): добавлены `SCSiegeSubHqPacket`
  (`u16 id + DominionUnkData`, тот же сериализатор, что `SCSiegeDeclaredPacket`) и
  `SCSiegeZoneConfigPacket` (`i32 count≤10`, затем `(u16 type, bool declaredominion)×count`).
  Сверены без изменений: `SCSiegeDeclaredPacket`, `SCSiegeMemberPacket`
  (`u16, u32, u32, bool`), `SCSiegeReinforcePacket` (`u16`), `SCSiegeStatePacket`
  (`u16 + DominionTerritoryData + DominionSiegeTimers + u32 newOwner` и `u64 reignStart`
  только при `newOwner != 0`; константа-сентинел `dword_3D8E9D0C = 0`),
  `SCTrialAudienceJoinedPacket` (`u32 + BC + string`), `SCTrialAudienceLeftPacket`
  (`BC + string`), `SCTrialCanceledPacket` (`u32`). У `SCTrialWaitStatusPacket` типы
  исправлены на `i32 order, u32 sentenceTimeMs` (`sub_3C4D09C0`; байты те же).
- **Нации и доминионы** (`sub_3C4C1700`, `sub_3C4C1820`, `sub_3C4C1900`,
  `sub_3C4C19B0/19C0/1AE0/1B80/1BD0`, `sub_3C4C1C40`, `sub_3C4C1CA0`, `sub_3C413900`…
  `sub_3C413B00`): добавлены `NationMember` и `SCNationMemberAddPacket` /
  `SCNationMemberStateChangePacket` (`u32 id, string name, u8 level, u8 heirLevel,
  u32×2, u8 state`), `SCNationMemberListPacket` (`u8 count≤20` +
  `sub_3C48B460` строки), `SCNationMemberRemovePacket` (`u32×2`),
  `SCNationRelationSetGmPacket` (`bool×2`), `SCNationRelationVotePacket` (`u32×2, bool`).
  Сверены без изменений: `SCNationInfoGet/Set`, `SCNationMemberCountListPacket`
  (`u32 count≤100 + u32,u16,u16`), `SCNationListPacket` (`sub_3C48B370` =
  `SystemFaction + title + content`), `SCNationalMonumentChangedPacket`
  (`u16, u64, i64 x, i64 y, f32 z`), `SCNationalTaxRatePacket` (`u16, i32×2, u64`),
  `SCDominionDeleted/NonPvPStopped` (`u16`), `SCDominionNonPvPStarted` (`u16, u64, u16`),
  `SCDominionOwnerChanged` (`u16, u32, u64, bool`), `SCDominionTaxChanged`
  (`u16, i32×2, bool`), `SCDominionTaxRate` (`u16, i32`). Детально сверен
  `sub_3C89E8F0` с `DominionData::write`: `DominionTerritoryData` пишет после `id2`
  `u32 maxDominionBuildings`, `u8 maxGates`, `u8 maxKeeps`, `u8 maxWalls` (в Rust не было
  `maxDominionBuildings`/`maxKeeps`, из-за чего сдвигался весь хвост) — исправлено;
  `DominionUnkData` после `limit,count,unkIds` пишет `u8 unitsCount` и строки
  `BC objId, i64 x, i64 y, f32 z` (`sub_3C89EBD0`) — добавлены `DominionUnit` и `units`;
  `DominionSiegeTimers` (`5×i32 durations, i64 started, i64 fixed, i32 bdm, u8 siegePeriod,
  unkData, unk2Data`) совпал. Обновлены `snapshots.rs` и все байтовые тесты.
- **Команда (owner offer), UCC-дуд-пакеты и ReqBattleField** (`sub_3C4CFE30`,
  `sub_3C4CFF40`, `sub_3C413F60`, `sub_3C48D080`, `sub_3C48D120`, `sub_3C48D1C0`,
  `sub_3C413FB0`, `sub_3C414060`): добавлены `SCTeamAskAcceptOwnerOfferPacket` и
  `SCTeamAskHandOverOwnerPacket` (`u32 teamId, u32 type, u8 reason, u32×2, u8 level,
  i32 gearScore`), `SCTeamHandOverOwnerOfferResultPacket` (`u32, u32, bool`);
  `SCDoodadReqBattleFieldPacket` (`i32 corp, u32 type`, opcode 0x2F
  `SCReqBattleFieldPacket`); `SCDoodadUccDataPacket` (`BC objId`, 5×u64 header в порядке
  памяти `+0,+16,+8,+24,+32`, блок `u64,u64,u64,f32,u64`, блок
  `u64,string(100),u64`, `u32 action`) и `SCDoodadUccStringPacket` (`BC objId, u64`,
  блок `u64,string(100),u64`). `SCUpdateSkillActiveTypePacket` (`u32 + u8`) совпал с
  `sub_3C4C0B40` (`SCSkillActiveTypeChangedPacket`, opcode 0x34).
- **Экспедиции, вторая часть** (`sub_3C086CC0`, `sub_3C4147E0`, `sub_3C414990`,
  `sub_3C41CAC0`, `sub_3C44EA30`, `sub_3C4158A0`): добавлены
  `SCExpeditionApplicantAccept/RejectPacket` (`u32`), `SCExpeditionApplicantResultPacket`
  (`bool + string`), `SCExpeditionImmgrationPacket` (`u32×2`),
  `SCExpeditionImmgrationCancel/RequestPacket` (`u32`), `SCExpeditionRecruitmentAddPacket`
  (`u32`), `SCExpeditionSummonPacket` (`u8 count`), `SCExpeditionCreatedPacket`
  (`SystemFaction + BC leader + u8 count≤4 + (BC id, u32 type, string name)×count`),
  `SCExpeditionWarStatePacket` (`u32,u32,bool start,[u64 protectDate if !start],bool terminated`).
  Добавлены `SCExpeditionApplicantsGetPacket` (`i32 total, i32 count` + всегда 50 строк
  `ExpeditionApplicant`: `u32 id, string name, u8 level, u8 heirLevel, u32 type,
  string memo, u64 regTime`), `SCExpeditionDescPacket` (`SystemFaction + u32, i32 exp,
  u64 protectDate, i32 warDeposit, i32 dailyExp, u64 lastExpUpdate, bool isLevelUpdate,
  u16 interest, string motdTitle, string motdContent, i32 win/lose/draw, u32×2`) и
  `SCExpeditionImmigrationListPacket` (`i32 count≤100` + строки `u32, u32, i32, i32`).
  Также добавлены `SCExpeditionRecruitmentsGetPacket` (`i32 total, page, count`, затем всегда
  15 строк `ExpeditionRecruitment`: `u32, string, u32, string, string, u64, u64, u16, i32,
  bool`, и `u8 applyCount`), `SCExpeditionWarHistoriesPacket` (`u8 count≤30` + строки
  `u32, string, u32, string, u64, i32, i32`) и `SCExpeditionWarKillScorePacket` (`u64
  remainTime` — vtable `+224` пишет 8 байт, `u32 ourTotalKills, enemyTotalKills`, всегда 10
  пар `u32,u16`, `u8 enemyCount≤10`, строки `u32, string, u16, 3×u8`). Подтверждены размеры
  методов `XlNetInputSerialize`: `+168` = 1 байт, `+200` = 3×4 байта, `+224` = 8 байт,
  `+232` = 4 байта. Добавлен `SCExpeditionListPacket` (`sub_3C414B00`: `u8 count≤20`,
  затем `count × SystemFaction`). Для `ApplicantDel/RecruitmentDel` в `opcodes.rs` нет
  констант.
- **C→S экспедиции** (`sub_3C2FDCD0`, `sub_3C2FBF20`, `sub_3C2FBFB0`, `sub_3C2F1390`,
  `sub_3C0C7E90`, `sub_3C2FDD60/DD70/DE10/DE60/DEB0/DF40/DFC0`, `sub_3C301910`,
  `sub_3C2FC060/C120/C240/C320`, `nullsub_1`): сверены существующие
  `CSCreateExpeditionPacket` (`string name, u32 id`), `CSChangeExpeditionRolePolicyPacket`
  (`sub_3C48A160`: `u32 expeditionId, u8 role, string name, 9×bool`),
  `CSChangeExpeditionMemberRolePacket` (`u8 role, u32 id`), `CSChangeExpeditionOwnerPacket`
  (`u32 id`), `CSInviteToExpeditionPacket` (`string name`),
  `CSReplyExpeditionInvitationPacket` (`u32×2, bool`), `CSLeaveExpeditionPacket` (пустое
  тело), `CSKickFromExpeditionPacket` (`u32 id`). Добавлены и байтово закреплены
  декодеры новых 3.5-запросов (пока не зарегистрированы, т.к. поведение в Rust не
  портировано): `CSDeclareExpeditionWarPacket` (`BC id, i32 money`),
  `CSExpeditionApplicantAccept/RejectPacket` (`i32 count≤50, u32×count`),
  `CSExpeditionApplicantAddPacket` (`u32 type, string memo`),
  `CSExpeditionApplicantDelPacket` (`u32 id`), `CSExpeditionApplicantsGetPacket` (пусто),
  `CSExpeditionBeginnerJoinPacket` (`u32 id`), `CSExpeditionExpAddPacket`
  (`u32 type, i32 addExp`), `CSExpeditionImmigrationCancelPacket` (пусто),
  `CSExpeditionImmigrationReplyPacket` (`bool result, u32 type`),
  `CSExpeditionImmigrationRequestPacket` (`u32 id`),
  `CSExpeditionInterestUpdatePacket` (`u32 type, u16 interest`),
  `CSExpeditionLevelUpPacket` (`u32 id`), `CSExpeditionMotdUpdatePacket`
  (`u32 type, string title, string content`), `CSExpeditionRecruitmentAddPacket`
  (`u16 interest, i32 day, string introduce`), `CSExpeditionRecruitmentDelPacket` (пусто),
  `CSExpeditionRecruitmentsGetPacket` (`bool, i16 page, u16 interest, u32×2, string name,
  u8 sortType`), `CSExpeditionSummonGetPacket` (`i32 count≤50, string×count`),
  `CSExpeditionSummonReplyPacket` (`bool result, string name`),
  `CSExpeditionWarKillScorePacket` (пусто).
- **Герои** (`sub_3C418B10/C00/C20/CB0/CC0/DA0/E10/F90/FB0/010/060`,
  `sub_3C824CD0`, `sub_3C2C5440`, `sub_3C48A450/A530`, `sub_3C086CC0`): добавлены
  `SCHeroCandidateListPacket` (`u32 type, u32 count≤20, count × HeroCandidateEntry`),
  `SCHeroCandidateNotificationPacket` (`u8 candidate`), `SCHeroElectionMailPacket` и
  `SCHeroInfoDeletedPacket` (`u32 type`), `SCHeroEventStatePacket` (`bool clearAll,
  u32 count, count × (u8 eventState, u32 type, u8 state)`), `SCHeroInfoUpdatedPacket`
  (`HeroInfo`), `SCHeroListPacket` (`u32 count≤100, count × HeroInfo`),
  `SCHeroMobilizationOrderUpdatedPacket` (`u8 action + HeroMobilizationOrder`),
  `SCHeroScoreUpdatedPacket` (`u32 score`), `SCHeroSeasonInfoPacket` (`u32×3`),
  `SCHeroSeasonOffPacket` (`u32×2`), `SCHeroVotingPacket` (`u32 type, u8 voteInfo`).
  `HeroCandidateEntry` = `8×u32 + i32 reputation`; `HeroInfo` = `7×u32 + u8`;
  `HeroEventEntry` = `u8,u32,u8`; `HeroMobilizationOrder` = `4×u32`. У
  существующего `SCHeroRankingListPacket` предел строк исправлен с 99 на 100
  (`sub_3C418E10`: count clamp 100). Добавлены незарегистрированные декодеры
  `CSHeroAbstainPacket` (`u32`), `CSHeroCandidateListPacket` (пусто),
  `CSHeroVotingPacket` (`u32×2`). У `CSHeroRankingListPacket` (`ranking_manager.rs`)
  чтение исправлено с `u32×2` на один `u32 type` (`sub_3C2F1390`) и тесты
  `ranking_flow_tests` обновлены: запрос 0x0F1 всегда возвращает полный список без
  division-среза.
- **Второй пароль** (`sub_3C4CBD30/50/DD0/E20/E40/030/050`, `sub_3C457DC0`,
  `sub_3C457F40`): добавлены `SCSecondPassAccountLockedPacket` (`u64`),
  `SCSecondPassCheckOverFailedPacket` (`u64`), `SCSecondPassChangedPacket`
  (`u8 result, u8 failedCount`), `SCSecondPassCheckedPacket` и
  `SCSecondPassClearedPacket` (`bool success, u8 failedCount`),
  `SCSecondPassCreatedPacket` (`bool`), `SCSecondPassKeyTablesPacket`
  (`u8 pktm, u32 time, 4×string`), `SCSecondPassReservedClearTimePacket` (`u64`),
  `SCSecondPassSettedPacket` (`bool passed, u64 accountUnlockTime,
  u64 clearReserveTime, u8 failedCount`). Добавлены незарегистрированные декодеры
  `CSChangeSecondPasswordPacket` (`u32 time, u8 oldTable, u8 newTable,
  string oldPass, string newPass`) и `CSCheck/CSClear/CSCreateSecondPasswordPacket`
  (`u32 time, u8 tableIndex, string pass`).
- **Зональные группы и ограничения мира** (`sub_3C48DAA0`, `sub_3C4D52B0`,
  `sub_3C4D5580`, `sub_3C4D5590`, `sub_3C4D6530`, `sub_3C4D6780`, `sub_3C48DB20`):
  добавлены `SCZoneGroupStateStartPacket` / `SCZoneGroupStateEndPacket`
  (`ZoneGroupHeader`: `u16 type, u8 state`), `SCZoneGroupStateWinnerPacket`
  (`header + u32 winnerType`), `SCZoneGroupStateBriefingPacket` (`header,
  u32 remainTime, u8 count≤6`, записи `u32 type, u32 type, i32 rank`),
  `SCZoneGroupStateScorePacket` (`header, u8 count≤20`, записи
  `u32 type, i32 score, i32 rank`), `SCZonePermissionChangedPacket`
  (`u32, u16, u32, u8 permission, i32 waitingNum`) и
  `SCWorldRestrictOwnerChangePacket` (`bool`).
- **Репутация и мобилизация фракций** (`sub_3C4C4CC0`, `sub_3C4C09F0`,
  `sub_3C4C74D0`, `sub_3C415E10`, `nullsub_1`, `sub_3C416230`): добавлены
  `SCReputationChangedPacket` (`u64 reputationUpdate, bool weeklyReset`),
  `SCReputationRelationChangedPacket` (`u32 type, i32 good, i32 bad, u64 updated,
  i16 errorMessage`), `SCReputationRelationsPacket` (`u8 count≤50`, строки
  `u32 type, i32 good, i32 bad, u64 updated`),
  `SCFactionMobilizationOrderPacket` (`u16 type, u32 type, string name`),
  `SCFactionMobilizationOrderSuccessPacket` (пусто) и
  `SCFactionRenameFailedPacket` (`u32 type, u8 renameType, i16 errorMessage,
  u64 remainTime`).
- **Мобилизация Героев C->S** (портал Heroes `h3-re-mobilization-packets`,
  ctor `sub_3C2FBD40` / `sub_3C2FDA40`, vtable slot 2 `sub_3C2F0D10` /
  `sub_3C2FE230`): `CSFactionIssuanceOfMobilizationOrderPacket` (`0x148`:
  `bc` — 3-байтный little-endian u32 через `XlNetInputSerialize +0x198` с длиной 3;
  `+0x38` — константа 1, байтов не читает),
  `CSFactionMobilizationOrderPacket` (`0x19B`: `u32 result` (`+0x98`),
  `u32 type` (`+0x78`), `u16 type` (`+0x80`)). Оба зарегистрированы на level 5;
  `SCFactionMobilizationOrderSuccessPacket` (`0x04D`) — пустое тело (`nullsub_1`).
- **Дружба NPC, следование и daily reset** (`sub_3C48BAE0`, `sub_3C4C21C0`,
  `sub_3C4C2230`, `sub_3C417190`, `sub_3C417220`, `sub_3C412BE0`): добавлены
  `SCNpcFriendshipChangedPacket` (`u32 type, i16 value, u64 time`),
  `SCNpcFriendshipListPacket` (`i32 count≤200`, строки `u32 type, i16 value,
  u64 time`), `SCFollowAskPacket` и `SCFollowRespPacket` (`BC unitId, bool`),
  `SCDailyResetPacket` (`u8 kind`). `SCBalanceLevelChangedPacket` (`sub_3C40FAA0`:
  `BC unitId` 3 байта через `+408`, опциональное поле через `+40`) + `u8 balance`;
  `SCBombUpdatedPacket` (`sub_3C410480`: `BC bombId` 3 байта). В 3.5
  `XlNetInputSerialize +40 = return 1`, поэтому поля присутствуют всегда; оба пакета
  реализованы в `misc_sc.rs` с байтовыми тестами.
- **Малые SC-пакеты** (`sub_3C4174E0`, `sub_3C4C0950`, `sub_3C4CD270`,
  `sub_3C4CD350`, `sub_3C40F300`, `sub_3C086CC0`): добавлены
  `SCGamePointInitedPacket` (`u8 kind, i32 point`), `SCMoneyAmountPacket`
  (`i32 moneyAmount`), `SCSplitCofferItemResultPacket` (`u8 type, u8 index,
  u8 type, u8 index, i16 errorMessage`), `SCStoreTradeFailedPacket` (`bool buy`),
  `SCSoundAreaEventPacket` (`bool enter, BC unitId, u32 type`),
  `SCIsUnitInFarmPacket` и `SCShowDemoModeUiPacket` (`u32 type`).
- **Дополнительные малые SC-пакеты** (`sub_3C40E840`, `sub_3C412C50`,
  `sub_3C4CC3B0`, `sub_3C4C3270`, `sub_3C4CD4B0`, `sub_3C4C7EC0`,
  `sub_3C41CDC0`, `sub_3C44EC10`): добавлены `SCAccountAttributeRemovedPacket`
  (`u8 accountAttribute, i32 extraKind`), `SCDeclarationFailureReasonPacket`
  (`i16 errorMessage, i32 param`), `SCSetExpeditionProtectDatePacket` (`u64 date`),
  `SCPremiumServiceBuyCountPacket` (`10×i32 pids, 10×i32 buyCounts`),
  `SCSysIndunIndexPacket` (`i32 zoneId, u32 instanceId, i32 instanceIndex`),
  `SCSysIndunStatPacket` (`u32 type, i32 count≤32`, строки
  `i32 idx, u32 instId, i32 restrict, i32 current`),
  `SCGachaLootPackItemLogPacket` (`i32 count≤10, i32 glpId, i32 totalCount`,
  строки `i32 galpId, i32 lastRound`) и `SCGachaLootPackItemResultPacket`
  (`i16 errorMessage`; при нуле `i32 count, i32 itemCount≤15, bool finish`,
  `itemCount × Item`). Добавлен `SCPremiumBonusListPacket` (`i32 pbid,
  u32 type, i32 bcount`, `sub_3C4C3170`). Добавлены `SCReportedSpammerPacket`
  (`i16 errorMessage, string targetName`, `sub_3C4C4BF0`), `SCMouldAskedPacket`
  (`u32 type`, `sub_3C086CC0`) и `SCRepreSentCharacterPacket` (пустое тело).
  Добавлены `SCMouldListPacket` (`i32 count≤128`, строки `u32 type,
  u64 started`; `sub_3C4BDB30` → `sub_3C489280`),
  `SCSpecialtyGoodsListPacket` (`i32 count≤20, bool isBegin, bool isEnd`,
  строки `u32 type, i32 refund, i32 noEventRefund, i32 ratio, i32 stock,
  bool canProduce, u8 currency, u8 type`; `sub_3C4C7CF0` → `sub_3C48C850`) и
  `SCSpecialtyRecordsPacket` (`u16 type, u32 type, i32 count≤256`, строки
  `i32 ratio, u64 recorded`; `sub_3C4CD150` → `sub_3C489350`). Добавлены `SCEmblemDownloadedPacket` (`EmblemData`:
  `u64 type, i32 size≤3072, bytes, u64 modified`, `sub_3C87F330`) и
  `SCEmblemUploadedPacket` (`bool success + EmblemData`, `sub_3C4142E0/42F0`).
  `SCGmDumpAchievementPacket` (`string name, i32 count≤50`, строки
  `u32 type, u64 completes`; `sub_3C417970` → `sub_3C4884D0`),
  `SCGmDumpDailyResetPacket` (`string name`, 11×`i32 value, u64 latest`;
  `sub_3C4C6D60` → `sub_3C4891C0`), `SCGmDumpGamePointPacket`
  (`string name`, 14×`u32`; `sub_3C417DA0` → `sub_3C48A350`) и
  `SCGmDumpAppellationPacket` (`string name, i32 count≤512`, строки
  `u32 type, u8 selected`; `sub_3C4C0610` → `sub_3C4BF0E0`, глобал
  `dword_3CF518D8 = 512`), `SCGmDumpNpcPacket` (`0x2B6`, `BC unitId` через
  `sub_3C41E750`, `string charName`, `i32 count≤200`, строки `u16 idx, u64 body`;
  `sub_3C44F2C0`) и
  `SCGmDumpReturnDistrictPacket` (`string name, i32 count≤160`, строки
  `i32 id, u32 type, bool isFavorite`; `sub_3C41D2E0`),
  `SCGmDumpBuycodePacket` (`string name, i32 count≤128`, строки `u8 type,
  u64 itemId, u64 buyCode, u8 status, u64 registered, u64 updated`;
  `sub_3C4C06B0` → `sub_3C4BF190` → `sub_3C4BF020`),
  `SCGmDumpRecordPacket` (`string name, i32 count≤50`, строки `u32 type,
  i32 value`; `sub_3C4C0890` → `sub_3C89BF20`) и `SCGmDumpMailPacket`
  (`string name`, затем `u64 type, u8 type, u8 status, u32 type, u64 openDate,
  u32 type, u32 type, u64 extra, i32×3 moneyAmount, string title, string text,
  u8 attachments, bool returned, u64×10 itemId, 10×Item`; `sub_3C4184A0` →
  `sub_3C48ACB0`). Добавлены `SCGmDumpCharPacket` (`PacketsA`, `0x2A3`: `i32×5 ranges,
  u8×3 types`, `sub_3C417A10`), `SCGmDumpPstatPacket` (`string name, i32×6 pstats`,
  `sub_3C4185E0`) и `SCGmDumpCompletedQuestsPacket` (`0x1E2`, `BC unitId,
  string charName, i32 count≤20`; запись `sub_3C4ED590`: `u64 type1,
  i32 type2, u8 status`, затем `u32×5 flags` бит-упакованными чанками по 4
  (`sub_3C4EDD70`/`sub_3C4EE0C0`: байт заголовка с 2-битными кодами размера
  1..4 байта на значение, затем little-endian payload), `bool is_checkset,
  BC a, u32 type3, BC b, BC c, i32 leftTime, u32 type4, u64 doodadId,
  u64 acceptTime, u8 type5, u32 acceptorType`; `sub_3C44F160`).
  Добавлены `SCGmDumpQuestsPacket` (`0x0FC`, `BC unitId, string charName`, затем
  `sub_3C4E04D0` mode 0: `i32 validFlags`, записи для установленных слотов
  (`type != 0`), у слотов 19..=25 только `i32 type`, в конце `i32 flags`),
  `SCGmDumpMatePacket` (`sub_3C418540` → `sub_3C4ECA80` → `sub_3C89D5A0`:
  `i32 type, string name, i32 type/exp/mileage, u8 userState, u64 itemId,
  f64 x, f64 y, f32 z, f32 rot, i32 hp/mp, u64 deadTime, i32 types[10]`,
  затем `sub_3C4E04D0` mode 5 без trailing flags) и
  `SCGmDumpSlavePacket` (`sub_3C4186A0` → `sub_3C89D7D0`: `i32 dbId, string name,
  i32 type×3, u64 itemId, u8×2, f64 x, f64 y, f32 z, f32 rot, i32 hp, u64 deadTime,
  bool hideSpawnEffect, u64 field168`, затем `i32 validFlags` и полные записи
  для всех установленных слотов). `GmQuestEntry` (`sub_3C48A8E0`) и
  `GmQuestDetail` (`sub_3C4EE140`: kind 1 с bit-packed 4+14 `u32`, kinds 2..12
  фиксированные блоки) проверены байтовыми тестами
  `gm_dump_quests_matches_x2game` и `gm_dump_mate_and_slave_match_x2game`.
  `SCGmDumpSubStatPacket` (`0x2b1`, `sub_3C418740` → `sub_3C48D380`, 51 значение):
  `string name` (max 128), затем 42×`f32`, `i32 maxHealth`, `i32 maxMana`,
  4×`f32`, `i32 maxAbilityResource`, 2×`f32`; проверено байтовым тестом
  `gm_dump_substat_matches_x2game`.
  `SCGmDumpRestrictInfoPacket` (`0x147`, `sub_3C4D55E0`: `string name` max 128, затем
  3 фиксированные записи через `sub_3C48C140`: `u32 index, u8 restrictCode, u32 duration,
  u64 startDate, u64 endDate`; константа в `opcodes.rs` переименована из ошибочной
  `SCGmDumpRestirctPacket` в `SCGmDumpRestrictInfoPacket`), тест
  `gm_dump_restrict_info_matches_x2game`.
  `SCGmDumpInventoryPacket` (`0x149`, `sub_3C4C0760`): `BC unitId`, `string charName` (max 128),
  `u8 inventoryType`, `u8 numChunks`, `u8 startChunkIdx`, затем `numChunks × 10` слотов через
  `sub_3C879AB0`; слот — `u32 templateId` (0 = пустой слот, конец записи), иначе `u64 id,
  u8 grade, u8 flags, i32 count, ItemDetail (sub_3C4EDE50), i64 createTime, i32 lifespanMins,
  u32 crafter, u8 worldId, i64 unsecureTime, i64 unpackTime, i64 chargeUseSkillTime` (совпадает
  с `Item.Write`). Клиентский объект хранит 5 чанков × 2000 байт, в Rust число чанков
  ограничено 5; тест `gm_dump_inventory_matches_x2game`.
  `SCGmDumpActabilityPacket` (`0x1A6`, конструктор `sub_3C4B6CE0`, константа в `opcodes.rs`
  переименована из `off_39D17428`): `sub_3C4C0560` — `string name` (max 128), затем ровно
  100 записей `sub_3C4EE860`: две `u32` (`id`, `point`) упакованы общим чанком
  (`sub_3C4EDD70`/`sub_3C4EE0C0`: 1 байт заголовка с 2-битными ширинами 1..4 байта, затем
  little-endian payload минимальной ширины), затем `u8 step`; тест
  `gm_dump_actability_matches_x2game`.
  `SCGmDumpSkillsPacket` (`0x1B1`, `sub_3C41D470`; константа переименована из
  `SCGmDumpSkillPacket` в имя класса x2game): `string name` (max 128), `i32 count`
  (кламп 128), затем `count × u32 type` (id навыков); тест
  `gm_dump_skills_matches_x2game`.
  `SCGmDumpGuidActionSlotPacket` (`0x02C`, конструктор `sub_3C3D0DF0`; константа
  переименована из `SCGmDumpExploredRegionPacket` в имя класса x2game): `sub_3C41D170` —
  `string name` (max 128), `i32 count` (кламп 1024), затем `count × (u16 type, u32 flag)`;
  тест `gm_dump_guid_action_slot_matches_x2game`.
  `SCGmDumpEquipmentPacket` (`0x154`, `sub_3C417C20`; опкод из диспетчера
  `sub_3C4E3390`: helper `sub_3C4E1D00` пишет functor в `a1 + 2728`, `(2728 - 8) / 8 = 340 =
  0x154`; константа переименована из `SCGmCommandPacket`): `BC unitId` (опциональное поле
  `+40`, в 3.5 всегда присутствует), `u8 cmd` (`"cmd"`), `u8 level`, `string params`
  (max 1023); тест `gm_dump_equipment_matches_x2game`.
  `SCGmDumpDoodadPacket` (`0x1B4`, диспетчер helper offset 3496 → `(3496 - 8) / 8 = 436 =
  0x1B4`; константа переименована из `off_39D1B5A8`): `sub_3C417B80` — `string name`
  (max 128), затем `sub_3C89CCD0`: `i32 count` (не более 16 записей), `sub_3C89D370` —
  `u64 type0, u32 type1, u32 type2, u32 id, u32 type3, u8 sub_type, u32 sub_id,
  u64 type4, i64 x, i64 y, f32 z, 16-байтный rot (sub_3C301E70: 12 + 4 байта), u32 type5,
  u32 data, u64 type6, u64 updated, u64 plant_time, Item.Write (sub_3C48A8E0),
  u32 owner_house_id, u32 consume_lp_after, u32 type7`; тест `gm_dump_doodad_matches_x2game`.
  **Исправление опкодов GmDump по `sub_3C4E3390` (M5.63):** `SCGmDumpNpcPacket` = `0x2B6`
  (было `0x0F5`), `SCGmDumpCompletedQuestsPacket` = `0x1E2` (было `0x2B6`),
  `SCGmDumpQuestsPacket` = `0x0FC` (было `0x1E2`), `SCGmDumpCharPacket` (`PacketsA`) = `0x2A3`
  (было `0x2A1`). `0x0F5` — `SCGmDumpItemGradeEnchantRatioPacket` (`sub_3C418490` →
  `sub_3C4ECA90`: `BC unitId, BC targetId, u32 zoneId, i64 zoneOrigin[3], u32 spawnerId,
  f32 spawnPos[3], f32 pos[3]`), добавлен в Rust. `0x2A1` — отдельный глобальный класс
  `SCGmDumpCharPacket` (полный профиль персонажа, `sub_3C4C0750` → `sub_3C4BF260`),
  реализован в Rust как `SCGmDumpCharProfilePacket` (60 полей в порядке сериализатора:
  `accountId` u64, `name` string≤128, `race/gender` u8, `factionId` u32, `ability[3]` u8,
  `level` u8, `posX/Y` f64, `posZ` f32, `angle[3]` f32, `exp` u32, `money` i64,
  `zoneId` u32, `nudeFace/Hair/Glasses/Horns/Tail/Body/Beard` u32, `deleted` u64,
  `health/mana` u32, `crimePoint` i16, `crimeRecord` u32, `crimeScore` i16,
  `returnDistrict/resurrectionDistrict` u32, `invenSlots` u8, `bankSlots` i16,
  `lastWorldLeave` u64, `expeditionId` u32, `deleteRequestTime` u64, `uqName` string≤128,
  `createdAt` u64, `recoverableExp/juryPoint` u32, `bankMoney` i64, `deadCount` i16,
  `rezTime` u64, `rezPenaltyDuration` u32, `gm` i16, `deadTime` u64,
  `rezWaitDuration` u32, `transferRequest` u64, `totalPlayTime` u32, `expandExpert` u8,
  `aaPoint/bankAaPoint` i64, `autoUseAaPoint/forceNameChange` u8, `penaltiedExp` u32,
  `deleteRequest` string≤14, `lastWorldLogin` u64, `highAbilityRsc` u32); тест
  `gm_dump_char_profile_matches_x2game`; `SCGmDumpReturnDistrictPacket` = `0x1D2` и
  `SCGmDumpSlavePacket` = `0x05D` подтверждены.
  Добавлен `SCGmDumpCharCustomPacket` (`0x1c0`, `sub_3C40E020` → `sub_3C4DFE10`):
  `i32 type, string name, u8 race, u8 gender, u8 level, i32 heirExp, i32 health,
  i32 mana, i32 zid, i32 type2, string factionName, i32 type3, i32 family`,
  затем `sub_3C4E04D0` mode 0 (quest slots + trailing `i32 flags`), `u8 abilities[3]`,
  `f64 x, f64 y, f32 z`, `GmCharCustomExt` (`sub_3C48E020`: `u8 ext`; при
  `ext != 0` — `i32 type1,type2,defaultHairColor,twoToneHair, f32 twoToneFirst/SecondWidth`;
  при `ext != 1` — `i32 type3,4,5, f32 weight`; при `ext != 2` —
  `GmCharCustomPart` из `sub_3C48EAA0` (`i32 type, f32 weight,scale,rotate,
  u16 moveX,moveY`), packed `u32[6]` чанками 4+2, packed `u32[3]`, `f32 weights[6]`,
  `f32 extraWeight`, `i32 lip,leftPupil,rightPupil,eyebrow,deco`, `string modifiers`),
  затем `u16 laborPower, i64 lastLaborPower, u16 localLaborPower, u16 deadCount,
  i64 deadTime, i32 rezWaitDuration, i64 rezTime, i32 rezPenaltyDuration,
  i64 lastWorldLeave, i64 moneyAmount,moneyAmount2, u16 crimePoint, i32 crimeRecord,
  u16 crimeScore, i64 deleteRequested,transferRequested,deleteDelay, i32 consumedLp,
  i64 bmPoint, i64 moneyAmount3,moneyAmount4, u8 autoUseAaPoint, i32 prevPoint,
  point, gift, i64 updated, u8 forceNameChange, i32 highAbilityRsc`.
  Проверено байтовым тестом `gm_dump_char_custom_matches_x2game` (ext = 3, 0, 1).
- **Мониторинг NPC, бот-трибунал и экипировка** (`sub_3C4BDAE0`, `sub_3C4CCFD0`,
  `sub_3C4CD400`, `sub_3C4D4A30`, `sub_3C410590`, `sub_3C4105E0`): добавлены
  `SCMonitorNpcSpawnedPacket` (`u32 type, bool spawned`),
  `SCSpawnedMonitorNpcsPacket` (`u16 count, count × u32 type`),
  `SCSuspectGoingBotTrialPacket` (`u32, u32, bool kicked`),
  `SCUnitEquipmentsRndAttrUnitModifierAvtivateChangedPacket` (`u32 flags` —
  упакованный битфилд из 29 булевых слотов),
  `SCBossTelescopeToggledPacket` (`bool on, f32 range`) и
  `SCBossTelescopeUnitsPacket` (`bool last, u8 count≤10`, затем
  `BossTelescopeUnit`: `BC id, u32 type, 9-байтовая packed position
  (sub_3C4EE460), string name`, `sub_3C4105E0` → `sub_3C48CDC0`).
  Подтверждено, что слоты `XlNetInputSerialize` `+40` = `return 1`, `+48` =
  `nullsub_1`, поэтому добавлены `SCDisarmamentChangedPacket` (`BC unitId,
  bool useDisarmament, u8×4`, `sub_3C413800`) и `SCGlideBuffRemovedPacket`
  (`BC unitId, u32 type, 9-байтовая packed position`, `sub_3C4178C0`).
- **Благословение/высокие способности** (`sub_3C40E520`, `sub_3C419250`,
  `sub_3C4193B0`): добавлены `SCAboxBlessUthstinApplyStatsPacket` (`BC unitId,
  bool bResult, i32×5 stats`), `SCHighAbilityExpChangedPacket` (`BC id,
  u8 highAbility, u8 ability, i32 exp, i16 errorMessage`) и
  `SCHighAbilityLevelUpPacket` (`BC id, u8 highAbility, u8 ability`).
- **Системные фракции и экспедиции** (`sub_3C489F10`, `sub_3C414920`, `sub_3C414BF0`,
  `sub_3C415530`, `sub_3C4154E0`, `sub_3C415630`, `sub_3C414970`, `sub_3C414BA0`,
  `sub_3C414ED0`, `sub_3C415680`, `sub_3C415750`, `sub_3C415810`):
  `SystemFaction` 3.5 — `u32 id, u32 motherId, string name, u32 ownerId, string ownerName,
  i8 unitOwnerType, u8 politicalSystem, i64 created, bool aggroLink, bool diplomacyTarget,
  u8 allowChangeName, i64 renameTime`; Rust писал `aggroLink` сразу после `id` и не имел
  `rename_time` — исправлено (затронуты фракционные пакеты, нации, `SCExpeditionSponsorChanged`).
  `SCExpeditionRolePolicyListPacket` и `SCExpeditionMemberListPacket` клампят count до 20;
  `ExpeditionRolePolicy` и `ExpeditionMember` совпали с `sub_3C48A160`/`sub_3C4899C0`.
  Сверены без изменений `SCExpeditionDismissed/Invitation/OwnerChanged/RoleChanged/
  RolePolicyChanged/SponsorChanged/ShowRenameUI/MemberStatusChanged`. Добавлены
  `SCExpeditionExpAddPacket` (`i32`), `SCExpeditionMemberListEndPacket` (`u32×2`),
  `SCExpeditionRejoinFailPacket` (`u8 + u64`), `SCExpeditionSummonGetPacket`
  (`i32 count≤50 + u32×count`), `SCExpeditionWarDeclarationMoneyPacket` (`BC + i32`),
  `SCExpeditionSummonSuggestPacket` (`string + u32 + 3×f32`).
- **Плоты/скиллы** (`sub_3C4C3A60`, `sub_3C4EEE80`, `sub_3C4C3090`, `sub_3C4C3000`):
  `PlotObject::Position` в 3.5 — `u8 type=2`, затем **две** пары
  `packed position (9) + i8×3 rotation` (`sub_3C4EEE80` вызывает `sub_3C4EE460`
  дважды: позиция+`aRotX/Y/Z`, затем вторая позиция+`aLinerotX/Y/Z`); Rust писал
  только одну пару — добавлены поля `x2..yaw2`, `plots.rs` дублирует позицию.
  `SCPlotEventPacket` клампит `targetUnitCount` до 201 (`sub_3C4C3A60`); вторая
  пара `objId2` (`BC 0`) и `duration2` (`u16 0`) пока фиксированы нулями.
  Добавлен отсутствовавший `SCPlotProcessingTimePacket` (`u32 type, u64 processingTime`,
  `sub_3C4C3090`). Сверены без изменений: `SCPlotCastingStopped/ChannelingStopped`
  (`u16 tl, u32 duration, bool lastEvent`) и `SCPlotEndedPacket` (`u16 tl`).
- **Дуды и гиммики** (`sub_3C4C0400`, `sub_3C41DE80`, `sub_3C44EF40`, `sub_3C41D070`,
  `sub_3C41CF90`, `sub_3C413BE0`, `sub_3C413C80`, `sub_3C410D40`, `sub_3C413D20`,
  `sub_3C413E40`, `sub_3C4177F0`, `sub_3C4178A0`, `sub_3C48A3A0`):
  `SCDoodadsCreatedPacket` и `SCGimmicksCreatedPacket` клампят count до 30;
  `SCDoodadsRemovedPacket` — count clamp 400, id упакованы группами по 8: `BC id`
  присутствующих, затем байт-маска (ранее Rust писал `BC id + bool` на каждый id);
  `SCGimmicksRemovedPacket` — clamp 500; `SCGimmickJointsBrokenPacket` — clamp 200
  (`u32 gimmickId, i32 jointId, i32 epicenter`). Добавлены отсутствовавшие
  `SCDoodadInteractionCallbackPacket` (`BC + u32 + u32`), `SCDoodadOwnershipTimeResetPacket`
  (`BC`), `SCGimmickGraspedPacket` (`u32 + u32 + bool`), `SCGimmickResetJointsPacket` (`u32`).
  Сверены без изменений: `SCDoodadChanged`, `SCDoodadCommon1`
  (`CompleteQuest/PhaseMsg/QuestAccept/Sound` = `BC + u32`), `SCDoodadOriginator`,
  `SCDoodadPhaseChanged` (порядок, `i64 freshness`, `u32 crafter`), `SCDoodadPuzzleScene`,
  `SCGimmickMovement` (`u32 time + position + quat + vel + angvel + scale`), торговые
  `SCTradeCanceled/ItemPutup/ItemTookdown/MoneyPutup/OkUpdate` (`SCTradeMade` уже был).
  Известны, но ещё не реализованы: `SCDoodadReqBattleFieldPacket` (`sub_3C413F60`: `i32 corp,
  u32 type`, опкод не подтверждён), `SCDoodadUccDataPacket` (`BC + UCC-блоки с 5×u64 +
  u32 action`) и `SCDoodadUccStringPacket` (`BC + u64 type + u64/string(100)/u64`).
- **Юниты** (`sub_3C4D2710`/`sub_3C48D280`, `sub_3C4D2F80`, `sub_3C4D2ED0`,
  `sub_3C4D2C00`, `sub_3C4D6390`, `sub_3C4D2480`): `SCUnitImpulsePacket` 3.5 —
  `BC targetUnitId, SkillCaster, 12 f32` (vel, angvel, impulse, angImpulse); удалён
  legacy-формат `BC + f32(objId<<8)`, `SCImpulseUnitPacket` стал type alias этого же
  пакета. `SCUnitsRemovedPacket`: count `u16` клампится до **350** (было 500).
  Добавлены отсутствовавшие `SCUnitTrackedPacket` (`BC + u32`),
  `SCUnitOpenEquipInfoPacket` (`BC + bool`), `SCUnitCollisionResultPacket`
  (`position i64,i64,f32 + f32 impactVel`, opcode 0xEC `SCUnitCollisionResultDebug`),
  `SCUnitEquipmentIdsPacket` (`BC + 29×u64`). Сверенные без изменений:
  `SCUnitGmModeChanged`, `SCUnitIdleStatus`, `SCUnitLocation` (`BC + packed position`),
  `SCUnitLootingState`, `SCUnitOffline`, `SCUnitPortalUsed`, `SCUnitPvPPointsChanged`,
  `SCUnitFlyingStateChanged`, `SCUnitBountyMoney`.
- **Команда и скиллы** (`sub_3C4D0270`, `sub_3C4CC700`, `sub_3C4C0030`, `sub_3C48C960`,
  `sub_3C4ECCF0`, `sub_3C4D0220`, `sub_3C4CFDE0`, `sub_3C4CFF20`, `sub_3C4CC810`,
  `sub_3C4CC870`): `SCTeamRemoteMembersExPacket` клампит count до 50; `SCSkillCooldownResetPacket`
  — `BC, u32 skillId, u32 tagId` и **4** bool (`gcd, rstc, rtsc, rtstc`; в Rust был только `gcd`);
  `SCAiAggroPacket` — `BC npcId, i32 count (clamp 100)` и `count` записей
  `BC hostileId, i32×3, u8 topFlags` (Rust писал одну запись). Сверенные без изменений:
  `SCTeamAreaInvited`, `SCTeamBecameRaidTeam`, `SCTeamDismissed`, `SCTeamOwnerChanged`,
  `SCTeamMemberRoleChanged`, `SCTeamLootingRuleChanged`/`LootingRule` (`u8,u8,u32,bool`),
  `TeamMemberInfo::WritePerson` (`u32, u64, u8 level, u8 heir, PISC×4, position`,
  3+3 ability bytes, `offline bool`, `u8 diceBidRule`), `SCSkillLearned` (`u32`),
  `SCSkillsReset` (`BC + u8`), `SCPlotCastingStopped` (`u16, u32, bool`). Сверено по
  x2game: `SCSkillActiveTypeChangedPacket` (`sub_3C4C0B40`: опциональный `u32 type`
  через `+40`, затем `u8 activeType`) — это C# `SCUpdateSkillActiveTypePacket` (0x034),
  Rust совпадает; `SCListSkillActiveType` (`sub_3C41B770` + `sub_3C86F530`: `u32 count≤100`,
  записи `u32 skillType + u8 activeType`) — это `SCListSkillActiveTypsPacket` (0x1FC),
  Rust `SCListSkillActiveTypePacket` совпадает. `SCTeamAskAcceptOwnerOffer/AskHandOverOwner/
  HandOverOwnerOfferResult` и `SCPlotProcessingTime` реализованы ранее (M5.15/M5.12).
- **`SCAddCharacterPStatPacket`** (`sub_3C40EED0`, 0x201): `BC id` (3 байта через
  `+408/+416`), `i16 pstat` (`+160`), `i32 add` (`+152`); C# 3.5 содержит только опкод.
  В Rust добавлен `SCAddCharacterPStatPacket` с байтовым тестом
  `add_character_pstat_matches_x2game`.
- **Рабы, урон среды, привязка, контроллер скилла** (`sub_3C4CCA10`, `sub_3C4CCB80`,
  `sub_3C4CCD00`, `sub_3C48C560`, `sub_3C489420`, `sub_3C4EF000`, `sub_3C23BDA0`):
  `SCSlaveCreatedPacket` 3.5 — `BC, u16, BC, u64 slaveType, string` (без `bool` перед
  `u64`); `SCSlaveDespawnPacket` — `BC + bool success` (в Rust не было `success`);
  `SCSlaveStatePacket` — `BC, u16, u64 type`, затем две секции
  `count i32 (clamp 150) + count×(u32,u32,u32)` (skills и tags), затем `string`, `u32`,
  `u32` (добавлены поля `slave_type/skills/tags`); `SCEnvDamagePacket` для
  `source == Collision (3)` пишет `u64 x, u64 y, f32 z, f32 impact, u8 p`
  (добавлены поля); `SCUnitAttachedPacket` для `(point == 0, objId == 0)` пишет
  одиночный `0xFF` без BC id; `SCSkillControllerStatePacket` пишет
  `len/teared/cutouted` только при `scType == 0`. Сверенные без изменений:
  `SCMySlave`, `SCSlaveRemoved` (`BC, u16`), `SCSlaveBound`, `SCBuffCreated`,
  `SCBuffUpdated`, `SCBuffRemoved`, `SCTargetChanged`, `SCUnitDetached`,
  `SCUnitFlyingStateChanged`, `SCUnitPoints`, `SCBlinkUnit`, `SCUnitModelPostureChanged`.
- **Жильё, вторая часть** (`sub_3C4123D0`, `sub_3C419C80`, `sub_3C419AB0`):
  `SCConstructHouseTaxPacket` 3.5 имеет после `isHeavyTaxHouse` **4** денежных `i32`
  (`base`, `deposit`, `total`, `oneWeek`) и финальный `hostileTaxRate: i32`; Rust писал
  только 3 денежных поля без `oneWeekTaxMoneyAmount` и `hostileTaxRate` — добавлено.
  `SCHouseSoldPacket.newOwnerAcc` — `u64` (8 байт), а не `u32`. `SCHouseRotated` =
  `bc objId + f32 zRot`; `SCHouseOwnerNameChanged` = `u16 tl + string`;
  `SCHousingDecoLimitExpanded` = `u16 tl + i32 count`; `SCHouseBuildProgress` =
  `u16 tl, u32 type, i32 allStep, i32 curStep`; `SCHousePermissionChanged`,
  `SCHouseResetForSale`, `SCHouseSetForSale`, `SCHouseFarm`, `SCHousingRecoverToggle`
  совпали с клиентом.
- **Жильё** (`sub_3C419DE0`): `SCHouseTaxInfoPacket` 3.5 — `u16 tl, i32 dominionTaxRate,
  i32 hostileTaxRate, i32 moneyAmount, i32 moneyAmount2, i64 due, bool isAlreadyPaid,
  u8 weeksWithoutPay, u8 weeksPrepay, bool isHeavyTaxHouse`. В Rust отсутствовал
  `hostileTaxRate`, `weeksWithoutPay` был `i32` перед `isAlreadyPaid`, не было
  `weeksPrepay`; исправлено. Сверенные без изменений: `SCChangeTrialStatePacket`,
  `SCCombatTextPacket`, `SCDeleteFriendPacket`, `SCDeleteBlockedUserPacket`,
  `SCNpcInteractionStatusChanged/EndedByZone`, `SCQuestRewardedByMail`, `SCSendUserMusic`,
  `SCSlaveBound`, `SCSnowingEverywhere`, `SCSummonDefendant`, `SCTeamMemberLeaved`,
  `SCTradeItemPutup`, `SCTradeMoneyPutup`, `SCUnitFlyingStateChanged`, `SCUnitInvisible`.
- **Движение** (`MoveType`, `UnitMove`, `ShipMove`, `VehicleMove`, `SCUnitMovements`):
  `MoveTypeEnum` 3.5: `Vehicle=2`, второй vehicle-вариант `3` (`Vehicle2`), `Ship=4`,
  `ShipRequest=5`, `Transfer=6`; `MoveTypeActorFlags` — `u16` (fall velocity — бит
  `0x8000`, `MaxPushedUnitId` — `0x100`, пишется `u32` в конце). В `UnitMove` блок
  grounded-creature (бит `0x20`) содержит `gcFlags u8, gcPart u16, gcPartId u16` перед
  позицией/поворотом. `ShipMove` содержит `rpm u8` между throttle и zoneId; `VehicleMove`
  клампит число `wheelAngVel` до `0x12`. `SCUnitMovementsPacket` пишет `count u16`
  (кламп 350), затем для каждого элемента `bc id`, байт `MoveType.Type` и тело типа.

## Осталось проверить

- 528 классов, у которых опкод не задаётся непосредственной константой в конструкторе
  (передаётся фабрикой/таблицей) — нужно добить дизассемблером/таблицей диспетчера.
- Полные раскладки `Character`/`CharacterState`/`UnitStatePacket` и ~800 остальных пакетов.
- `SCResultRestrictCheckPacket` в клиенте не найден: 0x15D — это `SCNotifyUIMessagePacket`;
  C#-класс с таким именем требует пересмотра.
- `CSGameGuardPacket`/`CSGameGuard_05_Packet` отсутствует в `skills/x2game` (в C# 0xFFF);
  есть только S->C `SCGameGuardRequestPacket` — C2G-пакет не портируется.
- `SCResponseUIDataPacket`: раскладка подтверждена (совпадает с текущим Rust).
- Крипто-слой 3.5 (`net/crypto.rs`): портированы `StoCEncrypt` (векторы совпадают с C#),
  `Crc8`, `WriteKeyParams` (256 байт: modulus 128 + 125 нулей + exponent), `StoreClientKeys`
  (RSA PKCS#1 v1.5 + вывод `XorKey` для 3.5.3.0), `Decode` (XOR + AES-128-CBC), счётчики
  сообщений. Ещё не встроено в `net/packet.rs` и `net/listener.rs` (level 5 framing).
- `Characters`/`CharacterState`/`SCUnitStatePacket` — перенести раскладки 3.5.

## Живой 3.5-клиент: сверка JSONL-записи трафика (M7.2, `4cd3d0a`)

Запущен `Scripts/client_log_parity.py` на реальной записи клиентского лога
(`loginklassik_aac.jsonl`, 9691 кадр, порты 1237/1239/1250):

```
frames: 9691; by_stream: {(1237, 'C2S'): 3, (1237, 'S2C'): 4, (1239, 'C2S'): 717,
  (1239, 'S2C'): 7978, (1250, 'C2S'): 535, (1250, 'S2C'): 454}
S->C game frames: 7978; distinct opcodes: 140 (Rust sc: 730, C# SCOffsets: 731)
S->C fieldError: 0; C->S fieldError (excluding encrypted handshake): 0;
unknown S->C opcodes: Rust 0, C# 0
```

- Все **7978** S→C кадров игрового потока декодированы клиентом без `fieldError`;
  все **140** различных S→C опкодов присутствуют и в Rust `opcodes::sc` (730), и в
  C# `SCOffsets` (731).
- Единственный `fieldError: true` во всей записи — исходящий зашифрованный
  `CSAesXorKey` (level 5, opcode 148): клиентский парсер видит нулевые длины
  `lenaeskey`/`lenxorkey` в ciphertext, это ожидаемо.
- Проверка воспроизводима: `python Scripts/client_log_parity.py <capture.jsonl>`;
  граничные случаи (ошибка декодирования S→C, посторонняя ошибка C→S, неизвестный
  опкод, битый JSON, шифрованный handshake) покрыты
  `Scripts/test_client_log_parity.py` (7/7).

## Live headless 3.5-клиент: базовые действия (`1262a72`, M7.2)

Прогон `AAEMU_LIVE_LOGIN=127.0.0.1:1237 cargo test -p aaemu-testclient --test live_world_entry_35`
против реальных Rust `aaemu-login` + `aaemu-game`, MySQL `aaemu_main_login`/`aaemu_main_game`
и 3.5 `compact.sqlite3` + клиентских данных `game_pak`: **2 passed / 0 failed**.

```
[live] lobby entry handshake: 0x15D + 0x2A4 ok
[live] selected character ... SCCharacterState 1017 bytes
[live] spawned obj 13057 at (105.0, 100.0, 99.9998): SCUnitStatePacket 613 bytes
[live] chat echoed live35-hello
[live] inventory bag swap acknowledged (41 bytes)
[live] movement frame accepted
[live] quest refusal answered 0x0F0 err=2
[live] skill cast answered: [1db]
[live] movement persisted on disconnect: x 105 -> 105.5
```

В логах серверов нет ошибок расшифровки или неизвестных пакетов; единственная
ошибка БД (`account_attributes.kind_value`) была вызвана устаревшей схемой
localhost-БД и устранена replay-safe миграцией `SQL/updates/2026-12-17_...`.

## M5.3: аудит паритета C# 3.5 ↔ Rust (`df91705`)

`python Scripts/skills_parity_audit.py --check` (оракул `AAC3500`, без изменений C#):

```
C# files: 418; public methods: 357; direct Rust match: 298;
documented merged: 59; unclassified: 0
```

59 merged-методов явно задокументированы с указанием Rust-модуля (например,
`ReleaseOccupancy` → `systems/npcs/doodad/occupancy.rs`, `BullsEyeReduction` /
`FlexibilityReduction` → `systems/skills/skill/apply.rs`, `ApplyActability` →
`systems/skills/effects/combat.rs`, `ReportDeathByPvp`/`ReportDeathByNpc` →
`systems/skills/combat/{pvp,death}.rs`, visual setters → `models/unit_model.rs`).
