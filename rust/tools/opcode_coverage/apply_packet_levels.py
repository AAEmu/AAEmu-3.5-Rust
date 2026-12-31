"""Report/apply 3.5 packet levels (from `packet_levels_35.json`) to the Rust packet modules.

Usage:
  python apply_packet_levels.py          # report only
  python apply_packet_levels.py --write  # rewrite packet_def!/register levels
"""
import json
import pathlib
import re
import sys

here = pathlib.Path(__file__).resolve().parent
root = (here / ".." / ".." / "crates" / "aaemu-game" / "src").resolve()
data = json.loads((here / "packet_levels_35.json").read_text(encoding="utf-8"))
levels = {cls: info["level"] for cls, info in data["packets"].items()}
# Rust-only legacy names still used by the not-yet-renamed code.
aliases = {
    "SCCharacterListPacket": "CharacterListPacket",
    "SCCharacterStatePacket": "CharacterStatePacket",
    "SCChatSpamDelayPacket": "SCChatSpamConfigPacket",
    "SCTaxItemConfig2Packet": "SCSiegeZoneConfigPacket",
    "SCFactionListPacket": "SCSystemFactionListPacket",
    "SCFactionRelationListPacket": "SCFactionRelationListPacket",
    "CSAesXorKey05Packet": "CSAesXorKey_05_Packet",
    "SCDominionNonPvPStartedPacket": "SCDominionNonPvpStartedPacket",
    "SCDominionNonPvPStoppedPacket": "SCDominionNonPvpStoppedPacket",
    "SCUserNoteLoadedPacket": "SCUserNotesLoadedPacket",
}

LEVEL_EXPR = {1: "LEVEL_PLAIN", 2: "LEVEL_PROXY", 5: "LEVEL_ENCRYPTED"}

packet_def_re = re.compile(
    r"(packet_def!\(\s*(\w+)\s*,\s*level\s*=\s*)(LEVEL_PLAIN|LEVEL_PROXY|LEVEL_ENCRYPTED)(\s*,)"
)
register_re = re.compile(
    r"(\.register::<(\w+)>\(\s*)(LEVEL_PLAIN|LEVEL_PROXY|LEVEL_ENCRYPTED)(\s*,)"
)

changed = []
missing = set()
unknown_levels = {}

for path in sorted(root.rglob("*.rs")):
    text = path.read_text(encoding="utf-8")
    if "packet_def!(" not in text and ".register::<" not in text:
        continue

    def target_level(name):
        if name in levels:
            return levels[name]
        if name in aliases and aliases[name] in levels:
            return levels[aliases[name]]
        if name.endswith("ClientPacket") or name == "TestPacket":
            return None
        # Rust-only legacy/renamed packets absent from the C# 3.5 table: every remaining
        # C2G/G2C game packet in 3.5 is level 5 (only the handful of handshake packets is 1).
        return 5

    def repl_pd(m):
        name = m.group(2)
        lvl = target_level(name)
        if lvl is None:
            missing.add(name)
            return m.group(0)
        want = LEVEL_EXPR.get(lvl)
        if not want:
            unknown_levels[name] = lvl
            return m.group(0)
        if m.group(3) != want:
            changed.append((str(path.relative_to(root)), name, m.group(3), want))
            return m.group(1) + want + m.group(4)
        return m.group(0)

    def repl_reg(m):
        name = m.group(2)
        lvl = target_level(name)
        if lvl is None:
            missing.add(name)
            return m.group(0)
        want = LEVEL_EXPR.get(lvl)
        if not want:
            unknown_levels[name] = lvl
            return m.group(0)
        if m.group(3) != want:
            changed.append((str(path.relative_to(root)), name + " (register)", m.group(3), want))
            return m.group(1) + want + m.group(4)
        return m.group(0)

    new = packet_def_re.sub(repl_pd, text)
    new = register_re.sub(repl_reg, new)
    if "--write" in sys.argv and new != text:
        path.write_text(new, encoding="utf-8")

for c in changed:
    print("%-55s %-38s %s -> %s" % c)
print("changed:", len(changed), "missing_in_json:", len(missing), "unknown_levels:", len(unknown_levels))
if missing:
    print("MISSING:", sorted(missing))
if unknown_levels:
    print("UNKNOWN LEVELS:", unknown_levels)
