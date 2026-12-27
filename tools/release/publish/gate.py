"""A strict local draft store for isolated drills. No API client, tokens or public release."""

from dataclasses import dataclass
from hashlib import sha256
import json
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_identity import check, load
from candidate.check import inspect, require
from verify_artifacts import digest, verify

REPORTS = ("checks", "performance", "trust", "installation", "licenses", "guide", "recovery", "rollback")


def fingerprint(value):
    raw = json.dumps(value, sort_keys=True, separators=(",", ":")).encode()
    return sha256(raw).hexdigest()


def copy_new(source, destination):
    require(source.is_file() and not source.is_symlink(), "expected regular asset")
    with source.open("rb") as original, destination.open("xb") as copy:
        shutil.copyfileobj(original, copy, 1024 * 1024)


def trial_copy(archive, trusted_digest, destination, validate):
    """Copy an archive to a fresh directory. Never switch the live workspace."""
    destination.mkdir(mode=0o700)
    trial = destination / "archive"
    copy_new(archive, trial)
    require(digest(trial) == trusted_digest, "corrupt backup")
    require(validate(trial) is True, "replay failed")
    require(digest(trial) == trusted_digest, "archive changed during replay")
    return trial


def evidence(root, candidate, run_id, attempt):
    final = root / "final"
    check(root, "final", candidate["commit"], candidate["version"], run_id, attempt)
    manifest = final / "inventory.json"
    inventory = load(manifest)
    receipt = dict(commit=candidate["commit"], tag=candidate["tag"], run_id=run_id,
                   attempt=attempt, inventory=digest(manifest), builds=digest(final / "builds.json"))
    reports = root / "reports"
    require(reports.is_dir() and not reports.is_symlink(), "no reports")
    ids = {record["artifact_id"] for record in load(final / "builds.json")}
    records = {}
    for kind in REPORTS:
        path = reports / (kind + ".log")
        require(path.is_file() and not path.is_symlink() and path.stat().st_size > 0,
                "missing evidence for " + kind)
        record = load(reports / (kind + ".json"))
        artifact = record.get("artifact_id")
        require(type(artifact) is int and artifact > 0 and artifact not in ids, "invalid evidence ID")
        ids.add(artifact)
        expected = dict(receipt, kind=kind, artifact_id=artifact, sha256=digest(path), status="passed")
        require(fingerprint(record) == fingerprint(expected), "unbound or failed report: " + kind)
        records[kind] = expected
    assets = {row["name"]: row["sha256"] for row in inventory}
    assets["inventory.json"] = receipt["inventory"]
    identity = dict(candidate=candidate, run=receipt, reports=records)
    return assets, fingerprint(identity)


@dataclass(frozen=True)
class Candidate:
    repo: Path
    tag: str
    run_id: int
    attempt: int
    root: Path
    store: Path

    def freeze(self, metadata):
        return inspect(self.repo, self.tag, metadata())

    def review(self, metadata, frozen):
        live = inspect(self.repo, self.tag, metadata(), frozen)
        return evidence(self.root, live, self.run_id, self.attempt)

    def stage(self, metadata, frozen):
        assets, identity = self.review(metadata, frozen)
        require(self.store.is_dir() and not self.store.is_symlink(), "invalid draft store")
        destination = self.store / frozen["tag"]
        # A failed stage leaves a reserved, non-distributable version for investigation.
        destination.mkdir(mode=0o700)
        with (destination / "candidate.json").open("x", encoding="utf-8") as stream:
            json.dump({"identity": identity, "assets": assets}, stream, sort_keys=True)
        remote = destination / "assets"
        remote.mkdir()
        for name in assets:
            source = self.root / "final"
            if name != "inventory.json":
                source = source / "installers"
            copy_new(source / name, remote / name)
        return identity

    def confirm(self, metadata, frozen, approval):
        expected, identity = self.review(metadata, frozen)
        destination = self.store / self.tag
        remote = destination / "assets"
        require(not destination.is_symlink() and not remote.is_symlink(), "unsafe draft")
        require(load(destination / "candidate.json") == {"identity": identity, "assets": expected},
                "candidate changed")
        require(not (destination / "stopped.json").exists(), "distribution suspended")
        require({p.name for p in remote.iterdir()} == set(expected), "draft asset set changed")
        with TemporaryDirectory() as temp:
            paths = Path(temp)
            installers = paths / "installers"
            installers.mkdir()
            for name, checksum in expected.items():
                local = (paths if name == "inventory.json" else installers) / name
                copy_new(remote / name, local)
                require(digest(local) == checksum, "download mismatch: " + name)
            verify(paths / "inventory.json", installers, frozen["commit"], frozen["version"])
        # A protected environment supplies the final decision, never the artifact.
        decision = approval()
        require(decision == {"identity": identity, "decision": "approve"}, "approval missing or stale")
        require(self.review(metadata, frozen) == (expected, identity), "candidate changed after review")
        require(not destination.is_symlink() and not remote.is_symlink()
                and load(destination / "candidate.json") == {"identity": identity, "assets": expected}
                and {p.name for p in remote.iterdir()} == set(expected)
                and all(not p.is_symlink() and p.is_file() and digest(p) == expected[p.name]
                        for p in remote.iterdir()), "draft changed after approval")
        require(not (destination / "stopped.json").exists(), "distribution suspended")
        # Only this local marker simulates the visibility switch. Do not create
        # a GitHub release or invoke a remotely writable transport.
        with (destination / "rehearsal-visible.json").open("x", encoding="utf-8") as stream:
            json.dump({"identity": identity, "run": self.run_id, "attempt": self.attempt}, stream)
        return identity

    def stop(self, reason):
        require(reason in {"startup", "integrity", "recovery"}, "unknown failure class")
        # Preserve every artifact and the original marker, even on first release.
        destination = self.store / self.tag
        require(destination.is_dir() and not destination.is_symlink(), "missing candidate")
        with (destination / "stopped.json").open("x", encoding="utf-8") as stream:
            json.dump({"reason": reason, "run": self.run_id, "attempt": self.attempt}, stream)

    def available(self):
        destination = self.store / self.tag
        return ((destination / "rehearsal-visible.json").is_file()
                and not (destination / "stopped.json").exists())
