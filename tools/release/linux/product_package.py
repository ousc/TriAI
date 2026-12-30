"""Static inspection of complete Tauri bundles. Never invoke an installer, AppRun or ldd."""
import mmap
import os
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import tarfile
import tempfile

from build_identity import load
from internal_archives import format_header
from resources import AGENT_FILES, integration_index, regular, require, verify_resources
from resources.bundled_model import native_assets
from stage_bundle import COMPLETE_PROGRAMS, binary
from verify_artifacts import digest, snapshot
from . import pair_preflight as elf
from .product_entry import install_entry

TARGET = "x86_64-unknown-linux-gnu"
HOST = "triai-desktop"
PRODUCT = "triAI"
ENV = {"PATH": "/usr/bin:/bin", "LC_ALL": "C"}
CLIENT_FILES = {name.removeprefix("clients/") for name in AGENT_FILES if name.startswith("clients/")}
STAGED = Path("usr/lib") / PRODUCT / "staged"
GRAMMAR = STAGED / "assets/grammar/triai-syntax"
MODEL_WORKER = STAGED / "assets/model/triai-embed-worker"
PROGRAMS = tuple(Path("usr/bin") / name for name in (HOST, *COMPLETE_PROGRAMS))
OPENSSL = {"libssl.so.3", "libcrypto.so.3"}
SYSTEM_RUNTIME = OPENSSL | {elf.CPP}


def _check_runtime(lib):
    # NSS's libssl3.so is unrelated to OpenSSL's libssl.so.3.
    if lib.startswith(("libssl.so", "libcrypto.so", "libstdc++.so")):
        require(lib in SYSTEM_RUNTIME, "unsupported Ubuntu 24.04 runtime: " + lib)


def _runtime_packages(programs):
    closure = {lib for row in programs for lib in row["closure"]}
    packages = ["libstdc++6"]
    if OPENSSL & closure:
        packages.append("libssl3t64")
    versions = {}
    for package in packages:
        status, version = subprocess.check_output(
            ["/usr/bin/dpkg-query", "-W", "-f=${Status}\\t${Version}", package + ":amd64"],
            text=True, env=ENV, timeout=10).split("\t")
        require(status == "install ok installed" and version, "missing system runtime: " + package)
        versions[package] = version
    return versions


def debian_dependencies(tree):
    """Compute the merged minimum versions for every ELF, including the parser."""
    # Give dpkg-shlibdeps a clean control directory, never one from an archive.
    with tempfile.TemporaryDirectory() as tmp:
        metadata = Path(tmp) / "debian"
        metadata.mkdir()
        (metadata / "control").write_text(
            "Source: triai\nSection: utils\nPriority: optional\nMaintainer: TriAI\n\n"
            "Package: triai\nArchitecture: amd64\nDescription: TriAI desktop\n")
        paths = [(tree / name).absolute() for name in (*PROGRAMS, GRAMMAR)]
        model = native_assets(tree / STAGED / "assets", load(tree / STAGED / "resources.json"))
        paths.extend(path.absolute() for path in model.values())
        line = subprocess.check_output(
            ["/usr/bin/dpkg-shlibdeps", "-O", *("-e" + str(path) for path in paths)],
            cwd=tmp, env=ENV, text=True, timeout=180).strip()
    require(line.startswith("shlibs:Depends=") and len(line.splitlines()) == 1,
            "unexpected system dependency result")
    deps = line.partition("=")[2]
    names = {part.strip().split()[0].split(":")[0] for part in deps.split(",") if part.strip()}
    required = {"libc6", "libstdc++6", "libwebkit2gtk-4.1-0"}
    # Only direct DT_NEEDED entries belong in Depends. Transitive providers
    # are checked separately for both package formats below.
    direct = {lib for path in paths for lib in elf.inspect(path, True).dependencies}
    for lib in direct:
        _check_runtime(lib)
    if OPENSSL & direct:
        required.add("libssl3t64")
    require(required <= names and names & {"libgtk-3-0", "libgtk-3-0t64"},
            "missing product dependencies")
    return deps


