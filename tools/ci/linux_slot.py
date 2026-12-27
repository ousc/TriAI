"""Check an explicitly bound, detached api-slot/1 publication on Linux.

Only for linux_setup's isolated two-repository CI fixture. The expected
identifier offsets come from the fixture contract rather than a checkout.
"""
from hashlib import sha256
import os
from pathlib import Path
import re
import socket
import stat
import struct
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import linux_import as base
from linux_search import daemon_env, isolation, ready, trusted
from linux_session import child
from service_pair import HELLO, encode, exchange, require


APP = b"import { lookup } from 'api'; export function resolve(): number { return lookup(); }\n"
LIB = b"export function lookup(): number { return 42; }\n"


def _hex(value):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value)


def _id(value):
    return isinstance(value, str) and re.fullmatch("0|[1-9][0-9]{0,127}", value)


def selection(store) -> dict:
    """Return caller, call reference and exported declaration, in that order."""
    base._private(store, directory=True)
    base._private(store / "objects", directory=True)
    require(base._pinned_file(store / "workspace", 1)[0] == b"w", "wrong workspace")
    require(re.fullmatch(rb"[0-9a-f]{64}", base._pinned_file(store / "selection.sha256", 64)[0]),
            "invalid profile binding")
    catalog = (store / "catalog.lbug").lstat()
    require(stat.S_ISREG(catalog.st_mode) and catalog.st_size > 0 and catalog.st_nlink == 1
            and catalog.st_uid == os.geteuid(), "missing or redirected native catalog")
    require(not os.path.lexists(store / "initial.json"), "unexpected fallback import")
    policy = base._receipt(base._pinned_file(store / "policy.json", 4096)[0])
    require(set(policy) == {"workspace", "replay", "approved", "text_search"}
            and policy["workspace"] == "w" and policy["replay"] is False
            and isinstance(policy["approved"], dict) and set(policy["approved"]) == {"a"}
            and _hex(policy["approved"]["a"]) and isinstance(policy["text_search"], list)
            and len(policy["text_search"]) == 1, "unexpected publication policy")
    selected = policy["text_search"][0]
    require(isinstance(selected, dict) and set(selected) == {"release", "build", "spans"}
            and selected["release"] == "a" and _hex(selected["build"])
            and isinstance(selected["spans"], list) and len(selected["spans"]) == 3,
            "wrong selection or span count")
    intervals = {}
    for span in selected["spans"]:
        require(isinstance(span, dict) and set(span) == {"entity", "object", "kind", "lo", "hi"}
                and span["kind"] == "symbol" and all(type(span[key]) is int and span[key] >= 0
                                                      for key in ("entity", "object", "lo", "hi")),
                "invalid symbol interval")
        intervals[span["lo"], span["hi"]] = span

    # Do not count the equally spelled import as the actual call reference.
    expected = [(APP.index(b"resolve"), len(b"resolve")),
                (APP.index(b"lookup()"), len(b"lookup")),
                (LIB.index(b"lookup"), len(b"lookup"))]
    keys = [(start, start + length) for start, length in expected]
    require(set(intervals) == set(keys), "unexpected identifier spans")
    caller, reference, callee = [intervals[key] for key in keys]
    ids = {str(row["entity"]): row["object"] for row in (caller, reference, callee)}
    require(len(ids) == 3 and caller["object"] == reference["object"] != callee["object"]
            and set(ids).isdisjoint(map(str, ids.values())), "wrong repository or occurrence identities")
    return ids


def verify(stream, entities, *, subject=False) -> dict:
    """Compare both directions of the direct edge and its R18 membership."""
    caller, reference, callee = entities
    pin = {"workspace": "w", "release": "a"}

    def read(name, op, **fields):
        reply = exchange(stream, dict(id=name, op=op, args={**pin, **fields}))
        require(isinstance(reply, dict) and set(reply) == {"id", "result"} and reply["id"] == name,
                "unexpected " + name + " response")
        value = reply["result"]
        require(isinstance(value, dict) and all(value.get(k) == v for k, v in pin.items()),
                "response escaped the selected release")
        return value

    context = read("ctx", "context")
    targets = context.get("targets")
    require(context.get("rule_version") == "triai/1" and isinstance(targets, list)
            and len(targets) == 1 and _id(targets[0]), "expected a single build target")
    target = targets[0]

    def page(name, op, **fields):
        value = read(name, op, **fields)
        items = value.get("items")
        require(value.get("next_cursor", False) is None and isinstance(items, list)
                and len(items) == 1 and isinstance(items[0], dict), "ambiguous " + name + " page")
        return value, items[0]

    results, hit = page("resolve", "search", text="resolve", mode="text", limit=10)
    require(results.get("coverage") == "complete" and hit.get("source") == "text"
            and hit.get("kind") == "occurrence" and hit.get("entity") == caller,
            "resolve did not match the approved caller")
    _, edge = page("outgoing", "calls", direction="outgoing", scope="direct",
                   target=target, symbol=caller, limit=10)
    site = edge.get("site")
    require(_id(site) and len({target, caller, reference, callee, site}) == 5,
            "call site cannot be the callee-name reference")
    args = [target, site, callee]
    handle = sha256(encode(["w", "a", "R18", list(map(int, args))])).hexdigest()
    require(edge == dict(caller=caller, callee=callee, site=site, honey_id=handle),
            "unexpected direct edge")
    _, reverse = page("incoming", "calls", direction="incoming", scope="direct",
                      target=target, symbol=callee, limit=10)
    require(reverse == edge, "reverse lookup disagrees with caller")
    result = read("summary", "explain", subject={"honey_id": handle}, view="summary")
    summary = result.get("result")
    require(result.get("rule_version") == "triai/1" and isinstance(summary, dict)
            and summary.get("member") is True and summary == dict(view="summary", member=True,
                relation="R18", args=args, honey_id=handle), "unverified R18 edge")
    if subject:
        # An R18 subject starts with the build target, not the edge's caller.
        return dict(target=target, site=site, callee=callee, honey_id=handle)
    return edge


