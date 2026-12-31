import re, pathlib

here = pathlib.Path(__file__).resolve().parent
# rust/tools/opcode_coverage -> _AAClassic/AAC3500
csrc = (here / ".." / ".." / ".." / ".." / "AAC3500").resolve()
out = (here / ".." / ".." / "crates" / "aaemu-game" / "src" / "opcodes.rs").resolve()

files = [
    ('cs', 'CSOffsets', 'AAEmu.Game/Core/Packets/C2G/CSOffsets.cs'),
    ('sc', 'SCOffsets', 'AAEmu.Game/Core/Packets/G2C/SCOffsets.cs'),
    ('pp', 'PPOffsets', 'AAEmu.Game/Core/Packets/Proxy/PPOffsets.cs'),
    ('gl', 'GLOffsets', 'AAEmu.Game/Core/Packets/G2L/GLOffsets.cs'),
    ('lg', 'LGOffsets', 'AAEmu.Game/Core/Packets/L2G/LGOffsets.cs'),
]

# Names/value overrides verified against the 3.5 client in `skills/x2game`
# (IDA Pro, analysis/x2game.i64; see Docs/x2game-verification.md).
overrides = {
    'cs': {
        'CSAllowRecoverPacket': 0x16f,
        'CSHangPacket': 0x131,
        'CSListSpecialtyGoodsPacket': 0x19c,
        'CSRequestSecondPasswordKeyTablesPacket': 0x118,
        'CSTeleportEndedPacket': 0x89,
    },
    'sc': {
        'SCNotifyUIMessagePacket': 0x15d,
        'SCUiMessageNoticePacket': 0x214,
        'SCMoneyAmountPacket': 0x3f,
        'SCOtherTradeMoneyPutupPacket': 0xa6,
        'SCQuestAcceptConditionalPacket': 0x139,
        'SCQuestUnitReqFailedPacket': 0x1d0,
        'SCRacingResultPacket': 0x233,
        'SCShowCommonFarmPacket': 0x241,
        'SCSpecialtyGoodsListPacket': 0x06,
        'SCSpecialtyGoodsPacket': 0x6e,
        'SCRepreSentCharacterPacket': 0x259,
        'SCRepresentCharacterPacket': 0x259,
        'SCWorldInteractionCanceledPacket': 0x8e,
        'SCChatSpamConfigPacket': 0x2d6,
        'SCSiegeZoneConfigPacket': 0x229,
    },
    'pp': {},
    'gl': {},
    'lg': {},
}

aliases = {
    'cs': [
        ('CSChangeAutoUseAAPointPacket', 0x21, 'renamed in 3.5: CSChangeAutoUseAaPointPacket'),
        ('CSICSBuyAAPointPacket', 0x44, 'renamed in 3.5: CSBuyAaPointPacket'),
        ('CSRequestSetBountyMoneyPacket', 0xee, 'renamed in 3.5: CSRequestSetBountyPacket'),
        ('CSSendBountyUpdatePacket', 0x18d, 'renamed in 3.5: CSUpdateBountyPacket'),
        ('CSSelectSysInstanceChannelPacket', 0xfff, 'not in 3.5 CSOffsets'),
    ],
    'sc': [
        ('CDominionStartUnkPacket', 0xfff, 'not in 3.5 SCOffsets'),
        ('CSQuestAcceptConditionalPacket', 0x139, 'client name: SCQuestAcceptConditionalPacket'),
        ('SCAreaTeamMessagePacket', 0x132, 'renamed in 3.5: SCAreaTeamMsgPacket'),
        ('SCCharacterListPacket', 0x76, 'client name: CharacterListPacket'),
        ('SCCharacterStatePacket', 0x17e, 'client name: CharacterStatePacket'),
        ('SCChatLocalizedMessagePacket', 0xfff, 'not in 3.5 SCOffsets'),
        ('SCCraftItemUnlockPacket', 0x242, 'renamed in 3.5: SCCraftItemNulockPacket'),
        ('SCDominionEndUnkPacket', 0xfff, 'not in 3.5 SCOffsets'),
        ('SCFactionListPacket', 0x296, 'renamed in 3.5: SCSystemFactionListPacket'),
        ('SCInstantGameInviteTimeoutPacket', 0xfff, 'not in 3.5 SCOffsets'),
        ('SCInstantGameStatePacket', 0xfff, 'not in 3.5 SCOffsets'),
        ('SCInvitationCanceledPacket', 0x2af, 'renamed in 3.5: SCInviteCanceledPacket'),
        ('SCItemTaskNotifyPacket', 0xfff, 'not in 3.5 SCOffsets'),
        ('SCNationShowRenameUIPacket', 0x28c, 'renamed in 3.5: SCNationShowRenameUiPacket'),
        ('SCNpcInteractionStatusChangedPacket', 0x49, 'renamed in 3.5: SCNpcInteractionStatusChangePacket'),
        ('SCRankCharacterPacket', 0xfff, 'not in 3.5 SCOffsets'),
        ('SCRankSnapshotPacket', 0xfff, 'not in 3.5 SCOffsets'),
        ('SCTeleportUnitPacket', 0x157, 'renamed in 3.5: SCUnitTeleportPacket'),
        ('SCUnitImpulsePacket', 0x16e, 'renamed in 3.5: SCImpulseUnitPacket'),
        ('SCUnkPacket15', 0xfff, '1.2 anonymous packet, not in 3.5 SCOffsets'),
        ('SCUnkPacket16', 0xfff, '1.2 anonymous packet, not in 3.5 SCOffsets'),
    ],
}

