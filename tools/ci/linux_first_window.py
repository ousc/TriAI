"""Run the detached ArkTS export in a private Xvfb + D-Bus session.

Supply the manifest SHA256 emitted by first_run, independently of the export.
Only the disposable host receives the native library path. No checkout is used.
Use --coverage-log NEW_FILE with --grants directory or source for an
independent Registry export from the live management connection.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from linux_repositories import desktop_pid, supervised, target
from linux_search import isolation, trusted, daemon_env
from service_pair import require
import merge_coverage


def run(args):
    isolation()
    require(os.environ.get("DISPLAY") and os.environ.get("DBUS_SESSION_BUS_ADDRESS"),
            "missing isolated display or session")
    host, reader, desktop = map(trusted, (args.host, args.reader, args.desktop))
    probe = trusted(args.probe, False)
    export = args.export
    require(export.is_absolute() and export.resolve(strict=True) == export, "invalid export path")
    manifest = trusted(export / "manifest.json", False)
    def snapshot():
        return tuple(sha256(trusted(export / name, False).read_bytes()).hexdigest()
                     for name in ("manifest.json", "initial.json", "policy.json"))
    before = snapshot()
    require(before[0] == args.sha256, "unexpected export")
    meta = json.loads(manifest.read_bytes())
    require(before[1:] == (meta["package_sha256"], meta["policy_sha256"]), "export mismatch")
    env = {k: os.environ[k] for k in ("DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "HOME",
                                     "XAUTHORITY", "LANG", "XDG_RUNTIME_DIR") if k in os.environ}
    env["PATH"] = "/usr/bin:/bin"
    digest = sha256(desktop.read_bytes()).hexdigest()
    with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
        root = Path(tmp)
        for name, expected in zip(("manifest.json", "initial.json", "policy.json"), before):
            data = trusted(export / name, False).read_bytes()
            require(sha256(data).hexdigest() == expected, "export changed")
            (root/name).write_bytes(data)
            (root/name).chmod(0o600)
        marker = root/".installed-window-test"
        marker.write_bytes(b"triAI-test\n")
        marker.chmod(0o600)
        service = env.copy()
        if args.daemon_libs:
            service["LD_LIBRARY_PATH"] = daemon_env(root, args.daemon_libs)["LD_LIBRARY_PATH"]
        grants = {"directory": ["--directory"], "source": ["--source"],
                  "both": ["--directory", "--source"]}[args.grants]
        coverage = getattr(args, "coverage_log", None)
        if coverage is not None:
            require(args.grants in ("directory", "source"), "probe one management read per coverage log")
            grants.append("--coverage")
        with subprocess.Popen([host, root, reader, desktop, digest, "--first-run", args.sha256, *grants],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
                              env=service, cwd=root, start_new_session=True) as child:
            with supervised(child, snapshot, before):
                pid = desktop_pid(child.stdout)
                target(child, pid, desktop)
                receipt = json.loads(subprocess.check_output(
                    [sys.executable, "-I", "-B", probe, str(pid), manifest],
                    env=env, cwd="/", timeout=95))
                target(child, pid, desktop)
                require(receipt["pid"] == pid and receipt["manifest_sha256"] == before[0]
                        and receipt["package_sha256"] == before[1]
                        and sha256(desktop.read_bytes()).hexdigest() == digest,
                        "unexpected desktop identity")
                if args.grants == "directory":
                    require(receipt["directory"] == dict(repository="app", path="", commit=meta["app_commit"],
                            entries=[dict(name="main.ets", directory=False)], closed=True,
                            dependency_file_visible=False, dependency_repository_visible=False),
                            "unexpected directory")
        if coverage is not None:
            # Only release the host's own, single-window export after the UI
            # assertions, authorization checks and supervised shutdown pass.
            if args.grants == "source":
                require(receipt["source"]["closed"] is True and
                        receipt["summary"] == dict(honey_id=meta["honey_id"], relation="R18", member=True,
                                                   args=[meta["target"], meta["site"], meta["callee"]]),
                        "unexpected call excerpt")
            report = trusted(root / ".managed-coverage", False)
            require(0 < report.stat().st_size <= 1024 * 1024, "invalid coverage size")
            raw = report.read_text(encoding="utf-8")
            rows = merge_coverage.validate(json.loads(raw, object_pairs_hook=merge_coverage.unique))
            observed = [(r["caller"], r["op"], r["variant"]) for r in rows.values() if r["observed"]]
            expected = ("repositories", "list_directory") if args.grants == "directory" else ("honey", "call_source")
            require(observed == [({"Desktop": expected[0]}, expected[1], "management")],
                    "unexpected management coverage")
            with coverage.open("x", encoding="utf-8") as output:
                output.write(raw)
        return dict(binary_sha256=digest, manifest_sha256=before[0], grants=args.grants, observed=receipt)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("host", "reader", "desktop", "probe", "export"):
        parser.add_argument("--"+name, type=Path, required=True)
    parser.add_argument("--daemon-libs", type=Path)
    parser.add_argument("--sha256", required=True)
    parser.add_argument("--grants", choices=("source", "directory", "both"), default="source")
    parser.add_argument("--coverage-log", type=Path)
    print(json.dumps(run(parser.parse_args()), sort_keys=True))
