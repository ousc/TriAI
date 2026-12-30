"""Build a private Linux desktop from trusted local sources. No packaging or launch.

Use Python 3.11+ with binutils and the workspace's pnpm and Cargo dependencies
already installed. Supply a separate directory of five locally built programs,
the original Tool::bundle directory and its independently recorded manifest
digest. The destination must be a new directory under a trusted existing parent.
Optionally provide a previously approved local model with its independent
installation.json digest. The installer never fetches models or runs inference.
"""
import argparse
import ctypes
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import re
import stat
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HOST = ROOT / "apps/desktop/src-tauri"
TARGET = "x86_64-unknown-linux-gnu"
GRAMMAR = {"manifest.json", "Cargo.lock", "probe", "arkts.LICENSE", "cangjie.LICENSE"}
sys.path.insert(0, str(Path(__file__).resolve().parent))
from local_menu import ICON, app_roots, check_destination, directory, finish, menu_entry, prepare_menu, require
sys.path.insert(0, str(ROOT / "crates/analysis/tests/grammar_distribution"))
from locks import static
from resources import AGENT_FILES
from linux.pair_preflight import inspect
from stage_bundle import COMPLETE_PROGRAMS
from verify_artifacts import digest, unique_object


def copy_file(source, output, *, executable, cargo=False, private_model=False):
    """Copy through a pinned descriptor and check the bytes before accepting."""
    before = source.lstat()
    limit = (1 << 30) if executable else (65536 if source.name == "manifest.json" else 16 << 20)
    if private_model:
        limit = (1 << 20) if source.name == "installation.json" else (1 << 63) - 1
    # Cargo may hardlink the desktop binary from deps/. Only this host output
    # may have aliases, and the installed copy always gets a new inode.
    require(stat.S_ISREG(before.st_mode) and 0 < before.st_size <= limit
            and before.st_uid in (0, os.geteuid()) and not before.st_mode & 0o6022
            and (cargo or before.st_nlink == 1)
            and (not executable or before.st_mode & 0o100), f"unsafe input: {source}")

    def stamp(meta):
        return meta.st_dev, meta.st_ino, meta.st_size, meta.st_ctime_ns, meta.st_mtime_ns

    fingerprint = sha256()
    fd = os.open(source, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_NOCTTY)
    with os.fdopen(fd, "rb") as src, output.open("xb") as dst:
        require(stamp(os.fstat(fd)) == stamp(before), "input replaced")
        remaining = before.st_size
        while remaining:
            data = src.read(min(remaining, 1024 * 1024))
            require(data, "short input")
            fingerprint.update(data)
            dst.write(data)
            remaining -= len(data)
        require(not src.read(1) and stamp(before) == stamp(os.fstat(fd)) == stamp(source.lstat()),
                "input changed during copy")
        mode = 0o500 if executable else 0o400
        os.fchmod(dst.fileno(), mode | 0o200 if private_model else mode)
    require(digest(output) == fingerprint.hexdigest(), "copy mismatch")
    return fingerprint.hexdigest()


def model_json(path):
    def invalid(_):
        raise ValueError("模型文件包含无效数字")

    data = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_object,
                      parse_constant=invalid)
    require(isinstance(data, dict), "模型文件应为 JSON 对象")
    return data


