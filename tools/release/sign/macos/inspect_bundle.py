"""Read-only macOS component plan and native verification of an already stapled DMG."""
import argparse
from graphlib import TopologicalSorter
from heapq import heappop, heappush
from hashlib import sha256
import json
import os
from pathlib import Path, PurePosixPath
import platform
import plistlib
import re
import stat
import struct
import subprocess
import sys
from uuid import UUID
from xml.parsers.expat import ExpatError

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from build_identity import load
from macos.host_preflight import TARGETS, UniquePlist, inspect_app
from macos.image_preflight import GRAMMAR, SIDECARS, installed, installed_resources, grammar_digest
from sign.macos.checks import verify_binding, verify_result
from sign.platform_common import fields, filename, inventory, metadata, require, sha, text
from verify_artifacts import check_commit, digest, snapshot, unique_object

READER = "MacOS/triai-reader"
READER_ID = "com.ousc.triai.reader"
PROGRAMS = {"MacOS/triai": "cli", "MacOS/triai-daemon": "daemon",
            "MacOS/triai-analyzer": "analyzer", READER: "helper",
            "MacOS/triai-bootstrap": "helper", GRAMMAR: "helper"}
CONTAINERS = {".app", ".appex", ".bundle", ".framework", ".plugin", ".xpc"}


def trusted(path, expected):
    before = snapshot(path)
    require(before[2] <= 65536 and path.stat().st_nlink == 1 and digest(path) == sha(expected),
            "untrusted record")
    record = load(path)
    require(snapshot(path) == before, "record changed")
    return record


def tree_digest(app, wrappers=None):
    """Include non-executable resources and the plist in the trusted tree."""
    rows = []
    pending = [app]
    seen = set()
    while pending:
        folder = pending.pop()
        snapshot(folder, folder=True)
        for entry in folder.iterdir():
            name = filename(entry.relative_to(app).as_posix())
            require(name.casefold() not in seen, "ambiguous bundle member")
            seen.add(name.casefold())
            if stat.S_ISDIR(entry.lstat().st_mode):
                if wrappers is not None and entry.suffix.lower() in CONTAINERS:
                    wrappers.add(name)
                pending.append(entry)
                rows.append([name, None])
                continue
            before = snapshot(entry)
            require(entry.stat().st_nlink == 1, "shared bundle member")
            rows.append([name, digest(entry)])
            require(snapshot(entry) == before, "bundle member changed")
    return sha256(json.dumps(sorted(rows), ensure_ascii=False, separators=(",", ":")).encode()).hexdigest()


def preserved_reader(app, expected, pin, daemon_build, mounted):
    # reader_pin also uses this module's read-only system runner.
    from sign.macos.reader_pin import reader_pin

    binding = expected["reader_binding"]
    fields(binding, ["team", "pin_sha256", "daemon_build_sha256"])
    for record in (pin, daemon_build):
        require(record.resolve(strict=True) == record and app not in record.parents,
                "external, canonical reader records required")
    approved = trusted(pin, binding["pin_sha256"])
    build = trusted(daemon_build, binding["daemon_build_sha256"])
    fields(build, ["schema", "target", "commit", "lock_sha256", "daemon_sha256",
                   "reader", "pin_sha256", "comparison_sha256", "protocol"])
    sha(build["lock_sha256"])
    sha(build["comparison_sha256"])
    require(build["schema"] == "triai-daemon-build/2" and build["protocol"] == "request-v1"
            and build["reader"] == approved
            and build["pin_sha256"] == binding["pin_sha256"]
            and build["target"] == expected["target"] and build["commit"] == expected["commit"],
            "reader and daemon build do not match")
    # Signing the daemon changes its bytes. The protected per-stage inventory
    # binds the original build record to the independently approved final hash.
    original = sha(build["daemon_sha256"])
    sidecars = expected["sidecar_sha256"]
    require(original != sidecars["triai-reader"], "reused reader digest")
    if mounted:
        require(original != sidecars["triai-daemon"], "unsigned daemon build in final image")
    else:
        require(original == sidecars["triai-daemon"], "wrong pre-sign daemon")
    path = "Contents/" + READER
    observed = reader_pin(app / path, binding["team"], expected["target"])
    require(observed == approved and observed["sha256"] == sidecars["triai-reader"],
            "embedded reader was replaced or re-signed")
    return dict(path=path, identifier=READER_ID, sha256=observed["sha256"],
                cdhash=observed["cdhash"], team=observed["team"])


