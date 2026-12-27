"""Protected Linux signer adapter. The controller owns approval and key access.

An independently installed supervisor passes one connected socketpair end per
approved attempt. No artifact, command line or checkout supplies a key path.
The only stdout on success is the verified detached signature.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import struct
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from sign.linux.manifest import bounded, linux_builds, manifest
from sign.platform_common import fields, require, sha, text
from trust import actions, isolation
from verify_artifacts import unique_object


def external(path, root, limit):
    require(path.is_absolute() and path.resolve(strict=True) == path
            and root not in path.parents, "external trust input required")
    return bounded(path, limit)


def exchange(fd, raw):
    # The trusted parent creates the socketpair before starting this process.
    # It retains the peer, consumes the approval once, and closes after signing.
    require(sys.platform == "linux" and fd >= 3, "missing controller channel")
    with socket.socket(fileno=fd) as channel:
        require(channel.family == socket.AF_UNIX and channel.type == socket.SOCK_SEQPACKET
                and channel.getsockname() in ("", b"") and channel.getpeername() in ("", b""),
                "expected private socketpair")
        cred = struct.Struct("iII")
        pid, uid, _ = cred.unpack(channel.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, cred.size))
        require(pid > 1 and pid == os.getppid() and uid == os.geteuid(), "unexpected controller")
        channel.settimeout(30)
        require(channel.send(raw) == len(raw), "incomplete signing request")
        channel.shutdown(socket.SHUT_WR)
        signature, _, flags, _ = channel.recvmsg(65)
        require(len(signature) == 64 and not flags & (socket.MSG_TRUNC | socket.MSG_CTRUNC)
                and channel.recv(1) == b"", "invalid signature response")
        return signature


def issue(args):
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

    root = args.root.resolve(strict=True)
    require(args.root == root, "expected absolute input directory")
    raw = external(args.approval, root, 65536)
    require(hashlib.sha256(raw).hexdigest() == sha(args.approval_sha256), "untrusted approval")
    record = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
    fields(record, ["schema", "approval_id", "commit", "version", "run_id", "attempt",
                    "internal_builds_sha256", "manifest_sha256", "identity", "actions_policy_sha256"])
    require(record["schema"] == "triai-linux-signing/1"
            and text(record["approval_id"]) == text(args.approval_id), "wrong approval")
    key = external(args.public_key, root, 32)
    require(len(key) == 32 and hashlib.sha256(key).hexdigest() == sha(args.fingerprint)
            == record["identity"], "wrong signing identity")
    verifier = Ed25519PublicKey.from_public_bytes(key)
    pins = external(args.actions_policy, root, 65536)
    require(hashlib.sha256(pins).hexdigest() == sha(record["actions_policy_sha256"]),
            "untrusted Actions policy")
    actions.audit(root, args.policy, args.actions_policy, int(time.time()))
    require(external(args.actions_policy, root, 65536) == pins, "Actions policy changed")
    actions_claims = json.loads(pins, object_pairs_hook=unique_object)
    policy = isolation.bound(args.policy, actions_claims["policy_sha256"])
    for field in ("approval_id", "commit", "version", "run_id", "attempt"):
        isolation.equal(record[field], policy[field])
    isolation.equal(record["internal_builds_sha256"], policy["internal_sha256"])
    entries = linux_builds(root, record["commit"], record["version"], record["run_id"],
                           record["attempt"], record["internal_builds_sha256"], stage="internal",
                           deb_name=args.deb_name, appimage_name=args.appimage_name)
    data = manifest(entries)
    require(hashlib.sha256(data).hexdigest() == sha(record["manifest_sha256"]),
            "manifest does not match approval")
    for claims in (policy, actions_claims):
        isolation.fresh(claims["issued_at"], claims["expires_at"], int(time.time()))
    signature = exchange(args.signer_fd, data)
    verifier.verify(signature, data)
    return signature


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--approval", type=Path, required=True)
    parser.add_argument("--approval-id", required=True)
    parser.add_argument("--approval-sha256", required=True)
    parser.add_argument("--policy", type=Path, required=True)
    parser.add_argument("--actions-policy", type=Path, required=True)
    parser.add_argument("--public-key", type=Path, required=True)
    parser.add_argument("--fingerprint", required=True)
    parser.add_argument("--signer-fd", type=int, required=True)
    parser.add_argument("--deb-name")
    parser.add_argument("--appimage-name")
    args = parser.parse_args()
    try:
        require(not sys.stdout.isatty(), "binary output required")
        sys.stdout.buffer.write(issue(args))
        sys.stdout.buffer.flush()
    except Exception:
        # Never expose the controller channel, approval data or backend errors.
        print("Linux signing refused", file=sys.stderr)
        return 3
    return 0


if __name__ == "__main__":
    sys.exit(main())
