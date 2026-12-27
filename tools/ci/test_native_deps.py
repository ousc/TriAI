from pathlib import Path
import tempfile
import unittest

from native_deps import CONFIG, ROOT, check_external, check_source


class Native(unittest.TestCase):
    def test_locked_tree(self):
        lock = (ROOT/"Cargo.lock").read_text(encoding="utf-8")
        tree = "lbug v0.24.1"
        env = dict(LBUG_BUILD_FROM_SOURCE="1")
        for target in CONFIG["targets"]:
            check_source(target,lock,tree,env)
            for bad, graph, config in [
                (lock.replace(CONFIG["lbug"]["checksum"], "other"),tree,env),
                (lock,tree+'\nlbug feature "arrow"',env),
                (lock,tree,dict(env,LBUG_SHARED="0")),
                (lock,tree,dict(env,DYLD_LIBRARY_PATH="/opt/developer/lib"))]:
                with self.assertRaises(ValueError):
                    check_source(target,bad,graph,config)

    def test_reject_external(self):
        with tempfile.TemporaryDirectory() as d:
            file = Path(d)/"liblbug-osx-x86_64.tar.gz"
            file.write_bytes(b"tamper")
            with self.assertRaisesRegex(ValueError,"digest mismatch"):
                check_external("x86_64-apple-darwin",file)
            with self.assertRaisesRegex(ValueError,"unapproved"):
                check_external("aarch64-apple-darwin",file)


if __name__=="__main__":
    unittest.main()
