"""Offline acceptance checks for externally recorded native runs.

Only the operator supplies the path of the trusted triAI executable. Records
contain opaque IDs and digests, never executable names or filesystem paths.
"""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[4]


class Rejected(ValueError):
    pass


def require(condition, step):
    if not condition:
        raise Rejected(step)


def unique(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate JSON field")
    return result


def decode(data):
    return json.loads(data, object_pairs_hook=unique)


def identifier(value):
    require(isinstance(value, str) and bool(value.strip()), "missing identity")
    return value


def nat(value):
    require(isinstance(value, str) and re.fullmatch(r"0|[1-9][0-9]*", value), "invalid decimal ID")
    return int(value)


def commit(value):
    require(re.fullmatch(r"[0-9a-f]{40}(?:[0-9a-f]{24})?", identifier(value)), "invalid commit")
    return value


def summary_identity(workspace, event):
    require(set(event) <= {"step", "workspace", "release", "entity", "generation", "request_id",
                           "package", "view", "member", "honey_id", "relation", "args"},
            "unexpected summary field")
    require(event["view"] == "summary" and type(event["member"]) is bool and
            isinstance(event["args"], list), "invalid summary")
    require(re.fullmatch(r"[1-9][0-9]{0,127}", identifier(event["request_id"])), "request identity")
    identifier(event["generation"])
    # Mirror reader/wire.rs::handle. This ID addresses an atom, not the archive.
    args = [nat(a) for a in event["args"]]
    key = [workspace, identifier(event["release"]), identifier(event["relation"]), args]
    canonical = json.dumps(key, ensure_ascii=False, separators=(",", ":")).encode()
    require(sha256(canonical).hexdigest() == event["honey_id"], "foreign honey handle")
    return args


class Capture:
    def __init__(self, folder, cli, scenario):
        self.folder = folder.resolve()
        self.cli = cli.resolve()
        trace = decode((self.folder / "trace.json").read_bytes())
        require("failed" not in trace, "failed native run")
        require(trace["scenario"] == scenario and trace["host"] == "tauri-2", "not the requested native run")
        self.workspace = identifier(trace["workspace"])
        self.version = identifier(trace["version"])
        self.commit = commit(trace["commit"])
        self.steps = trace["events"]
        self.position = 0
        self.artifact(trace["recording"])
        require(self.cli.is_file(), "trusted offline CLI unavailable")

    def artifact(self, digest):
        require(re.fullmatch("[0-9a-f]{64}", digest), "invalid artifact identity")
        path = self.folder / "objects" / digest
        require(path.resolve() == path and path.is_file(), "missing or redirected artifact")
        h = sha256()
        with path.open("rb") as stream:
            for block in iter(lambda: stream.read(1 << 20), b""):
                h.update(block)
        require(h.hexdigest() == digest and path.stat().st_size > 0, "artifact mismatch")
        return path

    def take(self, step, release=None):
        require(self.position < len(self.steps), "missing step: " + step)
        event = self.steps[self.position]
        self.position += 1
        require(event["step"] == step and event["workspace"] == self.workspace, "unexpected step: " + step)
        if release is not None:
            require(event["release"] == release, "release changed: " + step)
        return event

    def offline(self, *args):
        process = subprocess.run([str(self.cli), "offline", *map(str, args)],
                                 capture_output=True, timeout=90, check=False)
        require(process.returncode == 0, "offline CLI rejected " + args[0])
        return process.stdout.rstrip(b"\r\n")

    def explain(self, package, release, rule, args):
        data = self.offline("explain", package, release, rule, json.dumps(args))
        projection = decode(data)["projection"]
        require((projection["release"], projection["rule"], projection["args"]) ==
                (release, rule, args), "query binding")
        return data, projection["member"]

    def honey(self, event):
        args = summary_identity(self.workspace, event)
        package = self.artifact(event["package"])
        expected, answer = self.explain(package, event["release"], event["relation"], args)
        require(answer is event["member"], "summary differs from release projection")
        return decode(expected)["projection"]

    def replay(self, event, detail):
        require(set(event) <= {"step", "workspace", "release", "view", "honey_id", "honey", "reader"}
                and event["view"] == "replay" and event["honey_id"] == detail["honey_id"] and
                identifier(event["reader"]) != detail["generation"], "independent replay required")
        honey = self.artifact(event["honey"])
        expected, answer = self.explain(self.artifact(detail["package"]), detail["release"],
                                        detail["relation"], [nat(a) for a in detail["args"]])
        require(expected == honey.read_bytes(), "export differs from release projection")
        require(answer is detail["member"] and decode(self.offline("replay", honey)) is answer,
                "replay differs from UI")

    def finish(self):
        require(self.position == len(self.steps), "unexpected trailing steps")


def verify_desktop(run):
    start = run.take("empty")
    require(start["repositories"] == [] and start["release"] is None, "not a clean profile")
    failure = run.take("bad_binding")
    require(failure["error"] and failure["release"] is None, "bad binding published")
    fixed = run.take("binding_saved")
    commit(fixed["commit"])
    published = run.take("published")
    release = identifier(published["release"])
    require(published["commit"] == fixed["commit"], "unexpected revision")
    search = run.take("search", release)
    location = run.take("declaration", release)
    generation = identifier(search["generation"])
    require(identifier(search["entity"]) == location["entity"] and
            location["generation"] == generation, "cross-view identity")
    detail = run.take("honey", release)
    require(detail["generation"] == generation and detail["entity"] == location["entity"] and
            detail["entity"] in detail["args"] and detail["member"] is True, "wrong declaration")
    run.honey(detail)
    closed = run.take("window_closed", release)
    require(closed["generation"] == generation and closed["event"] in ("Destroyed", "Exit"),
            "unconfirmed window close")
    background = run.take("service_read", release)
    run.replay(background, detail)
    reopened = run.take("reopened", release)
    fresh = identifier(reopened["generation"])
    require(fresh not in (generation, background["reader"]), "reader reused")
    revoked = run.take("revoked", release)
    require(revoked["generation"] == fresh and revoked["content_visible"] is False,
            "revoked content visible")
    denied = run.take("source_denied", release)
    require(set(denied) == {"step", "workspace", "release", "generation", "error", "bytes"} and
            denied["generation"] == fresh and denied["error"] in ("FORBIDDEN", "UNAUTHORIZED") and
            type(denied["bytes"]) is int and denied["bytes"] == 0,
            "unauthorized delivery")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("scenario", choices=["desktop", "first-run", "rebuild-review"])
    parser.add_argument("folder", type=Path)
    parser.add_argument("--cli", type=Path, required=True)
    args = parser.parse_args()
    try:
        run = Capture(args.folder, args.cli, args.scenario)
        if args.scenario == "desktop":
            verify_desktop(run)
        else:
            import runpy
            module = ROOT / "tests" / "scenarios" / args.scenario / "verify.py"
            runpy.run_path(str(module))["verify"](run)
        run.finish()
    except (OSError, ValueError, KeyError, TypeError, IndexError, subprocess.TimeoutExpired) as error:
        reason = str(error) if isinstance(error, Rejected) else type(error).__name__
        print("Rejected:", reason, file=sys.stderr)
        return 1
    print("Checked capture:", args.scenario, run.version, run.commit, run.position, "events")
    return 0


if __name__ == "__main__":
    # Loaded scenarios import this module once, even when invoked as a script.
    sys.modules["desktop_capture"] = sys.modules[__name__]
    sys.exit(main())
