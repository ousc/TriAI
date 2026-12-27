"""Real bootstrap and detached desktop search for linux_setup's two Git roots.

Run only inside the disposable Linux CI session. The host supplies both
authorizations separately from the saved picker receipt. No initial package
or synthetic search response is installed by this harness.
"""
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import socket
import stat
import struct
import subprocess
import sys
import time

# Isolated Python (-I) does not add the script's directory to sys.path.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from linux_search import daemon_env, isolation, ready, trusted
from linux_session import child
from service_pair import HELLO, exchange, require


LIBS = Path("/tmp/libs")
GRAMMAR = Path("/tmp/grammar")


def _private(path, directory=False):
    meta = path.lstat()
    expected = 0o700 if directory else 0o600
    require(meta.st_uid == os.geteuid() and stat.S_IMODE(meta.st_mode) == expected
            and (stat.S_ISDIR(meta.st_mode) if directory else
                 stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1), "non-private " + path.name)


def _receipt(raw):
    require(len(raw) <= 4096 and len(raw.splitlines()) == 1, "expected one bounded JSON receipt")
    def unique(pairs):
        obj = dict(pairs)
        require(len(obj) == len(pairs), "duplicate receipt field")
        return obj

    result = json.loads(raw.decode("utf-8"), object_pairs_hook=unique)
    require(isinstance(result, dict), "invalid receipt")
    return result


def _selection(store):
    _private(store, directory=True)
    _private(store / "objects", directory=True)
    _private(store / "policy.json")
    _private(store / "workspace")
    require((store / "workspace").read_bytes() == b"w", "wrong private workspace")
    catalog = (store / "catalog.lbug").lstat()
    require(stat.S_ISREG(catalog.st_mode) and catalog.st_size > 0 and catalog.st_nlink == 1
            and catalog.st_uid == os.geteuid(), "missing or redirected native catalog")
    require(not os.path.lexists(store / "initial.json"), "unexpected fallback import")
    policy = json.loads((store / "policy.json").read_bytes())
    require(policy["workspace"] == "w" and policy["replay"] is False
            and set(policy["approved"]) == {"a"}
            and re.fullmatch("[0-9a-f]{64}", policy["approved"]["a"]), "incorrect approval")
    selected, = policy["text_search"]
    spans = selected["spans"]
    # Same identifier and offset, different bodies and repository slots.
    start = len(b"export function ")
    require(selected["release"] == "a" and len(spans) == 2 and all(
        span["kind"] == "symbol" and span["lo"] == start and span["hi"] == start + len(b"resolve")
        for span in spans), "unexpected searchable intervals")
    entities = {str(span["entity"]): span["object"] for span in spans}
    require(len(entities) == 2 and len(set(entities.values())) == 2
            and all(s.isascii() and s.isdecimal() for s in entities),
            "two distinct resolve occurrences required")
    return entities


def _host(root, repo, dependency):
    isolation()
    _private(root, directory=True)
    require(root.is_absolute() and root.resolve(strict=True) == root
            and (repo, dependency) == (root / "atlas", root / "library")
            and all(path.is_dir() and path.resolve(strict=True) == path for path in (repo, dependency)),
            "expected both original local test checkouts")
    store = root / "store-new"
    require(not os.path.lexists(store), "destination already exists")
    bootstrap = trusted(Path("/tmp/triai-bootstrap"))
    digest = os.environ["TRIAI_GRAMMAR_SHA256"]
    require(re.fullmatch("[0-9a-f]{64}", digest) and GRAMMAR.is_dir()
            and GRAMMAR.resolve(strict=True) == GRAMMAR, "invalid grammar input")
    return dict(program=str(bootstrap), store=str(store), workspace="w", release="a",
                grammar=str(GRAMMAR), sha256=digest, allow=[str(repo), str(dependency)],
                libs=daemon_env(store, LIBS)["LD_LIBRARY_PATH"])


