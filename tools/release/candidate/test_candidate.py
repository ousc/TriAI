import subprocess
import tempfile
import unittest
from pathlib import Path

from check import inspect


class Candidate(unittest.TestCase):
    object_format = "sha1"

    def git(self, *args):
        return subprocess.check_output(["git","-C",str(self.repo),*args], text=True).strip()

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo = Path(temp.name)
        self.git("init","-q","-b","main","--object-format="+self.object_format)
        for key, value in (("user.name","triAI fixture"),("user.email","fixture@example.invalid"),
                           ("commit.gpgsign","false"), ("tag.gpgsign","false"),
                           ("core.hooksPath",str(self.repo / "no-hooks"))):
            self.git("config",key,value)
        for path, content in (("Cargo.toml",'[workspace.package]\nversion="1.2.3"'),
                              ("crates/core/Cargo.toml","[package]\nversion.workspace=true"),
                              ("crates/cli/Cargo.toml","[package]\nversion.workspace=true"),
                              ("apps/desktop/package.json",'{"version":"1.2.3"}')):
            target = self.repo / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(content)
        self.git("add",".")
        self.git("commit","-qm","base")
        self.git("tag","-a","v1.2.3","-m","initial")
        self.git("update-ref","refs/remotes/origin/main","HEAD")

    def meta(self):
        return dict(ref="refs/tags/v1.2.3", protected=True, published=[],
                    oid=self.git("rev-parse","refs/tags/v1.2.3"),
                    main=self.git("rev-parse","refs/remotes/origin/main"))

    def test_recheck(self):
        frozen = inspect(self.repo,"v1.2.3",self.meta())
        self.assertEqual(len(frozen["commit"]), {"sha1":40, "sha256":64}[self.object_format])
        self.assertEqual(frozen["commit"], self.git("rev-parse","HEAD"))
        self.git("commit","--allow-empty","-qm","later")
        self.git("update-ref","refs/remotes/origin/main","HEAD")
        self.assertEqual(inspect(self.repo,"v1.2.3",self.meta(),frozen), frozen)
        for update in (dict(published=["1.2.3"]), dict(published=["v1.2.3"]),
                       dict(protected=False), dict(main="0"*40)):
            with self.assertRaises(ValueError):
                inspect(self.repo,"v1.2.3",dict(self.meta(),**update),frozen)
        self.git("tag","-f","v1.2.3")
        with self.assertRaisesRegex(ValueError,"candidate moved"):
            inspect(self.repo,"v1.2.3",self.meta(),frozen)

    def test_unmerged_and_version_mismatch(self):
        (self.repo / "apps/desktop/package.json").write_text('{"version":"2.0.0"}')
        self.git("commit","-qam","mismatch")
        self.git("tag","-f","v1.2.3")
        with self.assertRaisesRegex(ValueError,"outside main"):
            inspect(self.repo,"v1.2.3",self.meta())
        self.git("update-ref","refs/remotes/origin/main","HEAD")
        with self.assertRaisesRegex(ValueError,"version mismatch"):
            inspect(self.repo,"v1.2.3",self.meta())


class CandidateSha256(Candidate):
    object_format = "sha256"

    def test_truncated_tag_is_not_a_sha1_tag(self):
        metadata = self.meta()
        metadata["oid"] = metadata["oid"][:40]
        with self.assertRaisesRegex(ValueError, "unverified tag"):
            inspect(self.repo, "v1.2.3", metadata)


if __name__ == "__main__":
    unittest.main()
