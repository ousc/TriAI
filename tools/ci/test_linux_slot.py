"""Offline api-slot policy and IPC checks. No socket, daemon or desktop is used."""
from copy import deepcopy
from hashlib import sha256
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import linux_slot as slot


APP = b"import { lookup } from 'api'; export function resolve(): number { return lookup(); }\n"
LIB = b"export function lookup(): number { return 42; }\n"
ENTITIES = {"262": 256, "263": 256, "264": 257}
HONEY = sha256(b'["w","a","R18",[266,265,264]]').hexdigest()
EDGE = dict(caller="262", site="265", callee="264", honey_id=HONEY)


def policy():
    def span(entity, obj, start, name):
        return dict(entity=entity, object=obj, lo=start, hi=start + len(name), kind="symbol")

    # Deliberately out of order. The first lookup in APP is the import, not
    # the reference in the return statement. Neither denotes the call site.
    spans = [
        span(264, 257, LIB.index(b"lookup"), b"lookup"),
        span(263, 256, APP.rindex(b"lookup"), b"lookup"),
        span(262, 256, APP.index(b"resolve"), b"resolve"),
    ]
    return dict(workspace="w", replay=False, approved={"a": "a"*64},
                text_search=[dict(release="a", build="b"*64, spans=spans)])


@unittest.skipUnless(sys.platform == "linux", "Linux publication permissions")
class Selection(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.store = Path(root.name)
        (self.store / "objects").mkdir(mode=0o700)
        for name, data in [("catalog.lbug", b"catalog"), ("workspace", b"w"),
                           ("selection.sha256", b"c"*64), ("policy.json", b"{}")]:
            path = self.store / name
            path.write_bytes(data)
            path.chmod(0o600)

    def selected(self, rules):
        (self.store / "policy.json").write_text(json.dumps(rules), encoding="utf-8")
        return slot.selection(self.store)

    def test_real_ranges_define_order_not_policy_order(self):
        rules = policy()
        self.assertEqual(list(self.selected(rules).items()), list(ENTITIES.items()))
        rules["text_search"][0]["spans"].reverse()
        self.assertEqual(list(self.selected(rules).items()), list(ENTITIES.items()))

    def test_import_token_expression_extent_and_wrong_object_are_not_candidates(self):
        for index, change in [
            (1, dict(lo=APP.index(b"lookup"), hi=APP.index(b"lookup")+6)),
            (1, dict(hi=APP.rindex(b"lookup")+8)),
            (0, dict(object=256)), (1, dict(object=257)), (2, dict(object=258)),
            (1, dict(entity=262)), (0, dict(entity=True)), (1, dict(kind="comment")),
            (0, dict(entity=256)), (0, dict(lo=16.0)),
            (2, dict(lo=APP.index(b"resolve")+1)), (1, dict(object="256")),
        ]:
            rules = policy()
            rules["text_search"][0]["spans"][index].update(change)
            with self.subTest(index=index, change=change), self.assertRaises(ValueError):
                self.selected(rules)

    def test_no_partial_or_extra_selection_or_replay_rights(self):
        rules = policy()
        search = rules["text_search"][0]
        spans = search["spans"]
        for change in [dict(release="b"), dict(build="wrong"), dict(spans=spans[:2]),
                       dict(spans=spans + [spans[0]]), dict(spans=[spans[0], spans[1], spans[1]])]:
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.selected(dict(rules, text_search=[dict(search, **change)]))
        for change in [dict(workspace="other"), dict(replay=True), dict(approved={"b": "b"*64}),
                       dict(approved={"a": "A"*64}), dict(text_search=[search, search])]:
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.selected(dict(rules, **change))

    def test_refuse_redirected_or_shared_selection_and_fallback_import(self):
        binding = self.store / "selection.sha256"
        binding.chmod(0o644)
        with self.assertRaises(ValueError):
            self.selected(policy())
        binding.chmod(0o600)
        actual = binding.rename(self.store / "moved")
        binding.symlink_to(actual)
        with self.assertRaises(ValueError):
            self.selected(policy())
        binding.unlink()
        actual.rename(binding)
        (self.store / "initial.json").write_bytes(b"{}")
        with self.assertRaises(ValueError):
            self.selected(policy())


def replies():
    def packet(request_id, **fields):
        return dict(id=request_id, result=dict(workspace="w", release="a", **fields))

    hit = dict(entity="262", kind="occurrence", source="text")
    summary = dict(view="summary", relation="R18", member=True,
                   args=["266", "265", "264"], honey_id=HONEY)
    return {
        "ctx": packet("ctx", targets=["266"], rule_version="triai/1"),
        "resolve": packet("resolve", coverage="complete", next_cursor=None, items=[hit]),
        "outgoing": packet("outgoing", next_cursor=None, items=[EDGE.copy()]),
        "incoming": packet("incoming", next_cursor=None, items=[EDGE.copy()]),
        "summary": packet("summary", rule_version="triai/1", result=summary),
    }


class SlotIPC(unittest.TestCase):
    def verify(self, packets, *, subject=False):
        stream = object()
        self.sent = []

        def reply(peer, request):
            self.assertIs(peer, stream)
            self.sent.append(deepcopy(request))
            return packets[request["id"]]

        with patch.object(slot, "exchange", side_effect=reply):
            return slot.verify(stream, ENTITIES.copy(), subject=subject)

    def test_grant_requires_verified_target_not_caller(self):
        expected = dict(target="266", site="265", callee="264", honey_id=HONEY)
        self.assertEqual(self.verify(replies(), subject=True), expected)
        packets = replies()
        packets["summary"]["result"]["result"]["args"][0] = EDGE["caller"]
        with self.assertRaises(ValueError):
            self.verify(packets, subject=True)

    def test_grant_rechecks_live_owner_and_frozen_intervals(self):
        root = Path("/unused")
        store = root / "store-new"
        subject = dict(target="266", site="265", callee="264", honey_id=HONEY)
        with patch.object(slot, "_detached", return_value=(store, ENTITIES)), \
                patch.object(slot, "_read", return_value=(72, subject)) as read, \
                patch.object(slot.base, "_owned") as owned, \
                patch.object(slot, "selection", return_value=ENTITIES.copy()) as current:
            self.assertEqual(slot.grant(root, 71), subject)
            read.assert_called_once_with(store, ENTITIES, desktop_pid=71, subject=True)
            owned.assert_called_once_with(72, 71)
            current.return_value = dict(reversed(list(ENTITIES.items())))
            with self.assertRaises(ValueError):
                slot.grant(root, 71)
            current.return_value = ENTITIES.copy()
            owned.side_effect = ValueError("retired child")
            with self.assertRaisesRegex(ValueError, "retired child"):
                slot.grant(root, 71)

    def test_reads_both_directions_and_only_requests_summary(self):
        self.assertEqual(self.verify(replies()), EDGE)
        self.assertEqual([r["op"] for r in self.sent], ["context", "search", "calls", "calls", "explain"])
        for request in self.sent:
            args = request["args"]
            self.assertEqual((args["workspace"], args["release"]), ("w", "a"))
        _, search, outgoing, incoming, explain = [r["args"] for r in self.sent]
        self.assertEqual((search["text"], search["mode"]), ("resolve", "text"))
        for args, symbol, direction in [(outgoing, "262", "outgoing"), (incoming, "264", "incoming")]:
            self.assertEqual((args["symbol"], args["direction"], args["scope"], args["target"]),
                             (symbol, direction, "direct", "266"))
        self.assertEqual((explain["subject"], explain["view"]), ({"honey_id": HONEY}, "summary"))

    def test_mismatched_frame_or_release_at_any_hop(self):
        for key in replies():
            for field in ("id", "workspace", "release"):
                packets = replies()
                where = packets[key] if field == "id" else packets[key]["result"]
                where[field] = "wrong"
                with self.subTest(key=key, field=field), self.assertRaises(ValueError):
                    self.verify(packets)

    def test_wrong_lookup_edge_or_pagination(self):
        for key, change in [
            ("ctx", dict(targets=["266", "267"])),
            ("resolve", dict(coverage="unknown")),
            ("resolve", dict(items=[dict(entity="263", kind="occurrence", source="text")])),
            ("resolve", dict(next_cursor="more")),
            ("outgoing", dict(items=[dict(EDGE, caller="263")])),
            ("outgoing", dict(items=[dict(EDGE, callee="263")])),
            ("outgoing", dict(items=[EDGE, EDGE])),
            ("incoming", dict(items=[dict(EDGE, site="263")])),
            ("incoming", dict(next_cursor="more")),
        ]:
            packets = replies()
            packets[key]["result"].update(change)
            with self.subTest(key=key, change=change), self.assertRaises(ValueError):
                self.verify(packets)

    def test_wrong_honey_or_even_consistently_substituted_handle(self):
        for change in [dict(relation="R04"), dict(member=False), dict(member=1), dict(view="replay"),
                       dict(args=["266", "263", "264"]), dict(honey_id="0"*64)]:
            packets = replies()
            packets["summary"]["result"]["result"].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.verify(packets)
        packets = replies()
        for direction in ("outgoing", "incoming"):
            packets[direction]["result"]["items"][0]["honey_id"] = "0"*64
        packets["summary"]["result"]["result"]["honey_id"] = "0"*64
        with self.assertRaises(ValueError):
            self.verify(packets)

    def test_even_a_matching_handle_cannot_promote_the_reference_to_call_site(self):
        packets = replies()
        replacement = sha256(b'["w","a","R18",[266,263,264]]').hexdigest()
        for direction in ("outgoing", "incoming"):
            packets[direction]["result"]["items"][0].update(site="263", honey_id=replacement)
        packets["summary"]["result"]["result"].update(
            args=["266", "263", "264"], honey_id=replacement)
        with self.assertRaises(ValueError):
            self.verify(packets)


class SlotProbe(unittest.TestCase):
    def test_source_flag_and_receipt_are_exclusive_to_requested_mode(self):
        script = Path("/tmp/linux_slot_probe.py")
        env = dict(DISPLAY=":71", TRIAI_INITIAL_HOST="secret", TRIAI_POSITION_GRANT="secret",
                   LD_LIBRARY_PATH="private")
        basic = dict(pid=71, **EDGE)
        with patch.object(slot, "trusted", return_value=script), \
                patch.object(slot.subprocess, "check_output") as run:
            for source in (False, True):
                receipt = dict(basic, source=True) if source else basic
                run.return_value = json.dumps(receipt).encode()
                self.assertEqual(slot._probe(71, env, EDGE, source=source), receipt)
                flags = ["--source"] if source else []
                run.assert_called_once_with([sys.executable, "-I", "-B", script, "71", *flags],
                                            env={"DISPLAY": ":71"}, cwd="/",
                                            stdin=slot.subprocess.DEVNULL, timeout=120)
                run.reset_mock()
            for source, invalid in [
                (False, dict(basic, source=True)), (False, dict(basic, source=False)),
                (True, basic), (True, dict(basic, source=1)), (True, dict(basic, source=False)),
                (True, dict(basic, source=True, chunk="private")),
                (True, dict(basic, source=True, recovered=True)),
                (True, dict(basic, source=True, site="263")),
                (True, dict(basic, source=True, honey_id="0"*64)),
            ]:
                run.return_value = json.dumps(invalid).encode()
                with self.subTest(source=source, receipt=invalid), self.assertRaises(ValueError):
                    slot._probe(71, env, EDGE, source=source)

    def test_non_boolean_mode_rejected_before_access(self):
        with patch.object(slot, "_detached") as access:
            for source, recover in [(1, False), (True, 1), (False, True)]:
                with self.assertRaises(ValueError):
                    slot.check_connected(Path("/unused"), 71, {}, source=source, recover=recover)
            access.assert_not_called()

    def test_recovery_uses_api_slot_supervisor_and_only_the_approved_call(self):
        root = Path("/unused")
        script = Path("/tmp/linux_slot_probe.py")
        env = dict(DISPLAY=":71", TRIAI_POSITION_GRANT="private", LD_LIBRARY_PATH="private")
        receipt = dict(pid=71, **EDGE, source=True, recovered=True)
        fault = Mock()
        fault.run.return_value = json.dumps(receipt).encode()
        with patch.dict(sys.modules, linux_archive_fault=fault), \
                patch.object(slot, "_detached", return_value=(root / "store-new", ENTITIES)), \
                patch.object(slot, "_read", return_value=(72, EDGE)), \
                patch.object(slot, "selection", return_value=ENTITIES.copy()), \
                patch.object(slot.base, "_owned") as owned, \
                patch.object(slot, "trusted", return_value=script), \
                patch.object(slot.subprocess, "check_output") as ordinary:
            result = slot.check_connected(root, 71, env, source=True, recover=True)
        self.assertEqual(result, dict(receipt, daemon_pid=72))
        fault.run.assert_called_once_with(root, [sys.executable, "-I", "-B", script, "71", "--source"],
                                          {"DISPLAY": ":71"}, api_slot=True)
        owned.assert_called_once_with(72, 71)
        ordinary.assert_not_called()

    def test_failed_recovery_is_not_retried_as_an_ordinary_probe(self):
        root = Path("/unused")
        basic = dict(pid=71, **EDGE, source=True)
        fault = Mock()
        with patch.dict(sys.modules, linux_archive_fault=fault), \
                patch.object(slot, "trusted", return_value=Path("/tmp/linux_slot_probe.py")), \
                patch.object(slot.subprocess, "check_output") as ordinary:
            with self.assertRaises(ValueError):
                slot._probe(71, {}, EDGE, fault_root=root)
            fault.run.assert_not_called()
            for bad in [basic, dict(basic, recovered=1), dict(basic, recovered=False),
                        dict(basic, recovered="true"), dict(basic, recovered=True, source=1),
                        dict(basic, recovered=True, chunk="unexpected"),
                        dict(basic, recovered=True, site="263")]:
                fault.run.return_value = json.dumps(bad).encode()
                with self.subTest(receipt=bad), self.assertRaises(ValueError):
                    slot._probe(71, {}, EDGE, source=True, fault_root=root)
            fault.run.side_effect = RuntimeError("fault failed")
            with self.assertRaisesRegex(RuntimeError, "fault failed"):
                slot._probe(71, {}, EDGE, source=True, fault_root=root)
            ordinary.assert_not_called()


if __name__ == "__main__":
    unittest.main()
