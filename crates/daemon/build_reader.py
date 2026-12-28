"""Build the reader separately from the native daemon.

Run from the repository root:
python3 crates/daemon/build_reader.py --stage-dir target/service
Place the separately built native triai-daemon in the same staging directory.
Never replace Cargo's own native artifacts or change the native ABI gate.

macOS and Windows native CI hosts only:
python3 crates/daemon/build_reader.py --compile-only TARGET --stage-dir NEW_DIRECTORY
This emits a target-qualified candidate and static import report. It never
executes that candidate, checks sandboxing, or enables runtime distribution.

macOS readiness diagnostic (not a release or confinement gate):
python3 crates/daemon/build_reader.py --probe-macos TARGET --stage-dir NEW_DIRECTORY

macOS request-protocol candidate from a clean native checkout:
python3 crates/daemon/build_reader.py --protocol-macos TARGET --stage-dir NEW_DIRECTORY
Uses a private temporary Cargo target unless a new --target-dir is specified.
Both the stage and the Cargo target must be outside the checkout.
This release-profile build never signs, launches or authorizes the reader.
"""
import argparse
import json
import os
from pathlib import Path
import platform
import re
import select
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
NAME = "triai-reader"
MAC_PROTOCOL = "request-v1"
LOADER = "/lib64/ld-linux-x86-64.so.2"
STATIC_HOSTS = {
    "aarch64-apple-darwin": ("Darwin", "arm64"),
    "x86_64-apple-darwin": ("Darwin", "x86_64"),
    "x86_64-pc-windows-msvc": ("Windows", "amd64"),
}


def build(target, debug, triple=None, *, probe=False, protocol=False):
    env = os.environ.copy()
    env.pop("LD_RUN_PATH", None)
    env.pop("TRIAI_READER_PROBE", None)
    env.pop("TRIAI_MAC_READER_PROTOCOL", None)
    if protocol:
        if probe or debug or triple not in STATIC_HOSTS or STATIC_HOSTS[triple][0] != "Darwin":
            raise ValueError("expected a dedicated macOS release candidate")
        # Cargo's profile metadata alone cannot detect a rustc flag that
        # re-enables debug assertions. Pin both the profile and the flags.
        for key in tuple(env):
            if key in {"RUSTFLAGS", "CARGO_BUILD_RUSTFLAGS"} or (
                key.startswith("CARGO_TARGET_") and key.endswith("_RUSTFLAGS")
            ):
                del env[key]
        env["CARGO_ENCODED_RUSTFLAGS"] = "-Cdebug-assertions=no"
        env["CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS"] = "false"
        env["RUSTC_WRAPPER"] = ""
        env["RUSTC_WORKSPACE_WRAPPER"] = ""
        env["TRIAI_MAC_READER_PROTOCOL"] = MAC_PROTOCOL
        env["MACOSX_DEPLOYMENT_TARGET"] = "14.0"
    if probe:
        env["TRIAI_READER_PROBE"] = "1"
    cmd = ["cargo", "build", "--locked", "--no-default-features", "-p", "triai-daemon",
           "--bin", NAME, "--target-dir", str(target), "--message-format=json-render-diagnostics"]
    if triple:
        cmd.extend(["--target", triple])
    if not debug:
        cmd.append("--release")
    result = subprocess.run(cmd, cwd=ROOT, env=env, text=True, stdout=subprocess.PIPE, check=True)
    binary = None
    finished = False
    for line in result.stdout.splitlines():
        artifact = json.loads(line)
        if finished:
            raise ValueError("unexpected data after Cargo completion")
        if artifact.get("reason") == "build-finished":
            finished = artifact["success"] is True
            if not finished:
                raise ValueError("reader build failed")
            continue
        if artifact.get("reason") != "compiler-artifact":
            continue
        name = artifact["target"]["name"]
        if protocol and name in {"triai_daemon", NAME}:
            profile = artifact.get("profile")
            if not isinstance(profile, dict) or profile.get("debug_assertions") is not False:
                raise ValueError("request-protocol reader requires disabled debug assertions")
        if name in {"lbug", "lbug_sys", "ladybug"} or (
            name in {"triai_daemon", "triai_store", NAME} and "native" in artifact["features"]
        ):
            raise ValueError(f"native dependency included in reader build: {name}")
        if name == NAME and artifact.get("executable"):
            if binary or artifact["target"]["kind"] != ["bin"]:
                raise ValueError("ambiguous reader artifact")
            binary = Path(artifact["executable"])
    if not finished or not binary or binary.is_symlink() or not binary.is_file() or not binary.resolve().is_relative_to(target):
        raise ValueError("missing isolated reader artifact")
    if triple:
        expected = target / triple / ("debug" if debug else "release")
        if binary != expected / (NAME + (".exe" if triple.endswith("msvc") else "")):
            raise ValueError("reader is outside the selected native target")
    return binary


