"""Synthetic offline acceptance records. No installer or system verifier is run."""
import copy
from hashlib import sha256
import json
from pathlib import Path
import unittest

import review
from test_isolation import Evidence, NOW, save
from build_identity import load
from install.receipts import STEPS
from sign.platform_samples import sample_report
from test_install import host
from verify_artifacts import digest, FIELDS


class Independent(Evidence):
    def log(self, value):
        raw = json.dumps(value).encode()
        key = sha256(raw).hexdigest()
        (self.logs / key).write_bytes(raw)
        return key

    def install(self, b):
        folder = self.evidence / "install" / (b["target"] + Path(b["name"]).suffix)
        folder.mkdir(parents=True)
        cli = r"C:\TriAI\triai.exe" if "windows" in b["target"] else "/app/bin/triai"
        steps = []
        for name in STEPS:
            log = folder / (name + ".log")
            log.write_text(name + b["sha256"], encoding="utf-8")
            steps.append(dict(name=name, offline=True, status="ok", release="kb-1",
                              version=b["version"], cli_path=cli, log_sha256=digest(log)))
        steps[7].update(status="UNAVAILABLE", release=None)
        machine = host(b["target"])
        machine["snapshot"] = "isolated-" + str(b["artifact_id"])
        data = dict.fromkeys(("before_uninstall", "after_uninstall", "after_reinstall"),
                             machine["workspace_sha256"])
        return save(folder / "receipt.json", dict(installer={k:b[k] for k in FIELDS},
                    source="measured", host=machine, workspace="测试", release="kb-1",
                    cli_path=cli, steps=steps, preserved=data))

    def setUp(self):
        super().setUp()
        self.review_policy = self.root.parent / "independent.json"
        self.evidence = self.root / "review"
        self.logs = self.evidence / "logs"
        self.logs.mkdir(parents=True)
        self.summary = dict(reviewer="reviewer", environment="independent",
                            signing_credentials=False,
                            inventory_sha256=digest(self.root / "final" / "inventory.json"),
                            rows=[])
        for b in self.builds:
            platform = review.records.PLATFORM[Path(b["name"]).suffix]
            items = self.builds[-2:] if platform == "linux" else [b]
            report = sample_report(platform, items, self.identity[platform])
            raw = bytearray((self.root / "final" / "installers" / b["name"]).read_bytes())
            raw[0] ^= 1
            tamper = dict(artifact_id=b["artifact_id"], original_sha256=b["sha256"],
                          mutated_sha256=sha256(raw).hexdigest(), offset=0,
                          result="tampering-rejected", checked_at=NOW-20,
                          diagnostic_sha256=self.log({"error":"changed", "input":b["name"]}))
            self.summary["rows"].append(dict(artifact_id=b["artifact_id"], sha256=b["sha256"],
                verified_at=NOW-30, platform_log=self.log(report), tamper_log=self.log(tamper),
                receipt_sha256=self.install(b)))
        self.write(self.summary)

    def write(self, summary):
        checksum = save(self.evidence / "summary.json", summary)
        save(self.review_policy, dict(reviewer="reviewer", trust_sha256=digest(self.trust),
             isolation_sha256=digest(self.policy), review_sha256=checksum,
             issued_at=NOW-10, expires_at=NOW+10))

    def check(self, now=NOW):
        return review.review(self.root, self.review_policy, self.trust, self.policy, now)

    def test_all_five_and_expiration(self):
        self.assertEqual(self.check(), 5)
        with self.assertRaises(ValueError):
            self.check(NOW+10)
        with self.assertRaises(ValueError):
            self.check(NOW-11)
        f = self.root / "final" / "installers" / self.builds[0]["name"]
        f.write_bytes(b"replacement")
        with self.assertRaises(ValueError):
            self.check()

    def test_unknown_identity_or_replaced_digest(self):
        for field, value in [("identity", "unknown"), ("signing_access", True),
                             ("independent", False)]:
            summary = copy.deepcopy(self.summary)
            entry = summary["rows"][0]
            report = load(self.logs / entry["platform_log"])
            report[field] = value
            entry["platform_log"] = self.log(report)
            self.write(summary)
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.check()
        for field, value in [("sha256", "0"*64), ("verified_at", NOW),
                             ("receipt_sha256", "2"*64), ("artifact_id", True)]:
            summary = copy.deepcopy(self.summary)
            summary["rows"][0][field] = value
            self.write(summary)
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.check()

    def test_wrong_tamper_target_or_no_rejection(self):
        for field, value in [("mutated_sha256", "1"*64), ("result", "accepted"), ("offset", -1)]:
            summary = copy.deepcopy(self.summary)
            entry = summary["rows"][2]
            report = load(self.logs / entry["tamper_log"])
            report[field] = value
            entry["tamper_log"] = self.log(report)
            self.write(summary)
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.check()

    def test_isolation_and_workspace_preservation(self):
        self.write(dict(self.summary, signing_credentials=True))
        with self.assertRaises(ValueError):
            self.check()
        self.write(dict(self.summary, environment="protected-sign"))
        with self.assertRaises(ValueError):
            self.check()
        b = self.builds[0]
        receipt = self.evidence / "install" / (b["target"] + ".dmg") / "receipt.json"
        data = load(receipt)
        data["preserved"]["after_reinstall"] = "0"*64
        self.summary["rows"][0]["receipt_sha256"] = save(receipt, data)
        self.write(self.summary)
        with self.assertRaises(ValueError):
            self.check()


if __name__ == "__main__":
    unittest.main()
