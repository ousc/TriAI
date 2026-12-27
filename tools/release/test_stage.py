"""Synthetic headers exercise staging invariants only. No installer runs here."""
import json
from pathlib import Path
import tempfile
import unittest

from resources import verify_resources
from stage_bundle import PLATFORMS, PROGRAMS, prepare
from verify_artifacts import digest


def image(target):
    if "windows" in target:
        return b"MZ" + bytes(58) + (64).to_bytes(4,"little") + b"PE\0\0\x64\x86" + bytes(32)
    if "linux" in target:
        return b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\0" + bytes(44)
    cpu = 0x0100000C if "aarch64" in target else 0x01000007
    return b"\xcf\xfa\xed\xfe" + cpu.to_bytes(4,"little") + bytes(56)


class Staging(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        (self.root/"bin").mkdir()
        self.assets = self.root/"assets"
        self.assets.mkdir()
        (self.assets/"license").write_text("Synthetic bytes, test only")
        (self.assets/"grammar").write_bytes(b"fixture")
        self.entry = dict(path="grammar",kind="grammar",source="fixture",version="1",
                          sha256=digest(self.assets/"grammar"),license="license",
                          license_sha256=digest(self.assets/"license"),redistribute=True)
        (self.root/"resources.json").write_text(json.dumps([self.entry]))

    def programs(self,target):
        programs = {}
        for name in PROGRAMS:
            path = self.root/"bin"/(name+(".exe" if "windows" in target else ""))
            path.write_bytes(image(target))
            path.chmod(0o755)
            programs[name] = dict(target=target,commit="a"*40,version="0.1.0",sha256=digest(path))
        (self.root/"programs.json").write_text(json.dumps(programs))

    def test_platforms(self):
        for target in PLATFORMS:
            self.programs(target)
            destination = self.root/target/"staged"
            destination.parent.mkdir()
            self.assertEqual(prepare(self.root,destination,target,"a"*40,"0.1.0"),"INDEX_NOT_READY")
            cfg = json.loads((destination/"bundle.json").read_bytes())["bundle"]
            self.assertEqual(len(cfg["externalBin"]),3)
            for binary in cfg["externalBin"]:
                prefix = binary+"-"+target
                self.assertTrue((destination.parent/(prefix+(".exe" if "windows" in target else ""))).is_file())
            if "windows" in target:
                self.assertEqual(cfg["windows"]["webviewInstallMode"]["type"],"offlineInstaller")
            elif "linux" in target:
                self.assertEqual(cfg["targets"],["deb","appimage"])
            else:
                self.assertEqual(cfg["targets"],["dmg"])
            with self.assertRaisesRegex(ValueError,"exists"):
                prepare(self.root,destination,target,"a"*40,"0.1.0")

    def test_architecture_or_version_mismatch_leaves_no_stage(self):
        mac = "aarch64-apple-darwin"
        self.programs(mac)
        destination = self.root/"staged"
        with self.assertRaisesRegex(ValueError,"wrong build"):
            prepare(self.root,destination,mac,"a"*40,"1.0.0")
        (self.root/"bin/triai").write_bytes(image("x86_64-apple-darwin"))
        with self.assertRaisesRegex(ValueError,"Mach-O"):
            prepare(self.root,destination,mac,"a"*40,"0.1.0")
        self.assertFalse(destination.exists())

    def test_model_and_license(self):
        model = dict(self.entry,kind="model")
        self.assertEqual(verify_resources(self.assets,[model]),"model_included")
        for mutation in [dict(redistribute=False),dict(sha256="b"*64),dict(license_sha256="d"*64),
                         dict(path="../bin/triai"),dict(license="missing")]:
            with self.assertRaises(ValueError):
                verify_resources(self.assets,[dict(model,**mutation)])
        (self.assets/"unapproved").touch()
        with self.assertRaisesRegex(ValueError,"unlisted"):
            verify_resources(self.assets,[model])


if __name__ == "__main__":
    unittest.main()
