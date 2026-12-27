"""Protected CI only. Produce and reconcile unsigned, full-product installer records."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

from build_identity import bind, load
from internal_archives import directory, format_header, require
from stage_bundle import PLATFORMS, PROGRAMS, ROOT, _stage_snapshot, binary, prepare, verify_complete
from verify_artifacts import EXPECTED, FIELDS, check_commit, digest, snapshot, validate_rows

REPO = ROOT.parents[1]
HOST = REPO / "apps/desktop/src-tauri"
FORMATS = {".dmg": "dmg", ".exe": "nsis", ".deb": "deb", ".AppImage": "appimage"}


def identity():
    env = os.environ
    require(env.get("GITHUB_ACTIONS") == env.get("GITHUB_REF_PROTECTED") == "true",
            "protected CI required")
    commit = env["GITHUB_SHA"]
    check_commit(commit)
    require(subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO,
                                    text=True).strip() == commit, "wrong checkout")
    version = load(HOST / "tauri.conf.json")["version"]
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version), "unexpected desktop version")
    run, attempt = int(env["GITHUB_RUN_ID"]), int(env["GITHUB_RUN_ATTEMPT"])
    require(run > 0 and attempt > 0, "bad run identity")
    return dict(commit=commit, version=version, run_id=run, attempt=attempt, stage="internal")


def slots(target):
    return sorted(suffix for triple, suffix in EXPECTED if triple == target)


def filename(target, suffix, version):
    return f"triai-internal-{version}-{target}{suffix}"


def write(path, value):
    with path.open("x", encoding="utf-8") as out:
        json.dump(value, out, sort_keys=True, indent=2)


def preflight(target, info):
    host = subprocess.check_output(["rustc", "-vV"], text=True).splitlines()
    require("host: " + target in host, "native target required")
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"], cwd=REPO))
    required = set(PROGRAMS) | {"triai-reader", "triai-bootstrap"}
    bins = {}
    for package in metadata["packages"]:
        for item in package["targets"]:
            name = item["name"]
            if item["kind"] == ["bin"] and name in required:
                require(name not in bins and package["version"] == info["version"],
                        "ambiguous program or incorrect version: " + name)
                bins[name] = package["name"]
    missing = sorted(required - bins.keys())
    require(not missing, "missing full-product Cargo binaries: " + ", ".join(missing))
    # The Mac producer can build a store, but the reader still refuses snapshots.
    # Require a working daemon/reader pair before staging a complete installer.
    require(PLATFORMS[target] == "linux", "no supported native daemon and reader probe for " + target)
    return bins


def _windows_reader(root, target):
    """Inspect the isolated binary before any native or CLI build uses daemon code."""
    require(os.name == "nt" and target == "x86_64-pc-windows-msvc", "Windows x64 reader required")
    snapshot(root, folder=True)
    inspection = root / "reader-inspection"
    pair = root / "pair"
    require(not any(os.path.lexists(path) for path in (inspection, pair, root / "reader", root / "native")),
            "fresh and separate Windows build directories required")
    env = os.environ.copy()
    env.pop("TRIAI_INSTALLED_READER_SHA256", None)
    subprocess.run([sys.executable, "-B", "crates/daemon/build_reader.py",
                    "--compile-only", target, "--stage-dir", inspection,
                    "--target-dir", root / "reader"], cwd=REPO, env=env, check=True)
    name = f"triai-reader-{target}.exe"
    files = {name, "reader.json"}
    before = _stage_snapshot(inspection, files)
    record = load(inspection / "reader.json")
    reader = inspection / name
    binary(reader, target)
    pin = digest(reader)
    require(record["schema"] == "triai-reader-inspection/1" and record["target"] == target
            and record["file"] == name and record["profile"] == "release"
            and record["static_only"] is True and record["isolation_checked"] is False
            and record["sha256"] == pin and record["cargo_lock"] == digest(REPO / "Cargo.lock")
            and isinstance(record["direct_imports"], list) and record["direct_imports"],
            "unexpected Windows reader inspection")
    pair.mkdir()
    installed = pair / "triai-reader.exe"
    shutil.copyfile(reader, installed)
    _stage_snapshot(pair, {installed.name})
    require(digest(installed) == pin and before == _stage_snapshot(inspection, files),
            "Windows reader changed during pairing")
    return pin


def _windows_pair(root, target, metadata, pin, *, probe_startup=False):
    pair = root / "pair"
    daemon = pair / "triai-daemon.exe"
    reader = pair / "triai-reader.exe"
    _stage_snapshot(pair, {reader.name})
    shutil.copyfile(root / "inputs/bin" / daemon.name, daemon)
    files = {reader.name, daemon.name}
    before = _stage_snapshot(pair, files)
    binary(reader, target)
    binary(daemon, target)
    require(digest(reader) == pin and digest(daemon) == metadata["triai-daemon"]["sha256"] != pin
            and before == _stage_snapshot(pair, files), "Windows pair differs from build inputs")
    # Check the compiler pin in the deployed layout. Never pass a runtime
    # digest, store path, inherited management channel or developer DLL path.
    system = Path(os.environ["SystemRoot"])
    require(system.is_absolute(), "absolute Windows system directory required")
    probe_env = {"SystemRoot": str(system), "PATH": str(system / "System32")}
    subprocess.run([daemon, "--verify-reader-pair"], cwd=pair, env=probe_env,
                   stdin=subprocess.DEVNULL, close_fds=True, timeout=30, check=True)
    if probe_startup:
        require(before == _stage_snapshot(pair, files) and digest(reader) == pin
                and digest(daemon) == metadata["triai-daemon"]["sha256"],
                "Windows pair changed before startup")
        subprocess.run([daemon, "--verify-reader-startup"], cwd=pair, env=probe_env,
                       stdin=subprocess.DEVNULL, close_fds=True, timeout=30, check=True)
    require(before == _stage_snapshot(pair, files) and digest(reader) == pin
            and digest(daemon) == metadata["triai-daemon"]["sha256"],
            "Windows pair changed during verification")


def _linux_native(program):
    # Use only this job's trusted Cargo output. The loader probe must never
    # run against files extracted from an installer or a downloaded archive.
    program = program.absolute()
    before = snapshot(program)
    checksum = digest(program)
    result = json.loads(subprocess.check_output(
        [sys.executable, "-B", "tools/ci/linux_native.py", "--binary", program],
        cwd=REPO, stdin=subprocess.DEVNULL, timeout=120))
    require(result["binary"] == program.name and result["sha256"] == checksum
            and digest(program) == checksum and snapshot(program) == before,
            "Linux native input changed during ABI check: " + program.name)
    return {key: result[key] for key in ("sha256", "required", "runtime", "runtime_sha256")}


def build(root, target, info):
    bins = preflight(target, info)
    platform = PLATFORMS[target]
    if platform == "windows":
        root = root.absolute()
    assets = root / "resources" / target
    from resources import integration_index, verify_agent_assets, verify_resources
    resources = load(assets / "resources.json")
    verify_resources(assets / "assets", resources)
    index = integration_index(assets / "assets", resources)
    require(index["target"] == target and index["version"] == info["version"],
            "component inventory target or version mismatch")
    if platform != "linux":
        verify_agent_assets(assets / "assets", resources)
    output = root / "packages"
    source = root / "inputs"
    (source / "bin").mkdir(parents=True)
    native_env = None
    if platform == "windows":
        pin = _windows_reader(root, target)
        native_env = os.environ.copy()
        native_env["TRIAI_INSTALLED_READER_SHA256"] = pin
    metadata = {}
    native_abi = {}
    for name in (*PROGRAMS, "triai-bootstrap"):
        args = ["cargo", "build", "--release", "--locked", "--target", target,
                "-p", bins[name], "--bin", name, "--target-dir", str(root / "native")]
        if name in ("triai-daemon", "triai-bootstrap"):
            args += ["--features", "native,repository-sync,search-text"]
            if platform == "linux":
                args[1] = "rustc"
                args += ["--", "-C", "linker=" + str(REPO / "tools/ci/linux_link.py")]
        subprocess.run(args, cwd=REPO, env=native_env, check=True)
        exe = name + (".exe" if platform == "windows" else "")
        program = root / "native" / target / "release" / exe
        snapshot(program)
        binary(program, target)
        if platform == "linux" and name in ("triai-daemon", "triai-bootstrap"):
            native_abi[name] = _linux_native(program)
        if name == "triai-bootstrap":
            bootstrap = program
            continue
        if name == "triai-analyzer":
            require(subprocess.check_output([program, "--version"], timeout=15, text=True)
                    == f"triai-analyzer {info['version']}\n", "wrong analyzer identity")
        if name == "triai":
            require(subprocess.check_output([program, "version"], timeout=15, text=True)
                    == f"triAI {info['version']} ({info['commit']})\n", "wrong CLI identity")
        shutil.copy2(program, source / "bin" / exe)
        metadata[name] = dict(target=target, commit=info["commit"], version=info["version"],
                              sha256=digest(program))
    require(len({v["sha256"] for v in metadata.values()}) == len(PROGRAMS), "reused binary")
    write(source / "programs.json", metadata)
    shutil.copytree(assets / "assets", source / "assets", symlinks=True)
    shutil.copyfile(assets / "resources.json", source / "resources.json")
    if platform == "windows":
        _windows_pair(root, target, metadata, pin)
        # This read-only check does not prove that a confined reader can serve
        # requests. Require a separate native service probe before packaging.
        raise ValueError("Windows isolated service probe required")
    stage = HOST / "staged"
    prepare(source, stage, target, info["commit"], info["version"])
    config = load(stage / "bundle.json")
    pair = root / "pair"
    if platform == "windows":
        reader = pair / "triai-reader.exe"
    elif platform == "linux":
        subprocess.run([sys.executable, "-B", "crates/daemon/build_reader.py", "--stage-dir", pair,
                        "--target-dir", root / "reader"], cwd=REPO, check=True)
        shutil.copy2(source / "bin/triai-daemon", pair / "triai-daemon")
        require(digest(pair / "triai-daemon") == native_abi["triai-daemon"]["sha256"],
                "Linux service probe differs from ABI-checked daemon")
        subprocess.run([sys.executable, "-B", "tools/ci/service_pair.py", pair], cwd=REPO, check=True)
        reader = pair / "triai-reader"
    else:
        raise ValueError("no supported native pair probe for " + target)
    binary(reader, target)
    for program in (reader, bootstrap):
        binary(program, target)
        metadata[program.stem] = dict(target=target, commit=info["commit"],
                                      version=info["version"], sha256=digest(program))
        shutil.copy2(program, stage / "bin" / (program.stem + "-" + target + program.suffix))
        config["bundle"]["externalBin"].append("staged/bin/" + program.stem)
    # Separate from the desktop-only configuration and any pre-existing host outputs.
    merge = stage / "internal.json"
    write(merge, config)
    sidecars = verify_complete(stage, target, info["commit"], info["version"], metadata, resources)
    if platform == "linux":
        require(set(native_abi) == {"triai-daemon", "triai-bootstrap"}
                and all(sidecars[name] == result["sha256"] for name, result in native_abi.items()),
                "staged Linux programs differ from ABI-checked build")
    if platform == "windows":
        require(sidecars["triai-reader"] == pin, "staged Windows reader differs from daemon pin")
        from windows import offline
        merge = offline.prepare(merge, Path(os.environ["TRIAI_WINDOWS_RUNTIME_ROOT"]),
                                os.environ["TRIAI_WINDOWS_RUNTIME_SHA256"])
    dist = HOST / "target" / target / "release/bundle"
    require(not dist.exists() and not dist.is_symlink(), "stale installer output")
    env = dict(os.environ)
    if platform == "macos":
        from macos.backdrop import generate
        generate(HOST / "generated/triai-install.png")
    env["TRIAI_INSTALLED_RESOURCES_SHA256"] = digest(stage / "resources.json")
    for name in ("bootstrap", "daemon", "reader"):
        env[f"TRIAI_INSTALLED_{name.upper()}_SHA256"] = sidecars["triai-" + name]
    if platform == "linux":
        # A generic AppImage bundler may patch RPATH or strip sidecars after
        # their digests are baked into the host. Both formats use the same tree.
        require("TAURI_CONFIG" not in env and "TRIAI_INITIAL_HOST" not in env,
                "unexpected host overrides")
        subprocess.run(["pnpm", "run", "build"], cwd=HOST.parent, check=True, env=env)
        subprocess.run(["cargo", "build", "--release", "--locked", "--target", target,
                        "--target-dir", HOST / "target", "--features", "custom-protocol",
                        "--bin", "triai-desktop"], cwd=HOST, check=True, env=env)
    else:
        subprocess.run(["cargo", "tauri", "build", "--ci", "--no-bundle", "--target", target,
                        "--config", str(merge), "--", "--locked"], cwd=HOST.parent, check=True, env=env)
    if platform != "windows":
        require(verify_complete(stage, target, info["commit"], info["version"], metadata, resources)
                == sidecars, "staged inputs changed during packaging")
    host = dist.parent / ("triai-desktop.exe" if platform == "windows" else "triai-desktop")
    snapshot(host)
    binary(host, target)
    host_hash = digest(host)
    if platform == "linux":
        from linux.host_checks import baseline
        from linux.product_archives import build_archives
        from linux.product_package import stage_tree, verify_package
        platform_info = baseline()
        tree = root / "linux-product"
        expected_usr = stage_tree(tree, stage, host, HOST / "generated/256x256.png",
                                  REPO / "integrations/skills/triai")
        dist.mkdir()
        archives = build_archives(tree, dist, info["version"],
                                  Path(env["TRIAI_APPIMAGE_RUNTIME"]), env["RUNTIME_SHA256"])
        require(set(archives) == set(slots(target)), "missing Linux format")
        require(verify_complete(stage, target, info["commit"], info["version"], metadata, resources)
                == sidecars, "staged inputs changed during Linux packaging")
    elif platform == "macos":
        from macos.assemble import assemble
        image, report = assemble(host, stage, target, info, metadata, resources, host_hash)
        archives = {".dmg": image}
        write(root / "macos-image.json", report)
    elif platform == "windows":
        installer, report = offline.bundle(host, stage, target, info, metadata, resources, host_hash, merge)
        archives = {".exe": installer}
        write(root / "windows-installer.json", report)
    else:
        raise ValueError("unknown production platform")
    require(set(archives) == set(slots(target)), "incorrect installer formats")
    subprocess.run(["git", "diff", "--exit-code", "HEAD"], cwd=REPO, check=True)
    output.mkdir()
    for suffix, produced in archives.items():
        require(produced.suffix == suffix, "incorrect installer extension")
        snapshot(produced)
        format_header(produced)
        package_hash = digest(produced)
        if platform == "linux":
            report = verify_package(produced, stage, target, info["version"], host,
                                    expected_usr=expected_usr)
            require(all(report["programs"][name]["sha256"] == result["sha256"]
                        for name, result in native_abi.items()),
                    "installed Linux programs differ from ABI-checked build")
            report.update(baseline=platform_info, native_build_abi=native_abi,
                          commit=info["commit"], run_id=info["run_id"],
                          attempt=info["attempt"])
            if suffix == ".AppImage":
                report["runtime_sha256"] = env["RUNTIME_SHA256"]
            write(root / ("linux-" + FORMATS[suffix] + ".json"), report)
        require(report["sha256"] == package_hash, "installer changed after inspection")
        destination = output / filename(target, suffix, info["version"])
        shutil.copyfile(produced, destination)
        if suffix == ".AppImage":
            destination.chmod(0o755)
        require(digest(host) == host_hash and digest(destination) == package_hash,
                "host or installer changed during verification")


def record(root, target, info):
    packages = root / "packages"
    directory(packages, {filename(target, s, info["version"]) for s in slots(target)})
    rows = []
    for index, suffix in enumerate(slots(target)):
        artifact = int(os.environ[f"ARTIFACT_{index}"])
        require(0 < artifact < 2**53, "invalid artifact ID")
        path = packages / filename(target, suffix, info["version"])
        before = snapshot(path)
        format_header(path)
        rows.append(dict(info, name=path.name, target=target, artifact_id=artifact,
                         size=before[2], sha256=digest(path)))
        require(before == snapshot(path), "installer changed during recording")
    write(root / (target + ".json"), rows)


def inventory(root, info):
    records = root / "records"
    prefix = f"unsigned-record-{info['run_id']}-{info['attempt']}-"
    directory(records, {prefix + target for target in PLATFORMS})
    builds = []
    for target in sorted(PLATFORMS):
        folder = records / (prefix + target)
        directory(folder, {target + ".json"})
        rows = load(folder / (target + ".json"))
        require(isinstance(rows, list) and len(rows) == len(slots(target)), "wrong record count")
        for row, suffix in zip(rows, slots(target)):
            require(row["target"] == target and row["name"] == filename(target, suffix, info["version"])
                    and row["artifact_id"] < 2**53, "wrong producer, installer or artifact ID")
            builds.append(row)
    rows = [{k: row[k] for k in FIELDS} for row in builds]
    validate_rows(rows, info["commit"], info["version"])
    bind(rows, builds, "internal", info["run_id"], info["attempt"])
    folder = root / "internal"
    folder.mkdir()
    write(folder / "inventory.json", rows)
    write(folder / "builds.json", builds)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["preflight", "build", "record", "inventory"])
    parser.add_argument("root", type=Path)
    parser.add_argument("--target", choices=PLATFORMS)
    args = parser.parse_args()
    info = identity()
    if args.action == "inventory":
        inventory(args.root, info)
    else:
        if not args.target:
            parser.error("expected --target")
        if args.action == "preflight":
            preflight(args.target, info)
        elif args.action == "build":
            build(args.root, args.target, info)
        else:
            record(args.root, args.target, info)
