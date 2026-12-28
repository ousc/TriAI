"""Internal CI gate: a disposable authorized native store and the actual x64 CLI.

No fixture creation, access changes, development protocol, or fallback to an
externally running daemon. Only the subprocess started here is stopped.
"""
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
from queue import Empty, Queue
import re
import subprocess
from threading import Thread

from resources import require
from stage_bundle import PROGRAMS, _stage_snapshot, binary
from verify_artifacts import digest, snapshot, unique_object
from windows.imports import installed_dependencies
from windows.offline import TARGET
from windows.verify_installed import Windows, checksum, document


def inputs(build, info):
    win = Windows()
    root = Path(os.environ["TRIAI_WINDOWS_PROBE_ROOT"])
    pin = os.environ["TRIAI_WINDOWS_PROBE_SHA256"]
    require(checksum(pin), "independent Windows service probe approval required")
    win.validate(root)
    snapshot(root, folder=True)
    require(not root.is_relative_to(build) and not build.is_relative_to(root),
            "separate Windows service probe directory required")
    record = document(root / "probe.json", pin)
    require(isinstance(record, dict) and set(record) == {
        "schema", "target", "commit", "version", "workspace", "release", "disposable",
        "catalog_sha256", "policy_sha256", "package_sha256", "r01",
    } and record["schema"] == "triai-windows-service-probe/1"
        and record["target"] == TARGET and record["commit"] == info["commit"]
        and record["version"] == info["version"] and record["disposable"] is True
        and all(checksum(record[k]) for k in ("catalog_sha256", "policy_sha256", "package_sha256"))
        and all(isinstance(record[k], str) and re.fullmatch(r"[a-zA-Z0-9._-]{1,120}", record[k])
                for k in ("workspace", "release"))
        and isinstance(record["r01"], list) and len(record["r01"]) == 3
        and all(isinstance(n, str) and re.fullmatch(r"0|[1-9][0-9]{0,76}", n)
                for n in record["r01"]), "invalid Windows service probe identity")
    return root, pin, record


def _store(root, record):
    store = root / "store"
    snapshot(store, folder=True)
    snapshot(store / "objects", folder=True)
    require(not os.path.lexists(store / "initial.json"), "Windows cannot import a probe database")
    marker = store / "workspace"
    require(snapshot(marker)[2] <= 120 and marker.stat().st_nlink == 1
            and marker.read_bytes() == record["workspace"].encode(), "wrong workspace marker")
    policy = document(store / "policy.json", record["policy_sha256"])
    require(isinstance(policy, dict) and policy.get("replay") is False
            and policy == dict(workspace=record["workspace"], replay=False,
                               approved={record["release"]: record["package_sha256"]}),
            "probe requires one approved read-only release")
    database = store / "catalog.lbug"
    before = snapshot(database)
    require(before[2] > 0 and database.stat().st_nlink == 1
            and digest(database) == record["catalog_sha256"] and snapshot(database) == before,
            "prebuilt Windows catalog does not match approval")
    return store


