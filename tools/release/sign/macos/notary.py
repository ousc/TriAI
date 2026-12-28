"""Explicit protected-host operations only. No CLI, polling, automatic retries or release."""
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import time
from uuid import UUID

from macos.assemble import _native
from sign.macos.inspect_bundle import (
    check_mount, check_submission, native, signature, tree_digest, trusted,
)
from sign.macos.reader_pin import CODESIGN
from sign.macos.seal import _approved_build, _copy, _deliver, _inner_checks, _plan, _verify
from sign.macos.sign_reader import canonical
from sign.platform_common import fields, filename, require, sha, text
from verify_artifacts import digest, snapshot, unique_object


XCRUN = Path("/usr/bin/xcrun")
DEVELOPER = Path("/Applications/Xcode.app/Contents/Developer")


def _tool(stage, record):
    require(digest(XCRUN) == sha(record["xcrun_sha256"]), "unapproved tool resolver")
    name = "notarytool" if stage == "submit" else "stapler"
    raw, _ = native(str(XCRUN), "--no-cache", "--find", name)
    path = Path(raw.decode("utf-8").rstrip("\n"))
    canonical(path)
    require(path.name == name and DEVELOPER in path.parents
            and path.stat().st_uid == 0 and not path.stat().st_mode & 0o022
            and digest(path) == sha(record["tool_sha256"]), "unapproved developer tool")
    return path


def _invoke(tool, *args):
    # Never surface subprocess exceptions containing output or the invocation.
    try:
        data, _ = native(str(tool), *args)
    except (OSError, subprocess.SubprocessError):
        raise ValueError("notary operation incomplete; reconcile with controller before retry") from None
    return data


def _sealed(record, seal_receipt, seal_approval):
    receipt = trusted(seal_receipt, record["seal_receipt_sha256"])
    fields(receipt, "stage approval_id approval_sha256 operations sha256 release_authorized".split())
    previous = trusted(seal_approval, receipt["approval_sha256"])
    require(previous["schema"] == "triai-macos-seal/1"
            and previous["stage"] == receipt["stage"] == "disk-image"
            and previous["approval_id"] == text(receipt["approval_id"]) != record["approval_id"]
            and receipt["release_authorized"] is False
            and receipt["sha256"] == sha(record["image_sha256"]) != sha(previous["image_sha256"]),
            "missing distinct sealed image")
    for key in ("commit", "version", "target", "run_id", "attempt", "artifact_id", "identity",
                "team", "developer_id_sha256", "expected_sha256", "host_build_sha256", "plan_sha256"):
        require(type(previous[key]) is type(record[key]) and previous[key] == record[key],
                "sealed build changed")
    operation, = receipt["operations"]
    fields(operation, ["operation", "timestamp"])
    require(operation["operation"] == "disk-image" and type(operation["timestamp"]) is int
            and previous["issued_at"] <= operation["timestamp"] < previous["expires_at"],
            "wrong sealing operation")
    return operation["timestamp"]


def _accepted(app, image, record, submission, submission_approval, log):
    report = trusted(submission, record["submission_sha256"])
    fields(report, ("schema approval_id approval_sha256 seal_receipt_sha256 submission "
                    "submitted_sha256 release_authorized").split())
    require(report["schema"] == "triai-notary-submission/1"
            and text(report["approval_id"]) != record["approval_id"]
            and report["seal_receipt_sha256"] == record["seal_receipt_sha256"]
            and report["submitted_sha256"] == record["image_sha256"]
            and report["release_authorized"] is False, "unrelated submission")
    previous = trusted(submission_approval, report["approval_sha256"])
    require(previous["schema"] == "triai-macos-notary/1" and previous["stage"] == "submit"
            and previous["approval_id"] == report["approval_id"]
            and previous["submission_sha256"] is None and previous["notary_log_sha256"] is None,
            "wrong submission approval")
    for key in ("commit", "version", "target", "run_id", "attempt", "artifact_id", "identity",
                "team", "developer_id_sha256", "seal_receipt_sha256", "image_sha256"):
        require(type(previous[key]) is type(record[key]) and previous[key] == record[key],
                "submission source changed")
    job = text(report["submission"])
    check_submission(app, image, log, {
        "notary_log_sha256": record["notary_log_sha256"],
        "notary": dict(submission=job, status="Accepted", submitted_sha256=record["image_sha256"]),
    })
    return job


