"""Read-only post-sign comparison. Run on the matching, isolated release Mac.

Supply both the retained pre-sign program and the independently signed copy.
The authorization record has the exact schema used by sign_reader.py. Obtain
its digest, commit, version, team, target and leaf DER hash independently.
No program under inspection is executed. Output is diagnostic only.
"""
import argparse
from contextlib import ExitStack
import ctypes as ct
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from macos.assemble import _native
from macos.host_preflight import clean_suffix, inspect_image
from sign.macos.inspect_bundle import trusted
from sign.macos.reader_pin import TARGETS, reader_pin
from sign.macos.sign_reader import authorize, canonical, check_candidate
from sign.platform_common import require, sha
from verify_artifacts import check_commit, digest, snapshot


def signing_info(path, expected_leaf):
    return _signing_info(path, expected_leaf, disk_image=False)


def image_signing_info(path, expected_leaf):
    return _signing_info(path, expected_leaf, disk_image=True)


def _signing_info(path, expected_leaf, *, disk_image):
    # SecCode.h: kSecCodeInfoTimestamp is the TSA-certified date.
    # kSecCodeInfoTime is chosen by the signer and cannot substitute for it.
    cf = ct.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    sec = ct.CDLL("/System/Library/Frameworks/Security.framework/Security")
    ref, index, status = ct.c_void_p, ct.c_ssize_t, ct.c_int32

    def api(lib, name, result, *args):
        fn = getattr(lib, name)
        fn.argtypes, fn.restype = list(args), result
        return fn

    release = api(cf, "CFRelease", None, ref)
    type_id = api(cf, "CFGetTypeID", ct.c_size_t, ref)
    lookup = api(cf, "CFDictionaryGetValue", ref, ref, ref)
    with ExitStack() as stack:
        def own(value):
            require(value, "missing security object")
            stack.callback(release, value)
            return value

        def typed(value, kind, library=cf):
            require(value and type_id(value) == api(library, kind + "GetTypeID", ct.c_size_t)(),
                    "missing or malformed signing attribute")
            return value

        raw = os.fsencode(path)
        url = own(api(cf, "CFURLCreateFromFileSystemRepresentation", ref, ref, ct.c_char_p,
                      index, ct.c_ubyte)(None, raw, len(raw), int(path.is_dir())))
        code, info = ref(), ref()
        require(api(sec, "SecStaticCodeCreateWithPath", status, ref, ct.c_uint32, ct.POINTER(ref))(
            url, 0, ct.byref(code)) == 0, "static code unavailable")
        own(code.value)
        # All architectures, strict validation, no network access.
        require(api(sec, "SecStaticCodeCheckValidity", status, ref, ct.c_uint32, ref)(
            code, 1 | (1 << 4) | (1 << 29), None) == 0, "invalid static signature")
        require(api(sec, "SecCodeCopySigningInformation", status, ref, ct.c_uint32, ct.POINTER(ref))(
            code, (1 << 1) | (1 << 2), ct.byref(info)) == 0, "no signing information")
        typed(own(info.value), "CFDictionary")

        def attribute(name):
            key = ref.in_dll(sec, "kSecCodeInfo" + name)
            require(key.value, "missing signing key")
            return lookup(info, key)

        flags = ct.c_int64()
        require(api(cf, "CFNumberGetValue", ct.c_ubyte, ref, index, ref)(
            typed(attribute("Flags"), "CFNumber"), 4, ct.byref(flags)), "missing signature flags")
        # CS_RUNTIME is mandatory. Exclude CS_ADHOC and CS_LINKER_SIGNED.
        if disk_image:
            require(path.suffix == ".dmg" and path.is_file()
                    and 0 <= flags.value <= 0xffffffff and not flags.value & 0x20002,
                    "Developer ID disk image required")
        else:
            require(0 <= flags.value <= 0xffffffff and flags.value & 0x30002 == 0x10000,
                    "hardened Developer ID runtime required")
        rights = attribute("EntitlementsDict")
        # SecCode.h permits a raw entitlement blob without a decoded dictionary.
        # An unreadable blob is not evidence that the reader has no privileges.
        require(rights or not attribute("Entitlements"), "undecoded reader entitlements")
        require(not rights or api(cf, "CFDictionaryGetCount", index, ref)(
            typed(rights, "CFDictionary")) == 0, "reader must not have entitlements")
        stamp = api(cf, "CFDateGetAbsoluteTime", ct.c_double, ref)(
            typed(attribute("Timestamp"), "CFDate")) + 978307200
        require(math.isfinite(stamp) and 978307200 < stamp <= time.time(), "invalid secure timestamp")
        certs = typed(attribute("Certificates"), "CFArray")
        require(api(cf, "CFArrayGetCount", index, ref)(certs) >= 2, "missing certificate chain")
        leaf = typed(api(cf, "CFArrayGetValueAtIndex", ref, ref, index)(certs, 0),
                     "SecCertificate", sec)
        data = typed(own(api(sec, "SecCertificateCopyData", ref, ref)(leaf)), "CFData")
        length = api(cf, "CFDataGetLength", index, ref)(data)
        pointer = api(cf, "CFDataGetBytePtr", ref, ref)(data)
        require(pointer and 0 < length <= 65536
                and sha256(ct.string_at(pointer, length)).hexdigest() == expected_leaf,
                "wrong Developer ID leaf certificate")
        return int(stamp)


