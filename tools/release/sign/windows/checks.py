"""Review the independent per-file Windows trust records, without launching NSIS."""
from datetime import datetime, timezone
from pathlib import PurePosixPath

from ..platform_common import consume, envelope, fields, inventory, require, text

TARGET = "x86_64-pc-windows-msvc"
# Paths relative to the NSIS installation root, after removing target suffixes.
PROGRAMS = {
    "triai-desktop.exe": "desktop",
    "triai.exe": "cli",
    "triai-daemon.exe": "daemon",
    "triai-analyzer.exe": "analyzer",
    "triai-reader.exe": "helper",
    "triai-bootstrap.exe": "helper",
    "staged/assets/grammar/triai-syntax.exe": "helper",
}


def verify(report, builds, identity):
    result = envelope(report, builds, identity, "windows", {(TARGET, ".exe")})
    fields(result, ["format", "files", "components", "installer"])
    require(result["format"] == "nsis", "unexpected installer")
    files = inventory(result["files"], TARGET)
    for path, role in PROGRAMS.items():
        entry = files.get(path)
        require(entry is not None and entry["path"] == path and entry["role"] == role,
                f"missing or misidentified installed program: {path}")
    require(len({files[path]["sha256"] for path in PROGRAMS}) == len(PROGRAMS),
            "reused installed executable")
    require(all(path in PROGRAMS or entry["role"] in ("library", "helper")
                for path, entry in files.items()), "unexpected primary program")
    require(isinstance(result["components"], list), "missing component receipts")
    for item in [*result["components"], result["installer"]]:
        fields(item, ["path", "sha256", "publisher", "signature", "chain", "timestamp", "timestamp_chain"])
        require(item["publisher"] == identity, "wrong publisher")
        require(all(item[key] is True for key in ("signature", "chain", "timestamp_chain")),
                "signature, publisher chain or timestamp chain failed")
        stamp = text(item["timestamp"])
        require("T" in stamp and stamp.endswith("Z"), "missing UTC timestamp")
        instant = datetime.fromisoformat(stamp[:-1] + "+00:00")
        require(instant.tzinfo == timezone.utc, "invalid UTC timestamp")
        if item is result["installer"]:
            require(item["path"] == builds[0]["name"] and item["sha256"] == builds[0]["sha256"],
                    "wrong installer receipt")
        else:
            entry = consume(files, item)
            ext = PurePosixPath(entry["path"]).suffix.casefold()
            require(ext == (".dll" if entry["role"] == "library" else ".exe"), "invalid component type")
    require(not files, "unsigned internal program or library")
    return dict(installer=True, executables=True, libraries=True, timestamp=True)