def host_env(root, repo, dependency, env) -> dict:
    """Supply the one-shot build capability to the picker process only."""
    require(not {"TRIAI_INITIAL_HOST", "TRIAI_STORE", "TRIAI_WORKSPACE", "LD_LIBRARY_PATH"} & env.keys(),
            "expected a clean first-launch environment")
    config = _host(root, repo, dependency)
    return {**env, "TRIAI_INITIAL_HOST": json.dumps(config, separators=(",", ":"))}


def connect_env(root, repo, dependency, env) -> dict:
    """Opt into launch of the approved daemon only on this picker process."""
    launch = host_env(root, repo, dependency, env)
    config = json.loads(launch["TRIAI_INITIAL_HOST"])
    daemon = trusted(Path("/tmp/triai-daemon"))
    trusted(daemon.with_name("triai-reader"))
    config["daemon"] = str(daemon)
    launch["TRIAI_INITIAL_HOST"] = json.dumps(config, separators=(",", ":"))
    return launch


def _pinned_file(path, limit):
    """Read one bounded, private file and detect replacement during observation."""
    _private(path)
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as stream:
        before = os.fstat(stream.fileno())
        require(stat.S_ISREG(before.st_mode) and stat.S_IMODE(before.st_mode) == 0o600
                and before.st_uid == os.geteuid() and before.st_nlink == 1
                and 0 < before.st_size <= limit, "bad private file " + path.name)
        data = stream.read(limit + 1)
        after = path.lstat()
        require(os.path.samestat(before, after) and before.st_ctime_ns == after.st_ctime_ns
                and before.st_mtime_ns == after.st_mtime_ns and len(data) == before.st_size,
                "publication changed while reading " + path.name)
    return data, dict(inode=before.st_ino, mtime_ns=before.st_mtime_ns, sha256=sha256(data).hexdigest())


def frozen_publication(root) -> dict:
    """Compare immutable publication artifacts, excluding mutable DB/index internals."""
    _private(root, directory=True)
    store = root / "store-new"
    _private(store, directory=True)
    files = {}
    for name, limit in (("workspace", 1), ("policy.json", 16 * 1024 * 1024), ("selection.sha256", 64)):
        data, files[name] = _pinned_file(store / name, limit)
        if name == "workspace":
            require(data == b"w", "unexpected workspace")
        if name == "selection.sha256":
            require(re.fullmatch(rb"[0-9a-f]{64}", data), "invalid selection binding")
    require(not os.path.lexists(store / "initial.json"), "unexpected fallback import")
    return files


def reopen_env(root, original_env, env, api_slot=False) -> dict:
    """Re-use only the original host grant, never the moved checkout paths."""
    isolation()
    require(not any(k.startswith("TRIAI_") or k == "LD_LIBRARY_PATH" for k in env),
            "expected a clean reopen environment")
    raw = original_env["TRIAI_INITIAL_HOST"]
    host = json.loads(raw)
    store = root / "store-new"
    roots = [root / name for name in ("atlas", "library")]
    require(all(not os.path.lexists(path) for path in roots), "original checkouts still present")
    require(type(api_slot) is bool, "invalid resolution mode")
    expected_host = dict(program="/tmp/triai-bootstrap", store=str(store), workspace="w", release="a",
                         grammar=str(GRAMMAR), sha256=os.environ["TRIAI_GRAMMAR_SHA256"],
                         allow=list(map(str, roots)), libs=str(LIBS), daemon="/tmp/triai-daemon")
    if api_slot:
        expected_host["resolution"] = "api-slot/1"
    require(host == expected_host, "unexpected original publication grant")
    before = frozen_publication(root)
    check_built(root, api_slot=api_slot)
    home = root / "home"
    profile = home / ".config/com.ousc.triai/selection/profile.json"
    require(env["HOME"] == str(home) and profile.parent.resolve(strict=True) == profile.parent,
            "wrong or redirected private configuration")
    _private(profile.parent, directory=True)
    receipt = json.loads(_pinned_file(profile, 32768)[0])
    rows = receipt["repositories"]
    require(set(receipt) == {"schema", "repositories"} and receipt["schema"] == "triai-selection/1"
            and [row["path"] for row in rows] == host["allow"], "unexpected saved roots")

    # Reproduce the typed length framing independently of Rust/JSON key order.
    prefix = b"triai/selection-binding/api-slot/1\0" if api_slot else b"triai/selection-binding/1\0"
    digest = sha256(prefix + bytes([len(rows)]))

    def append(data):
        digest.update(struct.pack(">Q", len(data)))
        digest.update(data)

    for key in ("workspace", "release", "sha256"):
        append(host[key].encode("utf-8"))
    fields = ("path", "device", "inode", "name", "branch", "commit")
    for row in rows:
        require(set(row) == set(fields) and all(isinstance(row[k], str) and row[k] for k in fields),
                "unexpected selection fields")
        for key in fields:
            append(row[key].encode("utf-8"))
    append(_pinned_file(store / "policy.json", 16 * 1024 * 1024)[0])
    actual = _pinned_file(store / "selection.sha256", 64)[0]
    require(actual == digest.hexdigest().encode("ascii"), "wrong selection binding")
    require(frozen_publication(root) == before, "publication mutated during validation")
    return {**env, "TRIAI_INITIAL_HOST": raw}


