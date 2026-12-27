"""Read an already signed thin reader on a trusted, read-only macOS build host.

python3 -I -B tools/release/sign/macos/reader_pin.py /absolute/triai-reader --team TEAMID1234

Supply the expected Team ID from an independent build policy. The JSON record
describes these exact signed bytes, not a signing approval or a notary ticket.
"""
import argparse
import json
from pathlib import Path
import platform
import re
import struct
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from macos.host_preflight import inspect_image
from sign.macos.inspect_bundle import READER_ID, native
from sign.platform_common import require
from verify_artifacts import digest, snapshot

TARGETS = {"arm64": "aarch64-apple-darwin", "x86_64": "x86_64-apple-darwin"}
CODESIGN = "/usr/bin/codesign"


def field(lines, name):
    prefix = name + "="
    matches = [line[len(prefix):] for line in lines if line.startswith(prefix)]
    require(len(matches) == 1, "missing or ambiguous signing field")
    return matches[0]


def reader_pin(reader, team, target=None):
    arch = platform.machine()
    require(sys.platform == "darwin" and arch in TARGETS, "native macOS required")
    require(target is None or target == TARGETS[arch], "wrong build architecture")
    require(re.fullmatch(r"[A-Z0-9]{10}", team), "invalid independent Team ID")
    require(reader.is_absolute() and reader.resolve(strict=True) == reader
            and str(reader).isprintable(), "unsafe reader path")
    before = snapshot(reader)
    meta = reader.lstat()
    require(meta.st_nlink == 1 and meta.st_mode & 0o100 and not meta.st_mode & 0o6022,
            "unsafe reader permissions")
    image = inspect_image(reader, TARGETS[arch], 14 << 16)
    require(image["kind"] == "executable" and not image["rpaths"], "unexpected reader image")
    require(snapshot(reader) == before, "reader changed")

    # Ask Security.framework to enforce the Developer ID Application chain
    # and leaf OU. Display strings by themselves do not authenticate a signer.
    requirement = (
        f'identifier "{READER_ID}" and anchor apple generic '
        'and certificate 1[field.1.2.840.113635.100.6.2.6] exists '
        'and certificate leaf[field.1.2.840.113635.100.6.1.13] exists '
        f'and certificate leaf[subject.OU] = "{team}"'
    )
    native(CODESIGN, "--verify", "--strict", "--all-architectures",
           "-R=" + requirement, str(reader))
    require(snapshot(reader) == before, "reader changed during verification")
    stdout, stderr = native(CODESIGN, "--display", "--architecture", arch,
                            "--verbose=4", str(reader))
    lines = (stdout + b"\n" + stderr).decode("utf-8").splitlines()
    require(field(lines, "TeamIdentifier") == team and field(lines, "Identifier") == READER_ID,
            "reader identity mismatch")
    cdhash = field(lines, "CDHash")
    require(re.fullmatch(r"[0-9a-f]{40}", cdhash), "invalid reader CDHash")
    require(reader.resolve(strict=True) == reader and digest(reader) == image["sha256"]
            and snapshot(reader) == before, "reader changed during inspection")
    return dict(target=TARGETS[arch], cdhash=cdhash, sha256=image["sha256"],
                team=team, identifier=READER_ID)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reader", type=Path)
    parser.add_argument("--team", required=True)
    parser.add_argument("--target", choices=TARGETS.values())
    args = parser.parse_args()
    try:
        record = reader_pin(args.reader, args.team, args.target)
    except (OSError, ValueError, RuntimeError, struct.error, subprocess.SubprocessError):
        print("Signed macOS reader verification failed. No pin emitted.", file=sys.stderr)
        return 3
    print(json.dumps(record, separators=(",", ":"), sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
