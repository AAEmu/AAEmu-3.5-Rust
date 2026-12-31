#!/usr/bin/env python3
"""Boundary tests for `skills_parity_audit.py`."""

from __future__ import annotations

import unittest

import skills_parity_audit as audit


class SkillsParityAuditTests(unittest.TestCase):
    def test_real_oracle_has_no_unclassified_methods(self):
        r = audit.audit()
        self.assertGreater(r["files"], 300)
        self.assertGreater(r["methods"], 300)
        self.assertEqual(r["unclassified"], [])
        self.assertGreater(len(r["direct"]), 200)
        self.assertGreater(len(r["merged"]), 40)

    def test_check_exit_codes(self):
        self.assertEqual(audit.main(["--check"]), 0)
        with self.assertRaises(SystemExit) as cm:
            audit.main(["--check", "--missing-path"])
        self.assertEqual(cm.exception.code, 2)

    def test_unclassified_method_is_detected(self):
        saved = dict(audit.MERGED)
        try:
            audit.MERGED.clear()
            r = audit.audit()
            self.assertGreater(len(r["unclassified"]), 0)
            self.assertEqual(audit.main(["--check"]), 1)
        finally:
            audit.MERGED.update(saved)

    def test_snake_case_conversion(self):
        self.assertEqual(audit.snake("GetQuestStartError"), "get_quest_start_error")
        self.assertEqual(audit.snake("BullsEyeReduction"), "bulls_eye_reduction")


if __name__ == "__main__":
    unittest.main()
