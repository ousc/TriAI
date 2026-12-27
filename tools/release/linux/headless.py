"""Private Linux x86_64 TUI archive. Run after service_archive.py pack.

python3 -I -B tools/release/linux/headless.py pack "$RUNNER_TEMP" --cli target/release/triai
Use readback instead of pack with HEADLESS_ARTIFACT_ID and a headless-readback/ download.
Both modes require the trusted CI build tree. No downloaded manifest grants execution.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import pair_preflight as elf
import service_archive as service
from pair_preflight import require, sha

ROOT = service.ROOT
ARCHIVE = "unsigned-linux-headless.tar.gz"
PROGRAMS = ("triai", *service.PROGRAMS)
SCOPE = "unsigned-linux-headless-only"


def dependencies(cli, pair):
    """Apply a positive list to transitive dependencies, including the native daemon."""
    require(not pair["errors"] and pair["reader_build"] == "matched", "failed service preflight")
    closure = {name: pair["programs"][name]["closure"] for name in service.PROGRAMS}
    closure["triai"] = elf.audit(elf.inspect(cli, True), True,
                                 lambda lib: elf.inspect(elf.system(lib), False))
    for name, libraries in closure.items():
        allowed = elf.PURE | ({elf.CPP} if name == "triai-daemon" else set())
        require("libc.so.6" in libraries and set(libraries) <= allowed,
                "non-headless dependency in " + name)
    return closure


def inputs(root, cli, env):
    pair = service.identity(root, env)
    service.verify(root / service.ARCHIVE, pair)
    programs = {"triai": cli, **{name: root / "pair" / name for name in service.PROGRAMS}}
    for path in programs.values():
        require(path.is_file() and not path.is_symlink() and path.stat().st_mode & 0o7777 == 0o755,
                "wrong executable type or mode")
    hashes = {name: sha(path) for name, path in programs.items()}
    require(len(set(hashes.values())) == 3 and
            all(hashes[name] == digest for name, digest in pair["programs"].items()),
            "changed or reused executable")
    report = elf.preflight(root / "pair", root / "reader.jsonl", env)
    require(report == json.loads((root / "pair-static.json").read_bytes()),
            "service ABI or build changed")
    license_path = ROOT / "LICENSE"
    require(license_path.is_file() and not license_path.is_symlink() and
            b"Apache License" in license_path.read_bytes(), "missing project license")
    manifest = dict(pair, scope=SCOPE, programs=hashes, service_sha256=sha(root / service.ARCHIVE),
                    dependencies=dependencies(cli, report), project_license="Apache-2.0",
                    license_sha256=sha(license_path))
    return manifest, {**programs, "LICENSE": license_path}


def members(manifest, files):
    # Fixed paths, modes, sizes and digests all obtained outside the candidate archive.
    for name in PROGRAMS:
        yield name, 0o755, files[name].stat().st_size, manifest["programs"][name], files[name]
    yield "LICENSE", 0o644, files["LICENSE"].stat().st_size, manifest["license_sha256"], files["LICENSE"]
    raw = json.dumps(manifest, sort_keys=True).encode()
    yield "headless.json", 0o644, len(raw), hashlib.sha256(raw).hexdigest(), raw


def create(path, manifest, files):
    with tarfile.open(path, "x:gz") as archive:
        for name, mode, size, _, source in members(manifest, files):
            info = tarfile.TarInfo(name)
            info.mode, info.size = mode, size
            with (io.BytesIO(source) if isinstance(source, bytes) else source.open("rb")) as stream:
                archive.addfile(info, stream)


def installed(directory, manifest, files):
    expected = list(members(manifest, files))
    require(not directory.is_symlink() and directory.is_dir() and
            {p.name for p in directory.iterdir()} == {row[0] for row in expected},
            "unexpected installation contents")
    for name, mode, size, digest, _ in expected:
        path = directory / name
        require(path.is_file() and not path.is_symlink() and path.stat().st_nlink == 1 and
                path.stat().st_mode & 0o7777 == mode and path.stat().st_size == size and
                sha(path) == digest, "changed installation: " + name)


def install(path, target, manifest, files):
    """Install into a fresh slot below a private scratch directory, never over a prior slot."""
    require(path.is_file() and not path.is_symlink(), "missing or redirected archive")
    require(not target.exists() and not target.is_symlink(), "slot already exists")
    with tempfile.TemporaryDirectory(dir=target.parent) as staging:
        directory = Path(staging) / "slot"
        directory.mkdir(mode=0o700)
        with tarfile.open(path, "r:gz") as archive:
            for name, mode, size, _, _ in members(manifest, files):
                member = archive.next()
                require(member is not None and member.name == name and member.type == tarfile.REGTYPE
                        and not member.pax_headers and member.mode == mode and member.size == size,
                        "unexpected headless member: " + name)
                with archive.extractfile(member) as src, (directory / name).open("xb") as dst:
                    shutil.copyfileobj(src, dst)
                    os.fchmod(dst.fileno(), mode)
            require(archive.next() is None, "extra headless member")
        installed(directory, manifest, files)
        directory.rename(target)


def exercise(path, manifest, files):
    sys.path.insert(0, str(ROOT / "tools/ci"))
    sys.path.insert(0, str(ROOT / "crates/cli/tests"))
    import service_pair
    import tui_pty

    with tempfile.TemporaryDirectory(prefix="tri-h-", dir="/tmp") as temp:
        home = Path(temp)
        store = home / "store"
        store.mkdir(mode=0o700)
        service_pair.seed(store)
        policy = sha(store / "policy.json")
        env = dict(PATH="/usr/bin:/bin", HOME=temp, LANG="C.UTF-8",
                   TRIAI_STORE=str(store), TRIAI_WORKSPACE="w")
        current = home / "current"
        for slot in ("first", "second", "first"):
            destination = home / slot
            if not destination.exists():
                install(path, destination, manifest, files)
            installed(destination, manifest, files)
            pending = home / "pending"
            pending.symlink_to(slot)
            pending.replace(current)
            cli, daemon = current / "triai", current / "triai-daemon"
            with tui_pty.service(daemon, env):
                result = subprocess.run([cli, "context", "--json", "{}"], env=env, cwd="/",
                                        capture_output=True, timeout=30, check=True)
                context = json.loads(result.stdout)
                require(not result.stderr and context["workspace"] == "w" and context["release"] == "a",
                        "lost workspace during slot switch")
            (store / "initial.json").unlink(missing_ok=True)
        version = subprocess.check_output([cli, "version"], env=env, cwd="/", timeout=10)
        require(version == f"triAI {manifest['version']} ({manifest['commit']})\n".encode(),
                "wrong CLI build identity")
        raw = subprocess.check_output([sys.executable, "-I", "-B", tui_pty.__file__,
                                       "--cli", cli, "--daemon", daemon],
                                      cwd="/", env=env, timeout=240)
        probe = json.loads(raw)
        require(probe["tty"] == "restored" and probe["reconnected"] is True and
                probe["revoked"] is True and probe["stdout"] == "clean", "TUI probe incomplete")
        catalog = store / "catalog.lbug"
        digest = sha(catalog)
        current.unlink()
        for slot in ("first", "second"):
            shutil.rmtree(home / slot)
        require(sha(catalog) == digest and sha(store / "policy.json") == policy,
                "uninstall changed user data")
        return dict(pty=probe, same_build_rollback=True, data_retained=True)


def readback(root):
    directory = root / "headless-readback"
    downloaded = directory / ARCHIVE
    original = root / ARCHIVE
    require(directory.is_dir() and not directory.is_symlink() and
            list(directory.iterdir()) == [downloaded] and
            all(p.is_file() and not p.is_symlink() for p in (original, downloaded))
            and sha(downloaded) == sha(original), "headless download mismatch")
    return downloaded


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("pack", "readback"))
    parser.add_argument("root", type=Path)
    parser.add_argument("--cli", type=Path, required=True)
    args = parser.parse_args()
    manifest, files = inputs(args.root, args.cli, os.environ)
    if args.action == "pack":
        path = args.root / ARCHIVE
        create(path, manifest, files)
        metadata = {}
    else:
        path = readback(args.root)
        identifier = int(os.environ["HEADLESS_ARTIFACT_ID"])
        require(identifier > 0, "invalid headless artifact ID")
        metadata = {"artifact_id": identifier}
    before = sha(path)
    checks = exercise(path, manifest, files)
    require(sha(path) == before, "archive changed during verification")
    print(json.dumps(dict(manifest, name=ARCHIVE, size=path.stat().st_size,
                          sha256=before, checks=checks, **metadata), sort_keys=True))
