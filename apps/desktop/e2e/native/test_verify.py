"""Self-tests of acceptance gates, not native execution records."""
from hashlib import sha256
from base64 import b64encode
import json
import os
from pathlib import Path
import runpy
import sys
import tempfile
import unittest

import verify
from record import Recording
sys.modules["desktop_capture"] = verify


class ContractTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        (self.folder / "objects").mkdir()
        self.trace = {"host": "tauri-2", "workspace": "w", "version": "test-only",
                      "commit": "a" * 40, "scenario": "desktop", "events": [],
                      "recording": self.save(b"test recording placeholder")}

    def save(self, data):
        digest = sha256(data).hexdigest()
        (self.folder / "objects" / digest).write_bytes(data)
        return digest

    def run_record(self, scenario="desktop", cli=sys.executable):
        (self.folder / "trace.json").write_text(json.dumps(self.trace), encoding="utf-8")
        return verify.Capture(self.folder, Path(cli), scenario)

    def test_rejects_sample_trace(self):
        self.trace["host"] = "sample-jsdom"
        with self.assertRaisesRegex(verify.Rejected, "native"):
            self.run_record()

    def test_failure_records_step_and_frame_without_preserving_the_exception_text(self):
        folder = self.folder / "recorder"
        recording = Recording(folder, "desktop", "w", "test", "a"*40, lambda: b"frame")
        with self.assertRaises(RuntimeError):
            with recording.step("search"):
                raise RuntimeError("private detail")
        trace = (folder / "trace.json").read_text(encoding="utf-8")
        self.assertNotIn("private detail", trace)
        fields = json.loads(trace)
        self.assertEqual(fields["failed"], "search")
        self.assertEqual((folder / "objects" / fields["screenshot"]).read_bytes(), b"frame")
        with self.assertRaisesRegex(verify.Rejected, "failed native"):
            verify.Capture(folder, Path(sys.executable), "desktop")
        with self.assertRaises(FileExistsError):
            Recording(folder, "desktop", "w", "test", "a"*40, lambda: b"")

    def test_artifacts_are_content_addressed(self):
        run = self.run_record()
        with self.assertRaises(verify.Rejected):
            run.artifact("../../not-an-artifact")
        artifact = run.artifact(self.trace["recording"])
        artifact.write_bytes(b"changed")
        with self.assertRaisesRegex(verify.Rejected, "mismatch"):
            run.artifact(self.trace["recording"])

    def test_failed_or_mixed_run_never_passes(self):
        self.trace["events"] = [{"step": "search", "workspace": "w", "release": "old"}]
        with self.assertRaisesRegex(verify.Rejected, "release changed"):
            self.run_record().take("search", "new")
        with self.assertRaisesRegex(verify.Rejected, "trailing"):
            self.run_record().finish()
        with self.assertRaisesRegex(verify.Rejected, "empty"):
            verify.verify_desktop(self.run_record())

    def test_offline_transition_requires_both_source_directories_gone(self):
        scenario = "first-run"
        self.trace["scenario"] = scenario
        events = [
            dict(step="empty", release=None, repositories=[]),
            dict(step="add_root", repository="a", branch="main", commit="1"*40),
            dict(step="add_dependency", repository="b", branch="next", commit="2"*40),
            dict(step="bind", root="1"*40, dependency="2"*40, slot="slot"),
            dict(step="published", release="r"),
            dict(step="index_ready", release="r", index_generation="g", coverage="complete"),
            dict(step="offline", release="r", network=False, moved=["a"]),
        ]
        self.trace["events"] = [dict(event, workspace="w") for event in events]
        module = runpy.run_path(str(verify.ROOT / "tests/scenarios/first-run/verify.py"))
        with self.assertRaisesRegex(verify.Rejected, "detached"):
            module["verify"](self.run_record(scenario))

    def test_review_round_checks_archived_decision_against_frozen_task(self):
        module = runpy.run_path(str(verify.ROOT / "tests/scenarios/rebuild-review/verify.py"))
        decision = dict(snapshot=1, task=6, fragment=2, claim=3, item=4, reviewer="human",
                        proposer="agent", action="reject", input="input", response="reply")
        raw = json.dumps(decision).encode()
        body = {"release": "r", "rows": [
            ["candidateAt", [1, 2, 3, 4]], ["candidateAt", [1, 2, 3, 5]],
            ["taskInput", [6, 2]], ["candidateItem", [6, 4, 3]], ["rejected", [1, 4]]],
            "objects": [["choice", b64encode(raw).decode()]], "approvals": [[6, "input", "reply", "choice"]],
            "sources": [[["rejected",[1,4]],"choice",0,len(raw),"review/1"]]}
        event = dict(package=self.save(json.dumps(body).encode()), release="r", snapshot="1",
                     ui=["rejected", "pending"], all_rejected=False)
        run = self.run_record()
        # Controlled result only to test independent rejections before a native run.
        run.explain = lambda _path, _release, rule, args: (None, rule == "R68" and args[1] == 4)
        check = module["check_round"]
        check(run, event, (2, 3, 4, 5), {4}, False, {4: (6, self.save(raw))})
        with self.assertRaisesRegex(verify.Rejected, "lost review"):
            check(run, event, (2, 3, 4, 5), {4}, False, {4: (6, self.save(b"b"))})
        with self.assertRaisesRegex(verify.Rejected, "R69"):
            check(run, dict(event, all_rejected=True), (2, 3, 4, 5), {4}, False, {4: (6, self.save(raw))})
        wrong = json.dumps(dict(decision, item=5)).encode()
        body["objects"][0][1] = b64encode(wrong).decode()
        event["package"] = self.save(json.dumps(body).encode())
        with self.assertRaisesRegex(verify.Rejected, "wrong archived"):
            check(run, event, (2, 3, 4, 5), {4}, False, {4: (6, self.save(wrong))})

    def test_summary_uses_wire_identity_and_never_accepts_replay_payloads(self):
        record = Recording(self.folder/"summary", "desktop", "w", "test", "a"*40, lambda: b"frame")
        handle = sha256(b'["w","r","R18",[1,2,9007199254740993]]').hexdigest()
        result = dict(view="summary", member=True, honey_id=handle, relation="R18",
                      args=["1", "2", "9007199254740993"])
        reply = dict(id="17", result=dict(workspace="w", release="r", rule_version="triai/1", result=result))
        record.summary("g", "17", reply, b"package")
        event = record.trace["events"][0]
        self.assertEqual(verify.summary_identity("w",event), [1,2,9007199254740993])
        with self.assertRaisesRegex(verify.Rejected, "foreign honey"):
            verify.summary_identity("other",event)
        reply["result"]["result"] = dict(view="replay",bytes_base64="private")
        with self.assertRaisesRegex(ValueError,"summary"):
            record.summary("g", "17", reply, b"package")
        self.assertNotIn("private", (record.folder/"trace.json").read_text())

    def test_lifecycle_cannot_reuse_a_destroyed_or_revoked_reader(self):
        events = [
            dict(step="empty", repositories=[],release=None),
            dict(step="bad_binding",error="INVALID_BASE",release=None),
            dict(step="binding_saved",commit="b"*40),dict(step="published",commit="b"*40),
            dict(step="search",generation="g",entity="7"),
            dict(step="declaration",generation="g",entity="7"),
            dict(step="honey",generation="g",entity="7",args=["1","7"],member=True),
            dict(step="window_closed",generation="g",event="Destroyed"),
            dict(step="service_read",reader="background"),
            dict(step="reopened",generation="g2"),
            dict(step="revoked",generation="g2",content_visible=False),
            dict(step="source_denied",generation="g2",error="FORBIDDEN",bytes=0)]
        self.trace["events"] = [dict({"release":"r","workspace":"w"},**e) for e in events]
        def check():
            run = self.run_record()
            # Isolate lifecycle ordering from the separate archive/CLI checks.
            run.honey = lambda _: None
            run.replay = lambda *_: None
            verify.verify_desktop(run)
            run.finish()
        check()
        for index, key, value in [(7,"event","CloseRequested"),(9,"generation","g"),
                                  (10,"content_visible",True),(11,"bytes",False),(11,"bytes",1)]:
            with self.subTest(index=index,key=key,value=value):
                event = self.trace["events"][index]
                old, event[key] = event[key], value
                with self.assertRaises(verify.Rejected):
                    check()
                event[key] = old

    def test_denial_failure_does_not_save_unexpected_bytes_or_a_screenshot(self):
        record = Recording(self.folder/"denied", "desktop", "w", "test", "a"*40, lambda: b"leak")
        with self.assertRaisesRegex(ValueError, "unauthorized delivery"):
            record.denied("r", "g2", "FORBIDDEN", b"leak")
        self.assertEqual(list((record.folder/"objects").iterdir()), [])
        self.assertNotIn("leak", (record.folder/"trace.json").read_text())

    @unittest.skipUnless(os.environ.get("TRIAI_TEST_CLI"), "requires an independently built triAI CLI")
    def test_cli_checks_a_real_negative_projection_and_rejects_substitution(self):
        run = self.run_record(cli=os.environ["TRIAI_TEST_CLI"])
        package = self.save((verify.ROOT / "fixtures/packages/minimal.json").read_bytes())
        honey, answer = run.explain(run.artifact(package), "demo", "R01", [0, 0, 1])
        self.assertIs(answer, False)
        handle = sha256(b'["w","demo","R01",[0,0,1]]').hexdigest()
        event = dict(package=package, member=False, generation="g", request_id="1", view="summary",
                     release="demo", relation="R01", args=["0", "0", "1"], honey_id=handle)
        run.honey(event)
        replay = dict(view="replay", honey=self.save(honey), reader="other", honey_id=handle)
        run.replay(replay, event)
        with self.assertRaisesRegex(verify.Rejected, "independent"):
            run.replay(dict(replay,reader="g"),event)
        with self.assertRaisesRegex(verify.Rejected, "projection"):
            run.replay(dict(replay,honey=self.save(b"substitution")),event)


if __name__ == "__main__":
    unittest.main()
