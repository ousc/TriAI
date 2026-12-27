"""Offline observer checks. No subprocess or live terminal is needed."""
import unittest
from unittest.mock import Mock, patch

import linux_tui as tui


def repaint(*lines, initial=False):
    return ((tui.ENTER if initial else b"") + tui.CLEAR
            + "\r\r\n".join([*lines, "q 退出   ? 帮助   Enter 连接"]).encode())


class TerminalProbe(unittest.TestCase):
    def setUp(self):
        self.screen = tui.Screen(37)
        self.screen.receive = Mock(side_effect=ValueError("no more frames"))

    def test_fragmented_utf8_and_coalesced_frames(self):
        data = repaint("正在连接", initial=True) + repaint(tui.ADMIN, "工作区  w") + tui.LEAVE
        parts = iter([bytes([c]) for c in data])
        self.screen.receive.side_effect = lambda _: self.screen.data.extend(next(parts))
        self.screen.expect(tui.ADMIN, "工作区  w")
        self.screen.restored()

    def test_no_authorization_from_stale_or_partial_output(self):
        self.screen.data.extend(repaint(tui.ADMIN, initial=True) + repaint("发布    a"))
        with self.assertRaisesRegex(ValueError, "no more frames"):
            self.screen.expect(tui.ADMIN, "发布    a")

    def test_even_transient_regrant_is_rejected(self):
        self.screen.read_only = True
        self.screen.data.extend(repaint(tui.ADMIN, initial=True) + repaint(tui.READ))
        with self.assertRaisesRegex(ValueError, "revived"):
            self.screen.expect(tui.READ)

    def test_denies_terminal_controls_and_unbalanced_teardown(self):
        for control in ("\x1b[31m","\x1b[?25l","\x1b]52;x\x07","\u202e"):
            self.screen.data[:] = repaint(tui.ADMIN, control, initial=True)
            with self.assertRaisesRegex(ValueError, "non-text"):
                self.screen.expect(tui.ADMIN)
        self.screen.data[:] = repaint(tui.ADMIN, initial=True) + tui.LEAVE + b"extra"
        self.screen.expect(tui.ADMIN)
        with self.assertRaisesRegex(ValueError, "unclean"):
            self.screen.restored()

    def test_reconnect_must_clear_release(self):
        self.screen.data.extend(repaint("正在连接", "工作区  w", "发布    a", initial=True))
        with patch.object(tui.os, "write", return_value=1), self.assertRaisesRegex(ValueError, "old session"):
            tui.retry(self.screen, tui.READ)

    def test_checks_identity_and_unique_status(self):
        frame = ["triAI  ·  UID " + str(tui.os.geteuid()), "工作区  w", "发布    a", tui.READ]
        self.screen.data.extend(repaint(*frame, initial=True) + repaint(*frame,tui.ADMIN))
        tui.connected(self.screen, tui.READ)
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            tui.connected(self.screen, tui.READ)

    def test_requires_exact_readiness_and_clean_stdout(self):
        host = Mock()
        host.wait.return_value = 0
        with patch.object(tui.select, "select", return_value=([host.stdout],[],[])), \
             patch.object(tui.os, "read", side_effect=[b"RE", b"ADY\n", b"X", b"BAD\n!!", b""]):
            tui.ready(host)
            with self.assertRaisesRegex(ValueError, "unexpected CLI"):
                tui.clean_exit(host)
            with self.assertRaisesRegex(ValueError, "unexpected host"):
                tui.ready(host)
            with self.assertRaisesRegex(ValueError, "before ready"):
                tui.ready(host)


if __name__ == "__main__":
    unittest.main()