def inspect(app, expected, pin, daemon_build, mounted=False, inner_signed=False):
    fields(expected, ["target", "commit", "version", "bundle_id", "host_sha256",
                      "sidecar_sha256", "grammar_sha256", "tree_sha256", "reader_binding"] + (["resources_sha256"] if mounted or inner_signed else []))
    target = expected["target"]
    check_commit(expected["commit"])
    wrappers = set()
    require(target in TARGETS and tree_digest(app, wrappers) == sha(expected["tree_sha256"]), "unknown application")
    sidecars = expected["sidecar_sha256"]
    fields(sidecars, SIDECARS)
    host_hash = sha(expected["host_sha256"])
    require(len({host_hash, *(sha(value) for value in sidecars.values())}) == len(sidecars) + 1,
            "repeated program digest")
    grammar_hash = sha(expected["grammar_sha256"])
    require(grammar_hash not in [host_hash, *sidecars.values()], "reused grammar executable")
    host = (installed(app.parent, target, host_hash, sidecars, grammar_hash) if mounted else
            inspect_app(app, target, host_hash))
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes(), dict_type=UniquePlist)
    require(host["version"] == expected["version"] and
            info["CFBundleIdentifier"] == expected["bundle_id"], "unexpected application identity")
    main = "MacOS/" + host["executable"]
    images = host["images"]
    programs = {"MacOS/" + k: v for k, v in sidecars.items()}
    require(main not in PROGRAMS and set(programs) == PROGRAMS.keys() - {GRAMMAR},
            "unexpected sidecar roles")
    programs[main] = host_hash
    programs[GRAMMAR] = grammar_hash
    require(programs == {k: v["sha256"] for k, v in images.items() if v["kind"] == "executable"},
            "unrecognized program set")
    files = []
    graph = {}
    containers = set()
    for name, item in sorted(images.items()):
        role = "desktop" if name == main else PROGRAMS.get(name)
        if role:
            require(item["kind"] == "executable", "unexpected program kind")
        else:
            role = "library" if item["kind"] == "dylib" else "helper"
        path = "Contents/" + name
        if item["kind"] == "executable":
            mode = (app / path).stat().st_mode
            require(mode & 0o100 and not mode & 0o6022, "unsafe executable permissions")
        files.append(dict(path=path, sha256=item["sha256"], role=role, target=target))
        graph[path] = {"Contents/" + lib for lib in item["resolved"].values()}
        child = path
        for parent in PurePosixPath(path).parents:
            if parent.suffix.lower() in CONTAINERS:
                container = parent.as_posix()
                containers.add(container)
                graph.setdefault(container, set()).add(child)
                child = container
    require(wrappers == containers, "untracked nested bundle")
    inventory(files, target)
    preserved = preserved_reader(app, expected, pin, daemon_build, mounted or inner_signed)
    # The main program is sealed with its .app. Sign sub-bundles only after
    # their contents, and dependency libraries before their consumers.
    priority = {item["path"]: (0 if item["role"] == "library" else 1) for item in files}
    sorter = TopologicalSorter(graph)
    sorter.prepare()
    ordered = []
    ready = []
    while sorter.is_active():
        for path in sorter.get_ready():
            heappush(ready, (priority.get(path, 2), -path.count("/"), path))
        _, _, path = heappop(ready)
        # Keep the reader in the inventory and graph, never in the signing queue.
        if path not in ("Contents/" + main, preserved["path"]):
            ordered.append(dict(kind="bundle" if path in containers else "component", path=path))
        sorter.done(path)

    require(tree_digest(app) == expected["tree_sha256"], "application changed")
    return files, ordered, preserved


