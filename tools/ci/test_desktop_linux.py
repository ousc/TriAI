from pathlib import Path
import hashlib
import re
import tempfile
import unittest

from desktop_linux import PACKAGES, installed, locked


class DesktopLinux(unittest.TestCase):
    def test_missing_probe_requires_source_mode_before_startup(self):
        import io
        import runpy
        import sys
        from unittest.mock import patch
        import linux_search

        script = Path(__file__).with_name("linux_repositories.py")
        base = [str(script), "--host", "/fixture/host", "--reader", "/fixture/reader",
                "--desktop", "/fixture/desktop", "--probe", "/fixture/probe"]

        class ReadyToStart(Exception):
            pass

        def parse(*flags):
            # Stop before resolving any executable, creating a fixture or starting the UI.
            with patch.object(sys, "argv", [*base, *flags]), patch.object(sys, "path", sys.path.copy()), \
                 patch.object(sys, "stderr", io.StringIO()), \
                 patch.object(linux_search, "isolation"), \
                 patch.object(linux_search, "trusted", side_effect=ReadyToStart):
                runpy.run_path(str(script), run_name="__main__")

        for flags in (("--source",), ("--source", "--missing")):
            with self.subTest(flags=flags), self.assertRaises(ReadyToStart):
                parse(*flags)
        for flags in (("--missing",), ("--branches", "--missing"), ("--branches", "--source", "--missing")):
            with self.subTest(flags=flags), self.assertRaises((ValueError, SystemExit)) as failure:
                parse(*flags)
            if isinstance(failure.exception, SystemExit):
                self.assertEqual(failure.exception.code, 2)

    def test_source_missing_requires_distinct_successful_recovery(self):
        from linux_repositories import verify_source

        handle = hashlib.sha256(b'["w","a","R18",[257,258,259]]').hexdigest()
        original = b"f"
        source = dict(repository="r", offset=0, length=1,
                      sha256=hashlib.sha256(original).hexdigest(), closed=True)
        receipt = dict(observer="at-spi", pid=222, workspace="w", release="a", query='["a"]',
                       caller="256", callee="259", site="258", returned=["calls","search","overview"],
                       summary=dict(honey_id=handle, relation="R18", args=["257","258","259"], member=True),
                       source=source)
        recovered = dict(source, recovered=True)
        verify_source(receipt, 222, handle, original)
        verify_source(dict(receipt, source=recovered), 222, handle, original, missing=True)
        with self.assertRaises(ValueError):
            verify_source(dict(receipt, source=recovered), 222, handle, original)
        for change in ({}, {"recovered": False}, {"recovered": 1}, {"recovered": "true"},
                       {"recovered": None}, {"recovered": True, "closed": False},
                       {"recovered": True, "sha256": hashlib.sha256(b"g").hexdigest()},
                       {"recovered": True, "offset": 1}, {"recovered": True, "repository": "other"}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                verify_source(dict(receipt, source={**source, **change}), 222, handle, original, missing=True)

    def test_offline_host_precedes_and_is_independent_of_packaging(self):
        workflow = Path(__file__).resolve().parents[2]/".github/workflows/desktop-linux.yml"
        source = workflow.read_text(encoding="utf-8")
        self.assertEqual(re.findall(r"^ *permissions:.*(?:\n +[^\n]+)*", source, re.M),
                         ["permissions:\n  contents: read"])
        self.assertNotRegex(source, r"(?m)^ *(?:secrets|continue-on-error|environment):")
        self.assertNotIn("secrets.", source)
        self.assertIn("  workflow_dispatch:\n\npermissions:", source)
        self.assertEqual(source.count("persist-credentials: false"), 2)
        self.assertEqual(source.count("default: false"), 2)
        host, service = source.split("\n  service-pair:\n")
        self.assertIn("\n    if: inputs.package\n", service.split("    steps:")[0])
        steps = host.split("\n      - ")[1:]
        first = next(i for i, step in enumerate(steps) if "host_package.py deb " in step)
        offline = "\n".join(steps[:first])
        self.assertNotRegex(offline, r"(?m)^ *if:|actions/.*-artifact@|host_package\.py |inputs\.")
        lines = [line.strip() for line in offline.splitlines()]
        cursor = -1
        for command in (
            "python3 -B tools/release/linux/test_host_package.py",
            "pnpm run test", "node integrations/check.cjs", "pnpm run build",
            'python3 -B "$HOST_DIR/checks/test_offline.py"',
            "cargo test --frozen --features custom-protocol",
            "cargo build --frozen --release --features offline-smoke",
            "cargo build --frozen --release --features custom-protocol",
            'mv apps/desktop/dist "$home/assets"',
            '--dist "$home/assets" --binary "$RUNNER_TEMP/smoke-host" | tee "$RUNNER_TEMP/offline.json"',
            "cargo build --locked --release -p triai-cli --bin triai",
            'cmp "$RUNNER_TEMP/production-host" "$HOST_DIR/target/release/triai-desktop"',
            "programs, hashes, assets = host.inputs(version, commit, receipt)",
            "host.contents(tree, programs, manifest)",
            "host.dependencies(tree)",
            "host.accept(tree, manifest, image=False)",
        ):
            cursor = lines.index(command, cursor+1)
        self.assertIn('test "$GITHUB_REF_PROTECTED" = true', steps[first])
        for step in steps[first:]:
            self.assertRegex(step, r"(?m)^        if: inputs\.package(?: && inputs\.appimage)?$")

    def test_absent_or_incomplete_package(self):
        lines = [f"{name}\tinstall ok installed\t1.0" for name in PACKAGES]
        self.assertEqual(len(installed("\n".join(lines))),len(lines))
        for broken in [lines[:-1],lines+lines, [s.replace("installed","unpacked") for s in lines]]:
            with self.assertRaises(ValueError):
                installed("\n".join(broken))

    def test_host_lock(self):
        with tempfile.TemporaryDirectory() as tmp:
            host = Path(tmp)
            (host/"Cargo.toml").write_text('[workspace]\nmembers=["."]\n[package]\nversion="1.0.0"\n')
            with self.assertRaisesRegex(ValueError,"independent"):
                locked(host)
            data = '[[package]]\nname="triai-desktop"\nversion="1.0.0"\ndependencies=["tauri","tauri-build"]\n'
            for dep in ("tauri","tauri-build"):
                data += (f'[[package]]\nname="{dep}"\nversion="2.0.0"\n'
                         'source="registry+https://github.com/rust-lang/crates.io-index"\n'
                         'checksum="'+"a"*64+'"\n')
            lock = host/"Cargo.lock"
            lock.write_text(data)
            self.assertEqual(len(locked(host)),64)
            for bad in [data.replace("triai-desktop","triai-store"),data.replace("2.0.0","1.0.0"),
                        data.replace("a"*64,"b"*63),data.replace("registry+","git+")]:
                lock.write_text(bad)
                with self.assertRaises(ValueError):
                    locked(host)


if __name__ == "__main__":
    # Also exercise the Linux drivers' constraints in the existing desktop gate.
    # Keep imports local so unittest discovery doesn't collect either case twice.
    from test_linux_repositories import RepositoryProbe
    from test_linux_search import DesktopSearch
    unittest.main()
