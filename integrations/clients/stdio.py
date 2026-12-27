"""Linux x86_64 manual MCP smoke. No installed client or user settings are used."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import tempfile
import time
from contextlib import contextmanager

from render import TEMPLATES, preview, read_json, tomllib

ROOT = Path(__file__).resolve().parents[1]


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def encode(value):
    return json.dumps(value, separators=(",", ":"), allow_nan=False)


def fixture(store):
    # Dictionary allocation follows sorted (kind, key) order. The file
    # binds use 259 to 260 before the change; its mapped use loses binding.
    rows = sorted([
        ["manifestAt", [256, 262]], ["manifestAt", [257, 264]],
        ["baseline", [258, 256]], ["proposed", [258, 257]], ["weights", [258, 1, 1, 1, 2]],
        ["validTarget", [256]], ["targetUnit", [256, 269]], ["memberOf", [269, 262]],
        ["buildPath", [269, 262, 264]], ["fileIn", [262, 262, 264, 263]], ["byteSize", [263, 4]],
        ["rangeAt", [259, 262, 0, 1]], ["rangeAt", [260, 262, 2, 3]],
        ["lexical", [259, 269, 1]], ["lexical", [260, 269, 0]],
        ["spelling", [259, 260, 269]], ["spelling", [260, 260, 269]],
        ["completeScope", [256, 259]], ["staticMethod", [260]], ["calleeName", [259, 259]],
        ["tokenRole", [259, 3]], ["enclosing", [259, 261]], ["asOf", [257, 1, 1]],
        ["envelope", [270, 0, 2, 0, 2]], ["judgement", [270, 256, 260, 257, 271, 1]],
        ["judgement", [270, 256, 259, 257, 272, 1]], ["completeScope", [257, 272]],
        ["eventRow", [265, 266, 0, 273, 0]], ["eventRow", [265, 267, 0, 274, 2]],
        ["observation", [267, 274, 268, 1, 1]],
    ])
    dictionary = [[i, "fixture" if i < 260 else "symbol", encode(["demo", str(i)])]
                  for i in range(256, 275)]
    dictionary[4] = [260, "function", encode(["demo", "publish"])]
    package = dict(schema="triai/1", release="pinned", parent=None, ids=[*range(5), *range(256, 275)],
                   rows=rows, dictionary=dictionary, objects=[["manifest", "YQ=="], [263, "ZiBmCg=="]],
                   sources=[[row, "manifest", 0, 1, "fixture/1"] for row in rows], approvals=[])
    data = encode(package).encode()
    policy = dict(workspace="sample", replay=False, approved={"pinned": hashlib.sha256(data).hexdigest()})
    store.mkdir(mode=0o700)
    for name, raw in (("initial.json", data), ("policy.json", encode(policy).encode())):
        path = store / name
        path.write_bytes(raw)
        path.chmod(0o600)


@contextmanager
def program(argv, cwd, env):
    with subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
                          cwd=cwd, env=env) as child:
        try:
            yield child
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()


def line(child):
    # Exactly one complete response is expected for every request.
    raw = bytearray()
    deadline = time.monotonic() + 35
    while not raw.endswith(b"\n"):
        timeout = max(0, deadline - time.monotonic())
        require(select.select([child.stdout], [], [], timeout)[0], "stdio timed out")
        chunk = os.read(child.stdout.fileno(), 65536)
        require(chunk, "unexpected EOF")
        raw.extend(chunk)
        require(len(raw) <= 4 * 1024 * 1024, "frame too large")
    require(raw.count(b"\n") == 1, "extra stdout lines")
    return raw.decode("utf-8").strip()


def exchange(child, samples):
    seq = 0

    def rpc(method, params, notify=False):
        nonlocal seq
        message = dict(jsonrpc="2.0", method=method, params=params)
        if not notify:
            seq += 1
            message["id"] = seq
        data = (encode(message) + "\n").encode()
        require(child.stdin.write(data) == len(data), "short write")
        if notify:
            return
        reply = read_json(line(child))
        require(reply["jsonrpc"] == "2.0" and reply["id"] == seq and "error" not in reply, method)
        return reply["result"]

    revision = "2025-06-18"
    init = rpc("initialize", dict(protocolVersion=revision, capabilities={},
                                  clientInfo={"name": "triai-template-check", "version": "1"}))
    require(init["protocolVersion"] == revision and "tools" in init["capabilities"], "handshake")
    rpc("notifications/initialized", {}, notify=True)
    tools = rpc("tools/list", {})["tools"]
    require(len(tools) == 8 and {t["name"] for t in tools} == {s["name"] for s in samples},
            "unexpected tool inventory")
    for tool in tools:
        require(tool["annotations"]["readOnlyHint"] is True, "unexpected write tool")
        definition = read_json((ROOT / "v1/tools" / (tool["name"][6:] + ".json")).read_text())
        for key in ("inputSchema", "outputSchema"):
            require(tool[key] == definition[key], f"{tool['name']} changed {key}")

    handles = {}
    for step in samples:
        name, args, expected = step["name"], step["arguments"], step["result"]
        if name == "triai_explain":
            args["subject"]["honey_id"] = handles[args["subject"]["honey_id"]]
            expected["result"]["honey_id"] = handles[expected["result"]["honey_id"]]
        result = rpc("tools/call", {"name": name, "arguments": args})
        require(result["isError"] is False, f"{name} failed")
        actual = result["structuredContent"]
        require(read_json(result["content"][0]["text"]) == actual, f"{name} text and JSON differ")
        for want, item in zip(expected.get("items", []), actual.get("items", []), strict=True):
            if "honey_id" in want:
                alias = want["honey_id"]
                handle = item["honey_id"]
                require(isinstance(handle, str) and handle and alias not in handles, "invalid handle")
                handles[alias] = want["honey_id"] = handle
        require(actual == expected, f"{name} differs from Skill sample")
    for name, args, error in (
        ("triai_context", {"workspace": "sample", "release": "missing"}, "NO_RELEASE"),
        ("triai_context", {"workspace": "other"}, "FORBIDDEN"),
        ("triai_explain", {"workspace": "sample", "release": "pinned", "view": "replay",
                           "subject": {"relation": "R18", "args": ["256", "259", "260"]}}, "FORBIDDEN"),
    ):
        result = rpc("tools/call", {"name": name, "arguments": args})
        require(result["isError"] is True and "structuredContent" not in result
                and result["content"][0]["text"] == error, "unexpected refusal")
    child.stdin.close()
    require(child.wait(timeout=5) == 0 and not child.stdout.read(), "unexpected shutdown output")


def run(directory, clients):
    require(directory.is_absolute(), "absolute --bin required")
    for name in ("triai", "triai-reader", "triai-daemon"):
        require((directory / name).is_file() and os.access(directory / name, os.X_OK), f"missing {name}")
    with tempfile.TemporaryDirectory(prefix="tri-", dir="/tmp") as tmp:
        root = Path(tmp)
        store = root / '测试 库\\目录'
        fixture(store)
        exe = root / '工具 "路径"\\triai'
        exe.symlink_to(directory / "triai")
        skill = root / "skills/triai"
        shutil.copytree(ROOT / "skills/triai", skill)
        require("](references/queries.json)" in (skill / "SKILL.md").read_text(), "missing Skill samples")
        source = (skill / "references/queries.json").read_text()
        env = {k: v for k, v in os.environ.items() if not k.startswith("TRIAI_")}
        env["HOME"] = tmp
        with program([directory / "triai-daemon"], root,
                     dict(env, TRIAI_STORE=str(store), TRIAI_WORKSPACE="sample")) as daemon:
            require(line(daemon) == "READY", "daemon not ready")
            for client in clients:
                path = root / TEMPLATES[client]
                config = preview(client, exe, store=store).merged
                path.write_text(config, encoding="utf-8")
                raw = path.read_text(encoding="utf-8")
                require(preview(client, exe, raw, store).action == "unchanged", "duplicate server")
                servers = (tomllib.loads(raw)["mcp_servers"] if client == "codex"
                           else read_json(raw)["mcpServers"])
                server = servers["triai"]
                argv = [server["command"], *server["args"]]
                require(argv == [str(exe), "mcp"] and server["env"] == {"TRIAI_STORE": str(store)},
                        "unexpected command or environment")
                require(server.get("type", "stdio") == "stdio", "unexpected transport")
                with program(argv, root, dict(env, **server["env"])) as child:
                    exchange(child, read_json(source))
                print(f"{client} template: 8 tools, 9 Skill steps, 3 refusals")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, required=True, help="absolute directory of trusted native programs")
    parser.add_argument("--client", choices=tuple(TEMPLATES), help="default: check all templates")
    args = parser.parse_args()
    run(args.bin, [args.client] if args.client else TEMPLATES)
