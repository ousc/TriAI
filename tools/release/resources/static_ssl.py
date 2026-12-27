"""Offline OpenSSL inputs for native desktop builds. Collection grants no approval."""
from hashlib import sha256
from pathlib import Path
import re

from . import regular, require
from verify_artifacts import snapshot


WINDOWS = "x86_64-pc-windows-msvc"
TARGETS = ("aarch64-apple-darwin", "x86_64-apple-darwin", WINDOWS)
SOURCE = "https://github.com/openssl/openssl/releases/tag/openssl-"
VERSION = re.compile(r"3\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)")
SHA256 = re.compile(r"[0-9a-f]{64}")


def _names(target):
    require(target in TARGETS, "unsupported static OpenSSL target")
    return ("libssl.lib", "libcrypto.lib") if target == WINDOWS else ("libssl.a", "libcrypto.a")


def validate(target, record):
    """Validate a single target's inventory without consulting the build machine."""
    names = _names(target)
    require(isinstance(record, dict) and set(record) == {
        "target", "version", "source", "libraries", "license_sha256"
    } and record["target"] == target, "wrong static OpenSSL inventory")
    version = record["version"]
    require(isinstance(version, str) and VERSION.fullmatch(version)
            and record["source"] == SOURCE + version, "invalid OpenSSL release")
    libraries = record["libraries"]
    require(isinstance(libraries, dict) and set(libraries) == set(names)
            and all(isinstance(value, str) and SHA256.fullmatch(value)
                    for value in (*libraries.values(), record["license_sha256"]))
            and len(set(libraries.values())) == 2, "invalid static OpenSSL digests")


def _text(path):
    before = snapshot(path)
    require(0 < before[2] <= 1024 * 1024, "invalid OpenSSL input size")
    data = path.read_bytes()
    require(snapshot(path) == before and len(data) == before[2]
            and b"\0" not in data and data.decode("utf-8").strip(), "invalid OpenSSL text")
    return data


def _version(header):
    text = _text(header).decode("utf-8")
    parts = []
    for field in ("MAJOR", "MINOR", "PATCH"):
        values = re.findall(r"(?m)^[ \t]*#[ \t]*define[ \t]+OPENSSL_VERSION_" + field
                            + r"\b([^\n]*)", text)
        require(len(values) == 1, "missing or ambiguous OpenSSL " + field)
        parts.append(values[0].strip())
    version = ".".join(parts)
    require(VERSION.fullmatch(version), "expected exact OpenSSL 3 release headers")
    for field, expected in (("PRE_RELEASE", ""), ("BUILD_METADATA", ""),
                            ("STR", version), ("FULL_VERSION_STR", version)):
        macro = "OPENSSL_FULL_VERSION_STR" if field == "FULL_VERSION_STR" else "OPENSSL_VERSION_" + field
        values = re.findall(r"(?m)^[ \t]*#[ \t]*define[ \t]+" + macro + r"\b([^\n]*)", text)
        require(not values or (len(values) == 1 and values[0].strip() == f'"{expected}"'),
                "inconsistent OpenSSL release headers")
    return version


def _archive(path, stamp):
    # Architecture and Windows import-library checks remain native build checks.
    checksum = sha256()
    with path.open("rb") as stream:
        require(stamp[2] > 8 and stream.read(8) == b"!<arch>\n", "expected a static OpenSSL archive")
        stream.seek(0)
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            checksum.update(chunk)
        require(stream.tell() == stamp[2], "truncated static OpenSSL archive")
    return checksum.hexdigest()


def _inputs(target, prefix):
    names = _names(target)
    # Use the resolved installation, never an opt alias or staged include link.
    require(prefix.is_absolute() and prefix.resolve(strict=True) == prefix,
            "expected a resolved OpenSSL prefix")
    folders = (prefix, prefix / "include", prefix / "include/openssl", prefix / "lib")
    roots = {folder: snapshot(folder, folder=True) for folder in folders}
    header = regular(prefix, "include/openssl/opensslv.h")
    paths = {name: regular(prefix, "lib/" + name) for name in names}
    stamps = {path: snapshot(path) for path in (header, *paths.values())}
    version = _version(header)
    libraries = {name: _archive(path, stamps[path]) for name, path in paths.items()}
    require(all(snapshot(path) == stamp for path, stamp in stamps.items())
            and all(snapshot(path, folder=True) == stamp for path, stamp in roots.items()),
            "OpenSSL inputs changed during inspection")
    return version, libraries


def collect(target, prefix: Path, license_path: Path):
    version, libraries = _inputs(target, prefix)
    raw_license = _text(regular(license_path.parent, license_path.name))
    record = dict(target=target, version=version, source=SOURCE + version,
                  libraries=libraries, license_sha256=sha256(raw_license).hexdigest())
    validate(target, record)
    return record, raw_license


def check_libraries(target, prefix: Path, record):
    validate(target, record)
    version, libraries = _inputs(target, prefix)
    require(version == record["version"] and libraries == record["libraries"],
            "static OpenSSL inputs differ from review")
