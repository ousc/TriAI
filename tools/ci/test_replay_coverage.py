"""Static replay-runner contract checks. No Cargo binaries are used here."""
import json
import unittest

import replay_coverage as replay
from test_merge_coverage import report


class SerialReplay(unittest.TestCase):
    def test_suites_include_the_expected_overlap(self):
        groups = [replay.expected(group) for _, _, group in replay.CASES]
        self.assertEqual([len(s) for s in groups], [6, 7, 4, 12, 3, 1, 2, 37, 2, 3])
        self.assertEqual(len(set.union(*groups)), 71)
        self.assertEqual(groups[0] & groups[1], groups[0])
        self.assertEqual(len({name for _, name, _ in replay.CASES}), 10)

    def test_exact_filter_and_single_export_required(self):
        _, name, group = replay.CASES[-1]
        sample = report(dict.fromkeys(group.split(), "dispatch"), lambda r: r["caller"] == "Publication")
        lines = ["running 1 test", f"test {name} ... " + json.dumps(sample), "ok",
                 "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1s"]
        source, _ = replay.verify_log(lines, "publication.log", name, group)
        self.assertEqual(source, "publication.log:2")
        for bad in [lines[:-1], [*lines, json.dumps(sample)], [*lines[:-1], lines[-1].replace("1 passed", "0 passed")]]:
            with self.assertRaises(ValueError):
                replay.verify_log(bad, "bad.log", name, group)
        for bad_name, bad_group in [(name, "shared"), ("unknown", group)]:
            with self.assertRaises(ValueError):
                replay.verify_log(lines, "wrong.log", bad_name, bad_group)


if __name__ == "__main__":
    unittest.main()
