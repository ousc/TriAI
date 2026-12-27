"""Synthetic archive validation only. None of these fixtures may execute."""
import io
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import headless as h


class Headless(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.files = {}
        for name in (*h.PROGRAMS, "LICENSE"):
            path = self.root / name
            path.write_bytes(("fixture " + name).encode())
            self.files[name] = path
        self.manifest = dict(scope=h.SCOPE, programs={n: h.sha(self.files[n]) for n in h.PROGRAMS},
                             license_sha256=h.sha(self.files["LICENSE"]), attempt=1)
        self.archive = self.root / h.ARCHIVE
        self.target = self.root / "slot"
        h.create(self.archive, self.manifest, self.files)

    def install(self):
        h.install(self.archive, self.target, self.manifest, self.files)

    def test_private_slot_and_rejection_of_overwrite(self):
        self.install()
        self.assertEqual(self.target.stat().st_mode & 0o7777, 0o700)
        self.assertEqual({p.name for p in self.target.iterdir()}, {*self.files, "headless.json"})
        for name in self.files:
            self.assertEqual(h.sha(self.target / name), h.sha(self.files[name]))
        with self.assertRaisesRegex(ValueError, "already exists"):
            self.install()
        (self.target / "triai").chmod(0o4755)
        with self.assertRaises(ValueError):
            h.installed(self.target, self.manifest, self.files)
        (self.target / "triai").unlink()
        (self.target / "triai").symlink_to(self.files["triai"])
        with self.assertRaises(ValueError):
            h.installed(self.target, self.manifest, self.files)

    def test_different_trusted_run_rejected(self):
        with self.assertRaisesRegex(ValueError, "headless.json"):
            h.install(self.archive, self.target, dict(self.manifest, attempt=2), self.files)
        self.assertFalse(self.target.exists())

    def test_repacked_archive_never_installs_bad_members(self):
        with tarfile.open(self.archive) as original:
            entries = [(member.name, member.mode, original.extractfile(member).read())
                       for member in original]
        for fault in ("../escape", "/absolute", "symlink", "hardlink", "setuid", "missing",
                      "duplicate", "triai-desktop", *self.files, "headless.json"):
            with self.subTest(fault=fault):
                rows = list(entries)
                if fault == "duplicate":
                    rows.append(rows[0])
                if fault == "triai-desktop":
                    rows.append((fault, 0o755, b"extra"))
                if fault == "missing":
                    rows.pop()
                with tarfile.open(self.archive, "w:gz") as archive:
                    for name, mode, body in rows:
                        info = tarfile.TarInfo(name)
                        info.mode = mode
                        if name == "triai":
                            if fault in ("../escape", "/absolute"):
                                info.name = fault
                            if fault in ("symlink", "hardlink"):
                                info.type = tarfile.SYMTYPE if fault == "symlink" else tarfile.LNKTYPE
                                info.linkname, body = "../escape", b""
                            if fault == "setuid":
                                info.mode |= 0o4000
                        if name == fault:
                            body = bytes([body[0] ^ 1]) + body[1:]
                        info.size = len(body)
                        archive.addfile(info, io.BytesIO(body))
                with self.assertRaises(ValueError):
                    self.install()
                self.assertFalse(self.target.exists())
                self.assertFalse((self.root / "escape").exists())

    def test_reject_modified_redirected_or_extra_downloads(self):
        directory = self.root / "headless-readback"
        directory.mkdir()
        download = directory / h.ARCHIVE
        download.write_bytes(self.archive.read_bytes())
        self.assertEqual(h.readback(self.root), download)
        download.write_bytes(b"changed")
        with self.assertRaises(ValueError):
            h.readback(self.root)
        download.unlink()
        download.symlink_to(self.archive)
        with self.assertRaises(ValueError):
            h.readback(self.root)
        download.unlink()
        download.write_bytes(self.archive.read_bytes())
        (directory / "extra").touch()
        with self.assertRaises(ValueError):
            h.readback(self.root)

    def test_transitive_graphics_and_unknown_libraries_rejected(self):
        pair = dict(reader_build="matched", errors=[], programs={
            "triai-reader": {"closure": ["libc.so.6"]},
            "triai-daemon": {"closure": ["libc.so.6", h.elf.CPP]},
        })
        cli = h.elf.Elf(("libc.so.6",), set(), {})
        provider = h.elf.Elf((), set(), {})
        with patch.object(h.elf, "system", side_effect=lambda name: Path(name)), \
             patch.object(h.elf, "inspect", side_effect=lambda _, program: cli if program else provider):
            self.assertEqual(h.dependencies(self.files["triai"], pair)["triai"], ["libc.so.6"])
            for name in h.service.PROGRAMS:
                libs = pair["programs"][name]["closure"]
                libs.append("libwayland-client.so.0")
                with self.assertRaisesRegex(ValueError, "non-headless"):
                    h.dependencies(self.files["triai"], pair)
                libs.pop()
            for lib in ("libgtk-3.so.0", "libX11.so.6", "libunknown.so.1"):
                provider.dependencies = (lib,)
                with self.assertRaisesRegex(ValueError, "outside pure runtime"):
                    h.dependencies(self.files["triai"], pair)


if __name__ == "__main__":
    unittest.main()