def stage_model(source, target, pin, hashes):
    """Copy only an independently pinned local installation. Never run its launcher."""
    roles = ("license", "weights", "tokenizer", "runtime", "launcher")
    target.mkdir(mode=0o700)
    manifest = target / "installation.json"
    hashes[manifest] = copy_file(source / manifest.name, manifest, executable=False, private_model=True)
    require(hashes[manifest] == pin, "离线模型清单与独立摘要不符")
    spec = model_json(manifest)
    require(set(spec) == {"model", "license_id", "dimensions", *roles}
            and type(spec["dimensions"]) is int and 1 <= spec["dimensions"] <= 65536
            and all(isinstance(spec[k], str) and spec[k].strip() and spec[k].isprintable()
                    for k in ("model", "license_id")), "离线模型清单字段无效")
    require(spec["license_id"].strip().casefold() not in {
        "unknown", "unlicensed", "none", "noassertion", "n/a", "unspecified",
        "undefined", "null", "tbd", "no license",
    }, "缺少有效的模型许可标识")

    paths = {manifest.name.casefold(): manifest.name}
    folders = {target}
    assets = {}
    for role in roles:
        asset = spec[role]
        require(isinstance(asset, dict) and set(asset) == {"file", "sha256"}
                and isinstance(asset["sha256"], str) and re.fullmatch("[0-9a-f]{64}", asset["sha256"])
                and isinstance(asset["file"], str), "模型资产格式无效")
        name = asset["file"]
        require(name.isprintable() and "\\" not in name and ":" not in name
                and all(part not in ("", ".", "..") for part in name.split("/")),
                "模型资产须使用安全的相对路径")
        require(name.casefold() not in paths, "模型资产名称重复")
        path = target / name
        for parent in reversed(path.relative_to(target).parents):
            if parent == Path("."):
                continue
            folder = target / parent
            if folder not in folders:
                require(parent.as_posix().casefold() not in paths, "模型资产路径冲突")
                paths[parent.as_posix().casefold()] = parent.as_posix()
                folder.mkdir(mode=0o700)
                folders.add(folder)
        paths[name.casefold()] = name
        original = source / name
        directory(original.parent)
        hashes[path] = copy_file(original, path, executable=role == "launcher", private_model=True)
        require(hashes[path] == asset["sha256"], f"模型资产摘要不符 {role}")
        assets[role] = path
    # Enumerate only declared directories. Never descend into an unlisted tree.
    for folder in folders:
        original = directory(source / folder.relative_to(target))
        expected = {p.name for p in folders | set(assets.values()) | {manifest} if p.parent == folder}
        for item in original.iterdir():
            require(item.name in expected, "模型目录中含未登记的文件或目录")
            expected.remove(item.name)
        require(not expected, "模型目录在安装期间发生变化")
    license_text = assets["license"].read_text(encoding="utf-8-sig")
    require(license_text.strip() and "\0" not in license_text, "模型许可原文为空或无效")
    tokenizer = model_json(assets["tokenizer"])
    require(set(tokenizer) == {"tokenizer", "config", "special_tokens_map", "tokenizer_config"}
            and all(isinstance(value, dict) for value in tokenizer.values()), "分词器配置不完整")
    return folders, assets["launcher"]


def build_desktop(pins):
    env = dict(os.environ)
    for key in ("TRIAI_INITIAL_HOST", "TAURI_CONFIG", "TRIAI_INSTALLED_RESOURCES_SHA256",
                "CARGO_BUILD_TARGET", "TRIAI_LOCAL_MODEL_SHA256"):
        require(key not in env, f"unset {key} for a local desktop build")
    rust = subprocess.check_output(["rustc", "-vV"], cwd=HOST, text=True)
    require("host: " + TARGET in rust.splitlines(), "native Linux GNU x86_64 Rust toolchain required")
    dist = HOST.parent / "dist"
    require(not dist.is_symlink(), "redirected frontend output")
    subprocess.run(["pnpm", "--filter", "@triai/desktop", "build"], cwd=ROOT, check=True)
    env.update(pins)
    command = ["cargo", "build", "--release", "--locked", "--features",
               "custom-protocol,local-grammar", "--bin", "triai-desktop",
               "--message-format=json-render-diagnostics"]
    result = subprocess.run(command, cwd=HOST, env=env, stdout=subprocess.PIPE, check=True)
    artifact = None
    finished = False
    for line in result.stdout.splitlines():
        item = json.loads(line)
        require(not finished, "unexpected output after Cargo completion")
        if item["reason"] == "build-finished":
            finished = item["success"] is True
        if item["reason"] == "compiler-artifact" and item.get("executable"):
            if item["target"]["name"] != "triai-desktop":
                continue
            require(artifact is None and item["target"]["kind"] == ["bin"]
                    and Path(item["manifest_path"]) == HOST / "Cargo.toml"
                    and {"custom-protocol", "local-grammar"} <= set(item["features"])
                    and "offline-smoke" not in item["features"], "unexpected desktop artifact")
            artifact = Path(item["executable"])
    require(finished and artifact is not None and artifact.is_absolute()
            and artifact.name == "triai-desktop", "missing desktop executable")
    directory(artifact.parent)
    return artifact