def check_built(root, api_slot=False) -> dict:
    """Check the installed state without invoking bootstrap or trusting the UI."""
    isolation()
    _private(root, directory=True)
    require(type(api_slot) is bool, "invalid resolution mode")
    if api_slot:
        import linux_slot
        entities = linux_slot.selection(root / "store-new")
        require(len(entities) == 3 and len(set(entities.values())) == 2,
                "expected three positions in two archived source files")
    else:
        entities = _selection(root / "store-new")
    return dict(files=len(set(entities.values())), spans=len(entities))


def build(root, profile, repo, dependency, env) -> dict:
    config = _host(root, repo, dependency)
    _private(profile)
    pinned = sha256(profile.read_bytes()).digest()
    # Do not pass the display, bus, or any configured reader environment
    # to the importer. The library override is for native host programs only.
    host = dict(PATH="/usr/bin:/bin", HOME=env["HOME"], LANG="C.UTF-8",
                LD_LIBRARY_PATH=config["libs"])
    command = [config["program"], "--profile", profile, "--store", config["store"], "--workspace", "w",
               "--release", "a", "--grammar", GRAMMAR, "--sha256", config["sha256"],
               "--allow", repo, "--allow", dependency]
    result = _receipt(subprocess.check_output(command, cwd="/", env=host,
                                              stdin=subprocess.DEVNULL, timeout=120))
    require(result == {"workspace": "w", "release": "a", **check_built(root)},
            "bootstrap did not confirm both files and declarations")
    _private(profile)
    require(sha256(profile.read_bytes()).digest() == pinned, "bootstrap changed selection")
    return result


def _owned(pid, desktop_pid):
    require(type(desktop_pid) is int and desktop_pid > 1 and pid > 1 and pid != desktop_pid,
            "invalid supervised processes")
    process = Path("/proc") / str(pid)
    require(process.stat().st_uid == os.geteuid()
            and (process / "exe").samefile(trusted(Path("/tmp/triai-daemon"))),
            "unexpected service executable")
    parent, = (int(line.split()[1]) for line in (process / "status").read_text().splitlines()
               if line.startswith("PPid:"))
    require(parent == desktop_pid, "service is not a child of the original desktop")


