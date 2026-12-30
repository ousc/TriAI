"""Build and mount a private verification DMG. No release credentials or upload."""
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_identity import load
from macos.assemble import PROJECT, _native
from macos.host_image import APP, ICON, PROGRAM, stage
from macos.image_preflight import SYNTAX, installed, installed_icon, mounted
from macos.internal_pair import _identity
from resources import integration_index, regular, require, static_ssl, verify_validation_resources
from sign.macos.inspect_bundle import native
from sign.macos.reader_pin import CODESIGN
from sign.macos.verify_signed_reader import payload
from stage_bundle import COMPLETE_PROGRAMS, binary
from verify_artifacts import digest, snapshot

REPO = PROJECT.parents[2]


def elapsed(label, start):
    seconds = time.monotonic() - start
    print(f"{label} / {seconds:.1f} s", flush=True)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as out:
            print(f"- {label} · {seconds:.1f} s", file=out)


def run(label, *args, env=None):
    print(f"::group::{label}", flush=True)
    start = time.monotonic()
    try:
        subprocess.run(args, cwd=REPO, stdin=subprocess.DEVNULL, env=env, check=True)
    finally:
        print("::endgroup::", flush=True)
        elapsed(label, start)


def signed_copy(source, destination, target):
    # Never mutate the Cargo output, which can share its inode with deps/.
    original = snapshot(source)
    with source.open("rb") as src, destination.open("xb") as dst:
        shutil.copyfileobj(src, dst)
    destination.chmod(0o755)
    require(digest(destination) == digest(source) and snapshot(source) == original,
            "changed program input")
    binary(destination, target)
    identity = "com.ousc.triai.internal." + destination.name.removeprefix("triai-")
    native(CODESIGN, "--force", "--sign", "-", "--identifier", identity,
           "--options", "runtime", "--timestamp=none", str(destination))
    return _identity(destination, identity)


def build(root, target, commit, pair, pin):
    inspection = root / "inspection"
    run("Reader", sys.executable, "-B", "crates/daemon/build_reader.py", "--protocol-macos", target,
        "--stage-dir", inspection, "--target-dir", root / "reader")
    record = load(inspection / "reader.json")
    reader = inspection / ("triai-reader-" + target)
    require(record["schema"] == "triai-macos-reader-candidate/1"
            and record["profile"] == "release" and record["protocol"] == "request-v1"
            and record["target"] == target and record["file"] == reader.name
            and record["commit"] == commit and record["sha256"] == digest(reader)
            and record["cargo_lock"] == digest(REPO / "Cargo.lock")
            and record["static_only"] is True and record["release_authorized"] is False
            and record["isolation_checked"] is False and record["protocol_checked"] is False,
            "unexpected request reader candidate")
    cdhash = signed_copy(reader, pair / "triai-reader", target)
    daemon = dict(os.environ, TRIAI_MAC_INTERNAL_ADHOC="1", TRIAI_MAC_READER_CDHASH=cdhash,
                  TRIAI_INSTALLED_READER_SHA256=digest(pair / "triai-reader"),
                  CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS="false")
    cargo = ("cargo", "build", "--locked", "--target", target, "--release")
    args = (*cargo, "--target-dir", root / "native")
    run("Daemon and bootstrap", *args, "-p", "triai-daemon", "--features", "native,repository-sync,search-text",
        "--bin", "triai-daemon", "--bin", "triai-bootstrap", env=daemon)
    run("CLI and analyzer", *args, "-p", "triai-cli", "--bin", "triai",
        "-p", "triai-analysis", "--bin", "triai-analyzer")
    for name in COMPLETE_PROGRAMS:
        if name != "triai-reader":
            signed_copy(root / "native" / target / "release" / name, pair / name, target)
    hashes = {name: digest(pair / name) for name in COMPLETE_PROGRAMS}
    require(hashes["triai-reader"] == daemon["TRIAI_INSTALLED_READER_SHA256"],
            "reader changed after daemon binding")
    host_env = dict(os.environ, TRIAI_INSTALLED_RESOURCES_SHA256=pin,
                    TRIAI_INSTALLED_CLI_SHA256=hashes["triai"])
    for role in ("bootstrap", "daemon", "reader"):
        host_env["TRIAI_INSTALLED_" + role.upper() + "_SHA256"] = hashes["triai-" + role]
    run("Desktop host", *cargo, "--manifest-path", PROJECT / "Cargo.toml", "--target-dir", root / "host",
        "--features", "custom-protocol", "--bin", PROGRAM.name, env=host_env)
    return root / "host" / target / "release" / PROGRAM.name, hashes


