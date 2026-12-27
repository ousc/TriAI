"""Exercise the archive supervisor with a real, disposable FD peer only."""
from hashlib import sha256
from pathlib import Path
import os
import subprocess
import sys
import tempfile
import unittest

if sys.platform == "linux":
    from linux_archive_fault import run


MAIN = b"export function resolve(): number { return 42 }\n"
DEPENDENCY = b"export function resolve(): number { return 7 }\n"
SLOT_MAIN = b"import { lookup } from 'api'; export function resolve(): number { return lookup(); }\n"
SLOT_DEPENDENCY = b"export function lookup(): number { return 42; }\n"
OUTPUT = b'{"recovered":true}\n'

# Do not import the implementation into the peer. Observe both filesystem
# states at the actual acknowledgements instead of assuming send == applied.
PEER = r"""
import os
from pathlib import Path
import socket
import sys

mode, main, other, marker, option, descriptor = sys.argv[1:]
assert option == "--fault-fd"
assert os.getcwd() == "/" and os.environ["ARCHIVE_TEST"] == "private"
main, other, marker = map(Path, (main, other, marker))
initial = main.stat()
dependency = other.read_bytes()
with socket.socket(fileno=int(descriptor)) as pipe:
    pipe.settimeout(5)
    if mode == "reversed":
        pipe.sendall(b"R")
        sys.exit(0)
    pipe.sendall(b"H")
    if pipe.recv(1) != b"Y":
        sys.exit(0)
    assert not os.path.lexists(main)
    assert other.read_bytes() == dependency
    marker.write_bytes(b"H")
    if mode == "exit":
        sys.exit(17)
    if mode == "repeat":
        pipe.sendall(b"H")
        sys.exit(0)
    if mode == "collision":
        with main.open("xb") as stream:
            stream.write(b"unexpected replacement")
        pipe.sendall(b"R")
        sys.exit(0)
    pipe.sendall(b"R")
    assert pipe.recv(1) == b"Y"
    assert os.path.samestat(initial, main.stat())
    assert other.read_bytes() == dependency
    marker.write_bytes(b"HR")
    if mode == "extra":
        pipe.sendall(b"R")
    if mode == "late_failure":
        sys.exit(18)
    sys.stdout.buffer.write(b'{"recovered":true}\n')
"""


