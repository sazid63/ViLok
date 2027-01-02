"""Offline unit tests for check-parity.py expectation and mismatch helpers."""

import importlib.util
import json
import pathlib
import unittest

SCRIPTS_DIR = pathlib.Path(__file__).resolve().parent
FIXTURES_PATH = SCRIPTS_DIR.parent / "tests" / "parity" / "fixtures.json"


def _load_check_parity():
    spec = importlib.util.spec_from_file_location(
        "check_parity", SCRIPTS_DIR / "check-parity.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


check_parity = _load_check_parity()


class CheckParityTests(unittest.TestCase):
    def test_mismatch_record_handles_expected_stdout_only_fixture(self):
        fixture = {
            "name": "stdlib_text_units_repeated",
            "mode": "run",
            "expected_ok": True,
            "expected_stdout": "2500",
        }
        native = {"ok": True, "output": "2500", "stdout": "2500"}
        wasm = {"ok": True, "output": "2499", "stdout": "2499"}

        record = check_parity.mismatch_record(fixture, native, wasm)
        self.assertEqual(record["fixture"], "stdlib_text_units_repeated")
        self.assertEqual(record["expected_contains"], [])
        self.assertEqual(record["expected_stdout"], "2500")
        self.assertNotIn("expected_absent", record)

    def test_mismatch_record_accepts_every_repo_fixture(self):
        fixtures = json.loads(FIXTURES_PATH.read_text(encoding="utf-8"))
        dummy = {"ok": False, "output": "", "stdout": ""}
        for fixture in fixtures:
            with self.subTest(fixture=fixture["name"]):
                record = check_parity.mismatch_record(fixture, dummy, dummy)
                self.assertEqual(record["fixture"], fixture["name"])
                self.assertIsInstance(record["expected_contains"], list)

    def test_check_expectations_stdout_and_absent(self):
        fixture = {
            "expected_ok": True,
            "expected_stdout": "hello",
            "expected_absent": ["ERROR"],
        }
        self.assertTrue(
            check_parity.check_expectations(
                fixture, {"ok": True, "output": "hello", "stdout": "hello"}
            )
        )
        self.assertFalse(
            check_parity.check_expectations(
                fixture, {"ok": True, "output": "ERROR hello", "stdout": "hello"}
            )
        )
        self.assertFalse(
            check_parity.check_expectations(
                fixture, {"ok": True, "output": "world", "stdout": "world"}
            )
        )


if __name__ == "__main__":
    unittest.main()
