"""Offline checks for search labels and their action ownership. No display needed."""
from hashlib import sha256
import importlib.util
import json
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("initial", Path(__file__).with_name("linux_initial.py"))
initial = importlib.util.module_from_spec(spec)
spec.loader.exec_module(initial)
first = initial.first

APP = b"export function resolve(): number { return 42 }\n"
LIB = b"export function resolve(): number { return 7 }\n"
ROOT = "主仓库 · src/main.ets · 16–23 · 声明"
API = "依赖仓库 · api/lib.ets · 16–23 · 声明"
ACTIONS = ("查看调用", "查找引用")
WITH_POSITION = (*ACTIONS, "位置蜜")
EXPECTED = {"9007199254740993": None, "257": "api"}


def legacy(slot, path, body, lo=16, hi=23, role="decl"):
    """Encode the fixture's dictionary key independently of the probe."""
    def encode(value):
        return json.dumps(value, separators=(",", ":"))

    return encode([
        encode([slot, list(path.encode("utf-8"))]),
        encode([sha256(body).hexdigest()]),
        encode(["1", str(lo), str(hi), role, "0"]),
    ]) + " · occurrence"


OLD_ROOT = legacy(None, "src/main.ets", APP)
OLD_API = legacy("api", "api/lib.ets", LIB)


def hit(prefix, entity="9007199254740993"):
    return f"{prefix} · {entity} · 词法"


def view(root=ROOT, api=API, actions=WITH_POSITION):
    # The dependency comes first; sorting must not assign repository identity.
    rows = [({hit(api, "257")}, list(actions)), ({hit(root)}, list(actions))]
    lines = {"词法候选 · resolve", *rows[0][0], *rows[1][0]}
    buttons = {action: [object(), object()] for action in actions}
    return lines, buttons, rows


class PositionLabels(unittest.TestCase):
    def test_compact_and_archived_identity_have_the_same_declaration(self):
        self.assertEqual(first.declaration_labels(None, "src/main.ets", APP), (ROOT, OLD_ROOT))
        self.assertEqual(first.declaration_labels("api", "api/lib.ets", LIB), (API, OLD_API))
        self.assertEqual(first.declaration_labels(None, "main.ets", first.APP),
                         ("主仓库 · main.ets · 48–55 · 声明",
                          legacy(None, "main.ets", first.APP, 48, 55)))
        # Offsets refer to bytes even when a comment contains non-ASCII text.
        short, _ = first.declaration_labels(None, "main.ets", "//蜜\n".encode() + APP)
        self.assertEqual(short, "主仓库 · main.ets · 22–29 · 声明")

    def test_position_button_preserves_both_actions_and_distinct_entities(self):
        for root, api, actions in [(ROOT, API, ACTIONS), (ROOT, API, WITH_POSITION),
                                   (OLD_ROOT, OLD_API, ACTIONS)]:
            with self.subTest(actions=actions, compact=root == ROOT):
                lines, buttons, rows = view(root, api, actions)
                self.assertEqual(initial.results(lines, buttons, rows), EXPECTED)
                rows.reverse()
                self.assertEqual(initial.results(lines, buttons, rows), EXPECTED)

    def test_no_near_matches_or_changed_legacy_identity(self):
        for wrong in [
            ROOT.replace("主仓库", "依赖仓库"), ROOT.replace("src/main.ets", "api/lib.ets"),
            ROOT.replace("16–23", "17–24"), ROOT.replace("16–23", "16–22"),
            ROOT.replace("声明", "引用"), ROOT.replace("声明", "调用"),
            legacy("api", "src/main.ets", APP), legacy(None, "src/main.ets", LIB),
            legacy(None, "src/main.ets", APP, 17, 24),
            legacy(None, "src/main.ets", APP, role="ref"),
        ]:
            with self.subTest(wrong=wrong), self.assertRaisesRegex(initial.Rejected, "unrecognised_occurrence"):
                initial.results(*view(wrong, OLD_API if wrong.startswith("[") else API))

    def test_mixed_formats_duplicate_entity_or_duplicate_repository_rejected(self):
        for root, api in ((ROOT, OLD_API), (OLD_ROOT, API)):
            with self.assertRaisesRegex(initial.Rejected, "mixed_result_formats"):
                initial.results(*view(root, api))
        with self.assertRaisesRegex(initial.Rejected, "missing_repository"):
            initial.results(*view(ROOT, ROOT))
        for entity, error in [("257", "duplicate_entity"), ("0257", "unrecognised_occurrence"),
                              ("-1", "unrecognised_occurrence"), ("２５７", "unrecognised_occurrence")]:
            lines, buttons, rows = view()
            lines.remove(hit(ROOT))
            lines.add(hit(ROOT, entity))
            with self.subTest(entity=entity), self.assertRaisesRegex(initial.Rejected, error):
                initial.results(lines, buttons, rows)

    def test_buttons_must_belong_to_the_individual_result(self):
        lines, buttons, rows = view()
        # Global counts remain correct even when one row owns both call buttons.
        rows[0][1].remove("查看调用")
        rows[1][1].append("查看调用")
        with self.assertRaisesRegex(initial.Rejected, "wrong_row_actions"):
            initial.results(lines, buttons, rows)
        for other in [{hit(API, "257")}, {hit(ROOT), hit(API, "257")}, set()]:
            lines, buttons, rows = view()
            rows[1] = (other, rows[1][1])
            with self.assertRaisesRegex(initial.Rejected, "wrong_row_actions"):
                initial.results(lines, buttons, rows)

    def test_never_confirm_partial_or_extra_rows(self):
        lines, buttons, rows = view()
        self.assertIsNone(initial.results(lines, {**buttons, "取消读取": [object()]}, rows))
        self.assertIsNone(initial.results(lines, {**buttons, "查看调用": [object()]}, rows))
        self.assertIsNone(initial.results(lines - {hit(ROOT)}, buttons, rows))
        with self.assertRaisesRegex(initial.Rejected, "extra_result"):
            initial.results(lines | {hit(ROOT, "258")}, buttons, rows)
        with self.assertRaisesRegex(initial.Rejected, "incomplete_result"):
            initial.results(lines | {"覆盖范围未知"}, buttons, rows)


if __name__ == "__main__":
    unittest.main()