@unittest.skipUnless(sys.platform == "linux", "Linux atomic archive recovery")
class ArchiveFault(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="launch-", dir="/tmp")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        store = self.root / "store-new"
        self.objects = store / "objects"
        store.mkdir(mode=0o700)
        self.objects.mkdir(mode=0o700)
        self.main = self.objects / sha256(MAIN).hexdigest()
        self.other = self.objects / sha256(DEPENDENCY).hexdigest()
        for path, content in ((self.main, MAIN), (self.other, DEPENDENCY)):
            path.write_bytes(content)
            path.chmod(0o600)
        self.marker = self.root / "observed"
        self.original = self.main.stat()
        self.untouched = self.other.stat()

    def invoke(self, mode, **options):
        command = [sys.executable, "-I", "-B", "-c", PEER, mode,
                   str(self.main), str(self.other), str(self.marker)]
        return run(self.root, command, {"ARCHIVE_TEST": "private"}, **options)

    def slot_fixture(self):
        # Keep both ordinary objects present to detect fallback or misrouting.
        self.main = self.objects / sha256(SLOT_MAIN).hexdigest()
        self.other = self.objects / sha256(SLOT_DEPENDENCY).hexdigest()
        for path, content in ((self.main, SLOT_MAIN), (self.other, SLOT_DEPENDENCY)):
            path.write_bytes(content)
            path.chmod(0o600)

    def test_slot_mode_only_moves_the_importing_file_and_restores_on_exit(self):
        ordinary = self.main
        self.slot_fixture()
        original = self.main.stat()
        unchanged = {p: p.stat().st_ctime_ns for p in self.objects.iterdir() if p != self.main}
        self.assertEqual(self.invoke("normal", api_slot=True), OUTPUT)
        self.assertEqual(self.marker.read_bytes(), b"HR")
        self.assertTrue(os.path.samestat(original, self.main.stat()))
        with self.assertRaises(ValueError):
            self.invoke("exit", api_slot=True)
        self.assertEqual(self.marker.read_bytes(), b"H")
        self.assertTrue(os.path.samestat(original, self.main.stat()))
        self.assertEqual(self.main.read_bytes(), SLOT_MAIN)
        self.assertEqual(ordinary.read_bytes(), MAIN)
        self.assertEqual(self.other.read_bytes(), SLOT_DEPENDENCY)
        self.assertEqual({p: p.stat().st_ctime_ns for p in self.objects.iterdir() if p != self.main}, unchanged)
        self.assertEqual(list(self.root.glob(".triai-held-*")), [])

    def test_explicit_slot_never_falls_back_to_default_or_accepts_wrong_bytes(self):
        with self.assertRaises(FileNotFoundError):
            self.invoke("normal", api_slot=True)
        self.restored()
        self.slot_fixture()
        wrong = SLOT_MAIN.replace(b"lookup()", b"lookUp()")
        self.main.write_bytes(wrong)
        before = self.main.stat()
        with self.assertRaises(ValueError):
            self.invoke("normal", api_slot=True)
        self.assertFalse(self.marker.exists())
        self.assertEqual(self.main.stat().st_ctime_ns, before.st_ctime_ns)
        self.assertEqual(self.main.read_bytes(), wrong)

    def test_archive_mode_requires_a_boolean(self):
        for invalid in (0, 1, None, "false", "api-slot/1"):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                self.invoke("normal", api_slot=invalid)
        self.assertFalse(self.marker.exists())
        self.restored()

    def restored(self, expected=MAIN):
        self.assertTrue(os.path.samestat(self.original, self.main.stat()))
        self.assertEqual(self.main.read_bytes(), expected)
        self.assertEqual(self.main.stat().st_mode, self.original.st_mode)
        self.assertEqual(self.other.read_bytes(), DEPENDENCY)
        self.assertEqual(self.other.stat().st_ctime_ns, self.untouched.st_ctime_ns)
        self.assertEqual(set(self.objects.iterdir()), {self.main, self.other})
        self.assertEqual(list(self.root.glob(".triai-held-*")), [])

    def test_real_fd_acknowledges_removal_then_restoration(self):
        self.assertEqual(self.invoke("normal"), OUTPUT)
        self.assertEqual(self.marker.read_bytes(), b"HR")
        self.restored()

    def test_peer_exit_after_hold_restores_the_same_inode(self):
        with self.assertRaises(ValueError):
            self.invoke("exit")
        self.assertEqual(self.marker.read_bytes(), b"H")
        self.restored()

    def test_duplicate_hold_is_rejected_and_restored(self):
        with self.assertRaises(ValueError):
            self.invoke("repeat")
        self.assertEqual(self.marker.read_bytes(), b"H")
        self.restored()

    def test_extra_checkpoint_invalidates_a_success_receipt(self):
        with self.assertRaises(ValueError):
            self.invoke("extra")
        self.assertEqual(self.marker.read_bytes(), b"HR")
        self.restored()

    def test_restore_before_hold_never_moves_the_object(self):
        with self.assertRaises(ValueError):
            self.invoke("reversed")
        self.assertFalse(self.marker.exists())
        self.assertEqual(self.main.stat().st_ctime_ns, self.original.st_ctime_ns)
        self.restored()

    def test_correct_digest_filename_with_wrong_content_is_untouched(self):
        wrong = MAIN.replace(b"42", b"43")
        self.main.write_bytes(wrong)
        before = self.main.stat()
        with self.assertRaises(ValueError):
            self.invoke("normal")
        self.assertFalse(self.marker.exists())
        self.assertEqual(self.main.stat().st_ctime_ns, before.st_ctime_ns)
        self.restored(wrong)

    def test_shared_inode_is_not_a_disposable_fixture(self):
        alias = self.root / "shared"
        os.link(self.main, alias)
        before = self.main.stat()
        with self.assertRaises(ValueError):
            self.invoke("normal")
        self.assertFalse(self.marker.exists())
        self.assertTrue(os.path.samestat(alias.stat(), before))
        self.assertEqual(self.main.stat().st_ctime_ns, before.st_ctime_ns)
        self.restored()

    def test_nonzero_exit_after_both_acknowledgements_is_not_success(self):
        with self.assertRaises(subprocess.CalledProcessError) as caught:
            self.invoke("late_failure")
        self.assertEqual(caught.exception.returncode, 18)
        self.assertEqual(self.marker.read_bytes(), b"HR")
        self.restored()

    def test_replacement_during_hold_cannot_be_overwritten(self):
        with self.assertRaises(FileExistsError):
            self.invoke("collision")
        self.assertEqual(self.marker.read_bytes(), b"H")
        self.assertEqual(self.main.read_bytes(), b"unexpected replacement")
        held, = self.root.glob(".triai-held-*")
        self.assertTrue(os.path.samestat(self.original, held.stat()))
        self.assertEqual(held.read_bytes(), MAIN)
        self.assertEqual(self.other.read_bytes(), DEPENDENCY)


if __name__ == "__main__":
    unittest.main()