def tree_inventory(tree, *, runtime_extract=False):
    snapshot(tree, folder=True)
    result = {}
    for path in sorted(tree.rglob("*")):
        folder = path.is_dir()
        snapshot(path, folder=folder)
        mode = stat.S_IMODE(path.stat().st_mode)
        directory_mode = 0o700 if runtime_extract else 0o755
        require(mode == directory_mode if folder else mode in (0o644, 0o755), "invalid product tree mode")
        require(folder or path.stat().st_nlink == 1, "linked product file")
        result[path.relative_to(tree).as_posix()] = (mode, None if folder else digest(path))
    return result


def stage_tree(tree, stage, host, icon, skill):
    """Make a single usr tree without modifying any compiled-in content pin."""
    tree.mkdir()
    tree.chmod(0o755)

    def install(source, relative, executable=False):
        snapshot(source)
        if executable:
            binary(source, TARGET)
        out = tree / "usr" / relative
        out.parent.mkdir(parents=True, exist_ok=True)
        with source.open("rb") as src, out.open("xb") as dst:
            shutil.copyfileobj(src, dst)
        out.chmod(0o755 if executable else 0o644)
        require(digest(out) == digest(source), "product file changed during staging")

    install(host, "bin/" + HOST, True)
    for name in COMPLETE_PROGRAMS:
        install(regular(stage, "bin/" + name + "-" + TARGET), "bin/" + name, True)
    prefix = "lib/" + PRODUCT + "/staged/"
    entries = load(stage / "resources.json")
    verify_resources(stage / "assets", entries)
    pins = integration_index(stage / "assets", entries)["integrations"]
    install(stage / "resources.json", prefix + "resources.json")
    paths = {entry[field] for entry in entries for field in ("path", "license")}
    require("grammar/triai-syntax" in paths, "missing grammar executable")
    for name in sorted(paths):
        install(regular(stage / "assets", name), prefix + "assets/" + name,
                name in ("grammar/triai-syntax", "model/triai-embed-worker"))
    # The input and installation directories have the same relative layout.
    integrations = skill.parents[1]
    snapshot(integrations, folder=True)
    require(skill == integrations / "skills/triai", "unexpected Skill source")
    for name in AGENT_FILES:
        source = regular(integrations, name)
        require(digest(source) == pins[name], "unapproved integration: " + name)
        install(source, "share/triai/" + name)
    install_entry(tree, icon)
    for directory in tree.rglob("*"):
        if directory.is_dir() and not directory.is_symlink():
            directory.chmod(0o755)
    inventory = tree_inventory(tree / "usr")
    for name in AGENT_FILES:
        require(inventory.get("share/triai/" + name) == (0o644, pins[name]),
                "staged integration changed: " + name)
    return inventory


def _deb(package, tree, version):
    fields = {}
    for key in ("Package", "Version", "Architecture", "Depends"):
        fields[key] = subprocess.check_output(
            ["/usr/bin/dpkg-deb", "-f", package, key], text=True, env=ENV, timeout=30).strip()
    require(re.fullmatch(r"[a-z0-9][a-z0-9+.-]+", fields["Package"]) and
            fields["Version"] == version and fields["Architecture"] == "amd64",
            "wrong Debian package identity")
    deps = {part.strip().split()[0].split(":")[0] for part in fields["Depends"].split(",") if part.strip()}
    require("libwebkit2gtk-4.1-0" in deps and deps.intersection({"libgtk-3-0", "libgtk-3-0t64"}),
            "missing WebKitGTK or GTK Debian dependency")
    # Read just the data archive. Do not install it or run maintainer scripts.
    with tempfile.TemporaryFile() as stream:
        subprocess.run(["/usr/bin/dpkg-deb", "--fsys-tarfile", package], stdout=stream,
                       env=ENV, timeout=180, check=True)
        stream.seek(0)
        tree.mkdir()
        seen = set()
        with tarfile.open(fileobj=stream, mode="r:") as data:
            for member in data:
                path = Path(member.name)
                require(not path.is_absolute() and ".." not in path.parts and path not in seen,
                        "unsafe or duplicate Debian path")
                seen.add(path)
                require(member.uid == member.gid == 0, "non-root Debian owner: "+member.name)
                require((member.isdir() or member.isreg()) and not member.mode & 0o7022,
                        "unexpected Debian member or permissions: "+member.name)
                if path == Path("."):
                    require(member.isdir(), "invalid Debian root")
                    continue
                data.extract(member, tree, filter="data")
                # tarfile's data filter normalizes some modes. A repair by
                # the inspector must not make an unusable installer pass.
                if member.isreg():
                    require(stat.S_IMODE((tree/path).lstat().st_mode) == stat.S_IMODE(member.mode),
                            "Debian file mode normalized: "+member.name)
                else:
                    require(member.mode & 0o555 == 0o555, "inaccessible Debian directory: "+member.name)
    return fields


