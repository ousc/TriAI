"""Observation policy tests. No connection to a display or AT-SPI bus."""
import importlib.util
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, call, patch

spec = importlib.util.spec_from_file_location("audit", Path(__file__).with_name("visual_audit.py"))
audit = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audit)


class BusError(Exception):
    pass


class VisualAuditTests(unittest.TestCase):
    def setUp(self):
        self.clock = 0
        timer = patch.object(audit, "time", monotonic=lambda: self.clock, sleep=self.advance)
        timer.start()
        self.addCleanup(timer.stop)
        context = Mock()
        context.pending.return_value = False
        self.glib = SimpleNamespace(Error=BusError, MainContext=SimpleNamespace(default=lambda: context))
        self.atspi = SimpleNamespace(CoordType=SimpleNamespace(SCREEN=0))
        self.frame = Mock()
        self.frame.get_extents.return_value = SimpleNamespace(width=800, height=600)
        self.alive = Mock()
        self.args = (42, self.alive, self.atspi, self.glib)

    def advance(self, duration):
        self.clock += duration

    def test_child_bound_and_nulls_are_not_clipped(self):
        for counts, code in [([-1], "stale_node"), ([129], "child_limit"),
                             ([-2], "child_limit"), ([128, 129], "child_limit"),
                             ([1, 0], "changing_tree"), ([1, 1], "changing_tree")]:
            with self.subTest(counts=counts):
                node = Mock()
                node.get_child_count.side_effect = counts
                node.get_child_at_index.return_value = None
                with self.assertRaisesRegex(audit.Unavailable, code):
                    audit.bounded(node)
        node = Mock()
        node.get_child_count.return_value = 128
        self.assertEqual(len(audit.bounded(node)), 128)

    def test_stale_snapshot_requires_two_new_matching_observations(self):
        page = {"page": "calls", "action_names": {}}
        with patch.object(audit, "document", side_effect=[
            (self.frame, n) for n in range(4)
        ]), patch.object(audit, "snapshot", side_effect=[
            page, audit.Unavailable("stale_node"), page, page
        ]) as snapshots:
            result = audit.stable_page(*self.args, destination="calls")
        self.assertEqual(result["page"], "calls")
        self.assertEqual(snapshots.call_args_list, [call(n, self.atspi) for n in range(4)])
        self.assertEqual(self.clock, .75)

    def test_persistent_staleness_reports_the_reason_within_existing_deadline(self):
        with patch.object(audit, "document", side_effect=audit.Unavailable("stale_node")) as docs:
            with self.assertRaisesRegex(audit.Unavailable, "stale_node"):
                audit.stable_page(*self.args, destination="calls")
        self.assertEqual(self.clock, 8)
        self.assertEqual(docs.call_count, 32)

    def test_reacquire_before_activation_and_check_host_between_attempts(self):
        with patch.object(audit, "document", side_effect=[
            audit.Unavailable("stale_node"), (self.frame, "old"), (self.frame, "new")
        ]) as docs, patch.object(audit, "navigation_button", side_effect=[
            BusError("private"), "fresh"
        ]) as buttons:
            self.assertEqual(audit.navigation_target(*self.args, "calls"), "fresh")
        self.assertEqual(buttons.call_args_list, [call(k, self.atspi, "calls") for k in ("old", "new")])
        self.assertEqual(docs.call_args_list, [call(42, self.atspi)] * 3)
        self.assertEqual(self.alive.call_count, 3)

    def test_persistent_bus_errors_are_bounded_and_redacted(self):
        with patch.object(audit, "document", side_effect=BusError("private")) as docs:
            with self.assertRaisesRegex(audit.Unavailable, "^accessibility_tree_changed$"):
                audit.navigation_target(*self.args, "calls")
        self.assertEqual(docs.call_count, 5)

    def test_limits_and_ambiguity_are_not_retried(self):
        for code in ["child_limit", "node_limit", "text_limit", "ambiguous_frame",
                     "ambiguous_document", "button_ambiguous", "host_changed"]:
            for read in [audit.navigation_target, audit.stable_page]:
                with self.subTest(code=code, read=read):
                    with patch.object(audit, "document", side_effect=audit.Unavailable(code)) as docs:
                        with self.assertRaisesRegex(audit.Unavailable, code):
                            if read is audit.navigation_target:
                                read(*self.args, "calls")
                            else:
                                read(*self.args, destination="calls")
                        docs.assert_called_once()

    def test_uncertain_activation_is_not_repeated_or_reported_as_visited(self):
        with patch.object(audit, "PAGES", {"overview": "概览"}), \
                patch.object(audit, "navigation_target", return_value="button"), \
                patch.object(audit.ui.SearchFlow, "click", side_effect=BusError("private")) as click:
            report = audit.visit_pages(*self.args)
        click.assert_called_once_with(self.atspi, "button")
        self.assertFalse(report["returned_to_overview"])
        self.assertEqual(report["unobserved_pages"], ["overview"])
        self.assertEqual(report["pages"]["overview"], {
            "status": "unobserved", "error": "accessibility_tree_changed",
        })


if __name__ == "__main__":
    unittest.main()
