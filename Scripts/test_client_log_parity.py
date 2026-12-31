#!/usr/bin/env python3
"""Boundary tests for `client_log_parity.py`."""

from __future__ import annotations

import json
import unittest
from pathlib import Path

from client_log_parity import (
    check_capture,
    csharp_sc_opcodes,
    main,
    rust_sc_opcodes,
)

ROOT = Path(__file__).resolve().parent.parent


def frame(direction: str, opcode: int, name: str, *, field_error: bool = False, port: int = 1239):
    return json.dumps(
        {
            "kind": "packet",
            "direction": direction,
            "port": port,
            "opcode": opcode,
            "name": name,
            "fieldError": field_error,
        }
    )


class ClientLogParityTests(unittest.TestCase):
    RUST_OPS = {0x0A1, 0x0F0, 0x258}
    CS_OPS = {0x0A1, 0x0F0, 0x258}

    def test_clean_capture_with_encrypted_handshake(self):
        lines = [
            frame("C2S", 148, "CSAesXorKey", field_error=True),
            frame("S2C", 0x0F0, "SCQuestContextFailed"),
            frame("S2C", 0x258, "SCResponseUIDataPacket"),
            frame("S2C", 0x0A1, "SCSomething", port=1250),  # CT stream
        ]
        r = check_capture(lines, self.RUST_OPS, self.CS_OPS)
        self.assertTrue(r["ok"])
        self.assertEqual(r["frames"], 4)
        self.assertEqual(r["s2c_frames"], 2)
        self.assertEqual(r["distinct_s2c_opcodes"], 2)
        self.assertEqual(r["s2c_field_errors"], [])
        self.assertEqual(r["c2s_field_errors"], [])

    def test_server_decode_error_is_a_violation(self):
        lines = [frame("S2C", 0x0F0, "SCQuestContextFailed", field_error=True)]
        r = check_capture(lines, self.RUST_OPS, self.CS_OPS)
        self.assertFalse(r["ok"])
        self.assertEqual(len(r["s2c_field_errors"]), 1)

    def test_client_decode_error_outside_handshake_is_a_violation(self):
        lines = [frame("C2S", 0x0A1, "CSFoo", field_error=True)]
        r = check_capture(lines, self.RUST_OPS, self.CS_OPS)
        self.assertFalse(r["ok"])
        self.assertEqual(len(r["c2s_field_errors"]), 1)

    def test_unknown_server_opcode_is_a_violation(self):
        lines = [frame("S2C", 0x999, "SCUnknown")]
        r = check_capture(lines, self.RUST_OPS, self.CS_OPS)
        self.assertFalse(r["ok"])
        self.assertEqual(r["unknown_rust"], [0x999])
        self.assertEqual(r["unknown_csharp"], [0x999])

    def test_malformed_json_line_is_a_violation(self):
        r = check_capture(["{not json"], self.RUST_OPS, self.CS_OPS)
        self.assertFalse(r["ok"])
        self.assertEqual(len(r["malformed"]), 1)

    def test_real_opcode_tables_parse(self):
        rust = rust_sc_opcodes((ROOT / "rust/crates/aaemu-game/src/opcodes.rs").read_text(encoding="utf-8"))
        cs = csharp_sc_opcodes(
            (ROOT.parent / "AAC3500/AAEmu.Game/Core/Packets/G2C/SCOffsets.cs").read_text(
                encoding="utf-8-sig"
            )
        )
        self.assertIn(0x0F0, rust)
        self.assertIn(0x0F0, cs)
        self.assertIn(0x258, rust)
        self.assertIn(0x258, cs)
        self.assertGreater(len(rust), 700)
        self.assertGreater(len(cs), 700)

    def test_cli_rejects_missing_capture(self):
        self.assertEqual(main([str(ROOT / "Scripts/does-not-exist.jsonl")]), 2)


if __name__ == "__main__":
    unittest.main()
