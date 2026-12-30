"""Cross-platform resource contracts with inert executables. No installer is run."""
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from resources import static_ssl, verify_distribution_resources
from resources.inventory import PINS, ROOT, TARGETS, inventory
from verify_artifacts import digest


class DistributionResources(unittest.TestCase):
    def check_target(self, root, target):
        assets = root / "assets"
        (assets / "grammar").mkdir(parents=True)
        ssl = None
        if target in static_ssl.TARGETS:
            names = static_ssl._names(target)
            ssl = dict(target=target, version="3.1.2", source=static_ssl.SOURCE + "3.1.2",
                       libraries={names[0]: "a"*64, names[1]: "b"*64}, license_sha256="c"*64)
        index = inventory(target, ssl)
        version = index["version"]
        dependencies = dict(index["parser_runtime"], lbug=index["native"])
        index.update(runner_lock_sha256=digest(ROOT / "tools/analysis/runner.lock"),
                     grammar_manifest_sha256="d"*64, license_inputs_sha256="e"*64,
                     upstream_sha256="f"*64, archive_notices={
                         key: dict(version=p["version"], archive_sha256=p["archive_sha256"],
                                   notices={"LICENSE": "a"*64})
                         for key, p in dependencies.items()})
        notice = "THIRD-PARTY-NOTICES.txt"
        for path in [notice, "grammar/" + notice]:
            (assets / path).write_text("Fixture notice", encoding="utf-8")
        rows = []

        def add(path, data, kind="runtime", source="test", label=version, license_file=notice):
            file = assets / path
            file.parent.mkdir(exist_ok=True, parents=True)
            file.write_bytes(data)
            rows.append(dict(path=path, kind=kind, source=source, version=label, sha256=digest(file),
                             license=license_file, license_sha256=digest(assets / license_file),
                             redistribute=True))

        add("grammar/triai-syntax" + (".exe" if target.endswith("msvc") else ""),
            b"inert", "grammar", " ".join(f"{p[0]}#{p[1]}" for p in PINS.values()),
            " + ".join(f"{key}@{p[2]}" for key, p in PINS.items()), "grammar/" + notice)
        add("components.json", json.dumps(index).encode())
        if target in static_ssl.TARGETS:
            for name in index["integrations"]:
                add("integrations/" + name, (ROOT / "integrations" / name).read_bytes())
        manifest = root / "resources.json"

        def check():
            manifest.write_bytes(json.dumps(rows, sort_keys=True).encode())
            return verify_distribution_resources(assets, rows, digest(manifest), target, version)

        self.assertEqual(check(), index)
        rows[1]["redistribute"] = False
        with self.assertRaises(ValueError):
            check()
        rows[1]["redistribute"] = True
        index["validation_only"] = True
        (assets / "components.json").write_bytes(json.dumps(index).encode())
        rows[1]["sha256"] = digest(assets / "components.json")
        with self.assertRaisesRegex(ValueError, "wrong component inventory"):
            check()
        (assets / notice).write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError, "license text or digest"):
            check()

    def test_full_kit_and_malformed_records(self):
        for target in TARGETS:
            with self.subTest(target=target), TemporaryDirectory() as folder:
                self.check_target(Path(folder), target)
