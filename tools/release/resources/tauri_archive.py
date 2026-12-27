"""Collect Tauri CLI review material from a pinned local crate, without extraction."""
import gzip
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import re
import tarfile
import zlib

from inventory import regular, require, snapshot, tomllib


MIB = 1024 * 1024
LICENSES = ("LICENSE_APACHE-2.0", "LICENSE_MIT")
LIMITS = {"Cargo.toml": MIB, "Cargo.lock": 8 * MIB - 1,
          **{name: MIB for name in LICENSES}}


def _members(blob, crate):
    # Bound the entire gzip stream (including tar metadata) before parsing it.
    with gzip.GzipFile(fileobj=BytesIO(blob), mode="rb") as stream:
        data = stream.read(96 * MIB + 1)
    require(len(data) <= 96 * MIB, "oversized Tauri CLI tar stream")
    files = {}
    seen = set()
    with tarfile.open(fileobj=BytesIO(data), mode="r:") as archive:
        for member in archive:
            parts = member.name.split("/")
            require(len(seen) < 20000 and member.name not in seen and parts[0] == crate
                    and all(p not in ("", ".", "..") and "\\" not in p and p.isprintable()
                            for p in parts)
                    and 0 <= member.size <= len(data) - member.offset_data,
                    "invalid or repeated Tauri CLI archive path")
            seen.add(member.name)
            if member.isdir():
                require(member.size == 0, "invalid Tauri CLI directory")
                continue
            require(len(parts) > 1 and member.type in (tarfile.REGTYPE, tarfile.AREGTYPE)
                    and member.sparse is None, "unexpected Tauri CLI archive member")
            if len(parts) != 2 or parts[1] not in LIMITS:
                continue
            name = parts[1]
            require(0 < member.size <= LIMITS[name], "invalid Tauri CLI file size: " + name)
            raw = data[member.offset_data:member.offset_data + member.size]
            require(b"\0" not in raw and raw.decode("utf-8-sig").strip(),
                    "invalid Tauri CLI text: " + name)
            files[name] = raw
    require(files.keys() == LIMITS.keys(), "missing Tauri CLI manifest, lock or license")
    return files


def collect_cli(path: Path, version: str, expected_sha256: str) -> tuple[dict, bytes, dict]:
    """Return the six tool fields, both verbatim notices and their per-file provenance."""
    require(isinstance(version, str) and re.fullmatch(r"2\.[0-9]+\.[0-9]+", version)
            and isinstance(expected_sha256, str) and re.fullmatch(r"[0-9a-f]{64}", expected_sha256),
            "invalid Tauri CLI version or SHA-256")
    crate = f"tauri-cli-{version}"
    parent = snapshot(path.parent, folder=True)
    archive = regular(path.parent, path.name)
    before = snapshot(archive)
    require(0 < before[2] <= 32 * MIB, "invalid Tauri CLI archive size")
    with archive.open("rb") as stream:
        blob = stream.read(before[2] + 1)
    require(len(blob) == before[2] and sha256(blob).hexdigest() == expected_sha256,
            "Tauri CLI archive digest mismatch")
    try:
        files = _members(blob, crate)
    except (EOFError, gzip.BadGzipFile, zlib.error, tarfile.TarError) as exc:
        raise ValueError("invalid Tauri CLI archive") from exc
    package = tomllib.loads(files["Cargo.toml"].decode("utf-8-sig")).get("package")
    require(isinstance(package, dict) and package.get("name") == "tauri-cli"
            and package.get("version") == version, "Tauri CLI manifest mismatch")
    packages = tomllib.loads(files["Cargo.lock"].decode("utf-8-sig")).get("package")
    require(isinstance(packages, list) and all(isinstance(p, dict) for p in packages)
            and [p.get("version") for p in packages
                 if p.get("name") == "tauri-cli" and "source" not in p] == [version],
            "Tauri CLI lock identity mismatch")
    license_text = b"\n\n".join(files[name] for name in LICENSES)
    record = dict(name="tauri-cli", version=version,
                  source=f"https://crates.io/api/v1/crates/tauri-cli/{version}/download",
                  sha256=expected_sha256, lock_sha256=sha256(files["Cargo.lock"]).hexdigest(),
                  license_sha256=sha256(license_text).hexdigest())
    provenance = dict(archive=crate + ".crate", archive_sha256=expected_sha256,
                      declared_license=package.get("license"), license_order=list(LICENSES),
                      members={f"{crate}/{name}": dict(bytes=len(raw), sha256=sha256(raw).hexdigest())
                               for name, raw in sorted(files.items())})
    require(snapshot(archive) == before and snapshot(path.parent, folder=True) == parent,
            "Tauri CLI archive changed during collection")
    return record, license_text, provenance
