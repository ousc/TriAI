"""Offline rehearsal against a protected tag checkout. Uses synthetic bytes only."""
import argparse
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from gate import Candidate, REPORTS, digest, require
from verify_artifacts import EXPECTED


def fixtures(candidate, frozen):
    """Populate a private temporary directory. This creates NO signing evidence."""
    final = candidate.root / "final"
    installers = final / "installers"
    reports = candidate.root / "reports"
    installers.mkdir(parents=True)
    reports.mkdir()
    candidate.store.mkdir()
    rows = []
    for target, suffix in sorted(EXPECTED):
        path = installers / ("DEMO-" + target + suffix)
        path.write_bytes(b"NOT AN INSTALLER\n" + target.encode() + suffix.encode())
        rows.append(dict(commit=frozen["commit"], version=frozen["version"], target=target,
                         name=path.name, size=path.stat().st_size, sha256=digest(path)))
    builds = [dict(row, run_id=candidate.run_id, attempt=candidate.attempt, artifact_id=i, stage="final")
              for i, row in enumerate(rows, 1)]
    for name, data in (("inventory", rows), ("builds", builds)):
        (final / (name + ".json")).write_bytes(json.dumps(data, sort_keys=True).encode())
    for idx, kind in enumerate(REPORTS, 101):
        log = reports / (kind + ".log")
        log.write_bytes(b"SYNTHETIC REHEARSAL ONLY\n" + kind.encode())
        item = dict(commit=frozen["commit"], tag=candidate.tag, run_id=candidate.run_id,
                    attempt=candidate.attempt, builds=digest(final / "builds.json"),
                    inventory=digest(final / "inventory.json"), sha256=digest(log),
                    status="passed", kind=kind, artifact_id=idx)
        (reports / (kind + ".json")).write_bytes(json.dumps(item, sort_keys=True).encode())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("commit")
    parser.add_argument("run", type=int)
    parser.add_argument("attempt", type=int)
    parser.add_argument("--protected", required=True, choices=["true"])
    parser.add_argument("--expected", help="rehearsal identity from the previously approved job")
    args = parser.parse_args()
    repo = Path.cwd()

    def metadata():
        def ref(name):
            return subprocess.check_output(["git", "--no-replace-objects", "rev-parse", "--verify", name],
                                           text=True).strip()
        tag = "refs/tags/" + args.tag
        # There is deliberately no remote distribution state in this drill.
        return dict(protected=True, ref=tag, oid=ref(tag), main=ref("refs/remotes/origin/main"), published=[])

    with TemporaryDirectory() as temp:
        root = Path(temp)
        candidate = Candidate(repo, args.tag, args.run, args.attempt, root, root / "isolated")
        state = candidate.freeze(metadata)
        require(state["commit"] == args.commit, "tag does not match the checked commit")
        fixtures(candidate, state)
        identity = candidate.stage(metadata, state)
        if args.expected is not None:
            require(identity == args.expected, "reviewed input changed")
            candidate.confirm(metadata, state, lambda: dict(identity=args.expected, decision="approve"))
            require(candidate.available(), "local transition failed")
            candidate.stop("startup")
            require(not candidate.available(), "simulated distribution still enabled")
        print(identity)