def inventory(staged, target, pin, *, distribution=False):
    manifest = staged / "resources.json"
    require(snapshot(manifest)[2] <= 16 << 20 and digest(manifest) == pin,
            "wrong validation manifest")
    entries = load(manifest)
    assets = staged / "assets"
    if distribution:
        from resources import verify_distribution_resources
        index = verify_distribution_resources(assets, entries, pin, target, load(PROJECT / "tauri.conf.json")["version"])
    else:
        verify_validation_resources(assets, entries, pin)
        index = integration_index(assets, entries)
    ssl = index["static_openssl"]
    static_ssl.validate(target, ssl)
    prefix = Path(os.environ["OPENSSL_DIR"])
    require(prefix == Path(os.environ["OPENSSL_ROOT_DIR"])
            and all(digest(regular(prefix, "lib/" + name)) == pin
                    for name, pin in ssl["libraries"].items()), "changed static OpenSSL archives")
    require(index["target"] == target and index["version"] == load(PROJECT / "tauri.conf.json")["version"]
            and all(row["redistribute"] is distribution and row["kind"] != "model" for row in entries),
            "unexpected validation inventory")
    grammar = [row["sha256"] for row in entries if row["kind"] == "grammar" and row["path"] == SYNTAX]
    require(len(grammar) == 1, "missing target grammar")
    return grammar[0]


def package(root, target, commit, source, pin, *, distribution=False):
    grammar = inventory(source, target, pin, distribution=distribution)
    pair = root / "pair"
    pair.mkdir(mode=0o700)
    host, hashes = build(root, target, commit, pair, pin)
    require(len(set(hashes.values()) | {digest(host), grammar}) == 7, "reused executable")
    tree = root / "volume"
    inputs = {PROGRAM: host, ICON: PROJECT / "generated/icon.icns"}
    inputs.update({PROGRAM.parent / name: pair / name for name in COMPLETE_PROGRAMS})
    staged = APP / "Contents/Resources/staged"
    inputs[staged / "resources.json"] = source / "resources.json"
    for path in (source / "assets").rglob("*"):
        require(not path.is_symlink(), "redirected validation asset")
        if path.is_file():
            inputs[staged / path.relative_to(source)] = path
    copied = stage(tree, inputs)
    for name in COMPLETE_PROGRAMS:
        (tree / PROGRAM.parent / name).chmod(0o755)
    (tree / staged / "assets" / SYNTAX).chmod(0o755)
    installed(tree, target, copied[PROGRAM], hashes, grammar)
    original, vm = payload(host)
    native(CODESIGN, "--force", "--sign", "-", "--options", "runtime", "--timestamp=none",
           str(tree / APP))
    require(payload(tree / PROGRAM, vm)[0] == original, "host payload changed during signing")
    sealed = digest(tree / PROGRAM)

    def verify(volume):
        require({p.name for p in volume.iterdir() if not p.name.startswith(".")}
                == {APP.name, "Applications"} and os.readlink(volume / "Applications") == "/Applications",
                "unexpected verification volume")
        installed(volume, target, sealed, hashes, grammar)
        require(installed_icon(volume / APP / "Contents")["sha256"] == copied[ICON]
                and inventory(volume / staged, target, pin, distribution=distribution) == grammar, "changed installed assets")
        _identity(volume / APP, "com.ousc.triai")
        for name in COMPLETE_PROGRAMS:
            _identity(volume / PROGRAM.parent / name, "com.ousc.triai.internal." + name.removeprefix("triai-"))

    verify(tree)
    start = time.monotonic()
    image = root / ("triAI-" + target + ".dmg")
    subprocess.run(["/usr/bin/hdiutil", "create", "-srcfolder", tree, "-volname", "triAI",
                    "-format", "UDZO", "-fs", "HFS+", image], check=True, timeout=1200,
                   cwd="/", stdin=subprocess.DEVNULL,
                   env={"PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LC_ALL": "C"})
    checksum = digest(image)
    with mounted(image, checksum) as volume:
        verify(volume)
    require(digest(image) == checksum, "image changed while mounted")
    elapsed("DMG creation and mounted checks", start)
    return image


def main():
    target = os.environ["TARGET"]
    _native(target)
    commit = os.environ["GITHUB_SHA"]
    pin = os.environ["TRIAI_VALIDATION_RESOURCES_SHA256"]
    require(os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("GITHUB_EVENT_NAME") == "push"
            and os.environ.get("GITHUB_REF", "").startswith("refs/heads/verification/triai-")
            and os.environ.get("TRIAI_COMMIT") == commit and re.fullmatch("[0-9a-f]{64}", pin)
            and not any(key.startswith(("TRIAI_INSTALLED_", "TRIAI_MAC_", "TRIAI_LOCAL_"))
                        for key in os.environ), "expected an isolated verification branch")
    temp = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    os.umask(0o022)
    with tempfile.TemporaryDirectory(dir=temp) as scratch:
        image = package(Path(scratch), target, commit, temp / "resources" / target, pin)
        dest = temp / "verify-installers"
        dest.mkdir(mode=0o700)
        image.rename(dest / image.name)


if __name__ == "__main__":
    main()
