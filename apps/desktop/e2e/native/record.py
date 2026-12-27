"""Failure-safe trace writer for a native driver using redistributable data."""
from contextlib import contextmanager
from hashlib import sha256
import json
from pathlib import Path


class Recording:
    """One new directory per run. No test resets an existing user profile."""

    def __init__(self, folder, scenario, workspace, version, commit, screenshot):
        self.folder = Path(folder)
        self.folder.mkdir(mode=0o700, parents=True, exist_ok=False)
        (self.folder / "objects").mkdir(mode=0o700)
        self.screenshot = screenshot
        self.trace = dict(scenario=scenario, workspace=workspace, host="tauri-2", version=version,
                          commit=commit, events=[])
        self._flush()

    def save(self, data):
        digest = sha256(data).hexdigest()
        path = self.folder / "objects" / digest
        if not path.exists():
            with path.open("xb") as out:
                out.write(data)
        return digest

    def summary(self, generation, request_id, reply, package, **selection):
        """Save a pinned read reply and a separately obtained oracle package.

        No replay or source bytes are requested through the read-only bridge.
        Accept a raw native envelope, not a flattened UI projection.
        """
        with self.step("honey", capture_failure=False, **selection) as fields:
            if (set(reply) != {"id", "result"} or reply["id"] != request_id or
                    not isinstance(request_id, str) or not request_id.isascii() or
                    not request_id.isdecimal() or request_id.startswith("0") or len(request_id) > 128):
                raise ValueError("uncorrelated reply")
            data = reply["result"]
            if (set(data) != {"workspace", "release", "rule_version", "result"} or
                    data["workspace"] != self.trace["workspace"] or data["rule_version"] != "triai/1"):
                raise ValueError("foreign reply")
            summary = data["result"]
            if (set(summary) != {"view", "member", "honey_id", "relation", "args"} or
                    summary["view"] != "summary" or set(selection) - {"entity"}):
                raise ValueError("not a summary")
            fields.update(summary, release=data["release"], generation=generation,
                          request_id=request_id, package=self.save(package))

    def denied(self, release, generation, code, delivered):
        """Never archive a denied payload, even if the host unexpectedly returned one."""
        with self.step("source_denied", capture_failure=False, release=release, generation=generation) as fields:
            if code not in ("FORBIDDEN", "UNAUTHORIZED") or delivered != b"":
                raise ValueError("unauthorized delivery")
            fields.update(error=code, bytes=0)

    def _flush(self):
        temporary = self.folder / "trace.tmp"
        temporary.write_text(json.dumps(self.trace, ensure_ascii=False, indent=2), encoding="utf-8")
        temporary.replace(self.folder / "trace.json")

    @contextmanager
    def step(self, name, *, capture_failure=True, **fields):
        if "failed" in self.trace or "recording" in self.trace:
            raise RuntimeError("trace already closed")
        if {"step", "workspace"} & fields.keys():
            raise ValueError("reserved identity")
        try:
            yield fields
            if {"step", "workspace"} & fields.keys():
                raise ValueError("reserved identity")
            self.trace["events"].append(dict(fields, step=name, workspace=self.trace["workspace"]))
            self._flush()
        except BaseException:
            self.trace["failed"] = name
            try:
                self.trace["screenshot"] = self.save(self.screenshot()) if capture_failure else None
            except Exception:
                self.trace["screenshot"] = None
            self._flush()
            raise

    def finish(self, recording):
        if "failed" in self.trace or "recording" in self.trace or not recording:
            raise RuntimeError("trace incomplete or closed")
        self.trace["recording"] = self.save(recording)
        self._flush()
