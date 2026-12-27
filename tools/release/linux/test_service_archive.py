"""Synthetic package tests. Do not execute the fixture bytes."""
import json
from pathlib import Path
import tempfile
import unittest

from service_archive import ARCHIVE, CPP, PROGRAMS, SCOPE, create, evidence, sha, verify


class ServiceArchive(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.stage = self.root/"pair"
        self.stage.mkdir()
        hashes,programs = {},{}
        for name in PROGRAMS:
            path = self.stage/name
            path.write_bytes(("fixture "+name).encode())
            path.chmod(0o755)
            hashes[name] = sha(path)
            closure = ["libc.so.6"] + ([CPP] if name=="triai-daemon" else [])
            programs[name] = dict(compatible=True,sha256=hashes[name],closure=closure)
        runtime = dict(path="/usr/lib/x86_64-linux-gnu/libstdc++.so.6.0.33",sha256="c"*64)
        programs["triai-daemon"]["needed"] = {CPP:["GLIBCXX_3.4.31"]}
        self.static = dict(static_only=True,errors=[],reader_build="matched",programs=programs,
                           libraries={CPP:runtime})
        self.dynamic = dict(binary="triai-daemon",sha256=hashes["triai-daemon"],
                            required=["GLIBCXX_3.4.31"],loaded=[CPP+" => "+runtime["path"]],
                            runtime=runtime["path"],runtime_sha256=runtime["sha256"])
        self.ipc = dict(pair_sha256=hashes,pages=2,missing_reader="INTERNAL",reuse="BAD_CURSOR")
        self.manifest = dict(scope=SCOPE,programs=hashes,evidence={})
        for name,value in [("pair-static",self.static),("pair-dynamic",self.dynamic),("pair-ipc",self.ipc)]:
            report = self.root/(name+".json")
            report.write_text(json.dumps(value))
            self.manifest["evidence"][report.name] = sha(report)

    def test_exact_pair_and_archive(self):
        self.assertEqual(evidence(self.stage,self.static,self.dynamic,self.ipc),self.manifest["programs"])
        create(self.root,self.manifest)
        verify(self.root/ARCHIVE,self.manifest)
        with self.assertRaisesRegex(ValueError,"content mismatch"):
            verify(self.root/ARCHIVE,dict(self.manifest,scope="unsigned-host-cli-only"))

    def test_refuse_incomplete_or_crossed_reports(self):
        for field in [dict(reader_build="not_supplied"),dict(errors=["missing ABI"])]:
            with self.assertRaises(ValueError):
                evidence(self.stage,dict(self.static,**field),self.dynamic,self.ipc)
        for field in [dict(sha256="d"*64),dict(runtime="/opt/gcc/libstdc++.so.6"),
                      dict(runtime_sha256="f"*64),dict(required=[]),dict(loaded=[])]:
            with self.assertRaises(ValueError):
                evidence(self.stage,self.static,dict(self.dynamic,**field),self.ipc)
        for field in [dict(pages=1),dict(missing_reader="OK"),dict(pair_sha256={})]:
            with self.assertRaises(ValueError):
                evidence(self.stage,self.static,self.dynamic,dict(self.ipc,**field))

    def test_staged_overwrite_and_host_injection(self):
        host = self.stage/"triai-desktop"
        host.touch()
        with self.assertRaisesRegex(ValueError,"unexpected service"):
            evidence(self.stage,self.static,self.dynamic,self.ipc)
        host.unlink()
        (self.stage/"triai-reader").write_bytes(b"other")
        with self.assertRaisesRegex(ValueError,"changed staged"):
            evidence(self.stage,self.static,self.dynamic,self.ipc)

    def test_archive_must_preserve_mode(self):
        (self.stage/"triai-reader").chmod(0o644)
        create(self.root,self.manifest)
        with self.assertRaisesRegex(ValueError,"executable mode"):
            verify(self.root/ARCHIVE,self.manifest)


if __name__=="__main__":
    unittest.main()
