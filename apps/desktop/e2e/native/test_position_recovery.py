"""Offline fault checks using the real position walk and synthetic AT-SPI rows."""
from hashlib import sha256
import importlib.util
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("initial", Path(__file__).with_name("linux_initial.py"))
initial = importlib.util.module_from_spec(spec)
spec.loader.exec_module(initial)

ROOT = "主仓库 · src/main.ets · 16–23 · 声明 · 262 · 词法"
API = "依赖仓库 · api/lib.ets · 16–23 · 声明 · 263 · 词法"
HONEY = sha256(b'["w","a","R04",[259,262]]').hexdigest()
ATSPI = SimpleNamespace(
    Role=SimpleNamespace(LIST_ITEM="item", PUSH_BUTTON="button"),
    StateType=SimpleNamespace(ENABLED="enabled"),
    Text=SimpleNamespace(get_text=lambda text, start, end: text),
)


def node(name, role="label", children=(), text=None, enabled=True):
    obj = SimpleNamespace(
        get_role=lambda: role,
        get_name=lambda: name,
        get_child_count=lambda: len(children),
        get_child_at_index=children.__getitem__,
        get_text_iface=lambda: text,
        get_state_set=lambda: SimpleNamespace(contains=lambda state: enabled and state == "enabled"),
    )
    for child in children:
        child.get_parent = lambda: obj
    return obj


def screen(stage, *, retry="root", exposed=None, disabled=False):
    root = [node(ROOT), node("查看调用", "button"), node("查找引用", "button")]
    api = [node(API), node("查看调用", "button"), node("查找引用", "button"), node("位置蜜", "button")]
    if stage == "closed":
        root.append(node("位置蜜", "button"))
    else:
        root.extend([node("收起位置蜜", "button"), node("位置蜜 · 262"),
                     node("R04 · 文件 259 · 位置 262"), node("蜜 " + HONEY),
                     node("查看蜜 " + HONEY, "button")])
        root.append(node("查看原文" if stage == "summary" else "收起原文", "button"))
    if stage == "failed":
        root.append(node("原文不可用"))
        (root if retry == "root" else api).append(node("重试", "button", enabled=not disabled))
    if exposed is not None:
        root.append(exposed)
    # The search field legitimately contains the identifier throughout.
    frame = node("window", children=[node("词法候选 · resolve"), node("检索内容", text="resolve"),
                                     node("root", "item", root), node("api", "item", api)])
    rows = []
    buttons, _, _, lines = initial.first.controls(frame, ATSPI, rows=rows)
    return buttons, rows, lines


class Recovery(unittest.TestCase):
    def setUp(self):
        self.events = []
        for target, method, callback in [
            (initial, "signal_archive", lambda fd, op, alive: self.events.append((fd, op))),
            (initial.ui.SearchFlow, "click", lambda atspi, button: self.events.append(
                (button.get_parent().get_name(), button.get_name()))),
        ]:
            stub = patch.object(target, method, side_effect=callback)
            stub.start()
            self.addCleanup(stub.stop)
        buttons, rows, lines = screen("closed")
        entities = initial.results(lines, buttons, rows)
        self.walk = initial.PositionWalk("w", "a", entities, lines, source=True, fault_fd=9)
        self.advance("closed")
        self.advance("summary")
        self.assertEqual(self.walk.step, "missing")
        self.assertEqual(self.events, [("root", "位置蜜"), (9, b"H"), ("root", "查看原文")])
        self.events.clear()

    def advance(self, stage, **options):
        buttons, rows, lines = screen(stage, **options)
        observed = initial.results(lines, buttons, rows, waiting_for_fault=self.walk.step == "missing")
        self.assertEqual(observed, self.walk.entities)
        self.assertFalse(self.walk.advance(ATSPI, buttons, rows, lines, lambda: None))

    def assert_unrecovered(self):
        self.assertFalse(self.walk.recovered)
        self.assertFalse(self.walk.verified_sources)
        self.assertFalse(self.walk.receipts)

    def test_bytes_or_source_region_before_restoration_are_rejected(self):
        for exposed in (node("resolve"), node("excerpt: resolve()"), node("位置原文 · 262")):
            with self.subTest(name=exposed.get_name()):
                with self.assertRaisesRegex(initial.Rejected, "source_visible_during_fault"):
                    self.advance("failed", exposed=exposed)
                self.assertEqual(self.events, [])
                self.assert_unrecovered()

    def test_retry_on_dependency_cannot_recover_the_root(self):
        with self.assertRaisesRegex(initial.Rejected, "unexpected_position_failure"):
            self.advance("failed", retry="api")
        self.assertEqual(self.events, [])
        self.assert_unrecovered()

    def test_retry_reparented_after_the_snapshot_is_not_clicked(self):
        buttons, rows, lines = screen("failed")
        # The original row snapshot still reports the correct retry, but the
        # live accessibility proxy now belongs to the other repository.
        other = node("api", "item", [node(API), buttons["重试"][0]])
        self.assertIs(buttons["重试"][0].get_parent(), other)
        with self.assertRaisesRegex(initial.Rejected, "wrong_position_button"):
            self.walk.advance(ATSPI, buttons, rows, lines, lambda: None)
        self.assertEqual(self.events, [])
        self.assert_unrecovered()

    def test_disabled_retry_does_not_signal_restoration(self):
        with self.assertRaisesRegex(initial.Rejected, "disabled_source_retry"):
            self.advance("failed", disabled=True)
        self.assertEqual(self.events, [])
        self.assert_unrecovered()

    def test_query_input_does_not_substitute_for_the_recovered_bytes(self):
        self.advance("failed")
        with self.assertRaisesRegex(initial.Rejected, "wrong_position_source_bytes"):
            self.advance("reading", exposed=node("位置原文 · 262", text="resolve "))
        self.assert_unrecovered()

    def test_restoration_precedes_retry_and_only_exact_closed_source_counts(self):
        self.advance("reading")
        self.assertEqual(self.events, [])
        self.advance("failed")
        self.assertEqual(self.events, [(9, b"R"), ("root", "重试")])
        self.assert_unrecovered()
        self.advance("reading", exposed=node("位置原文 · 262", text="resolve"))
        self.assertTrue(self.walk.recovered)
        self.assertFalse(self.walk.verified_sources)
        self.advance("summary")
        self.assertEqual(self.events[-2:], [("root", "收起原文"), ("root", "收起位置蜜")])
        self.assertEqual(self.walk.verified_sources, {"262"})
        self.assertEqual(self.walk.receipts, [dict(file="259", entity="262", honey_id=HONEY)])


if __name__ == "__main__":
    unittest.main()