def payload(path, previous_vm=None):
    # inspect_image has already validated this thin executable. Only allow
    # the trailing embedded signature, its command, and the associated size
    # fields to change. An existing linker signature may be replaced.
    with path.open("rb") as stream:
        size = os.fstat(stream.fileno()).st_size
        header = bytearray(stream.read(32))
        count, width = struct.unpack_from("<II", header, 16)
        require(0 < count <= width // 8 and width <= 16 << 20, "invalid commands")
        commands = bytearray(stream.read(width))
        require(len(commands) == width, "short load commands")
        pos, link, signature = 0, None, None
        for _ in range(count):
            tag, length = struct.unpack_from("<II", commands, pos)
            require(length >= 8 and length % 8 == 0 and pos + length <= width, "bad command")
            if tag == 0x19 and commands[pos+8:pos+24].rstrip(b"\0") == b"__LINKEDIT":
                require(link is None and length == 72, "unexpected link-edit segment")
                vm, link, span = struct.unpack_from("<QQQ", commands, pos + 32)
                # codesign_allocate can leave the previous mapping intact
                # when replacing a larger embedded linker signature.
                require(link >= 32 + width and link + span == size and span <= vm
                        and (vm == previous_vm or vm < span + 16384), "invalid link-edit bounds")
                for at in (pos + 32, pos + 48):
                    struct.pack_into("<Q", commands, at, 0)
            if tag == 0x1d:
                require(length == 16 and pos + length == width, "non-final code signature")
                signature, span = struct.unpack_from("<II", commands, pos + 8)
                require(link is not None and signature >= link and signature % 16 == 0
                        and span > 0 and signature + span == size, "invalid signature bounds")
            pos += length
        require(pos == width and link is not None and (previous_vm is None or signature is not None),
                "incomplete signature layout")
        if signature is not None:
            struct.pack_into("<II", header, 16, count - 1, width - 16)
            commands[-16:] = bytes(16)
        result = sha256(header)
        result.update(commands)
        remaining = (signature or size) - stream.tell()
        require(remaining >= 0, "overlapping command and signature data")
        while remaining:
            chunk = stream.read(min(remaining, 1 << 20))
            require(chunk, "short program")
            result.update(chunk)
            remaining -= len(chunk)
        if signature is None:
            result.update(bytes(-size % 16))
        return result.digest(), vm


def verify(reader, signed, candidate, approval, approval_sha256, team, developer_id_sha256, target, commit, version):
    _native(target)
    check_commit(commit)
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version), "bad version")
    paths = (reader, signed, candidate, approval)
    for path in paths:
        canonical(path)
    before = tuple(snapshot(p) for p in paths)
    require(reader != signed and signed.name == "triai-reader", "separate signed copy required")
    record = authorize(approval, approval_sha256, team, developer_id_sha256, target)
    require(record["commit"] == commit and record["version"] == version,
            "authorization does not match independent inputs")
    meta = reader.stat()
    require(meta.st_nlink == 1 and meta.st_mode & 0o100 and not meta.st_mode & 0o6022,
            "unsafe pre-sign program")
    original = inspect_image(reader, target, 14 << 16)
    require(original["sha256"] == sha(record["reader_sha256"]) and original["kind"] == "executable"
            and not original["rpaths"] and "/usr/lib/libSystem.B.dylib" in original["loads"]
            and all(name.startswith(("/usr/lib/", "/System/Library/Frameworks/"))
                    and clean_suffix(name[1:]) and not re.search(r"lib(?:stdc\+\+|c\+\+|lbug|ladybug)", name, re.I)
                    for name in original["loads"]), "unapproved pre-sign image")
    report = check_candidate(candidate, record, original)
    observed = reader_pin(signed, team, target)
    before_payload, before_vm = payload(reader)
    after_payload, _ = payload(signed, before_vm)
    require(original["sha256"] != observed["sha256"] and before_payload == after_payload,
            "changes outside signature")
    timestamp = signing_info(signed, developer_id_sha256)
    for path in paths:
        canonical(path)
    require(check_candidate(candidate, record, original) == report
            and digest(reader) == original["sha256"] and digest(signed) == observed["sha256"]
            and trusted(approval, approval_sha256) == record and before == tuple(snapshot(p) for p in paths),
            "input changed during comparison")
    return dict(scope="reader-signature-comparison", target=target, commit=commit, version=version,
                protocol=report["protocol"], team=team, cargo_lock=report["cargo_lock"],
                candidate_sha256=record["candidate_sha256"],
                approval_sha256=approval_sha256, before_sha256=original["sha256"],
                after_sha256=observed["sha256"], developer_id_sha256=developer_id_sha256,
                timestamp_unix=timestamp, hardened_runtime=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("reader", type=Path)
    parser.add_argument("signed", type=Path)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--approval", required=True, type=Path)
    for key in ("approval-sha256", "team", "developer-id-sha256", "commit", "version"):
        parser.add_argument("--" + key, required=True)
    parser.add_argument("--target", choices=TARGETS.values(), required=True)
    args = parser.parse_args()
    try:
        result = verify(**vars(args))
    except (OSError, RuntimeError, ValueError, TypeError, KeyError, AttributeError,
            ct.ArgumentError, struct.error, subprocess.SubprocessError):
        print("Signed reader comparison failed.", file=sys.stderr)
        return 3
    print(json.dumps(result, sort_keys=True, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