def check(path, *, package_only=False):
    dynamic = subprocess.check_output(["/usr/bin/readelf", "-d", path], text=True,
                                      env={"LC_ALL": "C"})
    if "(RPATH)" in dynamic or "(RUNPATH)" in dynamic:
        raise ValueError("reader contains an embedded runtime path")
    loaded = subprocess.check_output([LOADER, "--list", path], text=True, env={})
    if re.search(r"lib(?:stdc\+\+|c\+\+|lbug|ladybug)|not found", dynamic + loaded, re.I):
        raise ValueError("reader depends on C++ or a missing library")
    if package_only:
        return
    # Empty input is reported in-band after kernel isolation. A loader error
    # or failed seccomp setup cannot be mistaken for a successful self-check.
    probe = subprocess.run([path], input=b"", env={}, cwd="/", timeout=15,
                           stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=False)
    if probe.returncode != 0 or probe.stdout != b'{"Err":"BAD_FRAME"}':
        raise ValueError(f"unexpected isolated reader status {probe.returncode}")


def mac_imports(path):
    details = subprocess.check_output(["/usr/bin/otool", "-l", path], text=True, timeout=30)
    imports = set()
    for block in re.split(r"(?m)^Load command \d+\s*$", details):
        command = re.search(r"(?m)^\s*cmd\s+(LC_\w+)\s*$", block)
        if not command:
            continue
        kind = command[1]
        if kind in ("LC_RPATH", "LC_DYLD_ENVIRONMENT"):
            raise ValueError("reader contains a loader override")
        if kind not in ("LC_LOAD_DYLIB", "LC_LOAD_WEAK_DYLIB", "LC_REEXPORT_DYLIB",
                        "LC_LAZY_LOAD_DYLIB", "LC_LOAD_UPWARD_DYLIB"):
            continue
        entry = re.search(r"(?m)^\s*name (.+?) \(offset \d+\)\s*$", block)
        if not entry or not entry[1].startswith(("/usr/lib/", "/System/Library/Frameworks/")) \
                or ".." in Path(entry[1]).parts or re.search(r"lib(?:stdc\+\+|c\+\+|lbug|ladybug)", entry[1], re.I):
            raise ValueError("unexpected macOS reader dependency")
        imports.add(entry[1])
    if "/usr/lib/libSystem.B.dylib" not in imports:
        raise ValueError("missing macOS system runtime or unreadable load commands")
    return sorted(imports)


def windows_imports(path):
    # Inspect PE imports and delay imports without loading the executable
    # or resolving DLLs relative to the candidate directory.
    llvm = shutil.which("llvm-readobj.exe")
    if not llvm:
        llvm = Path(os.environ["ProgramFiles"]) / "LLVM/bin/llvm-readobj.exe"
        if not llvm.is_file():
            raise ValueError("LLVM llvm-readobj is required for the Windows reader audit")
    details = subprocess.check_output([llvm, "--coff-imports", path], text=True, timeout=30)
    imports = set()
    for block in re.split(r"(?m)^\s*(?:Delay)?Import\s*\{\s*$", details)[1:]:
        entry = re.search(r"(?m)^\s*Name:\s*([A-Za-z0-9._-]+\.dll)\s*$", block, re.I)
        if not entry:
            raise ValueError("unrecognized Windows reader import")
        name = entry[1].lower()
        system = Path(os.environ["SystemRoot"]) / "System32" / name
        if re.search(r"lbug|ladybug|msvcp|libstdc|libc\+\+|concrt|vcomp", name) or not (
            name.startswith(("api-ms-win-", "ext-ms-win-")) or system.is_file()
        ):
            raise ValueError("unexpected Windows reader dependency: " + name)
        imports.add(name)
    if not imports:
        raise ValueError("missing Windows runtime or unreadable import table")
    return sorted(imports)


def mac_readiness(path, triple, checksum):
    if platform.system() != "Darwin" or STATIC_HOSTS[triple][0] != "Darwin":
        raise ValueError("macOS reader diagnostics require a native macOS host")
    from verify_artifacts import digest

    empty = _mac_handshake(path, nonempty=False)
    if digest(path) != checksum:
        raise ValueError("macOS reader changed between startup checks")
    rejected = _mac_handshake(path, nonempty=True)
    return dict(schema="triai-macos-reader-readiness/1", target=triple, sha256=checksum,
                isolation_ready=True, empty_input_exit=empty, nonempty_input_exit=rejected,
                release_authorized=False)


