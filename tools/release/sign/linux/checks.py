"""Bind both installers to the precise bytes independently reported as signed."""
from base64 import b64decode
from binascii import Error as Base64Error
from hashlib import sha256
import json

from ..platform_common import INVENTORY, envelope, fields, filename, match, require, sha, text

TARGET = "x86_64-unknown-linux-gnu"


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs), "duplicate manifest key")
    return obj


def verify_manifest(raw, builds):
    require(0 < len(raw) <= 65536, "invalid manifest length")
    rows = json.loads(raw.decode("utf-8"), object_pairs_hook=unique)
    require(isinstance(rows, list) and len(rows) == 2, "both Linux formats required")
    expected = {b["name"]: b for b in builds}
    for row in rows:
        fields(row, INVENTORY)
        build = expected.pop(filename(row["name"]), None)
        require(build is not None, "unrecognized Linux installer")
        match(row, build, INVENTORY)
    require(not expected, "incomplete manifest")


def verify(report, builds, identity):
    result = envelope(report, builds, identity, "linux", {(TARGET, ".deb"), (TARGET, ".AppImage")})
    return verify_result(result, builds, identity)


def verify_result(result, builds, identity):
    fields(result, ["manifest_base64", "signature_sha256", "verified_manifest_sha256", "verified_key", "valid"])
    require(result["verified_key"] == identity and result["valid"] is True, "unknown key or invalid signature")
    sha(result["signature_sha256"])
    try:
        raw = b64decode(text(result["manifest_base64"]), validate=True)
        require(len(raw) <= 65536 and sha256(raw).hexdigest() == result["verified_manifest_sha256"],
                "verified manifest bytes differ")
        verify_manifest(raw, builds)
    except (Base64Error, RecursionError) as exc:
        raise ValueError("invalid signed manifest") from exc
    return dict(manifest=True, both_formats=True)
