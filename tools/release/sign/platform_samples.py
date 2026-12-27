"""Synthetic inputs only for test suites. No system calls or signatures."""
from base64 import b64encode
from copy import deepcopy
from hashlib import sha256
import json


def checksum(label):
    return sha256(label.encode("utf-8")).hexdigest()


def sample_report(platform, builds, identity):
    report = dict(platform=platform, independent=True, offline=True, signing_access=False,
                  builds=deepcopy(list(builds)), identity=identity)
    if platform == "linux":
        entries = [{k: b[k] for k in ("name", "target", "version", "commit", "size", "sha256")} for b in builds]
        data = json.dumps(entries, ensure_ascii=False).encode("utf-8")
        report["result"] = dict(manifest_base64=b64encode(data).decode("ascii"),
                                signature_sha256=checksum("fictional detached signature"),
                                verified_manifest_sha256=sha256(data).hexdigest(),
                                verified_key=identity, valid=True)
        return report
    build = builds[0]
    windows = platform == "windows"
    # Spell out the installed layout independently of the validators.
    programs = [
        ("desktop", "triai-desktop"), ("cli", "triai"),
        ("daemon", "triai-daemon"), ("analyzer", "triai-analyzer"),
        ("helper", "triai-reader"), ("helper", "triai-bootstrap"),
    ]
    paths = [(role, name + ".exe" if windows else "Contents/MacOS/" + name)
             for role, name in programs]
    if platform == "macos":
        paths.append(("helper", "Contents/Resources/staged/assets/grammar/triai-syntax"))
    elif windows:
        paths.append(("helper", "staged/assets/grammar/triai-syntax.exe"))
    paths.append(("library", "sample.dll" if windows else "Contents/Frameworks/sample.dylib"))
    files = [dict(role=role, path=path, target=build["target"], sha256=checksum(path + build["target"]))
             for role, path in paths]
    if windows:
        def receipt(path, digest):
            return dict(path=path, sha256=digest, publisher=identity, chain=True, signature=True,
                        timestamp="2025-01-01T00:00:00Z", timestamp_chain=True)
        report["result"] = dict(format="nsis", files=files,
                                components=[receipt(f["path"], f["sha256"]) for f in files],
                                installer=receipt(build["name"], build["sha256"]))
    elif platform == "macos":
        ticket = dict(submission="test-" + build["target"], submitted_sha256=checksum("submitted-" + build["name"]),
                      ticket_sha256=checksum("ticket-" + build["name"]))
        report["result"] = dict(bundle_id="test.triai.desktop", files=files,
                                nested=[dict(path=f["path"], sha256=f["sha256"], identity=identity,
                                             codesign=True) for f in files],
                                application=dict(identity=identity, codesign=True, spctl=True,
                                                 sha256=checksum("app-" + build["name"])),
                                image=dict(identity=identity, codesign=True, spctl=True, sha256=build["sha256"]),
                                notary=dict(ticket, status="Accepted"),
                                stapler=dict(ticket, final_sha256=build["sha256"], valid=True))
    else:
        raise ValueError("unknown platform")
    return report
