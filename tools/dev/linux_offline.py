"""Make a private reinstallable zipapp from an existing model-free Linux install."""
import argparse
import ctypes
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import stat
import subprocess
import sys
import tempfile
from zipfile import ZipFile, ZIP_DEFLATED, BadZipFile

if __name__ == "__main__" and __loader__ and hasattr(__loader__, "archive"):
    ARCHIVE = Path(__loader__.archive)
else:
    ARCHIVE = None
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from local_menu import (ICON, app_roots, check_destination, directory, finish, menu_entry,
                        menu_spec, publish_menu, require)


def pack(source, output):
    root = directory(source)
    sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
    from resources import AGENT_FILES
    from stage_bundle import COMPLETE_PROGRAMS
    programs = {"bin/" + name for name in (*COMPLETE_PROGRAMS, "triai-desktop")}
    programs.add("lib/triAI/grammar/probe")
    names = programs | {str(ICON)} | {"share/triai/" + name for name in AGENT_FILES}
    names.update("lib/triAI/grammar/" + name for name in
                 ("manifest.json", "Cargo.lock", "arkts.LICENSE", "cangjie.LICENSE"))
    expected = {root / name for name in names}
    expected.update(folder for path in list(expected) for folder in path.parents
                    if root in folder.parents)
    require(set(root.rglob("*")) == expected, "请使用不含模型的独立安装目录")
    base = directory(output.parent)
    with tempfile.TemporaryDirectory(dir=base) as temp:
        target = Path(temp) / "local.pyz"
        manifest = {}
        with ZipFile(target, "x", ZIP_DEFLATED, compresslevel=3) as archive:
            archive.write(__file__, "__main__.py")
            archive.write(Path(__file__).with_name("local_menu.py"), "local_menu.py")
            for name in sorted(names):
                path = root / name
                directory(path.parent)
                meta = path.lstat()
                require(not path.is_symlink() and path.is_file() and meta.st_nlink == 1
                        and meta.st_uid in (0, os.geteuid()) and not meta.st_mode & 0o6022
                        and 0 < meta.st_size <= 1 << 30, f"无效文件 {name}")
                data = path.read_bytes()
                archive.writestr("payload/" + name, data)
                manifest[name] = [sha256(data).hexdigest(), name in programs]
            archive.writestr("files.json", json.dumps(manifest, sort_keys=True))
        target.chmod(0o400)
        os.link(target, output)
    print(sha256(output.read_bytes()).hexdigest(), output)


def rename_api():
    rename = ctypes.CDLL(None, use_errno=True).renameat2
    rename.argtypes = (ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint)
    return rename


def verify_installation(prefix, *, check_menu, exact_modes):
    # Use the original installer as the inventory. Never trust paths supplied
    # by an existing installation, or recursively delete an installation tree.
    prefix = directory(prefix)
    menu, content = menu_spec(prefix)
    with ZipFile(ARCHIVE) as archive:
        manifest = json.loads(archive.read("files.json"))
    files = {prefix / name: (digest, 0o500 if program else 0o400)
             for name, (digest, program) in manifest.items()}
    files[prefix / "triAI.desktop"] = (sha256(content).hexdigest(), 0o500)
    dirs = {folder for path in files for folder in path.parents if prefix in folder.parents}
    for folder in [prefix, *sorted(dirs, key=lambda p: len(p.parts))]:
        meta = directory(folder).lstat()
        require(meta.st_uid == os.geteuid(), f"安装目录属主不符 {folder}")
        if exact_modes:
            require(stat.S_IMODE(meta.st_mode) == 0o700, f"安装目录权限不符 {folder}")
    require(set(prefix.rglob("*")) == files.keys() | dirs, "安装目录已变化，请核对文件")
    if check_menu:
        # An inaccessible menu must not be mistaken for an absent one.
        try:
            menu.lstat()
        except FileNotFoundError:
            pass
        else:
            directory(menu.parent)
            files[menu] = (sha256(content).hexdigest(), 0o600)
    stamps = {}
    for path, (expected, mode) in files.items():
        meta = path.lstat()
        require(stat.S_ISREG(meta.st_mode) and meta.st_nlink == 1
                and stat.S_IMODE(meta.st_mode) == mode and meta.st_uid == os.geteuid()
                and 0 < meta.st_size <= 1 << 30 and sha256(path.read_bytes()).hexdigest() == expected,
                f"安装文件与本版本不符 {path}")
        stamps[path] = (meta.st_dev, meta.st_ino, meta.st_ctime_ns)
    return files, dirs, stamps, menu, content


def maintain(prefix, repair):
    prefix = directory(prefix)
    files, dirs, stamps, menu, content = verify_installation(
        prefix, check_menu=True, exact_modes=False)
    if repair:
        if menu not in files:
            publish_menu(rename_api(), menu, content)
        print("菜单已就绪", menu)
        return
    # Check every unlink/rmdir parent before removing the first file.
    parents = dirs | {prefix, prefix.parent}
    if menu in files:
        parents.add(menu.parent)
    for folder in sorted(parents):
        directory(folder)
        require(os.access(folder, os.W_OK | os.X_OK, effective_ids=True)
                and not os.statvfs(folder).f_flag & os.ST_RDONLY,
                f"无法在此目录中删除文件，卸载已停止 {folder}")
    for path in files:
        directory(path.parent)
        meta = path.lstat()
        require(stamps[path] == (meta.st_dev, meta.st_ino, meta.st_ctime_ns), f"文件已变化 {path}")
        path.unlink()
    for folder in sorted(dirs, key=lambda p: len(p.parts), reverse=True):
        folder.rmdir()
    prefix.rmdir()
    print("已卸载 triAI，仓库配置和知识库已保留")