def _mac_handshake(path, *, nonempty):
    # Keep both peer descriptors open through the worker's pipe identity check.
    # communicate(input=b"") would close the writer before confinement.
    # Measure from launch, so a delayed observer cannot mistake a five-second
    # idle timeout for a prompt refusal. The first run warms up the image.
    deadline = time.monotonic() + (4 if nonempty else 15)
    with subprocess.Popen([path], cwd="/", env={}, close_fds=True, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, bufsize=0) as child:
        try:
            for byte in b"TRIAI-READER/1\n":
                remaining = deadline - time.monotonic()
                if remaining <= 0 or not select.select([child.stdout], [], [], remaining)[0]:
                    raise ValueError("macOS reader readiness timeout")
                actual = child.stdout.read(1)
                if not actual:
                    status = child.wait(timeout=max(0, deadline - time.monotonic()))
                    stages = ("task", "descriptors", "pipes", "core", "cpu", "file size",
                              "reserve", "memory size", "address limit", "address enforcement",
                              "sandbox", "fd limit", "task recheck", "fd recheck", "pipe recheck")
                    name = stages[status - 80] if 80 <= status < 80 + len(stages) else "unknown"
                    if 100 <= status <= 121:
                        operations = ("file-read-data", "file-write-data", "network-outbound",
                                      "network-inbound", "mach-lookup", "mach-register",
                                      "process-exec", "process-fork")
                        sandbox = ("initialization", "initialization message",
                                   *("allowed " + op for op in operations),
                                   *("check error " + op for op in operations),
                                   "read allowed", "read error", "write allowed", "write error")
                        name = "sandbox " + sandbox[status - 100]
                    raise ValueError(f"macOS reader closed before READY: {name}, exit={status}")
                if actual != bytes([byte]):
                    raise ValueError("missing macOS reader readiness signal")
            if nonempty:
                # Keep stdin open. Neither EOF nor the worker's five-second
                # idle timeout (also exit 77) may count as refusal of data.
                if child.stdin.write(b"\x00") != 1:
                    raise ValueError("macOS reader diagnostic byte not written")
                expected = 77
            else:
                child.stdin.close()
                expected = 65
            status = child.wait(timeout=max(0, deadline - time.monotonic()))
            os.set_blocking(child.stdout.fileno(), False)
            if status != expected or time.monotonic() >= deadline or child.stdout.read(1) != b"":
                raise ValueError(f"macOS reader expected silent exit {expected}, got {status}")
            return status
        finally:
            if child.poll() is None:
                child.kill()


def protocol_commit():
    from verify_artifacts import check_commit

    # Derive the identity from the worktree, not from the calling shell.
    env = {"PATH": "/usr/bin:/bin", "LC_ALL": "C"}

    def git(*args):
        return subprocess.check_output(
            ["/usr/bin/git", "--no-optional-locks", *args], cwd=ROOT, env=env,
            stdin=subprocess.DEVNULL, timeout=60,
        )

    if Path(os.fsdecode(git("rev-parse", "--show-toplevel").rstrip(b"\n"))).resolve() != ROOT:
        raise ValueError("expected the reader repository root")
    commit = git("rev-parse", "--verify", "HEAD").strip().decode("ascii")
    check_commit(commit)
    if git("status", "--porcelain=v1", "--untracked-files=all"):
        raise ValueError("request-protocol reader requires a clean checkout")
    return commit


