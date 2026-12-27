"""Synthetic metadata and byte fixtures. No workflow or release execution."""
import contextlib
import copy
import io
from pathlib import Path
import sys
import unittest

import isolation
from verify_artifacts import digest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "sign"))
import test_records
from test_records import save

NOW = 1800000000


class Evidence(unittest.TestCase):
    def setUp(self):
        bundle = test_records.Handoff()
        bundle.setUp()
        self.addCleanup(bundle.doCleanups)
        self.root, self.trust = bundle.root, bundle.trust
        self.identity = bundle.policy["identities"]
        self.builds = [r["output"] for r in bundle.rows]
        self.policy = self.root.parent / "sign-policy.json"
        self.steps = [dict(name=name, action="approved/" + name + "@" + "a"*40)
                      for name in isolation.STEPS]
        inputs = [{key: item["input"][key] for key in
                   ("artifact_id", "target", "sha256", "run_id", "attempt", "commit")}
                  for item in bundle.rows]
        shared = dict(commit=bundle.policy["commit"], run_id=23, attempt=1,
                      tag_oid="b"*40, reviewer="approver", approval_id="approval-3",
                      steps_sha256=save(self.root / "sign-steps.json", self.steps))
        self.job = dict(shared, event="push", ref="refs/tags/v"+bundle.policy["version"],
                        created=True, protected=True, main_ancestor=True, unpublished=True,
                        approved=True, environment="protected-sign", credentials_available=True,
                        permissions={"contents": "read"}, pr_cache=False, source_checkout=False,
                        hooks=False, dependency_install=False, inputs=inputs)
        self.expected = dict(shared, version=bundle.policy["version"],
                             sign_environment="protected-sign", publish_environment="release",
                             issued_at=NOW-100, expires_at=NOW+100,
                             internal_sha256=digest(self.root / "internal" / "builds.json"))
        self.persist(self.job)

    def persist(self, job):
        self.expected["job_sha256"] = save(self.root / "sign-job.json", job)
        save(self.policy, self.expected)


class Isolation(Evidence):
    def check(self):
        isolation.audit(self.root, self.policy, NOW)

    def test_sealed_inputs_and_freshness(self):
        self.check()
        for when in (NOW-101, NOW+100):
            with self.assertRaises(ValueError):
                isolation.audit(self.root, self.policy, when)
        for field, value in [("attempt", True), ("run_id", 22), ("sha256", "0"*64),
                             ("commit", "f"*40), ("artifact_id", 2)]:
            job = copy.deepcopy(self.job)
            job["inputs"][0][field] = value
            self.persist(job)
            with self.subTest(field=field), self.assertRaises(isolation.BLOCKED):
                self.check()

    def test_no_pr_nightly_write_token_hooks_or_credentials_fallback(self):
        for key, value in [
            ("event", "pull_request"), ("event", "schedule"), ("event", "workflow_run"),
            ("event", "workflow_dispatch"), ("ref", "refs/heads/main"), ("protected", False),
            ("environment", "release"), ("permissions", {"contents":"write"}),
            ("permissions", {"id-token":"write"}), ("attempt", 2), ("approval_id", "old"),
            ("approved", 1), ("credentials_available", False), ("pr_cache", True),
            ("source_checkout", True), ("hooks", True), ("dependency_install", True),
            ("main_ancestor", False), ("unpublished", False), ("created", False),
        ]:
            self.persist(dict(self.job, **{key:value}))
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                self.check()

    def test_only_audited_steps_and_no_secret_echo(self):
        for bad in [dict(run="SECRET_PLACEHOLDER"), dict(action="./repository-hook"),
                    dict(action="vendor/action@main")]:
            steps = copy.deepcopy(self.steps)
            steps[2].update(bad)
            self.expected["steps_sha256"] = save(self.root / "sign-steps.json", steps)
            self.persist(dict(self.job, steps_sha256=self.expected["steps_sha256"]))
            with self.assertRaises(ValueError):
                self.check()
        out = io.StringIO()
        with contextlib.redirect_stderr(out):
            self.assertEqual(isolation.main([str(self.root)]), 3)
        self.assertNotIn("SECRET_PLACEHOLDER", out.getvalue())


if __name__ == "__main__":
    unittest.main()
