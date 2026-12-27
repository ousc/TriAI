"""Synthetic exports for testing the merger only. No coverage is generated."""
import io
import json
import unittest
from copy import deepcopy
from unittest.mock import patch

import merge_coverage as audit


def report(handlers, select):
    routes, entries = audit.contract(handlers)
    pending = []
    for route in routes.values():
        route["observed"] = []
    for row in entries.values():
        row["observed"] = bool(select(row))
        if row["observed"]:
            if row["variant"] in (None, "summary"):
                routes[row["op"]]["observed"].append(row["caller"])
        else:
            pending.append(dict(caller=row["caller"], op=row["op"], variant=row["variant"],
                                reason="unobserved" if row["handler"] else "unregistered"))
    return dict(consumers=list(entries.values()), endpoints=list(routes.values()),
                pending=pending, complete=not pending)


def named(output, op, variant=None, caller=None):
    return next(row for row in output["consumers"] if row["op"] == op and row["variant"] == variant
                and (caller is None or row["caller"] == caller))


class Coverage(unittest.TestCase):
    def test_union_preserves_handler_provenance_and_distinct_variants(self):
        first = report({"explain": "read", "jobs": "queue"}, lambda r:
                       r["variant"] == "replay" or (r["op"] == "jobs" and r["variant"] is None))
        second = report({"explain": "bridge", "jobs": "unused"}, lambda r:
                        r["op"] == "explain" and r["caller"] == "Agent")
        lines = ["running 2 tests", "test a::b ... " + json.dumps(first), "ok", json.dumps(second)]
        result = audit.merge(audit.records(lines, "cargo.log"))
        self.assertEqual(result["sources"], {"cargo.log:2": 2, "cargo.log:4": 2})
        self.assertEqual((result["total"], result["observed"], result["missing"]), (75, 3, 72))
        self.assertEqual(result["scope"], "independent_replay_union")
        self.assertFalse(result["single_service_run"])
        self.assertFalse(result["complete"])
        self.assertEqual(named(result, "explain", "replay")["observations"], [
            {"source": "cargo.log:2", "handler": "read"},
            {"source": "cargo.log:4", "handler": "bridge"},
        ])
        self.assertEqual(named(result, "jobs")["observations"], [
            {"source": "cargo.log:2", "handler": "queue"}])
        self.assertFalse(named(result, "jobs", "repository")["observed"])
        self.assertFalse(named(result, "explain", "summary", {"Desktop": "honey"})["observed"])
        self.assertEqual({row["reason"] for row in result["pending"]}, {"unobserved", "unregistered"})

    def test_contract_drift_and_inconsistent_observation_are_fatal(self):
        original = report({"overview": "reader"}, lambda r: r["op"] == "overview")
        for change in [
            lambda d: d["consumers"].pop(),
            lambda d: d["consumers"].append(d["consumers"][0]),
            lambda d: d["endpoints"].pop(),
            lambda d: d["endpoints"][0].update(response_fields=[]),
            lambda d: d["endpoints"][0].update(required=[]),
            lambda d: d["endpoints"][0].update(observed=["Agent"]),
            lambda d: d.update(complete=True),
            lambda d: d["pending"].pop(),
            lambda d: d["pending"][0].update(reason="invalid"),
            lambda d: named(d, "overview").update(handler="another"),
            lambda d: named(d, "overview").update(observed=1),
            lambda d: named(d, "overview").update(permission="manage"),
            lambda d: named(d, "overview").update(response="outputSchema"),
            lambda d: named(d, "overview").update(extra=None),
            lambda d: named(d, "jobs", "repository").update(handler=None),
            lambda d: named(d, "explain", "replay").update(additional_permission=None),
            lambda d: named(d, "repository_sync", "track").update(caller="Agent"),
        ]:
            sample = deepcopy(original)
            change(sample)
            with self.subTest(change=change), self.assertRaises(ValueError):
                audit.validate(sample)
        with self.assertRaises(ValueError):
            audit.validate(report({}, lambda r: r["op"] == "overview"))

    def test_no_silent_skips_when_one_export_is_broken(self):
        valid = json.dumps(report({}, lambda r: False))
        for bad in [valid[:-1], '{"pending":[],"pending":[]}', "test result: FAILED"]:
            with self.subTest(bad=bad[-30:]), self.assertRaisesRegex(ValueError, "capture:2"):
                audit.merge(audit.records([valid, bad], "capture"))
        with self.assertRaises(ValueError):
            audit.merge(audit.records(["test result: ok"], "empty"))

    def test_strict_cli_exit_tracks_union_only(self):
        handlers = dict.fromkeys(audit.OPS, "registered")
        first = report(handlers, lambda r: r["caller"] == "Agent")
        second = report(handlers, lambda r: r["caller"] != "Agent")
        for reports, expected in [([first], 1), ([first, second], 0)]:
            source = io.StringIO("\n".join(map(json.dumps, reports)))
            output = io.StringIO()
            with patch("sys.argv", ["merge_coverage", "--require-complete"]), \
                    patch("sys.stdin", source), patch("sys.stdout", output):
                self.assertEqual(audit.main(), expected)
            result = json.loads(output.getvalue())
            self.assertEqual(result["complete"], expected == 0)
            self.assertEqual(result["observed"], 9 if expected else 75)
            self.assertFalse(result["single_service_run"])


if __name__ == "__main__":
    unittest.main()