def _exercise(cli, daemon, store, system, record):
    env = dict(system, TRIAI_STORE=str(store))
    options = dict(stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, close_fds=True)
    scope = dict(workspace=record["workspace"], release=record["release"])
    atom = dict(relation="R01", args=record["r01"])

    def call(op, arguments, *, reject=None):
        result = subprocess.run([cli, op, "--json", json.dumps(arguments)], cwd=cli.parent,
                                env=env, timeout=45, stderr=subprocess.PIPE, **options)
        if reject is not None:
            code, reason = reject
            require(result.returncode == code and not result.stdout
                    and result.stderr.splitlines() == [reason], "wrong Windows rejection: " + op)
            return None
        require(result.returncode == 0 and not result.stderr and len(result.stdout) < 1024 * 1024,
                "Windows native query failed: " + op)
        answer = json.loads(result.stdout.decode("utf-8"), object_pairs_hook=unique_object)
        require(isinstance(answer, dict) and all(answer.get(k) == v for k, v in scope.items()),
                "Windows response scope mismatch")
        return answer

    # Check absence on the real endpoint before and after our exclusive instance.
    call("context", {}, reject=(3, b"UNAVAILABLE"))
    with subprocess.Popen([daemon], cwd=daemon.parent,
                          env=dict(env, TRIAI_WORKSPACE=scope["workspace"]), **options) as child:
        try:
            ready = Queue(maxsize=1)
            thread = Thread(target=lambda: ready.put(child.stdout.readline(16)), daemon=True)
            thread.start()
            try:
                line = ready.get(timeout=60)
            except Empty as error:
                raise ValueError("Windows service readiness timed out") from error
            require(line in (b"READY\n", b"READY\r\n") and child.poll() is None,
                    "Windows isolated reader did not establish service readiness")
            context = call("context", {})
            require(context["rule_version"] == "triai/1" and context == call("context", scope),
                    "Windows current and explicit contexts differ")
            selected = call("query", dict(**scope, request=dict(op="select", limit=1, **atom)))
            require(selected["result"] == dict(op="select", rows=[record["r01"]], next_cursor=None),
                    "Windows reader did not return the approved R01 tuple")
            summary = call("explain", dict(**scope, subject=atom, view="summary"))
            handle = hashlib.sha256(json.dumps([scope["workspace"], scope["release"], "R01",
                list(map(int, record["r01"]))], separators=(",", ":")).encode()).hexdigest()
            require(summary["result"].get("member") is True and summary["rule_version"] == "triai/1"
                    and summary["result"] == dict(**atom, view="summary", member=True, honey_id=handle),
                    "Windows reader returned the wrong honey identity")
            call("explain", dict(**scope, subject=atom, view="replay"), reject=(1, b"FORBIDDEN"))
            call("context", dict(scope, workspace=scope["workspace"] + "-other"), reject=(1, b"FORBIDDEN"))
            call("context", dict(scope, release=scope["release"] + "-other"), reject=(1, b"NO_RELEASE"))
            require(child.poll() is None and context == call("context", scope),
                    "Windows service unavailable after denied requests")
        finally:
            if child.poll() is None:
                child.terminate()
            child.wait(timeout=15)
    call("context", {}, reject=(3, b"UNAVAILABLE"))


def check(build, metadata, pin, approved):
    win = Windows()
    root, expected, record = approved
    pair = build / "pair"
    daemon = pair / "triai-daemon.exe"
    reader = pair / "triai-reader.exe"
    cli = build / "inputs/bin/triai.exe"
    programs = {"triai-reader": pin, "triai": metadata["triai"]["sha256"],
                "triai-daemon": metadata["triai-daemon"]["sha256"]}
    require(len(set(programs.values())) == 3, "duplicate Windows service binaries")
    with ExitStack() as locks:
        for directory in (pair, cli.parent, root, root / "store"):
            win.validate(directory)
            for parent in (*reversed(directory.parents), directory):
                if parent != Path(directory.anchor):
                    win.hold(locks, parent, True)
        for path in (cli, daemon, reader, root / "probe.json",
                     root / "store/workspace", root / "store/policy.json"):
            win.hold(locks, path, False)
        before = _stage_snapshot(pair, {daemon.name, reader.name})
        cli_files = {name + ".exe" for name in PROGRAMS}
        cli_before = _stage_snapshot(cli.parent, cli_files)

        def unchanged():
            require(document(root / "probe.json", expected) == record
                    and _stage_snapshot(pair, {daemon.name, reader.name}) == before
                    and _stage_snapshot(cli.parent, cli_files) == cli_before
                    and all(path.stat().st_nlink == 1 and digest(path) == programs[path.stem]
                            for path in (cli, daemon, reader)), "Windows probe inputs changed")

        unchanged()
        store = _store(root, record)
        for path in (daemon, reader, cli):
            binary(path, TARGET)
            installed_dependencies(path, Path(win.environment["PATH"]))
        _exercise(cli, daemon, store, win.environment, record)
        unchanged()
    return dict(schema="triai-windows-service-check/1", target=TARGET, commit=record["commit"],
                version=record["version"], programs=programs, approval_sha256=expected,
                transport="named-pipe", relation="R01", summary=True, replay_denied=True,
                workspace_denied=True, release_denied=True, release_authorized=False)
