"""Purely static tests. Synthetic headers are never run."""
from pathlib import Path
import json
import shutil
import tempfile
import unittest
from locks import ROOT, TARGETS, PINS, RUNTIME, describe, digest, static
from matrix import verify
from stage_grammar import stage
from preflight import clean_tree
from resources import verify_resources
from test_stage import image


class Distribution(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.records = []
        for i, target in enumerate(TARGETS, 1):
            folder = self.root / target
            folder.mkdir()
            binary = folder / ("probe.exe" if target.endswith("msvc") else "probe")
            binary.write_bytes(image(target))
            binary.chmod(0o755)
            packages = []
            for lang, pin in PINS.items():
                shutil.copy2(ROOT / "grammars" / lang / "LICENSE.upstream", folder / (lang + ".LICENSE"))
                packages.append(f'[[package]]\nname = "tree-sitter-{lang}"\nversion = "{pin[2]}"\n'
                                'dependencies = ["cc", "tree-sitter-language"]\n')
            for name, (version, checksum) in RUNTIME.items():
                packages.append(f'[[package]]\nname = "{name}"\nversion = "{version}"\n'
                                'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
                                f'checksum = "{checksum}"\n')
            (folder / "Cargo.lock").write_bytes("".join(packages).encode())
            manifest = describe(folder, target)
            (folder / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
            self.records.append(dict(target=target, commit="a"*40, version="0.1.0", stage="internal",
                                     run_id=1, attempt=2, artifact_id=i, sha256=manifest["sha256"],
                                     manifest_sha256=digest(folder / "manifest.json")))

    def check(self):
        return verify(self.root, self.records, "a"*40, "0.1.0", "internal", 1, 2)

    def test_all_targets_and_cross_attempt(self):
        self.assertEqual(self.check(), 4)
        for key, bad in (("attempt", 1), ("run_id", True), ("stage", "final"),
                         ("artifact_id", 2), ("target", self.records[1]["target"]),
                         ("manifest_sha256", "0"*64), ("commit", "b"*40)):
            with self.subTest(key=key):
                old = self.records[0][key]
                self.records[0][key] = bad
                with self.assertRaises(ValueError):
                    self.check()
                self.records[0][key] = old
        shutil.rmtree(self.root / self.records[1]["target"])
        with self.assertRaises(ValueError):
            self.check()

    def test_wrong_architecture_and_extra_file(self):
        target = "aarch64-apple-darwin"
        folder = self.root / target
        (folder / "unexpected").write_bytes(b"extra")
        with self.assertRaises(ValueError):
            static(folder, target)
        (folder / "unexpected").unlink()
        (folder / "probe").write_bytes(image("x86_64-apple-darwin"))
        with self.assertRaises(ValueError):
            describe(folder, target)

    def test_runner_source_tree_must_include_scanner_and_no_extra_scripts(self):
        tree = self.root / "source"
        (tree / "src").mkdir(parents=True)
        scanner = tree / "src/scanner.c"
        scanner.write_bytes(b"verified test bytes")
        lock = {"sha256": {"src/scanner.c": digest(scanner)}}
        clean_tree(tree, lock)
        extra = tree / "build.rs"
        extra.write_bytes(b"unexpected")
        with self.assertRaises(ValueError):
            clean_tree(tree, lock)
        extra.unlink()
        scanner.unlink()
        with self.assertRaises(ValueError):
            clean_tree(tree, lock)

    def test_missing_grammar_license_and_runtime(self):
        target = next(iter(TARGETS))
        folder = self.root / target
        path = folder / "Cargo.lock"
        original = path.read_bytes()
        for token in (b"tree-sitter-arkts", b"tree-sitter-cangjie", b"0.25.10", b"0.1.7"):
            path.write_bytes(original.replace(token, b"bad"))
            with self.assertRaises(ValueError):
                describe(folder, target)
        path.write_bytes(original)
        (folder / "cangjie.LICENSE").write_bytes(b"MIT")
        with self.assertRaises(ValueError):
            describe(folder, target)

    def test_source_and_scanner_metadata(self):
        target = next(iter(TARGETS))
        folder = self.root / target
        path = folder / "manifest.json"
        for case in ("abi", "repository", "src/scanner.c", "common/scanner.h"):
            manifest = describe(folder, target)
            grammar = manifest["grammar"]["arkts"]
            if case in grammar:
                grammar[case] = 15 if case == "abi" else "quarantined"
            else:
                del grammar["sha256"][case]
            path.write_text(json.dumps(manifest), encoding="utf-8")
            with self.assertRaises(ValueError):
                static(folder, target)

    def test_desktop_staging_requires_approved_digest_and_both_notices(self):
        target = next(iter(TARGETS))
        folder = self.root / target
        manifest = static(folder, target)
        notice = self.root / "notice.txt"
        output = self.root / "staged"
        notice.write_bytes((folder / "cangjie.LICENSE").read_bytes())
        record = dict(target=target, manifest_sha256=digest(folder / "manifest.json"),
                      binary_sha256=manifest["sha256"], cargo_lock=manifest["cargo_lock"],
                      notice_sha256=digest(notice), redistribute=True)
        with self.assertRaises(ValueError):
            stage(folder, target, notice, record, output)
        notice.write_bytes(notice.read_bytes() + b"\n" + (folder / "arkts.LICENSE").read_bytes())
        with self.assertRaises(ValueError):
            stage(folder, target, notice, record, output)
        record["notice_sha256"] = digest(notice)
        with self.assertRaises(ValueError):
            stage(folder, target, notice, dict(record, redistribute=False), output)
        stage(folder, target, notice, record, output)
        entries = json.loads((output / "resources.json").read_bytes())
        self.assertEqual(verify_resources(output / "assets", entries), "INDEX_NOT_READY")


if __name__ == "__main__":
    unittest.main()
