"""Local state machine only. Never uses a network, signer or real release store."""
import json
from pathlib import Path
import sys
import unittest

from drill import fixtures
from gate import Candidate, digest, trial_copy

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "candidate"))
import test_candidate


class Publication(unittest.TestCase):
    def setUp(self):
        self.git = test_candidate.Candidate()
        self.git.setUp()
        self.addCleanup(self.git.doCleanups)
        self.root = self.git.repo / "trial"
        self.item = Candidate(self.git.repo, "v1.2.3", 41, 3, self.root, self.root / "isolated")
        self.metadata = self.git.meta
        self.state = self.item.freeze(self.metadata)
        fixtures(self.item, self.state)
        self.assets = self.item.store / self.item.tag / "assets"

    def stage(self):
        self.key = self.item.stage(self.metadata, self.state)

    def confirm(self, decision="approve"):
        return self.item.confirm(self.metadata, self.state, lambda: dict(identity=self.key, decision=decision))

    def test_private_until_verified_then_stop_first_release(self):
        self.stage()
        self.assertFalse(self.item.available())
        self.assertEqual(len(list(self.assets.iterdir())), 6)
        before = {p.name: digest(p) for p in self.assets.iterdir()}
        self.assertEqual(self.confirm(), self.key)
        with self.assertRaises(FileExistsError):
            self.confirm()
        self.assertTrue(self.item.available())
        self.item.stop("startup")
        self.assertFalse(self.item.available())
        with self.assertRaises(FileExistsError):
            self.stage()
        self.assertEqual(before, {p.name: digest(p) for p in self.assets.iterdir()})

    def test_no_partial_manifest_or_replacement(self):
        self.stage()
        for name in ["inventory.json", "DEMO-x86_64-unknown-linux-gnu.deb"]:
            asset = self.assets / name
            content = asset.read_bytes()
            asset.unlink()
            with self.assertRaises(ValueError):
                self.confirm()
            asset.write_bytes(b"altered")
            with self.assertRaises(ValueError):
                self.confirm()
            asset.write_bytes(content)
        (self.assets / "unknown").write_bytes(b"duplicate")
        with self.assertRaises(ValueError):
            self.confirm()
        self.assertFalse(self.item.available())

    def test_approval_or_moved_tag_stops_distribution(self):
        self.stage()
        with self.assertRaisesRegex(ValueError, "approval"):
            self.confirm("reject")
        with self.assertRaisesRegex(ValueError, "approval"):
            self.item.confirm(self.metadata, self.state, lambda: dict(identity="old",decision="approve"))
        self.git.git("tag", "-f", self.item.tag)
        with self.assertRaisesRegex(ValueError, "candidate moved"):
            self.confirm()
        self.assertFalse(self.item.available())

    def test_changed_tag_during_approval_is_rechecked(self):
        self.stage()
        def approval():
            self.git.git("tag", "-f", self.item.tag)
            return dict(identity=self.key, decision="approve")
        with self.assertRaisesRegex(ValueError, "candidate moved"):
            self.item.confirm(self.metadata, self.state, approval)
        self.assertFalse(self.item.available())

    def test_mismatched_reports_missing_logs_and_reused_versions(self):
        report = self.root / "reports" / "trust.json"
        original = json.loads(report.read_bytes())
        for patch in (dict(status="failed"), dict(commit="b"*40), dict(attempt=1),
                      dict(artifact_id=1), dict(inventory="0"*64), dict(run_id=43)):
            report.write_text(json.dumps(dict(original, **patch)))
            with self.assertRaises(ValueError):
                self.stage()
        report.write_text(json.dumps(original))
        with self.assertRaisesRegex(ValueError, "occupied"):
            self.item.stage(lambda: dict(self.metadata(), published=[self.item.tag]), self.state)
        (self.root / "reports" / "performance.log").unlink()
        with self.assertRaisesRegex(ValueError, "missing evidence"):
            self.stage()
        self.assertFalse(self.assets.exists())

    def test_changed_asset_during_approval(self):
        self.stage()
        def approval():
            (self.assets / "inventory.json").write_bytes(b"changed")
            return dict(identity=self.key, decision="approve")
        with self.assertRaisesRegex(ValueError, "draft changed"):
            self.item.confirm(self.metadata, self.state, approval)
        self.item.stop("integrity")
        self.assertFalse(self.item.available())
        with self.assertRaisesRegex(ValueError, "suspended"):
            self.confirm()

    def test_recovery_copy_only_in_fresh_directory(self):
        live = self.root / "live"
        live.mkdir()
        head = live / "archive"
        head.write_bytes(b"unchanged")
        archive = self.root / "backup"
        archive.write_bytes(b"p0-p1")
        trusted = digest(archive)
        valid = lambda path: path.read_bytes() == b"p0-p1"
        with self.assertRaises(FileExistsError):
            trial_copy(archive, trusted, live, valid)
        with self.assertRaisesRegex(ValueError, "replay failed"):
            trial_copy(archive, trusted, self.root / "bad-history", lambda _: False)
        trial = trial_copy(archive, trusted, self.root / "isolated-copy", valid)
        self.assertEqual(trial.read_bytes(), archive.read_bytes())
        archive.write_bytes(b"bad")
        with self.assertRaisesRegex(ValueError, "corrupt"):
            trial_copy(archive, trusted, self.root / "broken", valid)
        self.assertEqual(head.read_bytes(), b"unchanged")


if __name__ == "__main__":
    unittest.main()
