"""Offline mutation checks for the checked-in workflow conventions. Run actionlint too."""
import json
from pathlib import Path
import re
import tempfile
import unittest

from check_sources import ROOT, verify_generated
from oracle_identity import snapshot

WORKFLOWS = ROOT / ".github/workflows"
CHECKS = (WORKFLOWS / "checks.yml").read_text()
NATIVE = (WORKFLOWS / "native.yml").read_text()
DIFFERENTIAL = (WORKFLOWS / "differential.yml").read_text()
JOBS = ["differential", "frontend", "lean", "native", "preflight", "rust"]
COMMANDS = ("cargo fmt --all -- --check", "cargo clippy --locked --workspace --all-targets -- -D warnings",
            "cargo test --locked --workspace", "cargo run --locked -p xtask -- check-rules",
            "pnpm install --frozen-lockfile", "node integrations/check.cjs", "pnpm run typecheck",
            "pnpm run test", "pnpm run build", "bash check.sh",
            "lake env lean -DwarningAsError=true Projection.lean", "lake env lean --run Demo.lean",
            "python3 -IB tools/ci/pr_policy.py",
            "python3 tools/ci/check_sources.py", "python3 -B tools/ci/differential.py compare",
            "python3 -B tools/ci/test_differential.py", "needs: [lean, oracle]",
            "uses: ./.github/workflows/differential.yml", "TriAI.Review.allRejected",
            "TriAI.Review.rejectionExclusive", 'lake env lean --run "$BUNDLE/Batch.lean"')


def policy(text):
    # Exact conventions checked in addition to a real YAML/workflow parser in CI.
    if text.count("permissions:") != 1:
        raise ValueError("multiple permission blocks")
    if "\npermissions:\n  contents: read\n\n" not in text:
        raise ValueError("missing read-only permissions")
    if re.search(r"(?i)pull_request_target|workflow_run:|secrets\b|environment:|continue-on-error:|"
                 r"self-hosted|:\s*write\b|persist-credentials:\s*true", text):
        raise ValueError("privileged or bypassable job")
    for action in re.findall(r"\buses:\s*(\S+)", text):
        if action not in ("./.github/workflows/native.yml", "./.github/workflows/differential.yml") and not re.fullmatch(r"[\w.-]+/[\w.-]+@[0-9a-f]{40}", action):
            raise ValueError("unlocked action")
    if text.count("actions/checkout@") != text.count("persist-credentials: false"):
        raise ValueError("persisted checkout credentials")


def gates(text):
    policy(text)
    for command in COMMANDS:
        if command not in text:
            raise ValueError(command)
    if not all(f"\n  {event}:" in text for event in ("pull_request","merge_group","push","workflow_call")):
        raise ValueError("event coverage")
    required = text.split("\n  required:\n", 1)[-1]
    needs = re.search(r"needs: \[([^]]+)\]", required)
    if not needs or sorted(needs[1].split(", ")) != JOBS or "if: always()" not in required:
        raise ValueError("incomplete dependencies")
    if "keys == " + json.dumps(JOBS,separators=(",", ":")) not in required or 'all(.[]; .result == "success")' not in required:
        raise ValueError("result check")


class Gates(unittest.TestCase):
    def test_untrusted_workflows(self):
        gates(CHECKS)
        policy(NATIVE)
        policy(DIFFERENTIAL)
        for command in ("engine: [rust, native]", "fail-fast: false", "collect_external_batch",
                        "tools/oracle/golden.py collect", "tools/ci/differential.py seal",
                        "if: always()", "if-no-files-found: error"):
            self.assertIn(command, DIFFERENTIAL)
        for text in (CHECKS.replace("contents: read","contents: write"),
                     CHECKS.replace("pull_request:", "pull_request_target:"),
                     CHECKS.replace("steps:", "environment: signing\n    steps:",1),
                     CHECKS.replace("persist-credentials: false","persist-credentials: true"),
                     re.sub("checkout@[a-f0-9]+","checkout@main",CHECKS),
                     CHECKS.replace("native, differential]", "native]"),
                     CHECKS.replace("always()", "success()"),
                     CHECKS.replace('== "success"', '!= "failure"')):
            with self.assertRaises(ValueError):
                gates(text)
        for cmd in COMMANDS:
            with self.assertRaises(ValueError):
                gates(CHECKS.replace(cmd,"true"))

    def test_detect_stale_missing_extra(self):
        with tempfile.TemporaryDirectory() as tmp:
            a,b = Path(tmp)/"out",Path(tmp)/"src"
            for folder in (a,b):
                for name in ("model/columns.txt","model/index.json","TriAI/E2EA.lean"):
                    path = folder/name
                    path.parent.mkdir(exist_ok=True,parents=True)
                    path.write_bytes(b"data")
            self.assertEqual(verify_generated(a,b),3)
            path = b/"TriAI/E2EA.lean"
            path.write_bytes(b"stale")
            with self.assertRaises(SystemExit):
                verify_generated(a,b)
            path.unlink()
            with self.assertRaises(SystemExit):
                verify_generated(a,b)
            path.write_bytes(b"data")
            (b/"TriAI/E2EZ.lean").touch()
            with self.assertRaises(SystemExit):
                verify_generated(a,b)

    def test_differential_binding(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            cases = base/"cases"
            (cases/"inputs").mkdir(parents=True)
            (cases/"expected.json").write_text('{"a":{"package_sha256":"digest"}}')
            target = cases/"inputs/a.json"
            plan = base/"plan"
            plan.write_text("original")
            def write(commit):
                target.write_text(json.dumps(dict(commit=commit,rules="triai/1",package_sha256="digest")))
            for commit in ("b"*40, "b"*64):
                write(commit)
                identity = snapshot(base,commit,plan)
                self.assertEqual(identity["commit"],commit)
                with self.assertRaisesRegex(ValueError,"wrong commit"):
                    snapshot(base,"c"*len(commit),plan)
            with self.assertRaisesRegex(ValueError,"wrong commit"):
                snapshot(base,"b"*40,plan)
            plan.write_text("changed")
            self.assertNotEqual(identity,snapshot(base,"b"*64,plan))
            for bad in ("0"*40,"0"*64,"b"*39,"b"*41,"b"*63,"b"*65,"Z"*64):
                write(bad)
                with self.assertRaisesRegex(ValueError, "full Git commit"):
                    snapshot(base,bad,plan)


if __name__ == "__main__":
    unittest.main()