def _positions(stream, hits):
    """Read R04 directly on the authenticated search peer, independently of AT-SPI."""
    pin = dict(workspace="w", release="a")

    def call(request_id, op, **fields):
        reply = exchange(stream, dict(id=request_id, op=op, args={**pin, **fields}))
        require(set(reply) == {"id", "result"} and reply["id"] == request_id,
                f"{request_id} failed: {reply.get('error', 'bad frame')}")
        result = reply["result"]
        require(all(result[k] == v for k, v in pin.items()), "position escaped selected release")
        return result

    positions = {}
    for index, hit in enumerate(hits):
        entity = hit["entity"]
        require(hit["kind"] == "occurrence" and re.fullmatch(r"0|[1-9][0-9]*", entity),
                "invalid lexical position")
        request = dict(op="select", relation="R04", args=[None, entity], limit=2)
        selected = call(f"file-{index}", "query", request=request)["result"]
        rows = selected["rows"]
        require(selected["op"] == "select" and selected["next_cursor"] is None
                and isinstance(rows, list) and len(rows) == 1 and isinstance(rows[0], list)
                and len(rows[0]) == 2 and rows[0][1] == entity
                and re.fullmatch(r"0|[1-9][0-9]*", rows[0][0]), "missing or ambiguous R04 membership")
        file = rows[0][0]
        subject = dict(relation="R04", args=[file, entity])
        summary = call(f"position-{index}", "explain", subject=subject, view="summary")
        # The public handle uses integer arguments, unlike decimal strings on the socket.
        atom = ["w", "a", "R04", [int(file), int(entity)]]
        handle = sha256(json.dumps(atom, separators=(",", ":")).encode("ascii")).hexdigest()
        require(summary["rule_version"] == "triai/1" and summary["result"]["member"] is True
                and summary["result"] == dict(**subject, view="summary", honey_id=handle, member=True),
                "unexpected R04 summary or honey identity")
        positions[entity] = dict(file=file, entity=entity, honey_id=handle)
    require(len(positions) == 2 and len({p["file"] for p in positions.values()}) == 2
            and len({p["honey_id"] for p in positions.values()}) == 2,
            "positions must identify two distinct files and honey handles")
    return positions


def _check_search(store, pid, expected, *, desktop_pid=None, position=False):
    require(type(position) is bool, "expected boolean position switch")
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(35 if position else 20)
        client.connect(str(store / ".triai-ipc/local.sock"))
        peer = client.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12)
        actual, uid, _ = struct.unpack("3i", peer)
        require(uid == os.geteuid(), "unexpected service account")
        if desktop_pid is None:
            require(actual == pid, "unexpected search peer")
        else:
            _owned(actual, desktop_pid)
        with client.makefile("rwb") as stream:
            require(exchange(stream, HELLO) == HELLO, "wrong search protocol")
            args = dict(workspace="w", release="a", text="resolve", mode="text", limit=10)
            reply = exchange(stream, dict(id="resolve", op="search", args=args))
            result = reply["result"]
            hits = result["items"]
            require(reply["id"] == "resolve" and result["workspace"] == "w"
                    and result["release"] == "a" and result["next_cursor"] is None
                    and len(hits) == 2 and all(hit["source"] == "text" for hit in hits)
                    and {hit["entity"] for hit in hits} == expected, "unexpected text search results")
            positions = _positions(stream, hits) if position else None
        return actual, positions


