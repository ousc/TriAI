"""Synthetic container headers test identity and isolation, never installation."""
import json
from pathlib import Path
import tempfile
import unittest

from internal_archives import collect, package_event, plan
from verify_artifacts import EXPECTED, digest


def container(suffix):
    if suffix == ".exe":
        return b"MZ"+bytes(58)+(64).to_bytes(4,"little")+b"PE\0\0\x4c\x01"+bytes(18)
    if suffix == ".AppImage":
        return b"\x7fELF\x02\x01\0\0AI\x02"+bytes(5)+b"\x03\0\x3e\0"+bytes(44)
    if suffix == ".deb":
        return b"!<arch>\ndebian-binary"+bytes(64)
    return b"xkoly"+bytes(508)


class PackageEvent(unittest.TestCase):
    def test_requires_protected_creation_or_branch_build(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "event.json"
            env = dict(GITHUB_ACTIONS="true", GITHUB_REF_PROTECTED="true", GITHUB_REF_TYPE="tag",
                       GITHUB_REF="refs/tags/v1.2.3", GITHUB_EVENT_NAME="push", GITHUB_EVENT_PATH=str(path))
            payload = dict(ref=env["GITHUB_REF"], created=True, deleted=False)
            path.write_text(json.dumps(payload))
            self.assertTrue(package_event(env))
            for change in (dict(GITHUB_EVENT_NAME="workflow_dispatch"), dict(GITHUB_REF_PROTECTED="false"),
                           dict(GITHUB_REF_TYPE="branch"), dict(GITHUB_REF="refs/tags/v0.2.4-alpha")):
                self.assertFalse(package_event(env | change))
            for change in (dict(ref="refs/tags/v1.2.4"), dict(created=False), dict(deleted=True)):
                path.write_text(json.dumps(payload | change))
                self.assertFalse(package_event(env))
            for event in ("workflow_dispatch", "schedule"):
                self.assertTrue(package_event(dict(env, GITHUB_REF_TYPE="branch", GITHUB_EVENT_NAME=event)))


class Archives(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.meta = self.root/"internal"
        self.meta.mkdir()
        self.args = (self.root,"b"*64,"0.1.0",4,2)
        self.rows = []
        self.paths = []
        for i,(target,suffix) in enumerate(sorted(EXPECTED),1):
            path = self.root/"by-id"/str(i)/("测试"+str(i)+suffix)
            path.parent.mkdir(parents=True)
            path.write_bytes(container(suffix))
            self.paths.append(path)
            self.rows.append(dict(name=path.name,commit=self.args[1],version=self.args[2],
                                  target=target,size=path.stat().st_size,sha256=digest(path)))
        self.save()

    def save(self):
        records = [dict(row,artifact_id=i,run_id=4,attempt=2,stage="internal")
                   for i,row in enumerate(self.rows,1)]
        (self.meta/"inventory.json").write_text(json.dumps(self.rows))
        (self.meta/"builds.json").write_text(json.dumps(records[::-1]))

    def test_collect_verified_directory(self):
        self.assertEqual([r["artifact_id"] for r in plan(*self.args)],[1,2,3,4,5])
        self.assertEqual(collect(*self.args),5)
        self.assertEqual({p.name for p in (self.meta/"installers").iterdir()},
                         {p.name for p in self.paths})
        with self.assertRaises(ValueError):
            collect(*self.args)

    def test_swapped_ids_with_identical_flat_set(self):
        a,b = self.paths[:2]
        a.rename(b.parent/a.name)
        b.rename(a.parent/b.name)
        with self.assertRaisesRegex(ValueError,"directory"):
            collect(*self.args)
        self.assertFalse((self.meta/"installers").exists())

    def test_missing_extra_and_mutated(self):
        path = self.paths[0]
        extra = path.parent/"other"
        extra.touch()
        with self.assertRaisesRegex(ValueError,"directory"):
            collect(*self.args)
        extra.unlink()
        path.write_bytes(bytes(path.stat().st_size))
        with self.assertRaisesRegex(ValueError,"content"):
            collect(*self.args)
        path.unlink()
        with self.assertRaisesRegex(ValueError,"directory"):
            collect(*self.args)

    def test_mislabeled_containers_even_with_matching_digest(self):
        for row,path in zip(self.rows,self.paths):
            with self.subTest(suffix=path.suffix):
                original = path.read_bytes()
                path.write_bytes(bytes(len(original)))
                row["sha256"] = digest(path)
                self.save()
                with self.assertRaises(ValueError):
                    collect(*self.args)
                path.write_bytes(original)
                row["sha256"] = digest(path)

    def test_invalid_plan(self):
        for name in ("triai-host-internal-0.1.0.dmg","../bad.dmg","bad\\path.dmg","other.exe"):
            self.rows[0]["name"] = name
            self.save()
            with self.assertRaises(ValueError):
                plan(*self.args)

    def test_no_other_attempt_or_side_files(self):
        with self.assertRaisesRegex(ValueError,"identity"):
            plan(*self.args[:-1],3)
        (self.meta/"unsigned-copy").touch()
        with self.assertRaisesRegex(ValueError,"directory"):
            plan(*self.args)

    def test_artifact_ids_must_survive_action_input_conversion(self):
        path = self.meta/"builds.json"
        rows = json.loads(path.read_bytes())
        rows[0]["artifact_id"] = 2**53+1
        path.write_text(json.dumps(rows))
        with self.assertRaisesRegex(ValueError,"unsafe artifact ID"):
            plan(*self.args)


if __name__ == "__main__":
    unittest.main()
