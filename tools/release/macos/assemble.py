"""Bundle existing native outputs only, downstream of internal_build.preflight.

The caller builds the host once with --no-bundle and generates the background
before that build. Private DMGs use a local ad hoc application seal. This
does not grant release approval or replace the separate distribution gate.
"""
import os
from pathlib import Path
import platform
import subprocess
import sys

from build_identity import load
from internal_archives import format_header, require
from macos import backdrop
from macos.host_preflight import TARGETS, inspect_image
from macos.image_preflight import SYNTAX, grammar_digest, inspect_dmg
from stage_bundle import ROOT, verify_complete
from verify_artifacts import digest, snapshot


PROJECT = ROOT.parents[1] / "apps/desktop/src-tauri"


def _native(target):
    require(sys.platform == "darwin" and target in TARGETS and
            platform.machine() == {"aarch64-apple-darwin": "arm64",
                                   "x86_64-apple-darwin": "x86_64"}[target],
            "native macOS target required")
    # An x86_64 interpreter can itself be translated. Check the hardware
    # separately from the process architecture before invoking the CLI.
    if target == "x86_64-apple-darwin":
        translated = subprocess.check_output(
            ["/usr/sbin/sysctl", "-in", "sysctl.proc_translated"],
            timeout=10, env={"LC_ALL": "C"}, text=True,
        ).strip()
        require(translated in ("", "0"), "translated macOS builds are not supported")


def _inputs(host, stage, target, info, metadata, resources, host_hash):
    sidecars = verify_complete(stage, target, info["commit"], info["version"], metadata, resources)
    config = load(PROJECT / "tauri.conf.json")
    require(config["version"] == info["version"] and config["productName"] == "triAI"
            and "beforeBundleCommand" not in config["build"]
            and not any(PROJECT.glob("tauri.macos.conf.*"))
            and not (PROJECT / "Tauri.macos.toml").exists(), "unexpected macOS host configuration")
    background = PROJECT / backdrop.layout()["background"]
    # The grammar tool travels as a resource, outside the sidecar target checks.
    # Pin all seven native inputs before allowing the bundler to consume them.
    programs = {stage / "bin" / f"{name}-{target}": sha for name, sha in sidecars.items()}
    programs[stage / "assets" / SYNTAX] = grammar_digest(resources)
    programs[host] = host_hash
    require(len(set(programs.values())) == len(programs), "reused native program")
    paths = [*programs, PROJECT / "tauri.conf.json", PROJECT / "Cargo.toml", PROJECT / "Cargo.lock",
             stage / "internal.json", stage / "bundle.json", stage / "resources.json", background]
    icons = config["bundle"]["icon"]
    require("generated/icon.icns" in icons, "missing macOS icon")
    for icon in icons:
        require(Path(icon).parent == Path("generated"), "unexpected generated icon location")
        paths.append(PROJECT / icon)
    stamps = {}
    for path in paths:
        require(path.resolve(strict=True) == path, "redirected packaging input")
        before = snapshot(path)
        if path in programs:
            mode = path.stat().st_mode
            require(mode & 0o100 and not mode & 0o6022, "unsafe native program: " + path.name)
            image = inspect_image(path, target, 14 << 16)
            checksum = image["sha256"]
            require(image["kind"] == "executable" and checksum == programs[path],
                    "invalid native program: " + path.name)
        else:
            checksum = digest(path)
        require(before == snapshot(path) and before[2] > 0, "unstable packaging input")
        stamps[path] = (before, checksum)
    require(background.read_bytes() == backdrop.png(), "wrong DMG artwork")
    return sidecars, stamps


def assemble(host, stage, target, info, metadata, resources, host_hash, *, package_only=True):
    """Return the single DMG and either static build evidence or a mounted inspection."""
    _native(target)
    host, stage = Path(host), Path(stage)
    release = PROJECT / "target" / target / "release"
    require(host == release / "triai-desktop" and stage == PROJECT / "staged"
            and stage.resolve(strict=True) == stage, "unexpected macOS build tree")
    dist = release / "bundle"
    require(not dist.exists() and not dist.is_symlink(), "stale macOS bundle output")
    require(not any(key in os.environ for key in ("TAURI_CONFIG", "TRIAI_INITIAL_HOST")),
            "unexpected bundle overrides")

    def inputs():
        return _inputs(host, stage, target, info, metadata, resources, host_hash)

    verified = inputs()
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("APPLE_", "TAURI_SIGNING_", "TAURI_BUNDLER_", "DYLD_"))}
    env.update(CARGO_TARGET_DIR=str(PROJECT / "target"), CARGO_NET_OFFLINE="true",
               TAURI_BUNDLER_DMG_IGNORE_CI="true")
    # No fallback to 'build' or to a CLI that rewrites the pinned host.
    subprocess.run(
        ["cargo", "tauri", "bundle", "--ci", "--no-sign", "--no-binary-patching",
         "--target", target, "--bundles", "app" if package_only else "dmg",
         "--config", str(stage / "internal.json")],
        cwd=PROJECT.parent, env=env, stdin=subprocess.DEVNULL, check=True, timeout=1200,
    )
    require(inputs() == verified, "macOS inputs changed during bundling")
    snapshot(dist, folder=True)
    folder = dist / "dmg"
    if package_only:
        from macos.internal_pair import package_image
        package_image(dist, target, host, host_hash, verified[0], resources,
                      verified[1][PROJECT / "generated/icon.icns"][1])
    snapshot(folder, folder=True)
    candidates = [p for p in folder.iterdir() if p.suffix.casefold() == ".dmg"]
    require(len(candidates) == 1, "expected a single native DMG")
    image = candidates[0]
    before = snapshot(image)
    require(image.stat().st_nlink == 1, "linked DMG output")
    format_header(image)
    checksum = digest(image)
    if package_only:
        require(checksum not in {host_hash, *verified[0].values()} and inputs() == verified
                and snapshot(image) == before, "macOS bundle changed during packaging")
        return image, dict(scope="macos-internal-dmg", target=target, sha256=checksum,
                           size=before[2], host_sha256=host_hash, sidecars=verified[0],
                           mounted_inspection=False, release_authorized=False, **info)
    report = inspect_dmg(image, target, host_hash, verified[0], resources)
    require(report["detached"] is True and report["sha256"] == checksum
            and report["application"]["version"] == info["version"]
            and report["icon"]["sha256"] == verified[1][PROJECT / "generated/icon.icns"][1]
            and inputs() == verified and snapshot(image) == before and digest(image) == checksum,
            "macOS inputs or disk image changed during inspection")
    return image, report