def install(args):
    require(sys.platform == "linux" and platform.machine() == "x86_64", "Linux x86_64 required")
    require("TRIAI_LOCAL_MODEL_SHA256" not in os.environ, "请先取消设置 TRIAI_LOCAL_MODEL_SHA256")
    require((args.model is None) == (args.model_sha256 is None), "--model 和 --model-sha256 须同时提供")
    model = None
    if args.model is not None:
        require(re.fullmatch("[0-9a-f]{64}", args.model_sha256), "模型摘要应为 64 位小写十六进制")
        model = directory(args.model)
    require(re.fullmatch("[0-9a-f]{64}", args.grammar_sha256), "expected lowercase SHA-256")
    programs, grammar = directory(args.bin_dir), directory(args.grammar)
    require({p.name for p in grammar.iterdir()} == GRAMMAR, "unexpected grammar files")
    prefix = args.prefix.absolute()
    check_destination(prefix)
    parent = directory(prefix.parent)
    require(prefix.name not in ("", ".", "..") and not os.path.lexists(prefix),
            "prefix must be new")
    require(not (os.statvfs(parent).f_flag & os.ST_NOEXEC),
            "安装目录所在文件系统禁止执行程序（noexec），请用 --prefix 选择允许执行的本机目录")
    require(not prefix.is_relative_to(grammar) and not prefix.is_relative_to(HOST.parent / "dist"),
            "destination overlaps the grammar or frontend build output")
    if model:
        require(not prefix.is_relative_to(model) and not model.is_relative_to(HOST.parent / "dist"),
                "模型目录与安装目录或构建目录重叠")
    entry = None if args.no_menu else menu_entry(prefix)
    if entry:
        menu, content = entry
        require(not any(menu.is_relative_to(path) for path in (grammar, HOST.parent / "dist")),
                "菜单目录与解析包或构建目录重叠")
        require(not model or not menu.is_relative_to(model), "菜单目录与模型目录重叠")
        prepare_menu(menu.parent)
    # A plain rename can replace an existing empty directory in a race.
    rename = ctypes.CDLL(None, use_errno=True).renameat2
    rename.argtypes = (ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint)
    rename.restype = ctypes.c_int
    with tempfile.TemporaryDirectory(prefix=".triai-build-", dir=parent) as temp:
        tree = Path(temp) / "private"
        tree.mkdir(mode=0o700)
        out = tree / "bin"
        out.mkdir(mode=0o700)
        bundle = tree / "lib/triAI/grammar"
        for folder in (tree / "lib", bundle.parent, bundle):
            folder.mkdir(mode=0o700)
        hashes = {}
        for name in sorted(GRAMMAR):
            hashes[bundle / name] = copy_file(grammar / name, bundle / name, executable=name == "probe")
        require(hashes[bundle / "manifest.json"] == args.grammar_sha256, "wrong grammar manifest")
        expected = static(bundle, TARGET)
        # Python's ordinary equality treats integral floats as integers.
        observed = json.loads((bundle / "manifest.json").read_bytes())
        require(json.dumps(expected, sort_keys=True) == json.dumps(observed, sort_keys=True),
                "grammar field type mismatch")
        inspect(bundle / "probe", True)
        for name in COMPLETE_PROGRAMS:
            hashes[out / name] = copy_file(programs / name, out / name, executable=True)
            inspect(out / name, True)
        pins = {"TRIAI_INSTALLED_" + role.upper() + "_SHA256": hashes[out / ("triai-" + role)]
                for role in ("daemon", "bootstrap", "reader")}
        pins["TRIAI_LOCAL_GRAMMAR_SHA256"] = args.grammar_sha256
        pins["TRIAI_INSTALLED_CLI_SHA256"] = hashes[out / "triai"]
        model_dirs, launcher = set(), None
        if model:
            model_dirs, launcher = stage_model(model, bundle.parent / "model", args.model_sha256, hashes)
            pins["TRIAI_LOCAL_MODEL_SHA256"] = args.model_sha256
        desktop = build_desktop(pins)
        host = out / "triai-desktop"
        hashes[host] = copy_file(desktop, host, executable=True, cargo=True)
        inspect(host, True)
        icon = tree / ICON
        icon.parent.parent.mkdir(mode=0o700)
        icon.parent.mkdir(mode=0o700)
        generated = directory(HOST / "generated")
        hashes[icon] = copy_file(generated / icon.name, icon, executable=False)
        with icon.open("rb") as image:
            require(image.read(24) == bytes.fromhex(
                "89504e470d0a1a0a 0000000d 49484452 00000100 00000100"),
                "品牌图标应为 256×256 PNG")
        executables = {out / name for name in COMPLETE_PROGRAMS} | {host, bundle / "probe"}
        require(len({hashes[p] for p in executables}) == len(executables), "duplicate executable")
        folders = {out, tree / "lib", bundle.parent, bundle, icon.parent, icon.parent.parent}
        # Match the packaged Skill path. No client profile is read or changed.
        integrations = directory(ROOT / "integrations")
        agent_dir = tree / "share/triai"
        for name in AGENT_FILES:
            source = integrations / name
            directory(source.parent)
            target = agent_dir / name
            for folder in reversed(target.parents):
                if folder.is_relative_to(agent_dir) and folder not in folders:
                    folder.mkdir(mode=0o700)
                    folders.add(folder)
            hashes[target] = copy_file(source, target, executable=False)
        for folder in model_dirs:
            meta = folder.lstat()
            require(stat.S_ISDIR(meta.st_mode) and meta.st_uid == os.geteuid()
                    and stat.S_IMODE(meta.st_mode) == 0o700, "模型目录权限异常")
        folders.update(model_dirs)
        require(set(tree.rglob("*")) == folders | hashes.keys(), "unexpected installation files")
        for path, checksum in hashes.items():
            directory(path.parent)
            meta = path.lstat()
            mode = 0o500 if path in executables else 0o400
            if path.parent in model_dirs:
                mode = 0o700 if path == launcher else 0o600
                require(meta.st_uid == os.geteuid(), "模型文件属主异常")
            require(stat.S_ISREG(meta.st_mode) and stat.S_IMODE(meta.st_mode) == mode
                    and meta.st_nlink == 1 and digest(path) == checksum,
                    "staged file changed")
            if mode & stat.S_IXUSR:
                require(os.access(path, os.X_OK, effective_ids=True),
                        f"当前用户无法执行 {path.relative_to(tree)}，请检查安装目录权限或改用其他 --prefix")
        finish(tree, prefix, entry, rename)
    print(prefix / "bin/triai-desktop")
    if entry:
        print(f"菜单文件 {menu}", file=sys.stderr)
        print("在应用菜单中搜索 TriAI。", file=sys.stderr)
    config, data = app_roots()
    if os.path.lexists(data / "initial/knowledge"):
        print("已有知识库，请先用新版本打开，保留原配置和旧版本。", file=sys.stderr)
    elif os.path.lexists(config / "selection/profile.json"):
        print("已保存仓库，请核对分支后构建索引。", file=sys.stderr)
    else:
        print("首次打开时，添加仓库、选择分支，保存后点击「构建索引」。", file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, required=True)
    parser.add_argument("--grammar", type=Path, required=True)
    parser.add_argument("--grammar-sha256", required=True, help="independent SHA-256 of manifest.json")
    parser.add_argument("--model", type=Path, metavar="DIR", help="已核准的本机离线模型目录")
    parser.add_argument("--model-sha256", metavar="HEX", help="独立核准的 installation.json 原始字节 SHA-256")
    parser.add_argument("--prefix", type=Path, required=True)
    parser.add_argument("--no-menu", action="store_true", help="仅安装到指定目录，不创建应用菜单项")
    try:
        install(parser.parse_args())
    except (OSError, ValueError, TypeError, KeyError, AttributeError, RecursionError,
            subprocess.SubprocessError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