def _squashfs_offset(package):
    # A type-2 image places a SquashFS v4 superblock after the ELF runtime.
    # Obtain the boundary without asking the untrusted ELF for its offset.
    with package.open("rb") as src, mmap.mmap(src.fileno(), 0, access=mmap.ACCESS_READ) as image:
        table = struct.unpack_from("<Q", image, 40)[0]
        width, count = struct.unpack_from("<HH", image, 58)
        require(table >= 64 and width == 64 and count > 0, "invalid AppImage ELF section table")
        offset = table + width * count
        require(offset + 96 <= len(image) and image[offset:offset+4] == b"hsqs",
                "missing AppImage SquashFS at ELF boundary")
        require(struct.unpack_from("<HH", image, offset+28) == (4, 0) and
                96 <= struct.unpack_from("<Q", image, offset+40)[0] <= len(image)-offset,
                "invalid AppImage SquashFS header")
        return offset


def _image(package, tree):
    require(package.stat().st_mode & 0o7777 == 0o755, "expected executable AppImage")
    offset = _squashfs_offset(package)
    subprocess.run(["/usr/bin/unsquashfs", "-no-progress", "-no-xattrs", "-strict-errors",
                    "-processors", "2", "-offset", str(offset), "-dest", tree, package],
                   check=True, timeout=240, env=ENV, stdout=subprocess.DEVNULL)
    entry = tree/"AppRun"
    require(entry.resolve(strict=True).is_relative_to(tree) and entry.is_file()
            and entry.stat().st_mode & 0o7777 == 0o755, "invalid AppImage launch entry")
    return {"type": 2, "squashfs_offset": offset}


def _entrypoints(tree, suffix):
    from .product_archives import LAUNCH
    from .product_entry import DESKTOP

    desktop = regular(tree, "usr/share/applications/triai.desktop")
    icons = list(tree.glob("usr/share/icons/hicolor/*/apps/triai.png"))
    require(desktop.read_bytes() == DESKTOP.encode() and len(icons) == 1,
            "unexpected application entry")
    if suffix == ".deb":
        require({p.name for p in tree.iterdir()} == {"usr"}, "unexpected Debian root")
        return
    expected = {"AppRun", "usr", ".DirIcon", desktop.name, "triai.png"}
    require({p.name for p in tree.iterdir()} == expected, "unexpected AppImage root")
    for name, reference in [("AppRun", LAUNCH.encode()), (desktop.name, desktop.read_bytes()),
                            (icons[0].name, icons[0].read_bytes()), (".DirIcon", icons[0].read_bytes())]:
        path = regular(tree, name)
        require(path.stat().st_nlink == 1 and path.read_bytes() == reference,
                "AppImage entry point differs: " + name)


