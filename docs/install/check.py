"""Validate the installation guide without evaluating Markdown as shell code."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import select
import shlex
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def examples():
    guide = (HERE / "README.md").read_text(encoding="utf-8")
    for link in re.findall(r"\]\((\.[^)]+)\)", guide):
        require((HERE / link.split("#")[0]).exists(), f"missing link {link}")
    fixture = (HERE / "../../fixtures/packages/minimal.json").read_bytes().strip()
    [raw] = re.findall(r"""printf '%s' '([^']+)' > initial.json""", guide)
    require(raw.encode() == fixture, "initial.json differs from the fixture")
    require(json.dumps(json.loads(raw), separators=(",", ":")) == raw, "unexpected JSON encoding")
    [template] = re.findall(r"""printf '(\{.*\})\\n' .* > policy.json""", guide)
    digest = hashlib.sha256(fixture).hexdigest()
    policy = json.loads(template % digest)
    require(policy == {"workspace": "fixture", "replay": False, "approved": {"demo": digest}},
            "unexpected demo permissions")
    calls = [shlex.split(line)[1:] for line in guide.splitlines()
             if line.startswith('"$TRIAI_EXE" ') and " --json " in line]
    require([args[:2] for args in calls] == [[op, "--json"] for op in
            ("context", "query", "explain", "context")], "CLI examples changed")
    require(calls[0] == calls[-1], "shutdown check uses different arguments")
    context, query, explain, _ = [json.loads(payload) for _, _, payload in calls]
    require(context == {}, "initial context should be unbound")
    common = {"workspace": "fixture", "release": "demo"}
    atom = ["atom", "R01", "0", "0", "1"]
    require(query == {**common, "request": {"op": "ask", "query": atom}}, "query drift")
    require(explain == {**common, "subject": {"relation": atom[1], "args": atom[2:]},
                        "view": "summary"}, "summary drift")
    return fixture, policy, calls


def smoke(directory, fixture, policy, calls):
    require(directory.is_absolute(), "use an absolute binary directory")
    exe, daemon, reader = [directory / name for name in ("triai", "triai-daemon", "triai-reader")]
    for binary in (exe, daemon, reader):
        require(binary.is_file() and os.access(binary, os.X_OK), f"missing program {binary}")
    with tempfile.TemporaryDirectory(prefix="tri-demo-", dir="/tmp") as store:
        for name, data in (("initial.json", fixture), ("policy.json", json.dumps(policy).encode())):
            path = Path(store) / name
            path.write_bytes(data)
            path.chmod(0o600)
        env = dict(os.environ, TRIAI_STORE=store, TRIAI_WORKSPACE="fixture")

        def cli(args, expected=None, *, library=store):
            reply = subprocess.run([exe, *args], cwd=store, env=dict(env, TRIAI_STORE=library),
                                   stdin=subprocess.DEVNULL,
                                   capture_output=True, text=True, timeout=35)
            if expected:
                require(reply.returncode != 0 and reply.stderr.strip() == expected
                        and not reply.stdout, f"{args[0]} expected {expected}")
            else:
                reply.check_returncode()
                return reply.stdout

        require(cli(["version"]).startswith("triAI "), "version")
        require(cli(["self-check"]).startswith("OK:"), "self-check")
        with subprocess.Popen([daemon], cwd=store, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE) as host:
            try:
                require(select.select([host.stdout], [], [], 35)[0]
                        and os.read(host.stdout.fileno(), 64) == b"READY\n", "daemon not ready")
                missing = Path(store) / "wrong-store"
                cli(calls[0], "UNAVAILABLE", library=str(missing))
                require(not missing.exists(), "a failed query created a new library")
                cli(["context", "--json", '{"workspace":"unapproved"}'], "FORBIDDEN")
                cli(["context", "--json", '{"workspace":"fixture","release":"unavailable"}'], "NO_RELEASE")
                ctx, answer, summary = [json.loads(cli(args)) for args in calls[:3]]
                for out in (ctx, answer, summary):
                    require(out["workspace"] == "fixture" and out["release"] == "demo", "pin changed")
                require(ctx["rule_version"] == "triai/1", "unexpected rules")
                require(answer["result"]["member"] is False and summary["result"]["member"] is False,
                        "expected negative membership")
                replay = dict(json.loads(calls[2][-1]), view="replay")
                cli(["explain", "--json", json.dumps(replay)], "FORBIDDEN")
                require(json.loads(cli(calls[1])) == answer, "access refusal changed the pinned query")
                require(json.loads((Path(store) / "policy.json").read_bytes()) == policy, "policy changed")
            finally:
                host.terminate()
                try:
                    host.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    host.kill()
                    host.wait()
        cli(calls[-1], "UNAVAILABLE")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, help="run native Linux CLI and daemon against a private demo")
    args = parser.parse_args()
    data = examples()
    if args.bin:
        smoke(args.bin, *data)
        print("native CLI demo passed")
    else:
        print("installation examples match fixture")
