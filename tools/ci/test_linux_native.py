"""Portable fixture tests, without compiling or loading executables."""
import io
import json
import unittest

from linux_native import RUNTIME, audit, environment, executables, mapped

DYNAMIC = " 0x0001 (NEEDED) Shared library: [libstdc++.so.6]"
NEEDS = """Version needs section '.gnu.version_r' contains 1 entry:
  0x0010: Name: GLIBCXX_3.4.31  Flags: none
  0x0020: Name: CXXABI_1.3.15  Flags: none
"""
DEFINITIONS = """Version definition section '.gnu.version_d' contains 2 entries:
  0x0100: Rev: 1  Name: GLIBCXX_3.4.31
  0x0200: Rev: 1  Name: CXXABI_1.3.15
"""


class Linux(unittest.TestCase):
    def test_abi(self):
        self.assertEqual(audit(DYNAMIC, NEEDS, DEFINITIONS), ["CXXABI_1.3.15", "GLIBCXX_3.4.31"])
        old = DEFINITIONS.replace("3.4.31","3.4.30").replace("1.3.15","1.3.13")
        with self.assertRaisesRegex(ValueError, r"CXXABI_1\.3\.15, GLIBCXX_3\.4\.31"):
            audit(DYNAMIC, NEEDS, old + NEEDS)
        for dynamic in ("", DYNAMIC+"\n(NEEDED) [liblbug.so]",
                        DYNAMIC+"\n(NEEDED) [libc++.so.1]",
                        DYNAMIC+"\n(RUNPATH) [/opt/gcc]", DYNAMIC+"\n(RPATH) [$ORIGIN]"):
            with self.assertRaises(ValueError):
                audit(dynamic, NEEDS, DEFINITIONS)

    def test_mapping(self):
        line = f"  libstdc++.so.6 => {RUNTIME} (0x1)\n"
        mapped(line)
        for text in ("", line+line, line+"  libssl.so.3 => not found",
                     line+"  libc++.so.1 => /usr/lib/libc++.so.1",
                     "  libstdc++.so.6 => /opt/gcc/lib64/libstdc++.so.6"):
            with self.assertRaises(ValueError):
                mapped(text)

    def test_prefix(self):
        env = {"LBUG_BUILD_FROM_SOURCE": "1"}
        environment(env)
        for key in ("CC", "CXX", "LD_LIBRARY_PATH", "LIBRARY_PATH", "LD_PRELOAD",
                    "CXX_x86_64_unknown_linux_gnu", "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER"):
            with self.assertRaisesRegex(ValueError, "unexpected"):
                environment({**env, key:"/opt/gcc"})

    def test_exact_targets(self):
        lines = [json.dumps(dict(reason="compiler-artifact", executable="/tmp/"+name,
                                 target=dict(name=name,kind=["test"])))+"\n"
                 for name in ("native", "native_cancel", "native_libraries", "commit_crash")]
        self.assertEqual(len(executables(io.StringIO("".join(lines)))),4)
        for invalid in (lines[1:],lines+lines):
            with self.assertRaises(ValueError):
                executables(invalid)


if __name__ == "__main__":
    unittest.main()
