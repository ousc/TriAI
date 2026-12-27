import copy
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import records
import test_verify_artifacts as fixtures
from verify_artifacts import FIELDS


def save(path, value):
    raw = json.dumps(value).encode()
    path.write_bytes(raw)
    return sha256(raw).hexdigest()


class Handoff(unittest.TestCase):
    def setUp(self):
        sample = fixtures.Inventory()
        sample.setUp()
        self.addCleanup(sample.doCleanups)
        self.root = sample.bundle.parent / "run"
        self.trust = self.root.parent / "protected.json"
        self.args = [str(self.root), sample.commit, sample.version, "23", "1"]
        self.policy = dict(commit=sample.commit, version=sample.version, run_id=23, attempt=1,
                           approval_id="approval-3", identities={k: "test-" + k for k in records.CHECKS})
        self.rows = [{} for _ in sample.rows]
        self.logs = self.root / "final" / "verification"
        self.logs.mkdir(parents=True)
        self.file = self.root / "final" / "signatures.json"
        for stage in ("internal", "final"):
            folder = self.root / stage
            files = folder / "installers"
            files.mkdir(parents=True)
            inventory, builds = [], []
            for index, item in enumerate(sample.rows):
                platform = records.PLATFORM[Path(item["name"]).suffix]
                raw = item["name"].encode()
                if stage == "final" and platform != "linux":
                    raw += b"-sample"
                (files / item["name"]).write_bytes(raw)
                row = dict(item, size=len(raw), sha256=sha256(raw).hexdigest())
                inventory.append(row)
                build = dict(row, stage=stage, run_id=23, attempt=1,
                             artifact_id=index+(1 if stage == "internal" else 6))
                builds.append(build)
                if stage == "internal":
                    self.rows[index]["input"] = build
                else:
                    log = (platform if platform == "linux" else item["name"]).encode()
                    h = sha256(log).hexdigest()
                    (self.logs / h).write_bytes(log)
                    self.rows[index].update(output=build, identity="test-"+platform,
                                            approval_id="approval-3", log_sha256=h,
                                            checks={k: True for k in records.CHECKS[platform]})
            save(folder / "inventory.json", inventory)
            save(folder / "builds.json", builds)
        self.persist(self.rows)

    def persist(self, rows):
        save(self.trust, dict(self.policy, records_sha256=save(self.file, rows)))

    def verify(self):
        return records.main([*self.args, "--trust", str(self.trust)])

    def test_review_only(self):
        self.assertEqual(self.verify(), 0)
        save(self.file, self.rows[::-1])
        self.assertEqual(self.verify(), 3)

    def test_uncredentialed_process_and_empty_records(self):
        child = subprocess.run([sys.executable, "-B", records.__file__, *self.args], capture_output=True)
        self.assertEqual(child.returncode, 3)
        self.persist([])
        self.assertEqual(self.verify(), 3)

    def test_untrusted_or_mixed(self):
        for path, value in [
            (("identity",), "unknown"), (("approval_id",), ""), (("input", "attempt"), True),
            (("input", "sha256"), "0"*64), (("output", "run_id"), 22),
            (("output", "stage"), "internal"), (("checks", "nested"), 1),
            (("checks", "stapled"), False), (("checks",), {}),
        ]:
            with self.subTest(path=path):
                rows = copy.deepcopy(self.rows)
                obj = rows[0]
                for key in path[:-1]:
                    obj = obj[key]
                obj[path[-1]] = value
                self.persist(rows)
                self.assertEqual(self.verify(), 3)
        for invalid in [self.rows[:-1], self.rows[1:]+self.rows[1:2]]:
            self.persist(invalid)
            self.assertEqual(self.verify(), 3)

    def test_tamper_and_platform_specific_failures(self):
        for index, key in [(2, "timestamp"), (4, "both_formats")]:
            rows = copy.deepcopy(self.rows)
            rows[index]["checks"][key] = False
            self.persist(rows)
            self.assertEqual(self.verify(), 3)
        self.persist(self.rows)
        (self.logs / self.rows[0]["log_sha256"]).write_bytes(b"changed")
        self.assertEqual(self.verify(), 3)

    def test_same_bytes_allowed_only_for_detached_linux_records(self):
        # Rebind every field and the protected fixture digest. The only defect
        # is reusing the unsigned installer bytes with a fresh artifact ID.
        self.assertEqual(self.verify(),0)
        for index in (0,1,2):
            with self.subTest(index=index):
                row = self.rows[index]
                final = self.root/"final"
                target = final/"installers"/row["output"]["name"]
                original = target.read_bytes()
                old = row["output"].copy()
                def write(data):
                    target.write_bytes(data)
                    row["output"].update(size=len(data),sha256=sha256(data).hexdigest())
                    outputs = [r["output"] for r in self.rows]
                    save(final/"inventory.json",[{k:b[k] for k in FIELDS} for b in outputs])
                    save(final/"builds.json",outputs)
                    self.persist(self.rows)
                write((self.root/"internal"/"installers"/row["input"]["name"]).read_bytes())
                self.assertEqual(self.verify(),3)
                write(original)
                self.assertEqual(row["output"],old)
                self.assertEqual(self.verify(),0)

    def test_platform_and_architecture_log_reuse(self):
        for changed,other in ((1,0),(2,0),(4,2)):
            rows = copy.deepcopy(self.rows)
            rows[changed]["log_sha256"] = rows[other]["log_sha256"]
            self.persist(rows)
            with self.subTest(changed=changed):
                self.assertEqual(self.verify(),3)
        # Neither Linux format may refer to an unrelated, otherwise valid log.
        alternative = b"second Linux report"
        key = sha256(alternative).hexdigest()
        (self.logs/key).write_bytes(alternative)
        self.rows[4]["log_sha256"] = key
        self.persist(self.rows)
        self.assertEqual(self.verify(),3)

    def test_trust_inside_run_or_aliased_with_run(self):
        embedded = self.root/"shadow-policy.json"
        embedded.write_bytes(self.trust.read_bytes())
        self.assertEqual(records.main([*self.args,"--trust",str(embedded)]),3)
        embedded.unlink()
        try:
            os.link(self.trust,embedded)
        except OSError as error:
            self.skipTest(str(error))
        self.assertEqual(self.verify(),3)

    def test_aliased_logs_and_signatures(self):
        alias = self.root/"alias"
        for source in [self.logs/self.rows[0]["log_sha256"],self.file]:
            try:
                os.link(source,alias)
            except OSError as error:
                self.skipTest(str(error))
            with self.subTest(path=source):
                self.assertEqual(self.verify(),3)
            alias.unlink()
        self.assertEqual(self.verify(),0)

    def test_invalid_approval_even_when_all_rows_match(self):
        for approval in [" approval-3","approval-3\n","approval\x00id"]:
            self.policy["approval_id"] = approval
            self.persist([dict(row,approval_id=approval) for row in self.rows])
            self.assertEqual(self.verify(),3)

    def test_reuse_of_internal_artifact_id(self):
        self.rows[0]["output"]["artifact_id"] = self.rows[1]["input"]["artifact_id"]
        save(self.root/"final"/"builds.json",[r["output"] for r in self.rows])
        self.persist(self.rows)
        self.assertEqual(self.verify(),3)


if __name__ == "__main__":
    unittest.main()
