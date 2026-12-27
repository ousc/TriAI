"""Emit a Linux manifest or verify an existing detached Ed25519 signature.

No signing operations, environment attestations, approvals or publication.
Run from an independently provisioned, read-only verification environment.
"""
import argparse
from base64 import b64encode
from hashlib import sha256
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from build_identity import check, load
from sign.linux.checks import TARGET, verify_manifest, verify_result
from sign.platform_common import INVENTORY, group, require, sha
from verify_artifacts import digest, snapshot, validate_rows


def linux_builds(root, commit, version, run_id, attempt, builds_sha256, *, stage="final",
                 deb_name=None, appimage_name=None):
    """Check one immutable stage before projecting its Linux pair."""
    sha(builds_sha256)
    require(stage in ("internal", "final"), "unexpected stage")
    folder = root / stage
    snapshot(root, folder=True)
    snapshot(folder, folder=True)
    source = folder / "builds.json"
    before = snapshot(source)
    require(before[2] <= 65536 and source.stat().st_nlink == 1, "unsafe build record")
    require(digest(source) == builds_sha256, "unexpected build records")
    check(root, stage, commit, version, run_id, attempt)
    records = load(source)
    require(snapshot(source) == before, "build records changed")
    for row in records:
        require((folder / "installers" / row["name"]).stat().st_nlink == 1, "linked installer")
    if stage == "internal":
        # Detached signatures leave the packages untouched. Only their
        # destination basenames may change. Never predict final artifact IDs.
        names = {".deb": deb_name, ".AppImage": appimage_name}
        rows = [{key: row[key] for key in INVENTORY} for row in records]
        for row in rows:
            if row["target"] == TARGET:
                suffix = Path(row["name"]).suffix
                name = names[suffix]
                if name is not None:
                    require(Path(name).suffix == suffix, "installer format changed")
                    row["name"] = name
        validate_rows(rows, commit, version)
        builds = [row for row in rows if row["target"] == TARGET]
    else:
        require(deb_name is None and appimage_name is None, "cannot rename final builds")
        builds = [row for row in records if row["target"] == TARGET]
        group(builds, {(TARGET, ".deb"), (TARGET, ".AppImage")})
    return sorted(builds, key=lambda b: b["name"])


def manifest(builds):
    rows = [{key: row[key] for key in INVENTORY} for row in builds]
    raw = (json.dumps(rows, sort_keys=True, ensure_ascii=False, separators=(",", ":")) + "\n").encode()
    verify_manifest(raw, builds)
    return raw


def bounded(path, limit):
    before = snapshot(path)
    require(0 < before[2] <= limit and path.stat().st_nlink == 1, "invalid verifier input")
    with path.open("rb") as stream:
        raw = stream.read(limit + 1)
    require(len(raw) == before[2] and snapshot(path) == before, "verifier input changed")
    return raw


def verify_detached(root, builds, signed, signature, public_key, fingerprint):
    # Only the isolated verifier needs this preinstalled dependency.
    from cryptography.exceptions import InvalidSignature, UnsupportedAlgorithm
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

    require(root.resolve() not in public_key.resolve().parents, "external public key required")
    key = bounded(public_key, 32)
    require(len(key) == 32 and sha256(key).hexdigest() == sha(fingerprint), "untrusted public key")
    raw = bounded(signed, 65536)
    detached = bounded(signature, 64)
    require(len(detached) == 64, "invalid signature length")
    try:
        Ed25519PublicKey.from_public_bytes(key).verify(detached, raw)
    except (InvalidSignature, UnsupportedAlgorithm) as exc:
        raise ValueError("detached signature rejected") from exc
    # Parse only the bytes verified above. Do not normalize a pre-existing
    # signed manifest or re-open it to construct a different report.
    result = dict(manifest_base64=b64encode(raw).decode("ascii"),
                  signature_sha256=sha256(detached).hexdigest(),
                  verified_manifest_sha256=sha256(raw).hexdigest(),
                  verified_key=fingerprint, valid=True)
    verify_result(result, builds, fingerprint)
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for command in ("prepare", "verify"):
        sub = commands.add_parser(command)
        sub.add_argument("root", type=Path)
        sub.add_argument("commit")
        sub.add_argument("version")
        sub.add_argument("run_id", type=int)
        sub.add_argument("attempt", type=int)
        sub.add_argument("--builds-sha256", required=True)
        if command == "prepare":
            sub.add_argument("--deb-name")
            sub.add_argument("--appimage-name")
        else:
            sub.add_argument("--manifest", type=Path, required=True)
            sub.add_argument("--signature", type=Path, required=True)
            sub.add_argument("--public-key", type=Path, required=True)
            sub.add_argument("--fingerprint", required=True)
    args = parser.parse_args(argv)
    try:
        inputs = (args.root, args.commit, args.version, args.run_id, args.attempt, args.builds_sha256)
        if args.command == "prepare":
            builds = linux_builds(*inputs, stage="internal", deb_name=args.deb_name,
                                  appimage_name=args.appimage_name)
            output = manifest(builds)
        else:
            builds = linux_builds(*inputs, stage="final")
            result = verify_detached(args.root, builds, args.manifest, args.signature,
                                     args.public_key, args.fingerprint)
            output = (json.dumps(result, sort_keys=True, separators=(",", ":")) + "\n").encode()
    except (OSError, ImportError, ValueError, KeyError, TypeError, RecursionError):
        print("Linux manifest blocked. No publication authorized.", file=sys.stderr)
        return 3
    sys.stdout.buffer.write(output)
    return 0


if __name__ == "__main__":
    sys.exit(main())
