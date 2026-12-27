"""Production fixture adapter. Build triai-store --features native --example
oracle_persistent, then pass that executable and an exchange batch on stdin.
Report goes to stdout. Each query's physical route and package digest go to
stderr. Use --prefix for an ordered JSON array of prior production packages.
On Linux, --isolated requires /usr/bin/bwrap. It runs each worker in a new
network namespace with no checkout mount. Supply any non-system shared
libraries individually with --library /absolute/path/libNAME.so[.VERSION].
No reference backend is invoked or certified by this collector.
"""
import argparse
import hashlib
from pathlib import Path
import re
import subprocess
import sys
import tempfile

import exchange as ex


def isolated_command(worker, directory, libraries):
    ex.require(sys.platform == "linux" and Path("/usr/bin/bwrap").is_file(),
               "--isolated requires Linux and /usr/bin/bwrap")
    command = ["/usr/bin/bwrap", "--die-with-parent", "--new-session",
               "--unshare-net", "--unshare-pid", "--unshare-ipc", "--unshare-uts",
               "--cap-drop", "ALL", "--clearenv", "--setenv", "HOME", "/tmp",
               "--tmpfs", "/tmp", "--dev", "/dev", "--proc", "/proc"]
    for path in ("/lib", "/lib64", "/usr/lib", "/usr/lib64", "/etc/ld.so.cache"):
        if Path(path).exists():
            command.extend(["--ro-bind", path, path])
    names = set()
    for library in libraries:
        ex.require(library.is_absolute() and library.is_file() and library.name not in names
                   and re.fullmatch(r"lib[\w.+-]+\.so(?:\.[0-9]+)*", library.name),
                   "expected unique absolute shared library paths")
        names.add(library.name)
        command.extend(["--ro-bind", str(library.resolve(strict=True)), "/runtime/" + library.name])
    if names:
        command.extend(["--setenv", "LD_LIBRARY_PATH", "/runtime"])
    return command + ["--ro-bind", str(worker), "/collector", "--bind", str(directory), "/store",
                      "--chdir", "/store", "--", "/collector"]


def invoke(worker, directory, mode, value, *, isolated=False, libraries=(), runs=None):
    ex.require(isolated or not libraries, "--library requires --isolated")
    command = isolated_command(worker, directory, libraries) if isolated else [str(worker)]
    payload = ex.encode(value)
    child = subprocess.run([*command, mode], input=payload, cwd=directory,
                           env={} if isolated else None, capture_output=True, timeout=180)
    if runs is not None:
        runs.append(dict(mode=mode, exit=child.returncode if child.returncode >= 0 else None,
                         signal=-child.returncode if child.returncode < 0 else None,
                         input_sha256=hashlib.sha256(payload).hexdigest(),
                         output_sha256=hashlib.sha256(child.stdout).hexdigest()))
    child.check_returncode()
    return ex.loads(child.stdout)


def collect(worker, batch, prefix=(), *, isolated=False, libraries=()):
    ex.validate(batch)
    ex.require(batch["scope"] == "production", "requires complete packages")
    worker = Path(worker).resolve(strict=True)
    packages = [*prefix, batch["package"]]
    expected = {p["release"]: ex.digest(p) for p in packages}
    ex.require(len(expected) == len(packages), "repeated release")
    cases = batch["cases"]
    runs = []
    with tempfile.TemporaryDirectory(prefix="triai-oracle-") as tmp:
        imported = invoke(worker, tmp, "import", packages, isolated=isolated,
                          libraries=libraries, runs=runs)
        ex.require(batch["rules"] in ("triai/1", imported["rules_sha256"]),
                   "unexpected embedded rule set")
        if "error" in imported:
            ex.require(imported["error"] in ("BAD_PACKAGE", "BAD_SOURCE", "INVALID_BASE"),
                       "unexpected import failure")
            records = [[c["id"], c["release"], "error", imported["error"], "validation", None]
                       for c in cases]
        else:
            ex.require(imported["head"] == packages[-1]["release"], "wrong imported head")
            # The query process never receives the package or its expected result.
            requests = [[c["id"], c["release"], c["op"], c["input"]] for c in cases]
            database = Path(tmp) / "oracle.lbug"
            ex.require(database.exists() and not database.is_symlink(), "missing persistent database")
            records = invoke(worker, tmp, "query", requests, isolated=isolated,
                             libraries=libraries, runs=runs)
    answers, paths = [], []
    for cid, release, kind, raw, route, checksum in records:
        if "error" not in imported:
            ex.require(route in ("no-release", "Fact+Keyed/BoundQuery", "Fact+Keyed/Interpreter")
                       or re.fullmatch(r"Fact\+Keyed/exact/\w+", route), "unknown scan route")
            ex.require(checksum == expected.get(release), "wrong persisted package")
            ex.require((release in expected) == (route != "no-release"), "unreported release")
            if route == "no-release":
                ex.require((kind, raw) == ("error", "NO_RELEASE"), "unexpected unknown release answer")
        value = raw if kind == "error" else ex.loads(raw)
        answers.append(dict(id=cid, release=release, kind=kind, value=value))
        paths.append(dict(id=cid, release=release, route=route, package_sha256=checksum))
    version = "ladybug-0.24.1/" + hashlib.sha256(worker.read_bytes()).hexdigest()
    report = dict(batch_sha256=ex.digest(batch), backend="triai-store", version=version, answers=answers)
    ex.require(len(ex.index(batch, report)) == len(cases), "incomplete backend report")
    return report, dict(imported=imported, scans=paths, runs=runs,
                        isolation="bwrap-private-net-and-root" if isolated else "cwd-only")


