"""Offline controls for the repository host fixture. Never launches a window or process."""
import hashlib
import json
import signal
import subprocess
import tempfile
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import linux_repositories as driver


class RepositoryProbe(unittest.TestCase):
    def setUp(self):
        self.host = Mock(pid=111, returncode=None)
        self.host.poll.return_value = None
        self.args = SimpleNamespace(desktop="/test/desktop", probe="/test/probe", branches=True)
        self.receipt = dict(observer="at-spi", pid=222, workspace="w", release="a",
                            repository="r", branch="main", interval_seconds=60,
                            pause_observed=True, resume_observed=True, reopened=True,
                            returned_to_overview=True, branches=dict(added="dev", profile="standard",
                            dependencies="base", defaults=["main","dev","main"], untracked="dev"))

    def test_readiness_must_be_complete_and_bounded(self):
        stream = Mock()
        with patch.object(driver.select,"select",return_value=([stream],[],[])) as wait, \
             patch.object(driver.os,"read") as read:
            def feed(line):
                read.side_effect = [bytes([c]) for c in line] + [b""]
            feed(b"READY\nDESKTOP_PID=222\n")
            self.assertEqual(driver.desktop_pid(stream),222)
            for line in (b"READYbad\nDESKTOP_PID=222\n", b"READY\nDESKTOP_PID=1\n",
                         b"READY\nDESKTOP_PID=+123\n", b"READY\nDESKTOP_PID=3", b"x"*65):
                feed(line)
                with self.assertRaises(ValueError):
                    driver.desktop_pid(stream)
            feed(b"R")
            wait.side_effect = [([stream],[],[]),([],[],[])]
            with self.assertRaisesRegex(ValueError,"startup timeout"):
                driver.desktop_pid(stream)

    def test_parent_and_image_must_both_match(self):
        with patch.object(Path,"read_text",return_value="PPid:\t111\n") as status, \
             patch.object(Path,"samefile",return_value=True) as image:
            driver.target(self.host,222,self.args.desktop)
            image.return_value = False
            with self.assertRaises(ValueError):
                driver.target(self.host,222,self.args.desktop)
            image.return_value = True
            status.return_value = "PPid:\t333\n"
            with self.assertRaises(ValueError):
                driver.target(self.host,222,self.args.desktop)

    def test_receipt_identity_and_branch_round_trip(self):
        driver.verify(self.receipt,222,True)
        for key,value in (("pid",333),("interval_seconds",61),("resume_observed",1),
                          ("branches",{}),("returned_to_overview",False)):
            with self.assertRaises(ValueError):
                driver.verify({**self.receipt,key:value},222,True)
        with self.assertRaises(ValueError):
            driver.verify(self.receipt,222,False)
        del self.receipt["branches"]
        driver.verify(self.receipt,222,False)

    def test_source_seed_requires_approved_fixed_bytes_and_no_replay(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            driver.seed_calls(root, replay=False)
            self.assertEqual(driver.source_bytes(root), b"f")
            policy_path, initial = root/"policy.json", root/"initial.json"
            policy = json.loads(policy_path.read_bytes())
            for flag in (True,0,None):
                policy_path.write_text(json.dumps(dict(policy,replay=flag)))
                with self.assertRaises(ValueError):
                    driver.source_bytes(root)
            policy_path.write_text(json.dumps(policy))
            data = json.loads(initial.read_bytes())
            next(row for row in data["objects"] if row[0] == 264)[1] = "ZyBmCg=="  # changed first byte
            initial.write_text(json.dumps(data))
            with self.assertRaisesRegex(ValueError,"replay disabled"):
                driver.source_bytes(root)
            policy["approved"]["a"] = hashlib.sha256(initial.read_bytes()).hexdigest()
            policy_path.write_text(json.dumps(policy))
            with self.assertRaisesRegex(ValueError,"source object"):
                driver.source_bytes(root)

    def test_source_window_checks_handle_content_and_close(self):
        handle = hashlib.sha256(b'["w","a","R18",[257,258,259]]').hexdigest()
        receipt = dict(observer="at-spi", pid=222, workspace="w", release="a",query='["a"]',
                       caller="256", callee="259", site="258", returned=["calls","search","overview"],
                       summary=dict(honey_id=handle,relation="R18",args=["257","258","259"],member=True),
                       source=dict(repository="r",offset=0,length=1,
                                   sha256=hashlib.sha256(b"f").hexdigest(),closed=True))
        self.args.branches = False
        with tempfile.TemporaryDirectory() as tmp, patch.object(driver,"desktop_pid",return_value=222), \
             patch.object(driver,"target"), patch.object(driver.os,"pidfd_open",create=True,return_value=42), \
             patch.object(driver.os,"close"), patch.object(driver.select,"select",return_value=([],[],[])), \
             patch.object(driver,"verify_calls",return_value=handle) as live, \
             patch.object(driver.subprocess,"check_output",return_value=json.dumps(receipt)) as probe:
            root = Path(tmp)
            driver.seed_calls(root,replay=False)
            self.assertEqual(driver.observe(self.host,self.args,root), receipt)
            live.assert_called_once_with(root,111,replay=False)
            self.assertEqual(probe.call_args.args[0][-7:],
                             ["222","--source","f","--offset","0","--honey-id",handle])
            live.return_value = "0"*64
            with self.assertRaisesRegex(ValueError,"summary"):
                driver.observe(self.host,self.args,root)
            probe.assert_called_once()
        for part,key,value in (("source","closed",False),("source","offset",2),
                               ("source","sha256","0"*64),("source","repository","other"),
                               ("summary","member",1),("summary","honey_id","other")):
            bad = {**receipt, part:{**receipt[part], key:value}}
            with self.assertRaises(ValueError):
                driver.verify_source(bad,222,handle,b"f")

    def test_probe_timeout_desktop_exit_and_pidfd_cleanup(self):
        with patch.object(driver,"desktop_pid",return_value=222), patch.object(driver,"target") as target, \
             patch.object(driver.os,"pidfd_open",create=True,return_value=42), \
             patch.object(driver.os,"close") as close, patch.object(driver.select,"select") as poll, \
             patch.object(driver.subprocess,"check_output") as probe:
            probe.side_effect = subprocess.TimeoutExpired("probe",90)
            with self.assertRaises(subprocess.TimeoutExpired):
                driver.observe(self.host,self.args)
            close.assert_called_once_with(42)
            self.assertEqual(probe.call_args.kwargs["timeout"],90)
            self.assertEqual(probe.call_args.args[0][-2:],["222","--branches"])
            probe.side_effect = None
            probe.return_value = json.dumps(self.receipt)
            poll.return_value = ([42],[],[])
            with self.assertRaisesRegex(ValueError,"desktop exited"):
                driver.observe(self.host,self.args)
            poll.return_value = ([],[],[])
            self.assertEqual(driver.observe(self.host,self.args),self.receipt)
            self.assertEqual(close.call_count,3)
            target.side_effect = ValueError("wrong parent")
            with self.assertRaisesRegex(ValueError,"wrong parent"):
                driver.observe(self.host,self.args)
            self.assertEqual(probe.call_count,3)
            self.assertEqual(close.call_count,4)

    @patch.object(driver.os,"killpg")
    def test_shutdown_timeout_kills_only_fixture_group_and_rechecks_tree(self, kill):
        self.host.wait.side_effect = [subprocess.TimeoutExpired("fixture",15), -9]
        snapshot = Mock(return_value=("main","clean"))
        with self.assertRaises(subprocess.TimeoutExpired):
            with driver.supervised(self.host,snapshot,("main","clean")):
                pass
        self.host.stdin.close.assert_called_once()
        kill.assert_called_once_with(111,signal.SIGKILL)
        self.assertEqual(self.host.wait.call_count,2)
        snapshot.assert_called_once()

    @patch.object(driver.os,"killpg")
    def test_tree_checked_on_probe_error_even_after_clean_shutdown(self, kill):
        self.host.returncode = self.host.wait.return_value = 0
        with self.assertRaisesRegex(ValueError,"working tree"):
            with driver.supervised(self.host,lambda: "changed","clean"):
                raise subprocess.TimeoutExpired("probe",90)
        kill.assert_not_called()
        self.host.stdin.close.assert_called_once()

    @patch.object(driver.subprocess,"check_output",return_value=b"unchanged")
    def test_snapshot_sees_content_hidden_from_git_status(self, git):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root/"repo/.git").mkdir(parents=True)
            repo, snapshot = driver.prepare(root)
            before = snapshot()
            (repo/"atlas.cj").write_text("changed")
            self.assertNotEqual(snapshot(),before)
            (repo/"ignored").touch()
            with self.assertRaisesRegex(ValueError,"working tree"):
                snapshot()


if __name__ == "__main__":
    unittest.main()