def compile_candidate(target, stage, debug, triple, probe_macos=False, protocol_macos=False):
    system, machine = STATIC_HOSTS[triple]
    if (platform.system(), platform.machine().lower()) != (system, machine):
        raise SystemExit("reader inspection requires a matching native CI host")
    rust = subprocess.check_output(["rustc", "-vV"], cwd=ROOT, text=True).splitlines()
    if "host: " + triple not in rust:
        raise SystemExit("Rust host does not match the requested reader target")
    if stage.exists() or stage.is_symlink() or target.is_relative_to(stage):
        raise SystemExit("reader inspection requires a fresh directory separate from Cargo outputs")
    sys.path.insert(0, str(ROOT / "tools/release"))
    from stage_bundle import binary as check_header
    from verify_artifacts import digest

    if protocol_macos:
        if system != "Darwin" or debug or probe_macos:
            raise SystemExit("request-protocol mode requires a macOS release build")
        # Both paths have been resolved by main(). Also catch alternate
        # spellings of the checkout on case-insensitive macOS volumes.
        for path in (stage, target):
            if path.is_relative_to(ROOT) or any(
                parent.exists() and parent.samefile(ROOT) for parent in path.parents
            ):
                raise SystemExit("request-protocol stage and Cargo target must be outside the checkout")
        if stage.is_relative_to(target):
            raise SystemExit("use a staging directory outside the reader build tree")
        commit = protocol_commit()
        lock = digest(ROOT / "Cargo.lock")
        # Exclusive creation prevents reusing either a previous probe or a
        # release artifact from a different protocol build.
        target.mkdir(mode=0o700, parents=True, exist_ok=False)
    source = build(target, debug, triple, probe=probe_macos, protocol=protocol_macos)
    if protocol_macos:
        built_checksum = digest(source)
        if protocol_commit() != commit or digest(ROOT / "Cargo.lock") != lock:
            raise ValueError("request-protocol build inputs changed")
    name = NAME + "-" + triple + (".exe" if system == "Windows" else "")
    stage.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=stage.parent) as tmp:
        directory = Path(tmp) / "inspection"
        directory.mkdir()
        copy = directory / name
        shutil.copyfile(source, copy)
        if system == "Darwin":
            copy.chmod(0o755)
        checksum = digest(copy)
        check_header(copy, triple)
        dependencies = mac_imports(copy) if system == "Darwin" else windows_imports(copy)
        if checksum != digest(copy) or checksum != digest(source):
            raise ValueError("reader changed during inspection")
        record = dict(schema="triai-reader-inspection/1", static_only=True, isolation_checked=False,
                      target=triple, profile="debug" if debug else "release", file=name,
                      sha256=checksum, cargo_lock=digest(ROOT / "Cargo.lock"), direct_imports=dependencies)
        if protocol_macos:
            if checksum != built_checksum or record["cargo_lock"] != lock:
                raise ValueError("request-protocol build inputs changed")
            record.update(schema="triai-macos-reader-candidate/1", protocol=MAC_PROTOCOL,
                          commit=commit, protocol_checked=False, release_authorized=False)
        (directory / "reader.json").write_text(json.dumps(record, sort_keys=True, indent=2) + "\n", encoding="utf-8")
        if probe_macos:
            probe = mac_readiness(copy, triple, checksum)
            if checksum != digest(copy):
                raise ValueError("macOS reader changed during readiness probe")
            (directory / "macos-probe.json").write_text(json.dumps(probe, sort_keys=True, indent=2) + "\n",
                                                        encoding="utf-8")
        directory.rename(stage)
    print("Static inspection only:", stage / "reader.json")
    if probe_macos:
        print("macOS reader readiness only:", stage / "macos-probe.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--stage-dir", type=Path, required=True)
    parser.add_argument("--target-dir", type=Path)
    parser.add_argument("--debug", action="store_true")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--package-only", action="store_true",
                      help="internal Linux release packaging without starting the reader")
    mode.add_argument("--compile-only", choices=STATIC_HOSTS,
                      help="native macOS/Windows build and static inspection only")
    mode.add_argument("--probe-macos", choices=[t for t, (os_name, _) in STATIC_HOSTS.items() if os_name == "Darwin"],
                      help="check native macOS reader readiness and refusal on EOF and one byte")
    mode.add_argument("--protocol-macos", choices=[t for t, (os_name, _) in STATIC_HOSTS.items() if os_name == "Darwin"],
                      help="build a request-v1 release candidate for static inspection only")
    args = parser.parse_args()
    stage = args.stage_dir.resolve()
    if args.protocol_macos:
        if args.debug or args.stage_dir.is_symlink():
            parser.error("--protocol-macos requires release mode and a new non-symlink stage")
        if args.target_dir is None:
            with tempfile.TemporaryDirectory(prefix="triai-reader-") as tmp:
                target = Path(tmp).resolve() / "build"
                return compile_candidate(target, stage, False, args.protocol_macos, protocol_macos=True)
        if args.target_dir.exists() or args.target_dir.is_symlink():
            parser.error("--protocol-macos requires a new Cargo target directory")
        target = args.target_dir.resolve()
        return compile_candidate(target, stage, False, args.protocol_macos, protocol_macos=True)
    target = (args.target_dir or ROOT / "target" / "reader-only").resolve()
    if stage.is_relative_to(target):
        raise SystemExit("use a staging directory outside the reader build tree")
    if args.compile_only or args.probe_macos:
        if args.stage_dir.is_symlink():
            raise SystemExit("reader inspection stage must not be redirected")
        return compile_candidate(target, stage, args.debug, args.compile_only or args.probe_macos,
                                 probe_macos=args.probe_macos is not None)
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise SystemExit("requires Linux x86_64 with glibc")
    if args.package_only and (args.debug or stage.exists() or args.stage_dir.is_symlink()
                              or os.environ.get("GITHUB_ACTIONS") != "true"
                              or os.environ.get("GITHUB_REF_PROTECTED") != "true"
                              or os.environ.get("GITHUB_REF_TYPE") != "branch"
                              or os.environ.get("GITHUB_EVENT_NAME") not in {"workflow_dispatch", "schedule"}):
        parser.error("expected a fresh protected internal packaging job")
    binary = build(target, args.debug)
    stage.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=stage) as tmp:
        copy = Path(tmp) / NAME
        shutil.copyfile(binary, copy)
        copy.chmod(0o755)
        check(copy, package_only=args.package_only)
        copy.replace(stage / NAME)
    print(stage / NAME)


if __name__ == "__main__":
    main()
