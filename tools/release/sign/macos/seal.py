"""Protected-host adapter. Import only from an independently reviewed tool tree.

No command-line entry point, credential discovery, build, mount or submission.
The trusted controller must issue a fresh approval for each stage and consume
the operation in its own one-use ledger immediately before every signature.
"""
import ctypes as ct
from hashlib import sha256
import json
import os
from pathlib import Path
import re
import shutil
import stat
import sys
import tempfile
import time

from macos.assemble import _native
from sign.macos.inspect_bundle import (
    READER_ID, check_host, check_mount, inspect, native, signature, tree_digest, trusted,
)
from sign.macos.reader_pin import CODESIGN
from sign.macos.sign_reader import canonical
from sign.macos.verify_signed_reader import image_signing_info, payload, signing_info
from sign.platform_common import fields, filename, require, sha, text
from trust import isolation, unsigned_preflight
from verify_artifacts import digest, snapshot


def _approval(path, expected_hash, stage, expected, root, policies):
    record = trusted(path, expected_hash)
    fields(record, ("schema approval_id issued_at expires_at stage target commit version "
                    "run_id attempt artifact_id team identity developer_id_sha256 codesign_sha256 "
                    "adapter_sha256 candidate_sha256 actions_sha256 handoff_sha256 "
                    "expected_sha256 plan_sha256 host_build_sha256 image_sha256").split())
    require(record["schema"] == "triai-macos-seal/1" and record["stage"] == stage
            and stage in ("inner", "application", "disk-image"), "wrong signing scope")
    return _approved_build(record, expected, root, policies, Path(__file__))


def _approved_build(record, expected, root, policies, adapter):
    """Shared approval checks after the caller has fixed its own schema and operation."""
    text(record["approval_id"])
    team = record["team"]
    require(re.fullmatch("[A-Z0-9]{10}", team) and team == expected["reader_binding"]["team"]
            and text(record["identity"]).startswith("Developer ID Application: ")
            and record["identity"].endswith(" (" + team + ")"), "wrong signing identity")
    sha(record["developer_id_sha256"])
    require(digest(adapter) == sha(record["adapter_sha256"]), "unapproved adapter")
    now = int(time.time())
    isolation.fresh(record["issued_at"], record["expires_at"], now)
    candidate, actions, handoff = policies
    for policy, key in zip(policies, ("candidate_sha256", "actions_sha256", "handoff_sha256")):
        trusted(policy, record[key])
    unsigned_preflight.audit(root, candidate, actions, handoff, now)
    bound = trusted(candidate, record["candidate_sha256"])
    builds = trusted(root / "internal/builds.json", bound["internal_sha256"])
    for key in ("commit", "version", "target"):
        require(record[key] == expected[key], "wrong stage inputs")
    for key in ("run_id", "attempt", "artifact_id"):
        require(type(record[key]) is int and record[key] > 0, "bad build identity")
    rows = [row for row in builds if row["artifact_id"] == record["artifact_id"]]
    require(len(rows) == 1 and rows[0]["name"].endswith(".dmg") and
            all(rows[0][key] == record[key] for key in
                ("run_id", "attempt", "commit", "target", "version")), "wrong source build")
    return record, min([record["expires_at"]] + [
        trusted(policy, record[key])["expires_at"] for policy, key in zip(
            policies, ("candidate_sha256", "actions_sha256", "handoff_sha256"))])


