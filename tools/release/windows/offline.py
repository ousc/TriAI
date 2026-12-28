"""Attach pinned local runtime inputs to an existing x64 Tauri NSIS stage.

The command line only prepares the merge. The internal builder calls bundle()
after its native checks and host build. Neither operation authorizes release.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from build_identity import load
from internal_archives import format_header
from resources import regular, require, stage, verify_resources
from stage_bundle import COMPLETE_PROGRAMS, _stage_snapshot, binary, verify_complete
from verify_artifacts import digest, snapshot
from windows.artwork import sidebar

TARGET = "x86_64-pc-windows-msvc"
HOST_EXE = "triai-desktop.exe"
SIDECARS = COMPLETE_PROGRAMS
RUNTIMES = {"MicrosoftEdgeWebView2RuntimeInstallerX64.exe", "VC_redist.x64.exe"}


def _literal(name: str) -> str:
    """One relative path, safe both in a Tauri resource list and a quoted NSIS macro."""
    require(isinstance(name, str) and not re.search(r'[\x00-\x1f<>:"\\|*?\[\]{}$]', name)
            and all(part and not part.endswith((" ", ".")) and
                    not re.fullmatch(r"CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|CLOCK\$|(?:COM|LPT)[0-9¹²³]",
                                     part.partition(".")[0].rstrip(), re.IGNORECASE)
                    for part in name.split("/")), "unsafe Windows resource path")
    return name.replace("/", "\\")


def _vc_defines(version: str) -> list[str]:
    # Emit only canonical decimal integers, never raw manifest text in NSIS.
    require(isinstance(version, str) and re.fullmatch(r"14(?:\.(?:0|[1-9][0-9]{0,4})){3}", version),
            "expected VC_redist.x64.exe version 14.x.y.z")
    parts = [int(part, 10) for part in version.split(".")]
    require(all(part <= 65535 for part in parts), "VC runtime version component exceeds 65535")
    return [f"!define TRIAI_VC_{key} {part}"
            for key, part in zip(("MAJOR", "MINOR", "BUILD", "REVISION"), parts)]


def _installed_checks(staged: Path, output: Path, licenses: set[str], vc_version: str,
                      pins: dict[str, str]) -> None:
    """Check installed data as well as executables. Runtime EXEs are transient."""
    manifest = staged / "resources.json"
    snapshot(manifest)
    resources = load(manifest)
    require(isinstance(resources, list) and resources, "application resource manifest required")
    assets = {row[key] for row in resources for key in ("path", "license")}
    for name in assets:
        _literal(name)
    before = _stage_snapshot(staged / "assets", assets)
    verify_resources(staged / "assets", resources)
    checks = []
    # POSTINSTALL checks the host separately, then each TriAIPrograms entry.
    # Count the literal separator in "$INSTDIR\$R2", excluding the NUL.
    installed_names = [HOST_EXE]

    def check_file(source: Path, installed: str) -> None:
        size = snapshot(source)[2]
        require(0 < size <= 0x7fffffff, "file outside NSIS FileSeek size range")
        installed_names.append(installed)
        checks.append(f'  !insertmacro TriAICheckFile "{installed}" {size}')

    for name in SIDECARS:
        check_file(staged / "bin" / f"{name}-{TARGET}.exe", f"{name}.exe")
    for root, prefix, names in ((staged, "staged", assets), (output, "staged/offline", licenses)):
        for rel in ["resources.json", *sorted("assets/" + name for name in names)]:
            check_file(root / rel, _literal(prefix + "/" + rel))
    require(before == _stage_snapshot(staged / "assets", assets), "resource tree changed")
    longest = max(1 + len(name.encode("utf-16-le")) // 2 for name in installed_names)
    # Standard Unicode NSIS has 1024 WCHARs. Reserve at least a drive root
    # and the terminator. The hook checks the actual directory at install time.
    require(0 < longest <= 1024 - 3 - 1, "installed path exceeds the NSIS string buffer")
    # Pin the two temporary executables to the independently approved manifest.
    # Do not derive expected digests from whatever makensis happens to embed.
    require(set(pins) == RUNTIMES and all(isinstance(pin, str) and
            re.fullmatch("[0-9a-f]{64}", pin) for pin in pins.values()), "invalid runtime pin")
    (output / "installed.nsh").write_text(
        "\n".join([*_vc_defines(vc_version), f"!define TRIAI_MAX_INSTALLED_SUFFIX {longest}",
                   "!define TRIAI_VC_PIN " + pins["VC_redist.x64.exe"],
                   "!define TRIAI_WEBVIEW_PIN " + pins["MicrosoftEdgeWebView2RuntimeInstallerX64.exe"],
                   "!macro TriAIPrograms", *checks, "!macroend", ""]),
        encoding="utf-8-sig")


def prepare(config: Path, runtime_root: Path, manifest_sha256: str) -> Path:
    """Return the NSIS merge path after internal_build has added both helpers."""
    # The parent packager supplies the digest separately from the runtime tree.
    # Both Microsoft installers can use 32-bit bootstrap stubs. The approved
    # manifest pins the x64 payload, not the CPU field of the wrapper.
    staged = config.parent
    require(staged.name == "staged" and config.name == "internal.json",
            "expected the final staged/internal.json configuration")
    snapshot(staged, folder=True)
    snapshot(staged / "bin", folder=True)
    require(runtime_root.is_absolute(), "absolute Windows runtime root required")
    require(isinstance(manifest_sha256, str) and re.fullmatch("[0-9a-f]{64}", manifest_sha256),
            "independent Windows runtime manifest digest required")
    snapshot(runtime_root, folder=True)
    snapshot(runtime_root / "assets", folder=True)
    runtime_path, stage_path = runtime_root.resolve(strict=True), staged.resolve(strict=True)
    require(not runtime_path.is_relative_to(stage_path) and not stage_path.is_relative_to(runtime_path),
            "runtime inputs and application stage must be separate")
    merged = load(config)
    require(isinstance(merged, dict) and set(merged) == {"version", "bundle"}
            and isinstance(merged["version"], str)
            and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", merged["version"]),
            "expected the internal build version and bundle only")
    bundle = merged["bundle"]
    # All Tauri paths are relative to src-tauri, not to offline/merge.json.
    expected = dict(load(HERE / "bundle.json"), active=True,
                    externalBin=["staged/bin/" + name for name in SIDECARS],
                    resources=["staged/assets/**/*", "staged/resources.json"])
    require(json.dumps(bundle, sort_keys=True) == json.dumps(expected, sort_keys=True),
            "expected the exact full Windows sidecar and resource configuration")
    require({p.name for p in (staged / "bin").iterdir()} ==
            {f"{name}-{TARGET}.exe" for name in SIDECARS}, "unexpected Windows sidecar directory")
    sidecars = set()
    for name in SIDECARS:
        path = regular(staged, f"bin/{name}-{TARGET}.exe")
        snapshot(path)
        binary(path, TARGET)
        sidecars.add(digest(path))
    require(len(sidecars) == len(SIDECARS), "reused Windows sidecar")
    manifest = regular(runtime_root, "resources.json")
    snapshot(manifest)
    require(digest(manifest) == manifest_sha256, "untrusted runtime manifest")
    rows = load(manifest)
    require(isinstance(rows, list) and len(rows) == 2 and {row["path"] for row in rows} == RUNTIMES
            and all(row["kind"] == "runtime" for row in rows), "expected both offline x64 installers")
    require(len({row["sha256"] for row in rows}) == 2, "reused offline installer")
    licenses = {row["license"] for row in rows}
    for name in licenses:
        require(_literal(name).endswith(".txt"), "expected literal text notice paths")
    # Reject extra directories, hard links and junctions before traversing
    # assets, including any nested directory holding a notice.
    inputs = _stage_snapshot(runtime_root / "assets", RUNTIMES | licenses)
    destination = staged / "offline"
    require(not destination.exists() and not destination.is_symlink(), "runtime stage exists")
    with tempfile.TemporaryDirectory(dir=staged) as scratch:
        output = Path(scratch) / "offline"
        output.mkdir()
        stage(runtime_root / "assets", rows, output / "assets")
        require(inputs == _stage_snapshot(runtime_root / "assets", RUNTIMES | licenses),
                "runtime inputs changed during staging")
        shutil.copyfile(manifest, output / "resources.json")
        require(digest(output / "resources.json") == manifest_sha256
                and load(output / "resources.json") == rows, "runtime manifest changed")
        # A BOM lets Unicode makensis read the language strings independently
        # of the Windows build account's ANSI code page.
        for hook in ("runtimes.nsh", "welcome.nsh"):
            (output / hook).write_text((HERE / hook).read_text(encoding="utf-8"),
                                       encoding="utf-8-sig")
        sidebar(output / "welcome.bmp")
        # NSIS strips the target suffix and installs externalBin files beside
        # the host. Derive checks from the same inventory as internal_build.
        vc_version = next(row["version"] for row in rows if row["path"] == "VC_redist.x64.exe")
        _installed_checks(staged, output, licenses, vc_version,
                          {row["path"]: row["sha256"] for row in rows})
        # Keep installers out of the app resources: NSIS embeds them in the
        # hook. Only the manifest and notices remain in the installed app.
        bundle["resources"].append("staged/offline/resources.json")
        bundle["resources"].extend("staged/offline/assets/" + name for name in sorted(licenses))
        # Tauri's stock offlineInstaller resolves an online URL during build.
        # Replace it only as a unit with the mandatory local NSIS hook.
        bundle["windows"] = {
            "webviewInstallMode": {"type": "skip"},
            "nsis": {
                "installerHooks": "staged/offline/runtimes.nsh",
                "installerIcon": "generated/icon.ico",
                "sidebarImage": "staged/offline/welcome.bmp",
                "languages": ["English", "SimpChinese"],
            },
        }
        (output / "merge.json").write_text(json.dumps(merged, sort_keys=True), encoding="utf-8")
        output.rename(destination)
    return destination / "merge.json"


def _reference(stage, info, metadata, resources, runtime, runtime_sha):
    """Reproduce the exact merge independently, without removing offline/ in place."""
    with tempfile.TemporaryDirectory() as scratch:
        clean = Path(scratch) / "staged"
        clean.mkdir()
        # Validate the exact directory graph before copying. In particular,
        # never walk a source tree containing an unexpected Windows junction.
        for folder, names in (
            ("bin", {f"{name}-{TARGET}.exe" for name in SIDECARS}),
            ("assets", {row[key] for row in resources for key in ("path", "license")}),
        ):
            source = stage / folder
            before = _stage_snapshot(source, names)
            for name in names:
                dest = clean / folder / name
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source / name, dest)
            require(before == _stage_snapshot(source, names), "Windows inputs changed during copy")
        for name in ("resources.json", "bundle.json", "internal.json"):
            snapshot(stage / name)
            shutil.copyfile(stage / name, clean / name)
        programs = verify_complete(clean, TARGET, info["commit"], info["version"], metadata, resources)
        require((clean / "resources.json").read_bytes() == json.dumps(resources, sort_keys=True).encode(),
                "resource manifest bytes differ from the staged host pin")
        prepare(clean / "internal.json", runtime, runtime_sha)
        files = {p.relative_to(clean).as_posix(): digest(p) for p in clean.rglob("*") if p.is_file()}
    return programs, files


def bundle(host, stage, target, info, metadata, resources, host_hash, merge):
    """Package the approved, already compiled host. Called only by internal_build."""
    require(os.name == "nt" and target == TARGET and info["stage"] == "internal"
            and os.environ.get("GITHUB_ACTIONS") == os.environ.get("GITHUB_REF_PROTECTED") == "true",
            "protected Windows x64 internal build required")
    app = HERE.parents[2] / "apps/desktop/src-tauri"
    host, stage, merge = (Path(p).absolute() for p in (host, stage, merge))
    release = app / "target" / TARGET / "release"
    require(host == release / HOST_EXE and stage == app / "staged"
            and merge == stage / "offline/merge.json", "unexpected Windows package inputs")
    for path in (host, stage, merge):
        require(path.resolve(strict=True) == path, "redirected Windows package input")
    require(not os.path.lexists(release / "bundle"), "existing bundle output")
    require(not any(name in os.environ for name in ("TAURI_CONFIG", "CARGO_TARGET_DIR",
                "TRIAI_INITIAL_HOST", "TRIAI_LOCAL_GRAMMAR_SHA256")), "unexpected host override")
    runtime = Path(os.environ["TRIAI_WINDOWS_RUNTIME_ROOT"])
    runtime_sha = os.environ["TRIAI_WINDOWS_RUNTIME_SHA256"]
    require(not runtime.resolve(strict=True).is_relative_to(stage), "runtime must be independent")
    config = app / "tauri.conf.json"
    icon = app / "generated/icon.ico"
    base = load(config)
    require(base["version"] == info["version"] and base["identifier"] == "com.ousc.triai"
            and base.get("mainBinaryName", HOST_EXE[:-4]) == HOST_EXE[:-4]
            and not base["build"].get("beforeBundleCommand")
            and not base["bundle"].get("windows") and not base["bundle"].get("createUpdaterArtifacts")
            and not any(app.glob("tauri.windows.conf.*")) and not (app / "Tauri.windows.toml").exists(),
            "unexpected desktop or signing configuration")
    host_before = snapshot(host)
    require(0 < host_before[2] <= 0x7fffffff, "desktop outside NSIS FileSeek size range")
    binary(host, TARGET)
    require(digest(host) == host_hash, "unapproved desktop executable")
    programs, files = _reference(stage, info, metadata, resources, runtime, runtime_sha)
    require(host_hash not in programs.values(), "reused desktop binary")
    runtime_hashes = {name: files["offline/assets/" + name] for name in sorted(RUNTIMES)}
    names = set(files)

    def verify_inputs():
        before = _stage_snapshot(stage, names)
        require(all(digest(stage / key) == checksum for key, checksum in files.items())
                and before == _stage_snapshot(stage, names), "Windows stage changed")
        require(digest(host) == host_hash and snapshot(host) == host_before, "desktop changed")
        snapshot(icon.parent, folder=True)
        return before, {p.name: (snapshot(p), digest(p)) for p in (config, icon)}

    original = verify_inputs()
    # Audit the actual build inputs. The clean installation machine does
    # not require LLVM and must never rely on the build machine's PATH.
    from windows.imports import verify as verify_imports
    syntax = "assets/grammar/triai-syntax.exe"
    images = {host: host_hash, stage / syntax: files[syntax]}
    from resources.bundled_model import native_assets
    model = native_assets(stage / "assets", resources)
    for path in model.values():
        images[path] = files[path.relative_to(stage).as_posix()]
    for name in SIDECARS:
        key = f"bin/{name}-{TARGET}.exe"
        images[stage / key] = files[key]
    for path, pin in images.items():
        result = (verify_imports(path, library=True) if path == model.get("runtime")
                  else verify_imports(path))
        require(result["target"] == TARGET and result["sha256"] == pin,
                f"Windows import scan input changed: {path.name}")
    require(original == verify_inputs(), "Windows package inputs changed during import checks")
    for name in runtime_hashes:
        format_header(stage / "offline/assets" / name)
    # Bundle only. Refuse tools lacking the switches to leave the executable
    # and signature state intact. The isolated job provisions NSIS in advance.
    env = {key: value for key, value in os.environ.items() if not key.upper().startswith("TAURI_")}
    # Only the final host is compiled after the sidecar inventory is sealed.
    env.update(CARGO_NET_OFFLINE="true", CARGO_TARGET_DIR=str(app / "target"),
               TRIAI_HOST_BYTES=str(host_before[2]))
    subprocess.run(["cargo", "tauri", "bundle", "--ci", "--no-sign", "--no-binary-patching",
                    "--target", TARGET, "--bundles", "nsis", "--config", str(merge)],
                   cwd=app.parent, check=True, timeout=1800, env=env)
    require(original == verify_inputs(), "Windows package inputs changed during bundling")
    folder = release / "bundle/nsis"
    snapshot(folder.parent, folder=True)
    snapshot(folder, folder=True)
    installers = list(folder.iterdir())
    require(len(installers) == 1 and installers[0].suffix.lower() == ".exe", "expected one NSIS installer")
    installer = installers[0]
    stamp = snapshot(installer)
    require(installer.stat().st_nlink == 1, "linked NSIS output")
    format_header(installer)
    checksum = digest(installer)
    require(stamp == snapshot(installer) and checksum not in
            {host_hash, *programs.values(), *runtime_hashes.values()}, "invalid NSIS output")
    report = dict(scope="windows-internal-nsis", target=TARGET, version=info["version"],
                  commit=info["commit"], run_id=info["run_id"], attempt=info["attempt"],
                  name=installer.name, size=stamp[2], sha256=checksum, host_sha256=host_hash,
                  sidecars=programs, resources_sha256=files["resources.json"],
                  runtime_manifest_sha256=runtime_sha, runtimes=runtime_hashes,
                  merge_sha256=files["offline/merge.json"], icon_sha256=original[1][icon.name][1],
                  installed=False, release_authorized=False)
    return installer, report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("config", type=Path, help="final staged/internal.json")
    parser.add_argument("runtime_root", type=Path, help="absolute directory of runtime resources.json and assets/")
    parser.add_argument("manifest_sha256", help="independent digest of the x64 runtime resources.json")
    args = parser.parse_args()
    try:
        require(os.name == "nt", "Windows build host required")
        print(prepare(args.config, args.runtime_root, args.manifest_sha256))
    except (OSError, ValueError, KeyError, TypeError) as error:
        parser.exit(1, f"Windows offline dependencies: {error}\n")