def host_inputs(app, expected):
    contents = app / "Contents"
    manifest = contents / "Resources/staged/resources.json"
    resources = trusted(manifest, expected["resources_sha256"])
    require(isinstance(resources, list) and all(isinstance(row, dict) for row in resources)
            and grammar_digest(resources) == expected["grammar_sha256"], "stale grammar approval")
    status = installed_resources(contents, resources)
    require(status["sha256"] == expected["resources_sha256"], "manifest changed")
    pins = {"TRIAI_INSTALLED_RESOURCES_SHA256": status["sha256"]}
    for name in ("bootstrap", "daemon", "reader"):
        pins[f"TRIAI_INSTALLED_{name.upper()}_SHA256"] = expected["sidecar_sha256"]["triai-" + name]
    return dict(target=expected["target"], commit=expected["commit"], env=pins,
                sidecars=expected["sidecar_sha256"], grammar=expected["grammar_sha256"],
                reader_binding=expected["reader_binding"])


def check_host(app, expected, record, signed):
    fields(record, ["inputs", "unsigned_host_sha256"])
    require(record["inputs"] == host_inputs(app, expected), "wrong desktop build inputs")
    require((sha(record["unsigned_host_sha256"]) != expected["host_sha256"]) == signed,
            "unexpected desktop signing stage")
    require(tree_digest(app) == expected["tree_sha256"], "application changed")


def native(*args):
    # Fixed system executables, no shell, no inherited developer-tool overrides,
    # no interactive prompts, and no candidate-provided commands or arguments.
    result = subprocess.run(args, check=True, timeout=120, stdin=subprocess.DEVNULL,
                            cwd="/", capture_output=True,
                            env={"PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LC_ALL": "C", "HOME": "/var/empty"})
    return result.stdout, result.stderr


def check_mount(app, image):
    root = app.parent
    require(root.is_mount() and os.statvfs(root).f_flag & os.ST_RDONLY, "read-only mount required")
    listing, _ = native("/usr/bin/hdiutil", "info", "-plist")
    owners = [info for info in plistlib.loads(listing, dict_type=UniquePlist)["images"]
              if any(item.get("mount-point") == str(root) for item in info["system-entities"])]
    require(len(owners) == 1 and not owners[0].get("shadow-path") and
            owners[0]["image-path"] == str(image), "mounted image mismatch")
    require([item for item in root.iterdir() if item.suffix.lower() == ".app"] == [app],
            "ambiguous application")


def signature(path, identity, team, bundle=False, identifier=None):
    require(re.fullmatch(r"[A-Z0-9]{10}", team), "invalid signing team")
    requirement = (
        'anchor apple generic '
        'and certificate 1[field.1.2.840.113635.100.6.2.6] exists '
        'and certificate leaf[field.1.2.840.113635.100.6.1.13] exists '
        f'and certificate leaf[subject.OU] = "{team}"'
    )
    native("/usr/bin/codesign", "--verify", "--strict", "--all-architectures",
           *(["--deep"] if bundle else []), "-R=" + requirement, str(path))
    stdout, stderr = native("/usr/bin/codesign", "--display", "--verbose=4", str(path))
    lines = (stdout + b"\n" + stderr).decode("utf-8").splitlines()
    authorities = [line for line in lines if line.startswith("Authority=")]
    teams = [line for line in lines if line.startswith("TeamIdentifier=")]
    require(authorities and authorities[0] == "Authority=" + identity and
            teams == ["TeamIdentifier=" + team], "signer mismatch")
    identifiers = [line.removeprefix("Identifier=") for line in lines if line.startswith("Identifier=")]
    require(len(identifiers) == 1 and text(identifiers[0]), "ambiguous signing identifier")
    if identifier is not None:
        require(identifiers[0] == identifier, "signed identifier mismatch")
    if identifier != READER_ID:
        require(identifiers[0] != READER_ID, "reserved reader identifier")
    if path.suffix.lower() == ".dmg":
        hashes = [line.removeprefix("CDHash=") for line in lines if line.startswith("CDHash=")]
        require(len(hashes) == 1 and re.fullmatch("[0-9a-fA-F]{40}", hashes[0]),
                "ambiguous image code directory")
        return identifiers[0], hashes[0].lower()