def _plan(app, stage, expected, pin, daemon, host, image, record):
    inner = stage == "inner"
    disk = stage == "disk-image"
    require((host is None) == inner and (record["host_build_sha256"] is None) == inner
            and (image is None) != disk and (record["image_sha256"] is None) != disk,
            "unrelated stage inputs")
    if disk:
        require(image.suffix == ".dmg" and snapshot(image)[2] > 0 and image.stat().st_nlink == 1
                and digest(image) == sha(record["image_sha256"]), "wrong disk image")
        check_mount(app, image)
    files, order, reader = inspect(app, expected, pin, daemon, mounted=disk, inner_signed=not inner)
    if inner:
        plan = dict(scope="inner-components-only", expected=expected, files=files,
                    order=order, preserve=[reader])
    else:
        check_host(app, expected, trusted(host, record["host_build_sha256"]), signed=disk)
        # The seal plan was issued before the outer signature. Its preserved
        # components must still be identical inside the mounted image.
        plan = dict(scope="outer-only", preserve=[f for f in files if f["role"] != "desktop"],
                    order=[dict(kind="application", path=app.name), dict(kind="disk-image")])
    raw = json.dumps(plan, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n"
    require(sha256(raw.encode()).hexdigest() == sha(record["plan_sha256"]), "different plan")
    return files, order, reader


def _copy(source, destination):
    # Do not propagate extended attributes, ACLs or links from the candidate.
    before = snapshot(source)
    info = source.stat()
    require(info.st_nlink == 1 and not info.st_mode & 0o6022, "unsafe source file")
    with source.open("rb") as reader, destination.open("xb") as writer:
        shutil.copyfileobj(reader, writer)
    destination.chmod((info.st_mode & 0o755) | 0o600)
    require(snapshot(source) == before, "source changed while copying")


def _copy_tree(source, destination):
    snapshot(source, folder=True)
    destination.mkdir(mode=0o755)
    for child in source.iterdir():
        target = destination / child.name
        if stat.S_ISDIR(child.lstat().st_mode):
            _copy_tree(child, target)
        else:
            _copy(child, target)


def _deliver(candidate, output):
    # Darwin RENAME_EXCL closes the check/replace race, including dangling links.
    rename = ct.CDLL("/usr/lib/libSystem.B.dylib", use_errno=True).renamex_np
    rename.argtypes = [ct.c_char_p, ct.c_char_p, ct.c_uint]
    rename.restype = ct.c_int
    if rename(os.fsencode(candidate), os.fsencode(output), 0x00000004):
        raise OSError(ct.get_errno(), "exclusive delivery failed")


def _verify(path, record, *, identifier=None, bundle=False, disk=False):
    signature(path, record["identity"], record["team"], bundle=bundle, identifier=identifier)
    checker = image_signing_info if disk else signing_info
    return checker(path, record["developer_id_sha256"])


def _inner_checks(app, files, order, reader, record):
    for item in files:
        if item["role"] != "desktop":
            path = app / item["path"]
            require(digest(path) == item["sha256"], "component changed")
            _verify(path, record, identifier=READER_ID if item["path"] == reader["path"] else None)
    for step in order:
        if step["kind"] == "bundle":
            _verify(app / step["path"], record, bundle=True)


def seal(*, stage, root, policies, app, expected_file, pin, daemon, output,
         approval, approval_sha256, consume, host=None, image=None):
    """Produce one new private copy only. The caller owns approval and revocation."""
    require(sys.platform == "darwin" and sys.flags.isolated and sys.dont_write_bytecode
            and callable(consume) and len(policies) == 3, "protected host required")
    controls = [approval, expected_file, pin, daemon, *policies]
    if host is not None:
        controls.append(host)
    for path in (app, root, output.parent, *controls):
        canonical(path)
    for path in controls:
        require(app not in path.parents and root not in path.parents, "external records required")
    require(output.is_absolute() and not os.path.lexists(output) and app.suffix == ".app"
            and app not in output.parents and root not in output.parents, "invalid destination")
    parent = output.parent.stat()
    require(stat.S_ISDIR(parent.st_mode) and parent.st_uid == os.geteuid()
            and stat.S_IMODE(parent.st_mode) == 0o700, "private output directory required")
    if image is not None:
        canonical(image)
        require(app.parent not in image.parents, "external image required")
    source = image if image is not None else app
    require(output.name == filename(source.name), "preserve candidate basename")
    stamps = [snapshot(p) for p in controls]
    expected = trusted(expected_file, trusted(approval, approval_sha256)["expected_sha256"])
    _native(expected["target"])
    record, expires = _approval(approval, approval_sha256, stage, expected, root, policies)
    identity = record["identity"]
    bundle_id = text(expected["bundle_id"])
    require(bundle_id != READER_ID and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9.-]*", bundle_id),
            "invalid bundle identifier")

    def current():
        require(record["issued_at"] <= time.time() < expires
                and stamps == [snapshot(p) for p in controls]
                and digest(Path(CODESIGN)) == sha(record["codesign_sha256"]),
                "expired or changed authorization")

    receipts = []

    def sign(path, operation, *, identifier=None, bundle=False, disk=False):
        current()
        args = ["--force", "--timestamp", "--sign", identity]
        if not disk:
            args.extend(["--options", "runtime"])
        if identifier:
            args.extend(["--identifier", identifier])
        require(consume(approval_sha256, stage, operation) is True, "approval refused")
        current()
        native(CODESIGN, *args, str(path))
        stamp = _verify(path, record, identifier=identifier, bundle=bundle, disk=disk)
        require(record["issued_at"] <= stamp < expires, "timestamp outside approval")
        receipts.append(dict(operation=operation, timestamp=stamp))

    current()
    files, order, reader = _plan(app, stage, expected, pin, daemon, host, image, record)
    if stage != "inner":
        _inner_checks(app, files, order, reader, record)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        candidate = Path(temp) / output.name
        if stage == "disk-image":
            _verify(app, record, identifier=bundle_id, bundle=True)
            _copy(image, candidate)
            require(digest(candidate) == record["image_sha256"], "changed disk image")
            sign(candidate, "disk-image", identifier=bundle_id + ".dmg", disk=True)
            checksum = digest(candidate)
            check_mount(app, image)
            require(checksum != record["image_sha256"] == digest(image), "incorrect image transition")
        else:
            _copy_tree(app, candidate)
            require(tree_digest(candidate) == expected["tree_sha256"], "changed application copy")
            inner = stage == "inner"
            if inner:
                for step in order:
                    name = step["path"]
                    sign(candidate / name, name, bundle=step["kind"] == "bundle")
            else:
                sign(candidate, "application", identifier=bundle_id, bundle=True)
            for item in files:
                path = item["path"]
                signed = candidate / path
                if (item["role"] == "desktop") == inner or path == reader["path"]:
                    require(digest(signed) == item["sha256"], "preserved program changed")
                else:
                    original, vm = payload(app / path)
                    require(payload(signed, vm)[0] == original, "changed program payload")
                    _verify(signed, record, identifier=None if inner else bundle_id)
            checksum = tree_digest(candidate)
            require(checksum != expected["tree_sha256"], "unchanged application")
        require(tree_digest(app) == expected["tree_sha256"] and not os.path.lexists(output),
                "changed input or destination")
        current()
        _deliver(candidate, output)
    return dict(stage=stage, approval_id=record["approval_id"], approval_sha256=approval_sha256,
                operations=receipts, sha256=checksum, release_authorized=False)
