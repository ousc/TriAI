"""Linux CI: start trusted copies of the native daemon and sibling pure Rust reader."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import select
import shutil
import signal
import socket
import struct
import subprocess
import tempfile

FRAME = 4 * 1024 * 1024
HELLO = {"protocol": 1, "max_frame": FRAME}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def encode(value):
    return json.dumps(value, separators=(",", ":")).encode()


def seed(root):
    # Keep the Package serialization order used by the service approval digest.
    rows = [["refAt",[256,256,257,258]],["refAt",[256,257,257,259]],
            ["treeOf",[258,256]],["treeOf",[259,257]]]
    data = encode(dict(schema="triai/1", release="a", parent=None,
                       ids=[0,1,2,3,4,256,257,258,259], rows=rows,
                       dictionary=[[256+i, "symbol", json.dumps([s])] for i,s in enumerate("abcd")],
                       objects=[["proof","YQ=="]],
                       sources=[[row,"proof",0,1,"fixture/1"] for row in rows], approvals=[]))
    policy = encode(dict(workspace="w", replay=True, approved={"a":hashlib.sha256(data).hexdigest()}))
    for name, content in (("initial.json",data), ("policy.json",policy)):
        path = root/name
        path.write_bytes(content)
        path.chmod(0o600)


def seed_calls(root, *, replay=True):
    # Package identities start at 256. The smaller integers in a rule-only
    # fixture are reserved for scalar fields in a validated release.
    rows = sorted([
        ["validTarget", [257]], ["targetUnit", [257, 260]],
        ["memberOf", [260, 261]], ["buildPath", [260, 261, 262]],
        ["fileIn", [263, 261, 262, 264]], ["byteSize", [264, 4]],
        ["rangeAt", [258, 261, 0, 1]], ["rangeAt", [259, 261, 2, 3]],
        ["lexical", [258, 265, 1]], ["lexical", [259, 265, 0]],
        ["spelling", [258, 266, 265]], ["spelling", [259, 266, 265]],
        ["completeScope", [257, 258]], ["staticMethod", [259]],
        ["calleeName", [258, 258]], ["tokenRole", [258, 3]],
        ["enclosing", [258, 256]],
    ])
    keys = ["a", "b-target", "c-site", "d-callee", "e-unit", "f-file",
            "g-path", "h-tree", "i-blob", "j-scope", "k-name"]
    # The only source span on the code object is the call, not the second
    # occurrence at [2, 3). Other facts cite a separate fixture manifest.
    sources = [[row, 264, 0, 1, "fixture/1"] if row == ["calleeName", [258, 258]]
               else [row, "manifest", 0, 8, "fixture/1"] for row in rows]
    data = encode(dict(schema="triai/1", release="a", parent=None,
                       ids=[0, 1, 2, 3, 4, *range(256, 267)], rows=rows,
                       dictionary=[[i, "symbol", json.dumps([key])] for i, key in enumerate(keys, 256)],
                       objects=[["manifest", base64.b64encode(b"manifest").decode("ascii")],
                                [264, base64.b64encode(b"f f\n").decode("ascii")]],
                       sources=sources, approvals=[]))
    require(type(replay) is bool, "expected boolean replay policy")
    policy = encode(dict(workspace="w", replay=replay, approved={"a": hashlib.sha256(data).hexdigest()}))
    for name, content in (("initial.json", data), ("policy.json", policy)):
        with (root/name).open("xb") as out:
            os.fchmod(out.fileno(), 0o600)
            out.write(content)


def exchange(stream, value):
    data = encode(value)
    stream.write(struct.pack(">I",len(data))+data)
    stream.flush()
    size, = struct.unpack(">I",stream.read(4))
    require(0 < size <= FRAME, "invalid frame size")
    payload = stream.read(size)
    require(len(payload) == size, "truncated frame")
    return json.loads(payload)


def verify_calls(root, daemon_pid, *, replay=True):
    """Check the live direct call and its R18 evidence on one authenticated peer."""
    require(type(replay) is bool, "expected boolean replay policy")
    pin = dict(workspace="w", release="a")
    atom = [257, 258, 259]
    handle = hashlib.sha256(encode(["w", "a", "R18", atom])).hexdigest()
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(35)
        client.connect(str(root/".triai-ipc/local.sock"))
        peer = client.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12)
        pid, uid, _ = struct.unpack("3i", peer)
        require(pid == daemon_pid and uid == os.geteuid(), "wrong call service")
        with client.makefile("rwb") as stream:
            require(exchange(stream, HELLO) == HELLO, "wrong call protocol")

            def read(name, op, **fields):
                reply = exchange(stream, dict(id=name, op=op, args={**pin, **fields}))
                require(reply.get("id") == name and set(reply) == {"id", "result"},
                        f"{name} failed: {reply.get('error', 'bad frame')}")
                result = reply["result"]
                require(all(result[k] == v for k, v in pin.items()), "call escaped release")
                return result

            ctx = read("ctx", "context")
            require(ctx["targets"] == ["257"] and ctx["rule_version"] == "triai/1", "wrong target")
            search = read("search", "search", text='["a"]', mode="exact")
            require(search["items"] == [dict(entity="256", kind="symbol", label='["a"]',
                                             source="exact", score=1.0)], "wrong caller")
            edge = dict(caller="256", site="258", callee="259", honey_id=handle)
            for direction, symbol in (("outgoing", "256"), ("incoming", "259")):
                calls = read(direction, "calls", target="257", symbol=symbol,
                             direction=direction, scope="direct")
                require(calls["items"] == [edge] and calls["next_cursor"] is None,
                        "wrong direct call: " + direction)
            subject = dict(honey_id=handle)
            summary = read("summary", "explain", subject=subject, view="summary")
            require(summary["rule_version"] == "triai/1" and summary["result"] == dict(
                view="summary", member=True, honey_id=handle, relation="R18", args=list(map(str, atom))),
                "wrong call evidence")
            if not replay:
                for op, args in (
                    ("explain", dict(**pin, subject=subject, view="replay")),
                    ("call_source", dict(**pin, repository="r", honey_id=handle, args=list(map(str, atom)))),
                ):
                    request_id = "deny-" + op
                    denied = exchange(stream, dict(id=request_id, op=op, args=args))
                    require(denied == {"id":request_id, "error":"FORBIDDEN"},
                            "ordinary read socket exposed " + op)
                return handle
            chunks = bytearray()
            cursor = {}
            for part in range(16):
                page = read(f"proof-{part}", "explain", subject=subject, view="replay", **cursor)["result"]
                require(page["view"] == "replay" and page["honey_id"] == handle
                        and page["part"] == part, "wrong evidence chunk")
                chunks.extend(base64.b64decode(page["bytes_base64"], validate=True))
                if page["next_cursor"] is None:
                    break
                cursor = {"cursor": page["next_cursor"]}
            else:
                raise ValueError("unbounded evidence replay")
            proof = json.loads(chunks)
            projection = proof["projection"]
            require(proof["format"] == "triai-honey/1" and
                    proof["sha256"] == hashlib.sha256(encode(projection)).hexdigest(),
                    "damaged evidence")
            require(projection["schema"] == "triai/1" and projection["release"] == "a" and
                    projection["rule"] == "R18" and projection["args"] == atom and
                    projection["member"] is True and ["enclosing", [258, 256]] in projection["rows"] and
                    ["staticMethod", [259]] in projection["rows"], "wrong evidence projection")
            require([s for s in projection["sources"] if s[1] == 264] ==
                    [[["calleeName", [258, 258]], 264, 0, 1, "fixture/1"]], "wrong call span")
    return handle


def exercise(stream, reader):
    require(exchange(stream, HELLO) == HELLO, "handshake failed")
    response = exchange(stream, dict(id="ctx", op="context", args={}))
    context = response["result"]
    require(response["id"] == "ctx" and context["workspace"] == "w" and
            context["release"] == "a" and context["rule_version"] == "triai/1", "wrong snapshot")
    query = dict(op="select", relation="R01", args=["256","257",None], limit=1)
    args = dict(workspace="w", release="a", request=query)

    def page(name, expected):
        response = exchange(stream, dict(id=name, op="query", args=args))
        require(response["id"] == name, "wrong response ID")
        require(response["result"]["workspace"] == "w" and response["result"]["release"] == "a",
                "page escaped the selected release")
        result = response["result"]["result"]
        require(result["rows"] == [["256","257",expected]], "wrong page")
        return result["next_cursor"]

    cursor = page("first", "258")
    require(isinstance(cursor, str) and cursor, "missing page cursor")
    # Only touch our private copy. A direct or fallback implementation must fail this test.
    hidden = reader.with_name("disabled")
    reader.rename(hidden)
    try:
        rejected = exchange(stream, dict(id="missing", op="query", args=args))
        require(rejected == {"id":"missing","error":"INTERNAL"}, "missing reader did not fail closed")
    finally:
        hidden.rename(reader)
    query["cursor"] = cursor
    require(page("second", "259") is None, "unexpected extra page")
    replay = exchange(stream, dict(id="reuse", op="query", args=args))
    require(replay == {"id":"reuse","error":"BAD_CURSOR"}, "consumed cursor accepted")


def run(stage):
    with tempfile.TemporaryDirectory(prefix="tri-ci-",dir="/tmp") as tmp:
        root = Path(tmp)
        receipts = {}
        for name in ("triai-reader","triai-daemon"):
            source = stage/name
            require(source.is_file() and not source.is_symlink() and os.access(source,os.X_OK),
                    f"invalid staged program: {name}")
            shutil.copy(source, root/name)
            receipts[name] = hashlib.sha256((root/name).read_bytes()).hexdigest()
        seed(root)
        with subprocess.Popen([root/"triai-daemon"], cwd="/", stdin=subprocess.DEVNULL,
                              env={"TRIAI_STORE":str(root),"TRIAI_WORKSPACE":"w"},
                              stdout=subprocess.PIPE, start_new_session=True) as daemon:
            try:
                ready, _, _ = select.select([daemon.stdout],[],[],45)
                require(ready and os.read(daemon.stdout.fileno(),6) == b"READY\n", "service not ready")
                with socket.socket(socket.AF_UNIX) as sock:
                    sock.settimeout(35)
                    sock.connect(str(root/".triai-ipc/local.sock"))
                    pid, uid, _ = struct.unpack("3i",sock.getsockopt(socket.SOL_SOCKET,socket.SO_PEERCRED,12))
                    require(pid == daemon.pid and uid == os.geteuid(), "wrong IPC peer")
                    with sock.makefile("rwb") as stream:
                        exercise(stream,root/"triai-reader")
                require(daemon.poll() is None, "service exited during test")
            finally:
                try:
                    os.killpg(daemon.pid,signal.SIGKILL)
                except ProcessLookupError:
                    pass
                daemon.wait(timeout=10)
        print(json.dumps({"pair_sha256":receipts,"pages":2,"missing_reader":"INTERNAL","reuse":"BAD_CURSOR"}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("stage",type=Path)
    run(parser.parse_args().stage.resolve())
