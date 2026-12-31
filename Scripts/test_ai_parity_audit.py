#!/usr/bin/env python3
"""Boundary tests for `ai_parity_audit.py`."""

from __future__ import annotations

import unittest

import ai_parity_audit as audit


class AiParityAuditTests(unittest.TestCase):
    def test_real_oracle_has_no_unclassified_methods(self):
        r = audit.audit()
        self.assertGreater(r["files"], 300)
        self.assertEqual(r["unclassified"], [])
        self.assertGreater(len(r["direct"]), 300)
        self.assertGreater(len(r["classified"]["merged"]), 50)
        self.assertGreater(len(r["classified"]["physics"]), 10)
        self.assertGreater(len(r["classified"]["csharp_only"]), 5)

    def test_check_exit_codes(self):
        self.assertEqual(audit.main(["--check"]), 0)
        with self.assertRaises(SystemExit) as cm:
            audit.main(["--check", "--missing-path"])
        self.assertEqual(cm.exception.code, 2)

    def test_unclassified_method_is_detected(self):
        saved = dict(audit.MERGED)
        try:
            audit.MERGED.clear()
            self.assertGreater(len(audit.audit()["unclassified"]), 0)
            self.assertEqual(audit.main(["--check"]), 1)
        finally:
            audit.MERGED.update(saved)

    def test_snake_case_conversion(self):
        self.assertEqual(audit.snake("TryTakeOccupancy"), "try_take_occupancy")
        self.assertEqual(audit.snake("ShouldRespawnMember"), "should_respawn_member")


if __name__ == "__main__":
    unittest.main()