def _read(store, entities, *, desktop_pid=None, daemon_pid=None, subject=False):
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(35)
        client.connect(str(store / ".triai-ipc/local.sock"))
        peer = client.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12)
        pid, uid, _ = struct.unpack("3i", peer)
        require(uid == os.geteuid(), "wrong service account")
        if desktop_pid is None:
            require(pid == daemon_pid, "wrong service PID")
        else:
            base._owned(pid, desktop_pid)
        with client.makefile("rwb") as stream:
            require(exchange(stream, HELLO) == HELLO, "wrong local protocol")
            return pid, verify(stream, entities, subject=subject)


def _probe(pid, env, edge, *, source=False, fault_root=None):
    require(type(source) is bool, "expected boolean source mode")
    require(fault_root is None or (source and isinstance(fault_root, Path) and fault_root.is_absolute()),
            "call recovery requires an authorized source and an absolute fixture root")
    observer = {k: v for k, v in env.items() if not k.startswith("TRIAI_") and k != "LD_LIBRARY_PATH"}
    probe = trusted(Path("/tmp/linux_slot_probe.py"), False)
    command = [sys.executable, "-I", "-B", probe, str(pid)]
    expected = {"pid": pid, **edge}
    if source:
        command.append("--source")
        expected["source"] = True
    if fault_root is None:
        raw = subprocess.check_output(command, env=observer, cwd="/",
                                      stdin=subprocess.DEVNULL, timeout=120)
    else:
        # The fault supervisor alone attaches the private synchronization FD.
        import linux_archive_fault
        raw = linux_archive_fault.run(fault_root, command, observer, api_slot=True)
        expected["recovered"] = True
    receipt = base._receipt(raw)
    require(type(receipt.get("pid")) is int and receipt == expected
            and (not source or receipt.get("source") is True)
            and (fault_root is None or receipt.get("recovered") is True),
            "desktop does not match the service's direct edge and R18 summary")
    return receipt


def _detached(root):
    isolation()
    base._private(root, directory=True)
    require(all(not os.path.lexists(root / name) for name in ("atlas", "library")),
            "both Git checkouts must be detached")
    store = root / "store-new"
    return store, selection(store)


def grant(root, desktop_pid) -> dict:
    """Derive the test host's explicit reopen selection from a fresh live query."""
    store, entities = _detached(root)
    pid, subject = _read(store, entities, desktop_pid=desktop_pid, subject=True)
    base._owned(pid, desktop_pid)
    require(list(selection(store).items()) == list(entities.items()), "changed identifier scope")
    return subject


def check_connected(root, desktop_pid, env, *, source=False, recover=False) -> dict:
    require(type(source) is bool, "expected boolean source mode")
    require(type(recover) is bool and (not recover or source), "call recovery requires source mode")
    store, entities = _detached(root)
    pid, edge = _read(store, entities, desktop_pid=desktop_pid)
    receipt = _probe(desktop_pid, env, edge, source=source, fault_root=root if recover else None)
    base._owned(pid, desktop_pid)
    require(list(selection(store).items()) == list(entities.items()), "changed identifier scope")
    return {**receipt, "daemon_pid": pid}


def search(root, desktop, env) -> dict:
    store, entities = _detached(root)
    daemon = trusted(Path("/tmp/triai-daemon"))
    trusted(daemon.with_name("triai-reader"))
    launch = {k: v for k, v in env.items() if not k.startswith("TRIAI_") and k != "LD_LIBRARY_PATH"}
    launch.update(daemon_env(store, None))
    with child([daemon], daemon_env(store, base.LIBS), stdin=subprocess.DEVNULL,
               stdout=subprocess.PIPE) as service:
        ready(service, store)
        _, edge = _read(store, entities, daemon_pid=service.pid)
        with child([trusted(desktop)], launch, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL) as app:
            receipt = _probe(app.pid, env, edge)
            require(app.poll() is None and service.poll() is None, "session exited during R18 lookup")
    require(list(selection(store).items()) == list(entities.items()), "changed identifier scope")
    return receipt