def _layout(tree, names):
    snapshot(tree, folder=True)
    programs = {tree/"usr/bin"/name for name in names}
    # These two data directories share the CLI's basename. Only real
    # directories at these exact paths are exempt from the shadow check.
    shared = tree/"usr/share/triai"
    data_dirs = {shared, shared/"skills/triai"}
    for item in tree.rglob("*"):
        mode = item.lstat().st_mode
        if item in data_dirs:
            require(stat.S_ISDIR(mode), "invalid triAI data directory")
        elif item.name in names:
            require(item in programs and stat.S_ISREG(mode), "shadow program: "+str(item.relative_to(tree)))
        if stat.S_ISLNK(mode):
            require(not Path(os.readlink(item)).is_absolute() and item.resolve(strict=True).is_relative_to(tree),
                    "external AppImage link: "+str(item.relative_to(tree)))
        else:
            require((stat.S_ISREG(mode) or stat.S_ISDIR(mode)) and not mode & 0o7022,
                    "unsafe installed permissions: "+str(item.relative_to(tree)))
    for relative in ("usr", "usr/bin", "usr/lib", "usr/lib/"+PRODUCT, "usr/lib/"+PRODUCT+"/staged"):
        snapshot(tree/relative, folder=True)
        require((tree/relative).stat().st_mode & 0o555 == 0o555, "inaccessible directory: "+relative)
    clients = shared/"clients"
    snapshot(clients, folder=True)
    require({item.name for item in clients.iterdir()} == CLIENT_FILES,
            "missing or extra MCP client files")


def _dependencies(tree, programs):
    # Reuse the daemon/reader ABI and pure-reader constraints, without
    # interpreting installed code. No dynamic loader runs against the package.
    pair = elf.preflight(tree/"usr/bin", None, os.environ)
    require(not pair["errors"], "; ".join(pair["errors"]))
    for name in ("triai-daemon", "triai-reader"):
        inspected = pair["programs"][name]
        require(inspected["compatible"] and inspected["sha256"] == programs[name]["sha256"],
                "preflight inspected a different program: "+name)
    # The pair preflight resolves the system closure. Check the entire set,
    # including indirect ABI providers, against the bundled search paths.
    roots = [tree/d for d in ("usr/lib", "usr/lib64", "usr/lib/x86_64-linux-gnu",
                              "lib", "lib64", "lib/x86_64-linux-gnu")]
    protected = set(pair["libraries"]) | {Path(elf.LOADER).name} | SYSTEM_RUNTIME
    for folder in roots:
        for lib in protected:
            require(not (folder/lib).exists(), "packaged library shadows verified service ABI: "+lib)
        if (folder/"glibc-hwcaps").is_dir():
            require(not any(p.name in protected for p in (folder/"glibc-hwcaps").rglob("*")),
                    "packaged hwcaps library shadows verified service ABI")
    providers = {}

    def resolve(lib):
        _check_runtime(lib)
        if lib not in providers:
            bundled = {p.resolve(strict=True) for folder in roots if (p := folder/lib).is_file()}
            require(len(bundled) <= 1, "ambiguous packaged provider: "+lib)
            require(not bundled or lib not in SYSTEM_RUNTIME, "expected system provider: " + lib)
            path = bundled.pop() if bundled else elf.system(lib)
            providers[lib] = elf.inspect(path, False)
        return providers[lib]

    parser = regular(tree, GRAMMAR.as_posix())
    require(stat.S_IMODE(parser.stat().st_mode) == 0o755, "invalid grammar executable mode")
    grammar = {"sha256": digest(parser)}
    images = [(tree/"usr/bin"/name, row, True) for name, row in programs.items()]
    images.append((parser, grammar, True))
    model = native_assets(tree / STAGED / "assets", load(tree / STAGED / "resources.json"))
    for role, path in model.items():
        require(role != "launcher" or path == tree / MODEL_WORKER, "wrong worker location")
        images.append((path, {"sha256": digest(path)}, role == "launcher"))
    for path, row, executable in images:
        name = path.name
        image = elf.inspect(path, executable)
        linked = set(image.dependencies)
        pending = [(name, image)]
        closure = set()
        while pending:
            owner, current = pending.pop()
            for lib in current.dependencies:
                provider = resolve(lib)
                missing = current.needs.get(lib, set()) - provider.definitions
                require(not missing, f"{name}: {owner} needs {lib}: missing {sorted(missing)}")
                if lib not in closure:
                    closure.add(lib)
                    pending.append((lib, provider))
        if name == HOST:
            require({"libwebkit2gtk-4.1.so.0", "libgtk-3.so.0"} <= linked, "desktop GTK dependencies")
        else:
            require(not any(dep.startswith(("libwebkit", "libgtk", "libjavascriptcoregtk"))
                            for dep in closure), "GUI dependency in "+name)
        row["needed"] = sorted(linked)
        row["closure"] = sorted(closure)
        if path in model.values():
            programs[path.relative_to(tree).as_posix()] = row
    return grammar


