"""ELF text fixtures and mocked Cargo output; no compilation or executable probes."""
import json
from pathlib import Path
import unittest
from unittest.mock import patch

from pair_preflight import CPP, LOADER, Elf, audit, inspect, parse, receipt

BASE = f"""ELF Header:
  Class: ELF64
  Data: 2's complement, little endian
  Type: DYN (Position-Independent Executable file)
  Machine: Advanced Micro Devices X86-64
      [Requesting program interpreter: {LOADER}]
 0x00000001 (NEEDED) Shared library: [libc.so.6]
"""
C_NEEDS = """Version needs section '.gnu.version_r' contains 1 entry:
  000000: Version: 1 File: libc.so.6 Cnt: 1
  0x0010: Name: GLIBC_2.34 Flags: none Version: 2
"""
CPP_NEEDS = """  0x0020: Version: 1 File: libstdc++.so.6 Cnt: 2
  0x0030: Name: CXXABI_1.3.15 Flags: none Version: 3
  0x0040: Name: GLIBCXX_3.4.31 Flags: none Version: 4
"""
NATIVE = BASE+" 0x1 (NEEDED) Shared library: [libstdc++.so.6]\n"+C_NEEDS+CPP_NEEDS
PURE = BASE+C_NEEDS


class Preflight(unittest.TestCase):
    def setUp(self):
        self.providers = {
            "libc.so.6": Elf((),{"GLIBC_2.34"},{}),
            CPP: Elf(("libc.so.6",),{"CXXABI_1.3.15","GLIBCXX_3.4.31"},{"libc.so.6":{"GLIBC_2.34"}}),
        }

    def audit(self, text, reader):
        return audit(parse(text,True),reader,self.providers.__getitem__)

    def test_native_daemon_and_separate_reader(self):
        self.assertEqual(set(self.audit(NATIVE,False)),set(self.providers))
        self.assertEqual(self.audit(PURE,True),["libc.so.6"])
        with self.assertRaisesRegex(ValueError,"native daemon lacks"):
            self.audit(PURE,False)
        with self.assertRaisesRegex(ValueError,"outside pure"):
            self.audit(NATIVE,True)

    def test_old_system_missing_both_versions(self):
        self.providers[CPP].definitions = {"GLIBCXX_3.4.30","CXXABI_1.3.13"}
        with self.assertRaisesRegex(ValueError,r"CXXABI_1\.3\.15, GLIBCXX_3\.4\.31"):
            self.audit(NATIVE,False)
        self.assertEqual(self.audit(PURE,True),["libc.so.6"])

    def test_indirect_and_wrong_provider(self):
        self.providers["libc.so.6"].dependencies = (CPP,)
        with self.assertRaisesRegex(ValueError,"outside pure"):
            self.audit(PURE,True)
        self.providers[CPP].definitions.add("GLIBC_2.34")
        self.providers["libc.so.6"].definitions.clear()
        with self.assertRaisesRegex(ValueError,"missing GLIBC_2.34"):
            self.audit(NATIVE,False)

    def test_search_paths_and_elf_target(self):
        for text in (PURE.replace("ELF64","ELF32"),PURE.replace(LOADER,"/opt/ld.so"),
                     PURE+" (RPATH) [/opt/gcc]",PURE+" (RUNPATH) [$ORIGIN]",
                     PURE+" (AUDIT) [libaudit.so]",PURE.replace("libc.so.6","/tmp/libc.so.6")):
            with self.assertRaises(ValueError):
                parse(text,True)

    def test_provided_names_are_separate_from_required_names(self):
        names = parse(BASE+"""Version definition section '.gnu.version_d' contains 1 entry:
  0x0000: Rev: 1 Flags: none Name: GLIBCXX_3.4.30
"""+C_NEEDS,False)
        self.assertEqual(names.definitions,{"GLIBCXX_3.4.30"})

    @patch("pair_preflight.subprocess.run")
    def test_readelf_is_the_only_invocation(self, run):
        run.return_value.returncode = 0
        run.return_value.stdout,run.return_value.stderr = PURE,""
        inspect(Path("/tmp/triai-reader"),True)
        run.assert_called_once()
        self.assertEqual(run.call_args.args[0][0],"/usr/bin/readelf")
        self.assertNotIn("LD_LIBRARY_PATH",run.call_args.kwargs["env"])

    def test_cargo_proof(self):
        reader = dict(reason="compiler-artifact",target=dict(name="triai-reader",kind=["bin"]),
                      features=[],executable=str(Path("triai-reader").absolute()))
        good = dict(reason="build-finished",success=True)
        with patch.object(Path,"is_file",return_value=True),patch.object(Path,"is_symlink",return_value=False), \
             patch("pair_preflight.sha",return_value="digest"):
            receipt(map(json.dumps,[reader,good]),"digest")
            with self.assertRaisesRegex(ValueError,"mismatch"):
                receipt(map(json.dumps,[reader,good]),"changed")
            for invalid in [[reader],[reader,reader,good],[dict(reader,features=["native"]),good],
                            [dict(reader,target=dict(name="lbug")),reader,good],
                            [reader,dict(good,success=False)]]:
                with self.assertRaises(ValueError):
                    receipt(map(json.dumps,invalid),"digest")


if __name__=="__main__":
    unittest.main()
