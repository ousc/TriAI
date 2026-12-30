"""Same-build ad hoc identities for private Mac packages, never Developer ID inputs."""
import os
import re
import shutil
import subprocess
import sys

from build_identity import load
from internal_archives import package_event, require
from macos.assemble import PROJECT, _native
from macos.host_preflight import SYSTEM, clean_suffix, inspect_image
from macos.image_preflight import grammar_digest, installed, installed_icon, installed_resources
from sign.macos.inspect_bundle import native
from sign.macos.reader_pin import CODESIGN, field
from sign.macos.verify_signed_reader import payload
from stage_bundle import COMPLETE_PROGRAMS, ROOT, binary
from verify_artifacts import digest, snapshot


def _guard(target):
    _native(target)
    require(package_event(os.environ)
            and "TRIAI_MAC_READER_TEAM" not in os.environ, "protected Mac packaging only")


def _identity(path, identifier):
    native(CODESIGN, "--verify", "--strict", "--all-architectures", str(path))
    out, err = native(CODESIGN, "--display", "--verbose=4", str(path))
    lines = (out + b"\n" + err).decode("utf-8").splitlines()
    cdhash = field(lines, "CDHash")
    flags = [int(match.group(1), 16) for line in lines
             if (match := re.match(r"^CodeDirectory .*\bflags=0x([0-9a-fA-F]+)\b", line))]
    # CS_ADHOC and CS_RUNTIME, never a linker-only signature. The daemon
    # checks the same bits at launch for both itself and the pinned reader.
    require(field(lines, "Identifier") == identifier and field(lines, "Signature") == "adhoc"
            and not any(line.startswith("Authority=") for line in lines)
            and len(flags) == 1 and flags[0] & 0x30002 == 0x10002
            and re.fullmatch("[0-9a-f]{40}", cdhash) and cdhash.strip("0"),
            "expected an internal ad hoc runtime signature")
    return cdhash


def sign_internal(program, target, name, pair):
    _guard(target)
    require(name in COMPLETE_PROGRAMS, "unexpected internal program")
    snapshot(pair, folder=True)
    # Cargo can hard-link release binaries into deps/. Sign only a new copy.
    before = snapshot(program)
    path = pair / name
    with program.open("rb") as source, path.open("xb") as dest:
        shutil.copyfileobj(source, dest)
    path.chmod(0o755)
    require(digest(program) == digest(path) and snapshot(program) == before, "changed build output")
    binary(path, target)
    identifier = "com.ousc.triai.internal." + name.removeprefix("triai-")
    native(CODESIGN, "--force", "--sign", "-", "--identifier", identifier,
           "--options", "runtime", "--timestamp=none", str(path))
    stamp = snapshot(path)
    image = inspect_image(path, target, 14 << 16)
    cdhash = _identity(path, identifier)
    require(image["kind"] == "executable" and image["sha256"] == digest(path)
            and path.stat().st_nlink == 1 and stamp == snapshot(path)
            and not image["rpaths"] and all(dep.startswith(SYSTEM) and clean_suffix(dep[1:])
                                           for dep in image["loads"]), "unsafe internal binary")
    return path, cdhash


def internal_reader(root, target, info):
    _guard(target)
    repo = ROOT.parents[1]
    stage = root / "reader-inspection"
    pair = root / "pair"
    pair.mkdir(mode=0o700)
    subprocess.run([sys.executable, "-B", "crates/daemon/build_reader.py",
                    "--protocol-macos", target, "--stage-dir", stage, "--target-dir", root / "reader"],
                   cwd=repo, stdin=subprocess.DEVNULL, check=True)
    report = load(stage / "reader.json")
    name = "triai-reader-" + target
    require(report["schema"] == "triai-macos-reader-candidate/1" and report["target"] == target
            and report["profile"] == "release" and report["protocol"] == "request-v1"
            and report["static_only"] is True and report["isolation_checked"] is False
            and report["protocol_checked"] is False and report["release_authorized"] is False
            and report["file"] == name and report["sha256"] == digest(stage / name)
            and report["commit"] == info["commit"] and report["cargo_lock"] == digest(repo / "Cargo.lock"),
            "reader does not match current build")
    path, cdhash = sign_internal(stage / name, target, "triai-reader", pair)
    checksum = digest(path)
    env = dict(os.environ, TRIAI_MAC_INTERNAL_ADHOC="1", TRIAI_MAC_READER_CDHASH=cdhash,
               TRIAI_INSTALLED_READER_SHA256=checksum, CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS="false")
    return path, {"triai-reader": checksum}, env