def _resource_mode(source, installed, executable):
    for path in (source, installed):
        mode = stat.S_IMODE(path.stat().st_mode)
        require(not mode & 0o7022 and mode & 0o444 == 0o444 and path.stat().st_nlink == 1,
                "unsafe or unreadable resource: "+path.name)
        require(mode & 0o111 == executable, "unexpected resource executable permission: "+path.name)


def verify_package(package, stage, target, version, host, *, expected_usr=None):
    """Match a Linux installer to the locked stage and its build's desktop executable."""
    package, stage, host = (Path(p).absolute() for p in (package, stage, host))
    require(os.geteuid() != 0 and target == TARGET and package.suffix in (".deb", ".AppImage"),
            "expected unprivileged Linux x86_64 package inspection")
    before = snapshot(package)
    format_header(package)
    snapshot(stage, folder=True)
    snapshot(stage/"bin", folder=True)
    require({item.name for item in (stage/"bin").iterdir()} == {n+"-"+target for n in COMPLETE_PROGRAMS},
            "missing or extra staged programs")
    sources = {n: stage/"bin"/(n+"-"+target) for n in COMPLETE_PROGRAMS}
    sources[HOST] = host
    programs = {}
    for name, source in sources.items():
        snapshot(source)
        binary(source, target)
        programs[name] = {"sha256": digest(source)}
    require(len({p["sha256"] for p in programs.values()}) == len(sources), "reused product program")
    entries = load(stage/"resources.json")
    verify_resources(stage/"assets", entries)
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp).resolve()/"root"
        metadata = _deb(package, tree, version) if package.suffix == ".deb" else _image(package, tree)
        _layout(tree, programs)
        if expected_usr is not None:
            require(tree_inventory(tree / "usr") == expected_usr, "installed usr tree differs")
            _entrypoints(tree, package.suffix)
        for name, row in programs.items():
            installed = regular(tree, "usr/bin/"+name)
            require(installed.stat().st_mode & 0o7777 == 0o755 and installed.stat().st_nlink == 1,
                    "expected isolated executable: "+name)
            binary(installed, target)
            require(digest(installed) == row["sha256"], "wrong installed program: "+name)
        resources = tree/"usr/lib"/PRODUCT/"staged"
        require({item.name for item in resources.iterdir()} == {"assets", "resources.json"} and
                digest(regular(resources,"resources.json")) == digest(stage/"resources.json"),
                "changed installed resource inventory")
        _resource_mode(stage/"resources.json", resources/"resources.json", 0)
        status = verify_resources(resources/"assets", entries)
        pins = integration_index(resources/"assets", entries)["integrations"]
        for name in AGENT_FILES:
            item = regular(tree, "usr/share/triai/" + name)
            require(item.stat().st_nlink == 1 and stat.S_IMODE(item.stat().st_mode) == 0o644
                    and digest(item) == pins[name], "installed integration changed: " + name)
        for folder in [resources/"assets", *(p for p in (resources/"assets").rglob("*") if p.is_dir())]:
            require(folder.stat().st_mode & 0o555 == 0o555, "inaccessible packaged asset directory")
        for entry in entries:
            for key in ("path", "license"):
                name = entry[key]
                installed = regular(resources/"assets", name)
                original = regular(stage/"assets", name)
                _resource_mode(original, installed, 0 if key == "license" else original.stat().st_mode & 0o111)
        grammar = _dependencies(tree, programs)
        if package.suffix == ".deb":
            require(metadata["Depends"] == debian_dependencies(tree),
                    "Debian dependency declarations differ from installed ELF requirements")
    result = dict(static_only=True, target=target, version=version, metadata=metadata,
                  runtime_packages=_runtime_packages([*programs.values(), grammar]),
                  sha256=digest(package), programs=programs, grammar=grammar, resources=status)
    require(before == snapshot(package), "package changed during inspection")
    return result
