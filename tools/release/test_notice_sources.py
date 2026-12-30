"""Locked npm archive paths and supplemental desktop license integrity."""
from io import BytesIO
from pathlib import Path
import sys
import tarfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent / "resources"))
from distribution import EXTRA, EXTRA_PINS, ROOT, read
from npm_archives import members


class NoticeSources(unittest.TestCase):
    @staticmethod
    def archive(root):
        data = BytesIO()
        with tarfile.open(fileobj=data, mode="w:gz") as archive:
            for name in ("package.json", "LICENSE"):
                entry = tarfile.TarInfo(root + "/" + name)
                entry.size = 2
                archive.addfile(entry, BytesIO(b"{}"))
        return data.getvalue()

    def test_typed_version_directory(self):
        blob = self.archive("node v24.19")
        self.assertEqual(members(blob, "@types/node", {}, "24.19.5")["LICENSE"], b"{}")
        for name, version in (("node", "24.19.5"), ("@types/node", "24.18.5"),
                              ("@types/node", None), ("@types/other", "24.19.5")):
            with self.subTest(name=name, version=version), self.assertRaises(ValueError):
                members(blob, name, {}, version)

    def test_desktop_notices(self):
        for label, name in EXTRA.items():
            with self.subTest(label=label):
                text = read(ROOT, name, EXTRA_PINS.get(name))
                self.assertTrue(b"Apache License" in text or b"Permission is hereby granted" in text)
        with self.assertRaises(ValueError):
            read(ROOT, "LICENSE", "0" * 64)


if __name__ == "__main__":
    unittest.main()