def notarize(*, stage, root, policies, app, image, expected_file, pin, daemon, host,
             seal_receipt, seal_approval, approval, approval_sha256, consume,
             submission=None, submission_approval=None, log=None, output=None):
    """One independently authorized action on the submitted original or a new staple copy."""
    require(sys.platform == "darwin" and sys.flags.isolated and sys.dont_write_bytecode
            and callable(consume) and len(policies) == 3 and stage in ("submit", "staple"),
            "protected host required")
    staple = stage == "staple"
    require(all((arg is not None) == staple for arg in (submission, submission_approval, log, output)),
            "wrong notarization inputs")
    controls = [approval, expected_file, pin, daemon, host, seal_receipt, seal_approval, *policies]
    if staple:
        controls.extend([submission, submission_approval, log])
    for path in (app, image, root, *controls):
        canonical(path)
    require(app.suffix == ".app" and image.suffix == ".dmg" and filename(image.name)
            and os.statvfs(image).f_flag & os.ST_RDONLY
            and all(app.parent not in p.parents and root not in p.parents for p in [image, *controls]),
            "external inputs required")
    stamps = [snapshot(p) for p in [image, *controls]]
    record = trusted(approval, approval_sha256)
    fields(record, ("schema approval_id issued_at expires_at stage target commit version "
                    "run_id attempt artifact_id team identity developer_id_sha256 codesign_sha256 "
                    "adapter_sha256 candidate_sha256 actions_sha256 handoff_sha256 "
                    "expected_sha256 plan_sha256 host_build_sha256 image_sha256 "
                    "seal_receipt_sha256 xcrun_sha256 tool_sha256 submission_sha256 "
                    "notary_log_sha256").split())
    require(record["schema"] == "triai-macos-notary/1" and record["stage"] == stage
            and all((record[key] is not None) == staple
                    for key in ("submission_sha256", "notary_log_sha256")), "wrong approval")
    expected = trusted(expected_file, record["expected_sha256"])
    _native(expected["target"])
    _, expires = _approved_build(record, expected, root, policies, Path(__file__))
    stamp = _sealed(record, seal_receipt, seal_approval)
    tool = _tool(stage, record)

    def current():
        require(stamps == [snapshot(p) for p in [image, *controls]]
                and digest(image) == record["image_sha256"]
                and digest(Path(CODESIGN)) == sha(record["codesign_sha256"])
                and _tool(stage, record) == tool
                and record["issued_at"] <= time.time() < expires, "authorization no longer current")

    def permit():
        check_mount(app, image)
        require(tree_digest(app) == expected["tree_sha256"], "mounted application changed")
        current()
        require(consume(approval_sha256, stage, stage) is True, "authorization refused")
        current()

    current()
    files, order, reader = _plan(app, "disk-image", expected, pin, daemon, host, image, record)
    _inner_checks(app, files, order, reader, record)
    _verify(app, record, identifier=expected["bundle_id"], bundle=True)
    identifier = expected["bundle_id"] + ".dmg"
    require(_verify(image, record, identifier=identifier, disk=True) == stamp, "wrong signed image")
    if not staple:
        permit()
        # A submission ID is NOT an acceptance. Do not wait or fetch a log here.
        raw = _invoke(tool, "submit", str(image), "--keychain-profile", "triai-notary",
                      "--output-format", "json")
        require(0 < len(raw) <= 65536, "invalid submission response")
        result = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
        job = text(result["id"]).lower()
        require(job == str(UUID(job)), "bad submission ID")
        current()
        return dict(schema="triai-notary-submission/1", approval_id=record["approval_id"],
                    approval_sha256=approval_sha256, seal_receipt_sha256=record["seal_receipt_sha256"],
                    submission=job, submitted_sha256=record["image_sha256"], release_authorized=False)

    job = _accepted(app, image, record, submission, submission_approval, log)
    canonical(output.parent)
    parent = output.parent.stat()
    require(output.name == image.name and not os.path.lexists(output) and root not in output.parents
            and app.parent not in output.parents and stat.S_ISDIR(parent.st_mode)
            and parent.st_uid == os.geteuid() and stat.S_IMODE(parent.st_mode) == 0o700,
            "private new staple destination required")
    original = signature(image, record["identity"], record["team"], identifier=identifier)
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        copy = Path(temp) / output.name
        _copy(image, copy)
        require(digest(copy) == record["image_sha256"], "changed staple input")
        permit()
        _invoke(tool, "staple", str(copy))
        after = snapshot(copy)
        final = digest(copy)
        require(copy.stat().st_nlink == 1 and final != record["image_sha256"], "missing staple")
        current()
        _invoke(tool, "validate", str(copy))
        require(signature(copy, record["identity"], record["team"], identifier=identifier) == original
                and _verify(copy, record, identifier=identifier, disk=True) == stamp
                and snapshot(copy) == after and digest(copy) == final, "altered signed payload")
        current()
        _deliver(copy, output)
    return dict(schema="triai-notary-staple/1", approval_id=record["approval_id"],
                approval_sha256=approval_sha256, submission=job, submitted_sha256=record["image_sha256"],
                final_sha256=final, notary_log_sha256=record["notary_log_sha256"],
                release_authorized=False)
