"""Receipt and capability tests only. Never start a desktop, daemon or AT-SPI probe."""
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import linux_import as driver


class PositionProbe(unittest.TestCase):
    def setUp(self):
        self.pid = 721
        self.env = {"DISPLAY": ":77"}
        self.main = dict(file="259", entity="262", honey_id="a" * 64)
        self.dependency = dict(file="260", entity="263", honey_id="b" * 64)
        self.positions = {item["entity"]: item for item in (self.main, self.dependency)}
        self.basic = dict(pid=self.pid, hits=2, query="resolve")
        self.full = dict(self.basic, positions=[self.dependency, self.main])
        self.script = Path("/tmp/linux_initial.py")
        trusted = patch.object(driver, "trusted", return_value=self.script)
        execute = patch.object(driver.subprocess, "check_output")
        self.trusted = trusted.start()
        self.addCleanup(trusted.stop)
        self.execute = execute.start()
        self.addCleanup(execute.stop)

    def observe(self, receipt, positions=None, *, source=False):
        self.execute.return_value = (json.dumps(receipt) + "\n").encode()
        return driver._probe(self.pid, self.env, positions, source=source)

    def test_three_modes_and_exact_invocation(self):
        for receipt, expected, flags in [
            (self.basic, None, []),
            (self.full, self.positions, ["--position"]),
            (dict(self.full, sources=2), self.positions, ["--position", "--source"]),
        ]:
            with self.subTest(flags=flags):
                self.execute.reset_mock()
                self.assertEqual(self.observe(receipt, expected, source="--source" in flags), receipt)
                self.execute.assert_called_once_with(
                    [driver.sys.executable, "-I", "-B", self.script, str(self.pid), *flags],
                    env=self.env, cwd="/", stdin=driver.subprocess.DEVNULL,
                    timeout=120 if flags else 85)

    def test_invalid_capability_combinations_do_not_launch(self):
        for source, positions in [(True, None), (1, self.positions), ("true", self.positions)]:
            with self.subTest(source=source), self.assertRaises(ValueError):
                self.observe(self.full, positions, source=source)
        with patch.object(driver, "check_built") as check:
            for position, source in [(False, True), (1, True), (True, 1)]:
                with self.subTest(position=position, source=source), self.assertRaises(ValueError):
                    driver.check_connected(Path("/unused"), self.pid, self.env,
                                           position=position, source=source)
            check.assert_not_called()
        self.trusted.assert_not_called()
        self.execute.assert_not_called()

    def test_recovery_without_source_is_rejected_before_any_observation(self):
        root = Path("/unused")
        with patch.object(driver, "check_built") as check:
            for position, source, recover in [(False, False, True), (True, False, True),
                                              (False, True, True), (True, True, 1)]:
                with self.subTest(position=position, source=source, recover=recover), self.assertRaises(ValueError):
                    driver.check_connected(root, self.pid, self.env, position=position,
                                           source=source, recover=recover)
            check.assert_not_called()
        for source, path in [(False, root), (True, Path("relative")), (True, False)]:
            with self.assertRaises(ValueError):
                driver._probe(self.pid, self.env, self.positions, source=source, fault_root=path)
        self.trusted.assert_not_called()
        self.execute.assert_not_called()

    def test_recovery_uses_only_supervisor_and_scrubs_host_authorization(self):
        root = Path("/unused")
        supervisor = Mock()
        result = dict(self.full, sources=2, recovered=True)
        supervisor.run.return_value = json.dumps(result).encode()
        launch = dict(self.env, TRIAI_INITIAL_HOST="private", LD_LIBRARY_PATH="private")
        with patch.dict(sys.modules, linux_archive_fault=supervisor), \
                patch.object(driver, "check_built", return_value=dict(files=2, spans=2)), \
                patch.object(driver.os.path, "lexists", return_value=False), \
                patch.object(driver, "_selection", return_value=self.positions), \
                patch.object(driver, "_check_search", return_value=(722, self.positions)), \
                patch.object(driver, "_owned") as owned:
            live = driver.check_connected(root, self.pid, launch, position=True, source=True, recover=True)
        self.assertEqual(live, dict(result, daemon_pid=722))
        owned.assert_called_once_with(722, self.pid)
        supervisor.run.assert_called_once_with(
            root, [sys.executable, "-I", "-B", self.script, str(self.pid), "--position", "--source"], self.env)
        self.execute.assert_not_called()

    def test_recovery_requires_exact_true_and_valid_sources_exclusively(self):
        root = Path("/unused")
        supervisor = Mock()
        ordinary = dict(self.full, sources=2)
        with patch.dict(sys.modules, linux_archive_fault=supervisor):
            for receipt in [ordinary, dict(ordinary, recovered=1), dict(ordinary, recovered="true"),
                            dict(ordinary, recovered=False), dict(self.full, recovered=True, sources=1),
                            dict(ordinary, recovered=True, extra="unexpected")]:
                supervisor.run.return_value = json.dumps(receipt).encode()
                with self.subTest(receipt=receipt), self.assertRaises(ValueError):
                    driver._probe(self.pid, self.env, self.positions, source=True, fault_root=root)
            supervisor.run.side_effect = RuntimeError("fault injection failed")
            with self.assertRaisesRegex(RuntimeError, "fault injection failed"):
                driver._probe(self.pid, self.env, self.positions, source=True, fault_root=root)
        self.execute.assert_not_called()
        with self.assertRaises(ValueError):
            self.observe(dict(ordinary, recovered=True), self.positions, source=True)

    def test_source_confirmation_must_be_explicit_and_exact(self):
        for count in (None, False, True, 0, 1, 3, 2.0, "2"):
            with self.subTest(count=count), self.assertRaises(ValueError):
                self.observe(dict(self.full, sources=count), self.positions, source=True)
        with self.assertRaises(ValueError):
            self.observe(self.full, self.positions, source=True)
        for count in (0, 2):
            with self.assertRaises(ValueError):
                self.observe(dict(self.full, sources=count), self.positions)

    def test_only_fields_for_the_requested_mode_are_accepted(self):
        for extra in ({"sources": 2}, {"positions": []}, {"chunk": "unexpected"},
                      {"pid": float(self.pid)}, {"hits": 2.0}):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                self.observe({**self.basic, **extra})
        with self.assertRaises(ValueError):
            self.observe(dict(self.full, path="unexpected"), self.positions)
        with self.assertRaises(ValueError):
            self.observe(dict(self.full, sources=2, chunk="unexpected"), self.positions, source=True)

    def test_duplicate_keys_cannot_conceal_mismatched_receipts(self):
        raw = json.dumps(dict(self.full, sources=2), separators=(",", ":"))
        for first, duplicate in [
            ('"sources":2', '"sources":0,"sources":2'),
            ('"entity":"262"', '"entity":"263","entity":"262"'),
        ]:
            self.assertIn(first, raw)
            self.execute.return_value = raw.replace(first, duplicate).encode()
            with self.assertRaisesRegex(ValueError, "duplicate receipt field"):
                driver._probe(self.pid, self.env, self.positions, source=True)

    def test_wrong_window_search_or_position_never_passes_with_source_count(self):
        for key, value in [("pid", self.pid + 1), ("hits", 1), ("query", "resolve()")]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                self.observe({**self.full, key: value, "sources": 2}, self.positions, source=True)
        for rows in [
            None, {}, [], [self.main], [self.main, None], [self.main, self.main],
            [self.main, self.dependency, self.main],
            [self.main, dict(self.dependency, file=self.main["file"])],
            [self.main, dict(self.dependency, entity="264")],
            [self.main, dict(self.dependency, entity=[])],
            [self.main, {"file": "260", "honey_id": self.dependency["honey_id"]}],
            [self.main, dict(self.dependency, honey_id=self.main["honey_id"])],
            [dict(self.main, file=259), self.dependency],
            [dict(self.main, chunk="unexpected"), self.dependency],
        ]:
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                self.observe(dict(self.basic, positions=rows, sources=2), self.positions, source=True)

    def test_output_is_one_bounded_json_object(self):
        line = json.dumps(self.basic).encode()
        for data in (b"", b"[]", b"{", line + b"\n" + line, line + b" " * 4096):
            self.execute.return_value = data
            with self.assertRaises(ValueError):
                driver._probe(self.pid, self.env)


if __name__ == "__main__":
    unittest.main()