def _install_name(volume):
    """Keep Tauri's display name independent of the existing on-disk app path."""
    snapshot(volume, folder=True)
    display = load(PROJECT / "tauri.conf.json")["productName"]
    require(display == "TriAI", "unexpected macOS product name")
    generated = volume / (display + ".app")
    require(list(volume.iterdir()) == [generated], "unexpected macOS package contents")
    identity = snapshot(generated, folder=True)[:2]
    app = volume / "triAI.app"
    # A case-only rename must work on case-insensitive volumes as well.
    # Both moves stay on the volume. Never clean up the app on an error.
    temporary = volume / ".triai-installing"
    generated.rename(temporary)
    try:
        require(list(volume.iterdir()) == [temporary]
                and snapshot(temporary, folder=True)[:2] == identity, "changed macOS staging input")
        temporary.rename(app)
    except BaseException:
        if not os.path.lexists(generated) and snapshot(temporary, folder=True)[:2] == identity:
            temporary.rename(generated)
        raise
    require(list(volume.iterdir()) == [app] and snapshot(app, folder=True)[:2] == identity,
            "changed macOS installation path")
    return app


def package_image(dist, target, host, host_hash, sidecars, resources, icon_hash):
    """Inspect the actual .app before DMG creation, without mounting the installer."""
    _guard(target)
    volume = dist / "macos"
    app = _install_name(volume)
    grammar = grammar_digest(resources)
    installed(volume, target, host_hash, sidecars, grammar, resources=resources)
    contents = app / "Contents"
    if any(row["kind"] == "model" for row in resources):
        # Model approvals bind the signed bytes. Do not re-sign either file.
        from resources.bundled_model import native_assets
        for path in native_assets(contents / "Resources/staged/assets", resources).values():
            native(CODESIGN, "--verify", "--strict", "--all-architectures", str(path))
    main = contents / "MacOS/triai-desktop"
    original, vm = payload(host)
    # Only the app and its embedded programs need local code signatures.
    # Do not re-sign nested programs or sign the DMG itself.
    native(CODESIGN, "--force", "--sign", "-", "--options", "runtime", "--timestamp=none", str(app))
    _identity(app, load(ROOT.parents[1] / "apps/desktop/src-tauri/tauri.conf.json")["identifier"])
    require(payload(main, vm)[0] == original, "desktop executable changed during ad hoc signing")
    signed_host = digest(main)

    def verify():
        installed(volume, target, signed_host, sidecars, grammar, resources=resources)
        installed_resources(contents, resources)
        require(installed_icon(contents)["sha256"] == icon_hash, "macOS icon changed")
        for role in ("reader", "daemon"):
            _identity(contents / "MacOS" / ("triai-" + role), "com.ousc.triai.internal." + role)
        native(CODESIGN, "--verify", "--strict", "--all-architectures", str(app))

    verify()
    folder = dist / "dmg"
    folder.mkdir()
    link = volume / "Applications"
    link.symlink_to("/Applications", target_is_directory=True)
    try:
        subprocess.run(["/usr/bin/hdiutil", "create", "-srcfolder", volume, "-volname", "triAI",
                        "-format", "UDZO", "-fs", "HFS+", folder / "triAI.dmg"],
                       stdin=subprocess.DEVNULL, check=True, timeout=1200, cwd="/",
                       env={"PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LC_ALL": "C"})
    finally:
        link.unlink()
    require(set(volume.iterdir()) == {app}, "unexpected DMG inputs")
    verify()
