#!/usr/bin/env python3
"""Check a 3.5 client JSONL packet capture for wire/decoding parity.

The 3.5 client can log every frame it sends/receives as one JSON object per line
(`kind: "packet"`, `direction`, `port`, `opcode`, `name`, `fieldError`, ...).
This tool verifies that a capture produced while playing against the Rust servers:

  * has no S->C frame with `fieldError: true` (client could not decode a server packet),
  * uses only S->C game opcodes declared by both the Rust `opcodes::sc` table and
    the C# 3.5 `SCOffsets` oracle,
  * has no C->S `fieldError` other than the encrypted `CSAesXorKey` handshake frame
    (its key payload is ciphertext, so the client's parser sees zero-length fields).

Usage:
    python Scripts/client_log_parity.py <capture.jsonl> \
        [--rust rust/crates/aaemu-game/src/opcodes.rs] \
        [--csharp ../AAC3500/AAEmu.Game/Core/Packets/G2C/SCOffsets.cs]

Exit status is 0 on parity, 1 on any violation, 2 on bad usage / missing input.
"""

from __future__ import annotations

import argparse
import collections
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_RUST = ROOT / "rust/crates/aaemu-game/src/opcodes.rs"
DEFAULT_CSHARP = ROOT.parent / "AAC3500/AAEmu.Game/Core/Packets/G2C/SCOffsets.cs"

GAME_STREAM_PORT = 1239  # 3.5 game connection (CT streams use 1250, login uses 1237)
ENCRYPTED_HANDSHAKE = "CSAesXorKey"


def rust_sc_opcodes(text: str) -> set[int]:
    """Read the `pub mod sc` opcode table of `opcodes.rs`."""
    m = re.search(r"^pub mod sc \{(.*?)^\}", text, re.M | re.S)
    if not m:
        raise ValueError("Rust opcodes.rs has no `pub mod sc`")
    body = m.group(1)
    ops = {
        int(h, 16)
        for h in re.findall(r"pub const [A-Za-z0-9_]+: u16 = 0x([0-9a-fA-F]+);", body)
    }
    ops |= {int(h, 16) for h in re.findall(r'\(0x([0-9a-fA-F]+),\s*"[A-Za-z0-9_]+"\)', body)}
    return ops


def csharp_sc_opcodes(text: str) -> set[int]:
    """Read `SCOffsets.cs` name -> opcode constants."""
    return {
        int(h, 16)
        for _, h in re.findall(
            r"const\s+ushort\s+([A-Za-z0-9_]+)\s*=\s*0x([0-9a-fA-F]+)", text
        )
    }


def check_capture(
    lines,
    rust_ops: set[int],
    csharp_ops: set[int],
    game_port: int = GAME_STREAM_PORT,
) -> dict:
    """Analyze JSONL lines; return a report with `ok` and violation lists."""
    total = 0
    by_stream = collections.Counter()
    s2c_opcodes = collections.Counter()
    s2c_field_errors = []
    c2s_field_errors = []
    unknown_rust = []
    unknown_csharp = []
    malformed = []

    for idx, line in enumerate(lines, 1):
        line = line.strip()
        if not line:
            continue
        total += 1
        try:
            d = json.loads(line)
        except json.JSONDecodeError as e:
            malformed.append((idx, str(e)))
            continue
        if d.get("kind") != "packet":
            continue
        direction = d.get("direction")
        port = d.get("port")
        by_stream[(port, direction)] += 1
        if d.get("fieldError"):
            entry = (idx, direction, d.get("name"), d.get("opcode"), d.get("level"))
            if direction == "S2C":
                s2c_field_errors.append(entry)
            elif direction == "C2S":
                if d.get("name") != ENCRYPTED_HANDSHAKE:
                    c2s_field_errors.append(entry)
        if direction == "S2C" and port == game_port:
            op = d.get("opcode")
            s2c_opcodes[op] += 1
    for op in sorted(s2c_opcodes):
        if op not in rust_ops:
            unknown_rust.append(op)
        if op not in csharp_ops:
            unknown_csharp.append(op)

    ok = not (
        malformed
        or s2c_field_errors
        or c2s_field_errors
        or unknown_rust
        or unknown_csharp
    )
    return {
        "ok": ok,
        "frames": total,
        "by_stream": dict(by_stream),
        "distinct_s2c_opcodes": len(s2c_opcodes),
        "s2c_frames": sum(v for (port, direction), v in by_stream.items() if direction == "S2C" and port == game_port),
        "malformed": malformed,
        "s2c_field_errors": s2c_field_errors,
        "c2s_field_errors": c2s_field_errors,
        "unknown_rust": unknown_rust,
        "unknown_csharp": unknown_csharp,
    }


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("capture", type=Path, help="client JSONL packet capture")
    ap.add_argument("--rust", type=Path, default=DEFAULT_RUST)
    ap.add_argument("--csharp", type=Path, default=DEFAULT_CSHARP)
    ap.add_argument("--game-port", type=int, default=GAME_STREAM_PORT)
    args = ap.parse_args(argv)
    try:
        rust_ops = rust_sc_opcodes(args.rust.read_text(encoding="utf-8"))
        csharp_ops = csharp_sc_opcodes(args.csharp.read_text(encoding="utf-8-sig"))
        with args.capture.open(encoding="utf-8") as f:
            report = check_capture(f, rust_ops, csharp_ops, args.game_port)
    except (OSError, ValueError) as e:
        print(f"client_log_parity: {e}", file=sys.stderr)
        return 2

    print(f"frames: {report['frames']}; by_stream: {report['by_stream']}")
    print(
        f"S->C game frames: {report['s2c_frames']}; "
        f"distinct opcodes: {report['distinct_s2c_opcodes']} "
        f"(Rust sc: {len(rust_ops)}, C# SCOffsets: {len(csharp_ops)})"
    )
    print(
        f"S->C fieldError: {len(report['s2c_field_errors'])}; "
        f"C->S fieldError (excluding encrypted handshake): "
        f"{len(report['c2s_field_errors'])}; "
        f"unknown S->C opcodes: Rust {len(report['unknown_rust'])}, "
        f"C# {len(report['unknown_csharp'])}"
    )
    if not report["ok"]:
        for key in (
            "malformed",
            "s2c_field_errors",
            "c2s_field_errors",
            "unknown_rust",
            "unknown_csharp",
        ):
            if report[key]:
                print(f"  {key}: {report[key][:10]}", file=sys.stderr)
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