def private_folder(folder, created):
    # mkdir(parents=True) applies mode only to the final component. Create
    # each directory ourselves and never chmod a pre-existing path.
    if folder not in created:
        folder.mkdir(mode=0o700)
    fd = os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        meta = os.fstat(fd)
        require(stat.S_ISDIR(meta.st_mode) and meta.st_uid == os.geteuid(),
                f"安装目录类型或属主不符 {folder}")
        identity = (meta.st_dev, meta.st_ino)
        if folder not in created:
            os.fchmod(fd, 0o700)
            created[folder] = identity
        require(created[folder] == identity and stat.S_IMODE(os.fstat(fd).st_mode) == 0o700,
                f"安装目录已变化或权限不符 {folder}")
    finally:
        os.close(fd)


def check_runtime(programs):
    # Resolve dependencies without invoking a program or using developer paths.
    for program in sorted(programs):
        check = subprocess.run(["/lib64/ld-linux-x86-64.so.2", "--list", str(program)],
                               env={"LC_ALL": "C"}, capture_output=True, timeout=15)
        if check.returncode:
            detail = check.stderr.decode(errors="replace").strip().split(": ")[-3:]
            raise ValueError(f"{program.name} 运行库检查失败 · " + " ".join(detail))


def launch_help(prefix, menu):
    if menu is not None:
        print("菜单文件", menu)
    print("本版启动程序", prefix / "bin/triai-desktop")
    config, data = app_roots()

    def present(path):
        try:
            path.lstat()
        except FileNotFoundError:
            return False
        return True

    try:
        store = present(data / "initial/knowledge")
        profile = present(config / "selection/profile.json")
    except OSError:
        print("无法核对已有配置或知识库，请保留原配置和旧版程序。")
    else:
        if store and profile:
            print("请先用本版「打开知识库」。若无法打开，请勿清空配置，改用原版本。")
        elif store:
            print("已有知识库，未找到对应的仓库配置。请保留原库并核对配置备份。")
        elif profile:
            print("已有仓库配置，请先核对分支和提交。升级时请保留原配置和旧版程序。")
        else:
            print("首次使用：添加仓库 → 选择分支 → 保存 → 构建索引")


def install(prefix, no_menu):
    require(os.geteuid() != 0, "请以普通用户身份安装")
    prefix = prefix.absolute()
    check_destination(prefix)
    parent = directory(prefix.parent)
    require(not os.statvfs(parent).f_flag & os.ST_NOEXEC, "此目录禁止执行程序")
    if os.path.lexists(prefix):
        files, _, _, menu, content = verify_installation(
            prefix, check_menu=not no_menu, exact_modes=True)
        require(not os.statvfs(prefix).f_flag & os.ST_NOEXEC, "此目录禁止执行程序")
        check_runtime(path for path in files if path.parent == prefix / "bin"
                      or path == prefix / "lib/triAI/grammar/probe")
        if not no_menu and menu not in files:
            publish_menu(rename_api(), menu, content)
        print("已安装当前版本 triAI", prefix)
        launch_help(prefix, None if no_menu else menu)
        return
    entry = menu_spec(prefix) if no_menu else menu_entry(prefix)
    with ZipFile(ARCHIVE) as archive, tempfile.TemporaryDirectory(dir=parent) as temp:
        tree = Path(temp) / "app"
        created = {}
        private_folder(tree, created)
        for name, (expected, program) in json.loads(archive.read("files.json")).items():
            path = tree / name
            require(tree in path.parents and ".." not in path.parts, "无效路径")
            folder = tree
            for part in path.parent.relative_to(tree).parts:
                folder /= part
                private_folder(folder, created)
            data = archive.read("payload/" + name)
            require(sha256(data).hexdigest() == expected, f"文件损坏 {name}")
            with path.open("xb") as stream:
                stream.write(data)
                os.fchmod(stream.fileno(), 0o500 if program else 0o400)
        check_runtime([*(tree / "bin").iterdir(), tree / "lib/triAI/grammar/probe"])
        launcher = tree / "triAI.desktop"
        launcher.write_bytes(entry[1])
        launcher.chmod(0o500)
        for folder in created:
            private_folder(folder, created)
        finish(tree, prefix, None if no_menu else entry, rename_api())
    print("已安装 triAI", prefix)
    launch_help(prefix, None if no_menu else entry[0])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="triAI · Linux x86_64")
    if ARCHIVE:
        parser.add_argument("prefix", type=Path, nargs="?")
        action = parser.add_mutually_exclusive_group()
        action.add_argument("--no-menu", action="store_true", help="仅安装程序")
        action.add_argument("--repair-menu", action="store_true", help="恢复应用菜单")
        action.add_argument("--uninstall", action="store_true", help="移除指定目录中的本版本程序，保留知识库")
    else:
        parser.add_argument("source", type=Path)
        parser.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        require(sys.platform == "linux" and platform.machine() == "x86_64", "需要 Linux x86_64")
        if ARCHIVE:
            if args.repair_menu or args.uninstall:
                require(args.prefix is not None, "请指定安装目录")
                maintain(args.prefix, args.repair_menu)
            else:
                install(args.prefix or Path.home() / "triAI", args.no_menu)
        else:
            pack(args.source, args.output)
    except (OSError, subprocess.SubprocessError, BadZipFile, ValueError, KeyError) as error:
        parser.error(str(error))