def check_submission(app, submitted, log, handoff):
    for path in (submitted, log):
        require(path.resolve(strict=True) == path and app.parent not in path.parents,
                "external canonical notarization inputs required")
    original, record = snapshot(submitted), snapshot(log)
    notary = handoff["notary"]
    require(submitted.suffix.lower() == ".dmg" and submitted.stat().st_nlink == 1
            and digest(submitted) == notary["submitted_sha256"], "submitted image mismatch")
    require(record[2] <= 16 * 1024 * 1024 and log.stat().st_nlink == 1, "invalid notary log")
    with log.open("rb") as source:
        raw = source.read(record[2] + 1)
    require(len(raw) == record[2] and sha256(raw).hexdigest() == sha(handoff["notary_log_sha256"]),
            "untrusted notary log")
    report = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
    # The job ID in Apple's log may be uppercase even when the submission ID was lowercase.
    job = text(report["jobId"]).lower()
    require(job == str(UUID(job)) == notary["submission"].lower()
            and report["status"] == notary["status"] == "Accepted"
            and text(report["sha256"]).lower() == notary["submitted_sha256"],
            "notary log does not bind the submitted image")
    require(snapshot(submitted) == original and snapshot(log) == record, "notary inputs changed")
    return original, record


def verify(app, image, expected, handoff, pin, daemon_build, host_build, submitted, log):
    require(sys.platform == "darwin" and platform.machine() ==
            {"aarch64-apple-darwin": "arm64", "x86_64-apple-darwin": "x86_64"}[expected["target"]],
            "matching macOS verifier required")
    fields(handoff, ["build", "identity", "team", "notary", "binding", "host_build_sha256",
                     "notary_log_sha256"])
    build = handoff["build"]
    identity, team = text(handoff["identity"]), text(handoff["team"])
    require(re.fullmatch(r"[A-Z0-9]{10}", team) and identity.startswith("Developer ID Application: ")
            and identity.endswith(" (" + team + ")"), "untrusted identity")
    require(metadata(build) == (expected["target"], ".dmg") and
            all(build[key] == expected[key] for key in ("commit", "version")) and
            build["name"] == image.name, "mismatched final image")
    before = snapshot(image)
    require(image.stat().st_nlink == 1 and before[2] == build["size"] and
            digest(image) == build["sha256"], "image bytes differ")
    binding = handoff["binding"]
    verify_binding(handoff["notary"], binding, build["sha256"])
    original, record = check_submission(app, submitted, log, handoff)
    check_mount(app, image)
    files, order, preserved = inspect(app, expected, pin, daemon_build, mounted=True)
    check_host(app, expected, trusted(host_build, handoff["host_build_sha256"]), signed=True)
    require(team == preserved["team"], "reader team differs from final signer")
    reader_path = "Contents/" + READER
    require(expected["bundle_id"] != READER_ID and
            [item["role"] for item in files if item["path"] == reader_path] == ["helper"],
            "missing or ambiguous reader role")
    for item in files:
        # Shared receipts group several executables as helpers. Only the
        # installed reader path may claim its dedicated signing identifier.
        signature(app / item["path"], identity, team,
                  identifier=READER_ID if item["path"] == reader_path else None)
    for step in order:
        if step["kind"] == "bundle":
            signature(app / step["path"], identity, team, bundle=True)
    signature(app, identity, team, bundle=True, identifier=expected["bundle_id"])
    require(signature(submitted, identity, team) == signature(image, identity, team),
            "disk image signature changed after submission")
    status, _ = native("/usr/sbin/spctl", "--status")
    require(status.strip() == b"assessments enabled", "Gatekeeper unavailable")
    native("/usr/sbin/spctl", "--assess", "--type", "execute", "--verbose=4", str(app))
    native("/usr/sbin/spctl", "--assess", "--type", "open", "--context", "context:primary-signature",
           "--verbose=4", str(image))
    native("/usr/bin/xcrun", "--no-cache", "stapler", "validate", str(image))
    check_mount(app, image)
    require(tree_digest(app) == expected["tree_sha256"] and digest(image) == build["sha256"]
            and snapshot(image) == before and snapshot(submitted) == original
            and snapshot(log) == record, "verification input changed")
    nested = [dict(path=f["path"], sha256=f["sha256"], identity=identity, codesign=True) for f in files]
    result = dict(bundle_id=expected["bundle_id"], files=files, nested=nested,
                  application=dict(identity=identity, codesign=True, spctl=True, sha256=expected["tree_sha256"]),
                  image=dict(identity=identity, codesign=True, spctl=True, sha256=build["sha256"]),
                  notary=handoff["notary"], stapler=dict(binding, valid=True))
    verify_result(result, build, identity)
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("plan", "host-inputs", "seal", "verify"):
        sub = commands.add_parser(name)
        sub.add_argument("application", type=Path)
        sub.add_argument("--expected", type=Path, required=True)
        sub.add_argument("--expected-sha256", required=True)
        sub.add_argument("--pin", type=Path, required=True)
        sub.add_argument("--daemon-build", type=Path, required=True)
        if name in ("seal", "verify"):
            sub.add_argument("--host-build", type=Path, required=True)
        if name == "seal":
            sub.add_argument("--host-build-sha256", required=True)
        if name == "verify":
            sub.add_argument("--image", type=Path, required=True)
            sub.add_argument("--submitted-image", type=Path, required=True)
            sub.add_argument("--notary-log", type=Path, required=True)
            sub.add_argument("--handoff", type=Path, required=True)
            sub.add_argument("--handoff-sha256", required=True)
    args = parser.parse_args(argv)
    try:
        expected = trusted(args.expected, args.expected_sha256)
        app = args.application.absolute()
        require(app.resolve(strict=True) == app and app.suffix == ".app", "redirected application")
        filename(app.name)
        if args.command == "plan":
            files, order, preserved = inspect(app, expected, args.pin, args.daemon_build)
            result = dict(scope="inner-components-only", expected=expected, files=files,
                          order=order, preserve=[preserved])
        elif args.command in ("host-inputs", "seal"):
            files, _, preserved = inspect(app, expected, args.pin, args.daemon_build, inner_signed=True)
            if args.command == "host-inputs":
                result = host_inputs(app, expected)
                require(tree_digest(app) == expected["tree_sha256"], "application changed")
            else:
                record = trusted(args.host_build, args.host_build_sha256)
                check_host(app, expected, record, signed=False)
                result = dict(scope="outer-only", preserve=[f for f in files if f["role"] != "desktop"],
                              order=[dict(kind="application", path=app.name), dict(kind="disk-image")])
        else:
            image = args.image.absolute()
            require(image.resolve(strict=True) == image, "redirected image")
            handoff = trusted(args.handoff, args.handoff_sha256)
            result = verify(app, image, expected, handoff, args.pin, args.daemon_build, args.host_build,
                            args.submitted_image.absolute(), args.notary_log.absolute())
    except (OSError, ValueError, TypeError, KeyError, AttributeError, IndexError,
            RecursionError, ExpatError, struct.error, plistlib.InvalidFileException, subprocess.SubprocessError):
        print("macOS inspection blocked. No publication authorized.", file=sys.stderr)
        return 3
    print(json.dumps(result, ensure_ascii=False, sort_keys=True, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
