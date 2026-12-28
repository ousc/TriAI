"""Sign or verify a complete, locally collected TriAI installer set."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import tempfile

from build_identity import bind, load
from verify_artifacts import snapshot, verify


def fingerprint(value):
    value = value.upper()
    if not re.fullmatch(r"[A-F0-9]{40}", value):
        raise ValueError("expected a full OpenPGP primary key fingerprint")
    return value


def sums(args):
    folder = args.root / "internal"
    snapshot(args.root, folder=True)
    snapshot(folder, folder=True)
    rows = verify(folder / "inventory.json", folder / "installers", args.commit, args.version)
    bind(rows, load(folder / "builds.json"), "internal", args.run_id, args.attempt)
    lines = [f"# TriAI {args.version} {args.commit} run {args.run_id} attempt {args.attempt}"]
    for row in sorted(rows, key=lambda r: r["name"]):
        name = row["name"]
        if name != f'triai-internal-{args.version}-{row["target"]}{Path(name).suffix}':
            raise ValueError("unexpected installer filename")
        lines.append(f'{row["sha256"]}  {name}')
    return ("\n".join(lines) + "\n").encode("ascii")


def verify_signature(key, data, signature):
    with tempfile.TemporaryDirectory() as tmp:
        sig = Path(tmp) / "SHA256SUMS.asc"
        sig.write_bytes(signature)
        status = subprocess.run(["gpg", "--batch", "--no-auto-key-retrieve", "--status-fd=1",
                                 "--verify", str(sig), "-"], input=data,
                                stdout=subprocess.PIPE, check=True).stdout.splitlines()
    records = [line.split()[1:] for line in status if line.startswith(b"[GNUPG:] ")]
    valid = [row for row in records if row[0] == b"VALIDSIG"]
    if (len(valid) != 1 or valid[0][-1] != key.encode("ascii")
            or any(row[0] in {b"EXPKEYSIG", b"EXPSIG", b"REVKEYSIG", b"BADSIG", b"ERRSIG"}
                   for row in records)):
        raise ValueError("signature does not match the trusted primary key")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["sign", "verify"])
    parser.add_argument("root", type=Path)
    parser.add_argument("commit")
    parser.add_argument("version")
    parser.add_argument("run_id", type=int)
    parser.add_argument("attempt", type=int)
    parser.add_argument("--fingerprint", type=fingerprint)
    args = parser.parse_args()
    if args.action == "sign" and ("GITHUB_ACTIONS" in os.environ or "CI" in os.environ):
        parser.error("signing is local only")
    if args.action == "verify" and not args.fingerprint:
        parser.error("verification requires an independently trusted --fingerprint")
    key = args.fingerprint or fingerprint(subprocess.check_output(
        ["git", "config", "--local", "--get", "triai.gpgFingerprint"],
        cwd=Path(__file__).resolve().parents[2], text=True).strip())
    data = sums(args)
    destination = args.root / "internal" / "checksums"
    if args.action == "verify":
        snapshot(destination, folder=True)
        message, sig = destination / "SHA256SUMS", destination / "SHA256SUMS.asc"
        if (snapshot(message)[2] != len(data) or snapshot(sig)[2] > 65536
                or message.read_bytes() != data):
            raise ValueError("unexpected checksum manifest")
        verify_signature(key, data, sig.read_bytes())
        return
    if destination.exists() or destination.is_symlink():
        raise FileExistsError(destination)
    signature = subprocess.run(["gpg", "--local-user", key, "--armor", "--detach-sign",
                                "--output", "-", "-"], input=data,
                               stdout=subprocess.PIPE, check=True).stdout
    verify_signature(key, data, signature)
    if sums(args) != data:
        raise ValueError("installer inputs changed while signing")
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        staged = Path(tmp) / "checksums"
        staged.mkdir()
        (staged / "SHA256SUMS").write_bytes(data)
        (staged / "SHA256SUMS.asc").write_bytes(signature)
        staged.rename(destination)


if __name__ == "__main__":
    main()
