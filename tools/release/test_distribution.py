"""Regression checks for desktop distribution and verification-mode separation."""
from pathlib import Path
import re
import unittest

from windows.installer import public_setup
from windows.verify_package import INSTALLER, INSTALL_SECTION, SCRIPT


class Distribution(unittest.TestCase):
    def test_installer_scope(self):
        entries = ["triai.exe", "staged/assets/grammar/triai-syntax.exe"]
        script = public_setup(INSTALLER, INSTALL_SECTION, entries, "0.1.0")
        self.assertIn("个人验证版", SCRIPT)
        self.assertNotIn("个人验证版", script)
        for common in (INSTALLER, INSTALL_SECTION):
            self.assertIn(common, SCRIPT)
            self.assertIn(common, script)
        self.assertIn('WriteUninstaller "$INSTDIR\\Uninstall.exe"', script)
        self.assertNotIn("RMDir /r", script)
        self.assertIn(r'Delete "$INSTDIR\staged\assets\grammar\triai-syntax.exe"', script)
        self.assertNotIn("WriteUninstaller", SCRIPT)

    def test_no_arbitrary_paths_in_uninstaller(self):
        for name in ("../workspace", "/tmp", "C:/bin", "$PROFILE", "x/../../y", "*"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                public_setup(INSTALLER, INSTALL_SECTION, [name], "0.1.0")

    def test_manual_tag_only_avoids_duplicate_release(self):
        path = Path(__file__).resolve().parents[2] / ".github/workflows/release.yml"
        jobs = {}
        for name, body in re.findall(r"^  (\w+):\n((?:    .*\n)+)", path.read_text(), re.M):
            jobs[name] = body
        self.assertIn("candidate/check.py", jobs["candidate"])
        self.assertIn("checks.yml", jobs["checks"])
        for key in ("desktop", "web", "sign", "publish"):
            self.assertIn("github.ref_name != vars.TRIAI_MANUAL_RELEASE_TAG", jobs[key])
        for key in ("sign", "publish"):
            self.assertIn("github.ref_protected && github.event.created", jobs[key])

    def test_desktop_release_trigger(self):
        workflow = (Path(__file__).resolve().parents[2] /
                    ".github/workflows/desktop-distribution.yml").read_text()
        self.assertIn("workflow_dispatch:", workflow)
        build, publish = workflow.split("\n  publish:\n")
        self.assertIn("tags: ['v0.1.0']", build)
        self.assertEqual(build.count("github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main'"), 3)
        self.assertNotIn("contents: write", build)
        self.assertNotIn('sha256sum "$RUNNER_TEMP/', build)
        self.assertIn("needs: [macos, windows, linux]", publish)
        self.assertIn("uses: ./.github/workflows/release-desktop.yml", publish)
        self.assertIn("if: github.event_name == 'push' && github.event.created", publish)
        self.assertIn("github.ref == 'refs/tags/v0.1.0' && github.ref_name == vars.TRIAI_MANUAL_RELEASE_TAG", publish)
        self.assertNotIn("resources/validation.py", workflow)
        self.assertEqual(workflow.count("resources/distribution.py"), 3)
        self.assertEqual(workflow.count("tools/release/distribute.py"), 3)


if __name__ == "__main__":
    unittest.main()
