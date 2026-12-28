"""Accept two distinct independent macOS inspection records for further review."""
from ..platform_common import consume, envelope, fields, group, inventory, metadata, require, sha, text

TARGETS = {("aarch64-apple-darwin", ".dmg"), ("x86_64-apple-darwin", ".dmg")}
REQUIRED_PROGRAMS = {
    "Contents/MacOS/triai-desktop": "desktop",
    "Contents/MacOS/triai": "cli",
    "Contents/MacOS/triai-daemon": "daemon",
    "Contents/MacOS/triai-analyzer": "analyzer",
    "Contents/MacOS/triai-reader": "helper",
    "Contents/MacOS/triai-bootstrap": "helper",
    "Contents/Resources/staged/assets/grammar/triai-syntax": "helper",
}


def verify(report, builds, identity):
    require(isinstance(builds, (list, tuple)) and len(builds) == 1, "expected one disk image")
    build = builds[0]
    target = metadata(build)
    require(target in TARGETS, "unexpected disk image")
    result = envelope(report, builds, identity, "macos", {target})
    return verify_result(result, build, identity)


def verify_result(result, build, identity):
    target = metadata(build)
    require(target in TARGETS, "unexpected disk image")
    fields(result, ["bundle_id", "files", "nested", "application", "image", "notary", "stapler"])
    text(result["bundle_id"])
    files = inventory(result["files"], target[0])
    # A matching subset of the inventory and receipts can still omit a helper.
    # Check the installed paths before consuming each receipt exactly once.
    for path, role in REQUIRED_PROGRAMS.items():
        item = files.get(path.casefold())
        require(item is not None and item["path"] == path and item["role"] == role,
                "missing or misclassified macOS program")
    require(isinstance(result["nested"], list), "missing component receipts")
    for receipt in result["nested"]:
        fields(receipt, ["path", "sha256", "identity", "codesign"])
        consume(files, receipt)
        require(receipt["identity"] == identity and receipt["codesign"] is True, "invalid nested signature")
    require(not files, "unsigned component")
    for key in ("application", "image"):
        receipt = result[key]
        fields(receipt, ["identity", "codesign", "spctl", "sha256"])
        sha(receipt["sha256"])
        require(receipt["identity"] == identity and receipt["codesign"] is True and receipt["spctl"] is True,
                "invalid macOS trust result")
    require(result["image"]["sha256"] == build["sha256"], "image changed since verification")
    staple = result["stapler"]
    fields(staple, ["submission", "submitted_sha256", "ticket_sha256", "final_sha256", "valid"])
    require(staple["valid"] is True, "missing ticket validation")
    verify_binding(result["notary"], {k: v for k, v in staple.items() if k != "valid"}, build["sha256"])
    return dict(application=True, nested=True, image=True, notarized=True, stapled=True)


def verify_binding(notary, staple, final_sha256):
    fields(notary, ["submission", "status", "submitted_sha256", "ticket_sha256"])
    text(notary["submission"])
    sha(notary["submitted_sha256"])
    sha(notary["ticket_sha256"])
    require(notary["status"] == "Accepted", "missing notarization")
    fields(staple, ["submission", "submitted_sha256", "ticket_sha256", "final_sha256"])
    require(staple["final_sha256"] == sha(final_sha256) != notary["submitted_sha256"] and
            all(staple[k] == notary[k] for k in ("submission", "submitted_sha256", "ticket_sha256")),
            "ticket not bound to final image")


def verify_pair(reports, builds, identity):
    expected = group(builds, TARGETS)
    require(isinstance(reports, (list, tuple)) and len(reports) == 2, "both macOS reports required")
    bundles, submissions, images, tickets = set(), set(), set(), set()
    for report in reports:
        require(isinstance(report, dict) and isinstance(report.get("builds"), list) and
                len(report["builds"]) == 1, "bad disk image report")
        metadata(report["builds"][0])
        build = expected.pop(report["builds"][0]["name"], None)
        require(build is not None, "repeated disk image")
        checks = verify(report, [build], identity)
        bundles.add(report["result"]["bundle_id"])
        notary = report["result"]["notary"]
        submissions.add(notary["submission"].casefold())
        images.update((notary["submitted_sha256"], build["sha256"]))
        tickets.add(notary["ticket_sha256"])
    require(len(bundles) == 1 and len(submissions) == 2, "bundle or submission mismatch")
    require(len(images) == 4 and len(tickets) == 2, "reused disk image or ticket")
    return checks