def _probe(pid, env, positions=None, *, source=False, fault_root=None):
    require(type(source) is bool and (not source or positions is not None),
            "source observation requires authenticated positions")
    require(fault_root is None or (source and isinstance(fault_root, Path) and fault_root.is_absolute()),
            "archive recovery requires source mode and an absolute fixture root")
    probe = trusted(Path("/tmp/linux_initial.py"), False)
    flags = ["--position"] if positions is not None else []
    if source:
        flags.append("--source")
    command = [sys.executable, "-I", "-B", probe, str(pid), *flags]
    if fault_root is None:
        raw = subprocess.check_output(command, env=env, cwd="/", stdin=subprocess.DEVNULL,
                                      timeout=120 if flags else 85)
    else:
        # Only the fault supervisor may attach the private synchronization FD.
        import linux_archive_fault
        raw = linux_archive_fault.run(fault_root, command, env)
    result = _receipt(raw)
    keys = {"pid", "hits", "query"}
    if positions is not None:
        keys.add("positions")
    if source:
        keys.add("sources")
    if fault_root is not None:
        keys.add("recovered")
        require(result.get("recovered") is True, "missing archive recovery confirmation")
    require(set(result) == keys and type(result["pid"]) is int and result["pid"] == pid
            and type(result["hits"]) is int and result["hits"] == 2 and result["query"] == "resolve",
            "desktop search did not confirm both resolve declarations")
    if positions is not None:
        rows = result["positions"]
        require(isinstance(rows, list) and len(rows) == 2
                and all(isinstance(row, dict) and set(row) == {"file", "entity", "honey_id"}
                        and all(isinstance(value, str) for value in row.values()) for row in rows)
                and {row["entity"]: row for row in rows} == positions,
                "desktop position honey does not match both authenticated R04 results")
        if source:
            require(type(result["sources"]) is int and result["sources"] == 2,
                    "both approved source excerpts must be visible")
    return result


def check_connected(root, desktop_pid, env, *, position=False, source=False, recover=False) -> dict:
    """Observe the already-open picker PID after automatic activation."""
    require(type(source) is bool and (not source or position is True),
            "source observation requires position mode")
    require(type(recover) is bool and (not recover or source),
            "archive recovery requires source mode")
    require(check_built(root) == {"files": 2, "spans": 2}, "unexpected desktop publication")
    require(all(not os.path.lexists(root / name) for name in ("atlas", "library")),
            "both original Git roots must be detached")
    store = root / "store-new"
    expected = _selection(store)
    daemon_pid, positions = _check_search(store, None, set(expected), desktop_pid=desktop_pid,
                                          position=position)
    # No new desktop, service, selection or credentials for the observer.
    observer = {key: value for key, value in env.items()
                if not key.startswith("TRIAI_") and key != "LD_LIBRARY_PATH"}
    result = _probe(desktop_pid, observer, positions, source=source, fault_root=root if recover else None)
    _owned(daemon_pid, desktop_pid)
    require(_selection(store) == expected, "live desktop changed selected intervals")
    return {**result, "daemon_pid": daemon_pid}


def closed(root, daemon_pid, *, api_slot=False):
    """Require exit and reaping. The probe never terminates a process itself."""
    require(type(daemon_pid) is int and daemon_pid > 1, "invalid daemon PID")
    process = Path("/proc") / str(daemon_pid)
    deadline = time.monotonic() + 10
    while True:
        try:
            process.stat()
        except FileNotFoundError:
            break
        require(time.monotonic() < deadline, "desktop-owned service was not reaped")
        time.sleep(0.1)
    check_built(root, api_slot=api_slot)


def search(root, desktop, env, *, position=False) -> dict:
    isolation()
    store = root / "store-new"
    expected = _selection(store)
    require(all(not os.path.lexists(root / name) for name in ("atlas", "library")),
            "both original Git roots must be detached")
    daemon = trusted(Path("/tmp/triai-daemon"))
    trusted(daemon.with_name("triai-reader"))
    client_env = {**env, **daemon_env(store, None)}
    client_env.pop("TRIAI_INITIAL_HOST", None)
    client_env.pop("LD_LIBRARY_PATH", None)
    with child([daemon], daemon_env(store, LIBS), stdin=subprocess.DEVNULL,
               stdout=subprocess.PIPE) as service:
        ready(service, store)
        _, positions = _check_search(store, service.pid, set(expected), position=position)
        with child([trusted(desktop)], client_env, stdin=subprocess.DEVNULL,
                   stdout=subprocess.DEVNULL) as app:
            result = _probe(app.pid, client_env, positions)
            require(app.poll() is None and service.poll() is None, "desktop or service exited during search")
    require(_selection(store) == expected, "offline search changed the approved intervals")
    return result
