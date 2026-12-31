"""Extract packet class -> level from the AAC3500 C# 3.5 server.

Sources:
  * `AAEmu.Game/Core/Network/Game/GameNetwork.cs` (C2G `RegisterPacket(offset, level,
    typeof(Class))`; level can be 1 or 5),
  * `AAEmu.Game/Core/Packets/G2C/*.cs` (`: GamePacket(SCOffsets.X, level)` or
    `: base(SCOffsets.X, level)`),
  * `AAEmu.Game/Core/Packets/Proxy/*.cs` (level 2).

Output: `packet_levels_35.json` next to this script:
  {"(level, source)" ...
   "packets": {"ClassName": {"level": 5, "direction": "SC"|"CS"|"PP", "opcode_name": "..."} },
   "conflicts": {...}, "unparsed": [...] }
"""
import json
import pathlib
import re

here = pathlib.Path(__file__).resolve().parent
base = (here / ".." / ".." / ".." / ".." / "AAC3500").resolve()
out = here / "packet_levels_35.json"

packets = {}
conflicts = {}
unparsed = []


def add(cls, level, direction, opcode_name):
    entry = {"level": int(level), "direction": direction, "opcode_name": opcode_name}
    if cls in packets and packets[cls]["level"] != entry["level"]:
        conflicts.setdefault(cls, [packets[cls]]).append(entry)
        # Prefer the registration table (C2G) / first explicit level; report conflict.
        return
    packets[cls] = entry


# --- C2G registration table (includes Proxy? only C2G classes) -------------------------------
game_network = (base / "AAEmu.Game/Core/Network/Game/GameNetwork.cs").read_text(
    encoding="utf-8-sig", errors="replace"
)
for line in game_network.splitlines():
    if line.lstrip().startswith("//"):
        continue
    m = re.search(
        r"RegisterPacket\(\s*((?:CS|PP|LC)Offsets\.)?(\w+)\s*,\s*(\d+)\s*,\s*typeof\(\s*(\w+)\s*\)\s*\)",
        line,
    )
    if m:
        prefix, opcode_name, level, cls = m.group(1) or "", m.group(2), m.group(3), m.group(4)
        direction = "PP" if prefix.startswith("PP") else "CS"
        add(cls, level, direction, opcode_name)

# --- G2C / Proxy class declarations / base calls ---------------------------------------------
packet_dirs = {
    "SC": base / "AAEmu.Game/Core/Packets/G2C",
    "PP": base / "AAEmu.Game/Core/Packets/Proxy",
}
for direction, pdir in packet_dirs.items():
    for path in sorted(pdir.glob("*.cs")):
        txt = path.read_text(encoding="utf-8-sig", errors="replace")
        classes = re.findall(r"\bclass\s+(\w+Packet)\b", txt)
        # base calls / declaration constructors with explicit level
        if direction == "SC":
            pat = re.compile(
                r"(?:GamePacket|base)\(\s*(?:SCOffsets\.)?(\w+)\s*,\s*(\d+)\s*\)"
            )
        else:
            pat = re.compile(
                r"(?:GamePacket|base)\(\s*(?:PPOffsets\.)?(\w+)\s*,\s*(\d+)\s*\)"
            )
        matches = pat.findall(txt)
        for cls in classes:
            if cls in packets and packets[cls]["direction"] == "CS":
                continue  # C2G registration is authoritative
            if matches:
                # A file may define several packet classes with different levels; match the
                # nearest preceding class declaration for each match.
                pos_cls = [(txt.find(cls), cls)]
                best = None
                for opcode_name, level in matches:
                    # pick the class declared nearest before this match
                    for m in re.finditer(
                        r"(?:GamePacket|base)\(\s*(?:SCOffsets\.|PPOffsets\.)?"
                        + re.escape(opcode_name)
                        + r"\s*,\s*"
                        + re.escape(level)
                        + r"\s*\)",
                        txt,
                    ):
                        before = [
                            (txt.rfind(c, 0, m.start()), c) for c in classes if txt.rfind(c, 0, m.start()) >= 0
                        ]
                        if before:
                            _, owner = max(before)
                            if owner == cls:
                                best = (opcode_name, level)
                if best:
                    add(cls, best[1], direction, best[0])
                else:
                    unparsed.append((direction, path.name, cls))
            else:
                unparsed.append((direction, path.name, cls))

# De-duplicate unparsed (same class may appear in files without explicit base call)
seen = set()
uniq_unparsed = []
for item in unparsed:
    if item not in seen:
        seen.add(item)
        uniq_unparsed.append(item)

data = {
    "source": "AAC3500 GameNetwork.cs + G2C/Proxy class base calls",
    "packets": dict(sorted(packets.items())),
    "conflicts": conflicts,
    "unparsed": uniq_unparsed,
}
out.write_text(json.dumps(data, indent=1, ensure_ascii=False), encoding="utf-8")
levels = {}
for v in packets.values():
    levels[v["level"]] = levels.get(v["level"], 0) + 1
print(f"wrote {out}: {len(packets)} packets; levels={levels}; "
      f"conflicts={len(conflicts)}; unparsed={len(uniq_unparsed)}")
