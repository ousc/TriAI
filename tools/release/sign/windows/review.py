"""Bind independently approved Windows build, signing and installation evidence."""
import argparse
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from sign.platform_common import fields, metadata, require, sha, text
from sign.windows.checks import TARGET, verify
from windows.verify_installed import document, inventory


def review(handoff, handoff_sha256, manifest, inspection, report, daemon_build, reader_pin):
    # The external approval covers the exact bytes of all five records.
    binding = document(handoff, sha(handoff_sha256))
    fields(binding, ["schema", "identity", "build", "inventory_sha256", "inspection_sha256",
                     "report_sha256", "daemon_build_sha256", "signed_daemon_sha256",
                     "reader_pin_sha256", "lock_sha256"])
    build = binding["build"]
    require(binding["schema"] == "triai-windows-handoff/1"
            and metadata(build) == (TARGET, ".exe"), "unexpected Windows handoff")
    installed = inventory(manifest, binding["inventory_sha256"])
    observed = document(inspection, sha(binding["inspection_sha256"]))
    signed = document(report, sha(binding["report_sha256"]))
    source = document(daemon_build, sha(binding["daemon_build_sha256"]))
    pin = document(reader_pin, sha(binding["reader_pin_sha256"]))
    verify(signed, [build], text(binding["identity"]))
    for row in (installed, source, observed, pin):
        require(all(row[k] == build[k] for k in ("commit", "version", "target")),
                "mixed installation or build revision")
    files = installed["files"]
    executables = {path: pin for path, pin in files.items()
                   if path.lower().endswith((".exe", ".dll"))}
    require({row["path"]: row["sha256"] for row in signed["result"]["files"]} == executables,
            "installed and signed programs differ")
    require(installed["installer_sha256"] == observed["installer_sha256"] == build["sha256"]
            and observed["inventory_sha256"] == binding["inventory_sha256"]
            and observed["schema"] == "triai-windows-installed-check/1"
            and observed["file_count"] == len(files)
            and all(observed[k] is True for k in
                    ("pair_verified", "reader_started", "empty_input_refused",
                     "dedicated_reader_started")),
            "installation probe does not cover the approved package")
    receipt = next(r for r in signed["result"]["components"] if r["path"] == "triai-reader.exe")
    require(pin["schema"] == "triai-windows-reader-pin/1"
            and pin["lock_sha256"] == binding["lock_sha256"]
            and all(type(pin[k]) is type(value) and pin[k] == value for k, value in receipt.items()),
            "reader receipt changed after the daemon was built")
    require(source["schema"] == "triai-windows-daemon-build/1"
            and source["pin_sha256"] == sha(binding["reader_pin_sha256"])
            and source["lock_sha256"] == sha(binding["lock_sha256"])
            and source["features"] == "native,repository-sync,search-text"
            and "host: " + TARGET in source["rustc"].splitlines()
            and source["reader_sha256"] == files["triai-reader.exe"] == observed["reader_sha256"]
            and sha(source["daemon_sha256"]) != files["triai-daemon.exe"]
            and files["triai-daemon.exe"] == observed["daemon_sha256"] == binding["signed_daemon_sha256"],
            "signed reader or daemon differs from approved build")
    return dict(schema="triai-windows-review/1", commit=build["commit"],
                handoff_sha256=handoff_sha256, installer_sha256=build["sha256"],
                signed_files=len(executables), release_authorized=False)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("handoff", type=Path)
    parser.add_argument("handoff_sha256")
    for name in ("manifest", "inspection", "report", "daemon-build", "reader-pin"):
        parser.add_argument("--" + name, required=True, type=Path)
    try:
        print(json.dumps(review(**vars(parser.parse_args())), sort_keys=True))
    except (OSError, ValueError, StopIteration, TypeError, AttributeError, KeyError, RecursionError) as error:
        parser.error(str(error))