lines = []
lines.append('//! Opcode tables for the 3.5 client (ArcheAge Classic 3.5, `aac35@16055`,')
lines.append('//! `skills/x2game`).')
lines.append('//!')
lines.append('//! Base values come from `AAC3500` (`Core/Packets/{C2G/CSOffsets,G2C/SCOffsets,`')
lines.append('//! `Proxy/PPOffsets,G2L/GLOffsets,L2G/LGOffsets}.cs`); values marked in `overrides` and')
lines.append('//! client class names were verified against `skills/x2game/analysis/x2game.i64` with')
lines.append('//! IDA Pro (`Docs/x2game-verification.md`). `0xfff` marks packets the 3.5 offsets')
lines.append('//! leave unassigned.')
lines.append('#![allow(non_upper_case_globals, dead_code)]')
lines.append('')

for key, offname, rel in files:
    txt = (csrc / rel).read_text(encoding='utf-8-sig', errors='replace')
    consts = re.findall(r'public const ushort (\w+)\s*=\s*(0x[0-9a-fA-F]+)', txt)
    # de-dup keeping first occurrence (C# would not compile duplicates)
    seen = {}
    ordered = []
    for n, v in consts:
        if n not in seen:
            seen[n] = int(v, 16)
            ordered.append(n)
    for n, v, note in aliases.get(key, []):
        if n not in seen:
            seen[n] = v
            ordered.append(n)
    for n, v in overrides.get(key, {}).items():
        if n not in seen:
            ordered.append(n)
        seen[n] = v
    lines.append(f'/// `{offname}`')
    lines.append(f'pub mod {key} {{')
    for n in ordered:
        lines.append(f'    pub const {n}: u16 = 0x{seen[n]:03x};')
    lines.append('')
    lines.append('    /// `(opcode, name)` pairs, for logging unknown / not-yet-ported packets.')
    lines.append("    pub const NAMES: &[(u16, &str)] = &[")
    first = {}
    for n in ordered:
        first.setdefault(seen[n], n)
    for v in sorted(first):
        lines.append(f'        (0x{v:03x}, "{first[v]}"),')
    lines.append('    ];')
    lines.append('}')
    lines.append('')

lines.append('/// Looks up the C# constant name for an opcode in one of the [`NAMES`](cs::NAMES) tables.')
lines.append("pub fn name_of(table: &[(u16, &'static str)], opcode: u16) -> Option<&'static str> {")
lines.append('    table.iter().find(|(op, _)| *op == opcode).map(|(_, n)| *n)')
lines.append('}')
lines.append('')

out.write_text('\n'.join(lines), encoding='utf-8')
print('wrote', out, len(lines), 'lines')
