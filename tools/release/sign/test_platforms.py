"""Negative tests for independently captured platform-verification records."""
from base64 import b64decode, b64encode
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from sign.platform_samples import sample_report, checksum
from sign.macos import checks as mac
from sign.windows import checks as win
from sign.linux import checks as linux
from sign.records import CHECKS


def build(index, name, target):
    return dict(name=name, target=target, stage="final", run_id=5, attempt=1,
                artifact_id=index, version="0.2.0", commit="1"*40, size=10, sha256=checksum(name))


APPLE = [build(1, "桌面-arm64.dmg", "aarch64-apple-darwin"),
         build(2, "桌面-intel.dmg", "x86_64-apple-darwin")]
WIN = [build(3, "desktop.exe", "x86_64-pc-windows-msvc")]
LINUX = [build(4, "桌面.deb", "x86_64-unknown-linux-gnu"),
         build(5, "桌面.AppImage", "x86_64-unknown-linux-gnu")]
IDENTITY = "test-authority"


def inputs():
    return [("macos", mac, APPLE[:1]), ("windows", win, WIN), ("linux", linux, LINUX)]


def independent(platform, builds):
    return sample_report(platform, builds, IDENTITY)


class VerificationTests(unittest.TestCase):
    def test_results_match_handoff_checks_for_each_platform(self):
        for platform, checks, builds in inputs():
            report = independent(platform, builds)
            self.assertEqual(checks.verify(report, builds, IDENTITY), dict.fromkeys(CHECKS[platform], True))

    def test_signing_context_and_different_attempt_are_blocked(self):
        for platform, checks, builds in inputs():
            for key, value in [("independent", False), ("signing_access", True),
                               ("offline", 1), ("identity", "other"), ("builds", []), ("result", {})]:
                with self.subTest(platform=platform, key=key), self.assertRaises(ValueError):
                    record = independent(platform, builds)
                    record[key] = value
                    checks.verify(record, builds, IDENTITY)
            for key, value in [("commit", "2"*40), ("attempt", 2), ("stage", "internal"),
                               ("artifact_id", 100), ("attempt", True), ("sha256", "3"*64)]:
                with self.subTest(platform=platform, key=key), self.assertRaises(ValueError):
                    record = independent(platform, builds)
                    record["builds"][0][key] = value
                    checks.verify(record, builds, IDENTITY)

    def test_both_mac_architectures_share_identity_and_have_distinct_notarizations(self):
        reports = [independent("macos", [row]) for row in APPLE]
        self.assertTrue(mac.verify_pair(reports[::-1], APPLE, IDENTITY)["notarized"])
        with self.assertRaises(ValueError):
            mac.verify_pair(reports[:1] * 2, APPLE, IDENTITY)
        different = deepcopy(reports)
        different[1]["result"]["bundle_id"] = "test.other"
        with self.assertRaises(ValueError):
            mac.verify_pair(different, APPLE, IDENTITY)
        for part in ["notary", "stapler"]:
            reports[1]["result"][part]["submission"] = reports[0]["result"][part]["submission"]
        with self.assertRaises(ValueError):
            mac.verify_pair(reports, APPLE, IDENTITY)

    def test_modified_nested_code_and_missing_platform_proof(self):
        for part, key, value in [
            ("application", "identity", "other"), ("application", "spctl", False),
            ("image", "codesign", False), ("image", "sha256", checksum("restaged")),
            ("notary", "status", "Pending"), ("notary", "submission", ""),
            ("stapler", "ticket_sha256", checksum("unrelated")), ("stapler", "valid", False),
            ("stapler", "final_sha256", checksum("unstapled")),
        ]:
            with self.subTest(part=part, key=key), self.assertRaises(ValueError):
                record = independent("macos", APPLE[:1])
                record["result"][part][key] = value
                mac.verify(record, APPLE[:1], IDENTITY)
        for action in ("modify", "unsigned", "missing", "missing_notary"):
            with self.subTest(action=action), self.assertRaises(ValueError):
                record = independent("macos", APPLE[:1])
                result = record["result"]
                if action == "modify":
                    result["files"][2]["sha256"] = checksum("modified")
                elif action == "unsigned":
                    result["nested"][2]["codesign"] = False
                elif action == "missing":
                    result["nested"].pop()
                else:
                    del result["notary"]
                mac.verify(record, APPLE[:1], IDENTITY)

    def test_every_executable_library_and_installer_needs_a_valid_timestamp_and_chain(self):
        for file in ("installer", 1, -1):
            for key, value in [("publisher", "wrong"), ("signature", False), ("chain", False),
                               ("timestamp_chain", False), ("timestamp", None), ("timestamp", "bad"),
                               ("sha256", checksum("modified"))]:
                with self.subTest(file=file, key=key), self.assertRaises(ValueError):
                    report = independent("windows", WIN)
                    result = report["result"]
                    receipt = result["installer"] if file == "installer" else result["components"][file]
                    receipt[key] = value
                    win.verify(report, WIN, IDENTITY)
        for index in (1, -1):
            with self.assertRaises(ValueError):
                report = independent("windows", WIN)
                report["result"]["components"].pop(index)
                win.verify(report, WIN, IDENTITY)

    def test_replacing_either_installer_or_key_and_omitting_a_manifest_entry_fails(self):
        report = independent("linux", LINUX)
        with self.assertRaises(ValueError):
            linux.verify(report, LINUX, "unknown")
        for key, value in [("verified_key", "unknown"), ("valid", False),
                           ("manifest_base64", "???"), ("verified_manifest_sha256", checksum("other"))]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                broken = deepcopy(report)
                broken["result"][key] = value
                linux.verify(broken, LINUX, IDENTITY)
        rows = json.loads(b64decode(report["result"]["manifest_base64"]))
        for mutation in [rows[:1], rows[1:]*2, [dict(rows[0], name="other.deb"), rows[1]],
                         [dict(rows[0], sha256=checksum("modified")), rows[1]],
                         [rows[0], dict(rows[1], sha256=checksum("modified"))],
                         [rows[0], dict(rows[1], version="2.0.0")]]:
            with self.subTest(rows=len(mutation)), self.assertRaises(ValueError):
                raw = json.dumps(mutation).encode()
                changed = deepcopy(report)
                changed["result"].update(manifest_base64=b64encode(raw).decode(),
                                         verified_manifest_sha256=sha256(raw).hexdigest())
                linux.verify(changed, LINUX, IDENTITY)


if __name__ == "__main__":
    unittest.main()
