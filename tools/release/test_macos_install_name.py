"""Check Tauri output naming before native signing and installation validation."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from macos.internal_pair import _install_name


class MacInstallName(unittest.TestCase):
    def test_preserve_app_and_nested_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            app = root / "TriAI.app"
            (app / "Contents").mkdir(parents=True)
            (app / "Contents/Info.plist").write_bytes(b"TriAI")
            identity = app.stat().st_ino
            result = _install_name(root)
            self.assertEqual(result.name, "triAI.app")
            self.assertEqual(list(root.iterdir()), [result])
            self.assertEqual(result.stat().st_ino, identity)
            self.assertEqual((result / "Contents/Info.plist").read_bytes(), b"TriAI")

    def test_reject_ambiguous_or_wrong_input_without_changes(self):
        for names in ([], ["triAI.app"], ["Other.app"], ["TriAI.app", "extra"],
                      ["TriAI.app", ".triai-installing"]):
            with self.subTest(names=names), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                for name in names:
                    (root / name).mkdir()
                with self.assertRaises(ValueError):
                    _install_name(root)
                self.assertEqual(sorted(p.name for p in root.iterdir()), sorted(names))

    def test_reject_symlink(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "TriAI.app").symlink_to(root, target_is_directory=True)
            with self.assertRaises(ValueError):
                _install_name(root)
            self.assertTrue((root / "TriAI.app").is_symlink())

    def test_failed_move_restores_input(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            app = root / "TriAI.app"
            app.mkdir()
            original = Path.rename

            def rename(source, destination):
                if destination.name == "triAI.app":
                    raise PermissionError("move denied")
                return original(source, destination)

            with patch.object(Path, "rename", rename), self.assertRaises(PermissionError):
                _install_name(root)
            self.assertEqual(list(root.iterdir()), [app])


if __name__ == "__main__":
    unittest.main()
