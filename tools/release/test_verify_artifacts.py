"""Temporary byte fixtures exercise inventory checking, never real packaging."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from verify_artifacts import digest, validate_rows, verify


class Inventory(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        base = Path(temp.name)
        self.bundle = base / "bundle"
        self.bundle.mkdir()
        self.manifest = base / "inventory.json"
        self.commit = "a" * 40
        self.version = "0.1.0-rc.1"
        self.rows = []
        for name, target in [
            ("测试 arm.dmg", "aarch64-apple-darwin"),
            ("intel.dmg", "x86_64-apple-darwin"),
            ("setup.exe", "x86_64-pc-windows-msvc"),
            ("linux.deb", "x86_64-unknown-linux-gnu"),
            ("linux.AppImage", "x86_64-unknown-linux-gnu"),
        ]:
            data = name.encode()
            (self.bundle / name).write_bytes(data)
            self.rows.append(dict(name=name, target=target, commit=self.commit,
                                  version=self.version, size=len(data),
                                  sha256=hashlib.sha256(data).hexdigest()))
        self.save(self.rows)

    def save(self, rows):
        self.manifest.write_text(json.dumps(rows), encoding="utf-8")

    def check(self):
        verify(self.manifest, self.bundle, self.commit, self.version)

    def test_inventory_and_release_boundary(self):
        self.save(self.rows[::-1])
        self.check()
        for flags, expected in [([], 0), (["--require-signatures"], 3)]:
            cmd = [sys.executable, "-B", Path(__file__).with_name("verify_artifacts.py"),
                   self.manifest, self.bundle, "--commit", self.commit, "--version", self.version]
            result = subprocess.run(cmd + flags, capture_output=True, text=True)
            self.assertEqual(result.returncode, expected)
            self.assertIn("Signatures NOT verified", result.stdout)

    def test_cli_binds_run_and_rejects_partial_or_mixed_identity(self):
        builds = self.bundle.parent / "builds.json"
        cmd = [sys.executable, "-B", Path(__file__).with_name("verify_artifacts.py"),
               self.manifest, self.bundle, "--commit", self.commit, "--version", self.version,
               "--builds", builds, "--stage", "internal", "--run-id", "153", "--attempt", "3"]
        records = [dict(r, run_id=153, attempt=3, artifact_id=i+1, stage="internal")
                   for i, r in enumerate(self.rows)]
        builds.write_text(json.dumps(records), encoding="utf-8")
        self.assertEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
        self.assertEqual(subprocess.run(cmd[:-2], capture_output=True).returncode, 1)
        records[-1]["run_id"] = 152
        builds.write_text(json.dumps(records), encoding="utf-8")
        self.assertEqual(subprocess.run(cmd, capture_output=True).returncode, 1)

    def test_invalid_metadata(self):
        for change in [
            {"target": self.rows[1]["target"]}, {"target": "unknown"},
            {"name": "intel.dmg"}, {"name": "../intel.dmg"}, {"size": True},
            {"size": 0}, {"size": 1}, {"version": "0.2.0"}, {"commit": "b" * 40},
            {"sha256": "0" * 64}, {"extra": "unexpected"},
        ]:
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.save([{**self.rows[0], **change}, *self.rows[1:]])
                self.check()

    def test_external_reference_required(self):
        for commit, version in [("a" * 7, self.version), ("b" * 40, self.version),
                                (self.commit, "0.2.0")]:
            with self.assertRaises(ValueError):
                verify(self.manifest, self.bundle, commit, version)

    def test_full_git_object_ids_and_no_prefix_matching(self):
        for width in (40,64):
            oid = "0" * (width-1) + "f"
            self.save([dict(row, commit=oid) for row in self.rows])
            verify(self.manifest, self.bundle, oid, self.version)
        oid = "a" * 64
        self.save([dict(row, commit=oid) for row in self.rows])
        with self.assertRaisesRegex(ValueError, "commit or version mismatch"):
            verify(self.manifest, self.bundle, oid[:40], self.version)
        for malformed in ["a"*n for n in (0,7,39,41,52,63,65)] + [
                "0"*40, "0"*64, "A"*64, "z"*40, "a"*63+"\n", None]:
            self.save([dict(row, commit=malformed) for row in self.rows])
            with self.subTest(commit=malformed), self.assertRaisesRegex(ValueError, "Git commit"):
                verify(self.manifest, self.bundle, malformed, self.version)

    def test_bad_manifest(self):
        for rows in [self.rows[:-1], self.rows + self.rows[:1], {}, [None] * 5]:
            self.save(rows)
            with self.assertRaises(ValueError):
                self.check()
        duplicate = json.dumps(self.rows).replace('{"name":', '{"name":"ignored","name":', 1)
        self.manifest.write_text(duplicate, encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "duplicate JSON key"):
            self.check()

    def test_bad_extension(self):
        (self.bundle / "setup.exe").rename(self.bundle / "setup.msi")
        self.rows[2]["name"] = "setup.msi"
        self.save(self.rows)
        with self.assertRaises(ValueError):
            self.check()

    def test_unlisted_and_missing(self):
        extra = self.bundle / "unlisted"
        extra.touch()
        with self.assertRaises(ValueError):
            self.check()
        extra.unlink()
        (self.bundle / "setup.exe").unlink()
        with self.assertRaises(ValueError):
            self.check()

    def test_modified_bytes(self):
        path = self.bundle / "setup.exe"
        path.write_bytes(b"x" * path.stat().st_size)
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            self.check()

    def test_equivalent_names_and_partial_bundle(self):
        for left,right in [("Café.dmg","Cafe\u0301.dmg"),("Intel.dmg","intel.dmg"),
                           ("triai-host-internal-0.1.0.dmg","other.dmg")]:
            rows = [dict(self.rows[0],name=left),dict(self.rows[1],name=right),*self.rows[2:]]
            with self.subTest(name=left),self.assertRaisesRegex(ValueError,"unsafe filename"):
                validate_rows(rows,self.commit,self.version)

    def test_changed_directory_during_hashing(self):
        def mutate(path):
            result = digest(path)
            if path.name=="linux.AppImage":
                (self.bundle/"unlisted").touch()
            return result
        with patch("verify_artifacts.digest",side_effect=mutate):
            with self.assertRaisesRegex(ValueError,"changed during verification"):
                self.check()

    def test_manifest_replaced_during_hashing(self):
        def mutate(path):
            if path.name=="setup.exe":
                self.save([])
            return digest(path)
        with patch("verify_artifacts.digest",side_effect=mutate):
            with self.assertRaisesRegex(ValueError,"changed during verification"):
                self.check()

    def test_one_inode_cannot_fill_both_dmg_slots(self):
        first,second = self.rows[:2]
        target = self.bundle/second["name"]
        target.unlink()
        try:
            os.link(self.bundle/first["name"],target)
        except OSError as error:
            self.skipTest(str(error))
        second.update(size=first["size"],sha256=first["sha256"])
        self.save(self.rows)
        with self.assertRaisesRegex(ValueError,"same file"):
            self.check()

    def test_manifest_and_directory_redirects(self):
        linked = self.manifest.parent/"linked.json"
        alternate = self.bundle.parent/"linked-folder"
        try:
            linked.symlink_to(self.manifest)
            alternate.symlink_to(self.bundle,target_is_directory=True)
        except OSError as error:
            self.skipTest(str(error))
        for manifest,bundle in [(linked,self.bundle),(self.manifest,alternate)]:
            with self.subTest(path=manifest),self.assertRaises(ValueError):
                verify(manifest,bundle,self.commit,self.version)

    def test_redirected_file(self):
        path = self.bundle / "setup.exe"
        other = self.bundle.parent / "elsewhere"
        path.rename(other)
        try:
            path.symlink_to(other)
        except OSError as error:
            self.skipTest(str(error))
        with self.assertRaisesRegex(ValueError, "regular file"):
            self.check()


if __name__ == "__main__":
    unittest.main()