def self_test(worker, *, isolated=False, libraries=()):
    from fixtures.fixed import production_cases
    samples = list(production_cases("0" * 40))
    for b, expected in samples:
        report, _ = collect(worker, b, isolated=isolated, libraries=libraries)
        ex.require(report["answers"][0]["value"] == expected, "production fixture failed")
    first, second = [item[0]["package"] for item in samples[:2]]
    second["parent"] = first["release"]
    # Content IDs cannot be reused for a different report in one history.
    second["objects"][0][0] = "report-2"
    for src in second["sources"]:
        src[1] = "report-2"
    old, new = first["release"], second["release"]
    ask = ["atom", "R01", 260, 257, 258]
    cases = [
        ("old", old, "ask", ask),
        ("new", new, "ask", ask),
        ("lookup", old, "ask", ["atom", "R03", 258, 1, 259]),
        ("all", new, "select", ["R03", [258, 1, None]]),
        ("unknown", "missing", "ask", ["malformed"]),
        ("bad", old, "ask", ["malformed"]),
    ]
    batch = ex.batch("production", second, "triai/1", "0" * 40, 1,
                     [dict(id=i, release=r, op=op, input=v) for i, r, op, v in cases])
    report, audit = collect(worker, batch, [first], isolated=isolated, libraries=libraries)
    ex.require([a["value"] for a in report["answers"]] ==
               [True, False, True, [[258, 1, 259]], "NO_RELEASE", "BAD_QUERY"], "lineage")
    ex.require(audit["scans"][2]["route"] == "Fact+Keyed/exact/treeOf", "missing exact scan")
    with tempfile.TemporaryDirectory(prefix="triai-missing-") as tmp:
        runs = []
        invoke(worker, tmp, "import", [first], isolated=isolated, libraries=libraries, runs=runs)
        (Path(tmp) / "objects" / ex.digest(first["rows"])).unlink()
        try:
            invoke(worker, tmp, "query", [["probe", old, "ask", ask]],
                   isolated=isolated, libraries=libraries, runs=runs)
        except subprocess.CalledProcessError as exc:
            ex.require(not exc.stdout.strip(), "partial answer after object loss")
            ex.require(b"NotFound" in exc.stderr or
                       (b"panicked" in exc.stderr and b"not found" in exc.stderr.lower()),
                       "unexpected worker failure")
            audit["missing_object"] = dict(release=old, sha256=ex.digest(first["rows"]),
                                           stderr_sha256=hashlib.sha256(exc.stderr).hexdigest(), runs=runs)
        else:
            raise AssertionError("missing archive accepted")
    return report, audit


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("worker", type=Path)
    parser.add_argument("--prefix", type=Path)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--isolated", action="store_true")
    parser.add_argument("--library", action="append", type=Path, default=[])
    args = parser.parse_args()
    executable = args.worker.resolve(strict=True)
    if args.self_test:
        result, audit = self_test(executable, isolated=args.isolated, libraries=args.library)
    else:
        history = ex.loads(args.prefix.read_bytes()) if args.prefix else []
        result, audit = collect(executable, ex.loads(sys.stdin.buffer.read()), history,
                                isolated=args.isolated, libraries=args.library)
    sys.stderr.buffer.write(ex.encode(audit) + b"\n")
    sys.stdout.buffer.write(ex.encode(result) + b"\n")
