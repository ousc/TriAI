"""Shared private Linux install and menu operations."""
import ctypes
from contextlib import contextmanager
from hashlib import sha256
import os
from pathlib import Path
import stat
import tempfile

ICON = Path("share/triAI/256x256.png")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def directory(path):
    """Match the desktop's trusted directory policy, including sticky /tmp."""
    path = path.absolute()
    require(".." not in path.parts, "parent traversal in directory")
    for parent in reversed([path, *path.parents]):
        meta = parent.lstat()
        sticky = meta.st_uid == 0 and meta.st_mode & stat.S_ISVTX
        require(stat.S_ISDIR(meta.st_mode) and meta.st_uid in (0, os.geteuid())
                and (sticky or not meta.st_mode & 0o022), f"unsafe directory: {parent}")
    return path


def app_roots():
    home = Path.home()
    config = Path(os.environ.get("XDG_CONFIG_HOME") or home / ".config")
    data = Path(os.environ.get("XDG_DATA_HOME") or home / ".local/share")
    require(all(p.is_absolute() and ".." not in p.parts for p in (config, data)),
            "配置和数据目录须使用绝对路径")
    return config / "com.ousc.triai", data / "com.ousc.triai"


def check_destination(prefix):
    # The installation is disposable. Configuration and published stores
    # must survive removal, even when XDG roots use symbolic links.
    require(prefix.is_absolute() and ".." not in prefix.parts, "请使用绝对安装路径")
    for root in app_roots():
        for path in (root, root.resolve()):
            require(not prefix.is_relative_to(path) and not path.is_relative_to(prefix),
                    "安装目录与 triAI 配置或数据目录重叠，请另选目录")


def menu_spec(prefix):
    """Generate a desktop entry without shell expansion or desktop field codes."""
    require(os.geteuid() != 0, "请在自己的图形会话中安装菜单，勿使用 sudo")
    data = os.environ.get("XDG_DATA_HOME")
    base = Path(data) if data else Path.home() / ".local/share"
    for path in (prefix, base):
        require(path.is_absolute() and ".." not in path.parts
                and all(c.isalnum() or c in "/._-+ " for c in str(path)),
                "安装路径和应用数据目录请使用绝对路径，仅含文字、数字、空格或 . _ - +")
    # Different local builds can coexist. Do not mask the official desktop ID.
    suffix = sha256(os.fsencode(prefix)).hexdigest()[:16]
    menu = base / "applications" / f"com.ousc.triai.local{suffix}.desktop"
    require(not menu.is_relative_to(prefix), "菜单文件不能位于安装目录内")
    content = (
        "[Desktop Entry]\n"
        "Type=Application\n"
        "Name=triAI\n"
        "Comment=本地代码知识库\n"
        f'Exec="{prefix / "bin/triai-desktop"}"\n'
        f"Icon={prefix / ICON}\n"
        "Categories=Development;\n"
        "Terminal=false\n"
    )
    return menu, content.encode("utf-8")


def menu_entry(prefix):
    menu, content = menu_spec(prefix)
    require(not os.path.lexists(menu), "菜单文件已存在，请改用新目录或 --no-menu")
    return menu, content


def prepare_menu(folder):
    missing = []
    target = folder
    while not os.path.lexists(folder):
        missing.append(folder)
        folder = folder.parent
    directory(folder)
    for path in reversed(missing):
        path.mkdir(mode=0o700)
        directory(path)
    require(target.lstat().st_uid == os.geteuid(), "请使用当前用户自己的应用菜单目录")


def publish(rename, source, destination):
    # Linux AT_FDCWD and RENAME_NOREPLACE. Same filesystem, no fallback.
    directory(destination.parent)
    if rename(-100, os.fsencode(source), -100, os.fsencode(destination), 1) != 0:
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), destination)


@contextmanager
def _pending_menu(menu, content):
    prepare_menu(menu.parent)
    with tempfile.TemporaryDirectory(prefix=".triai-menu-", dir=menu.parent) as staging:
        pending = Path(staging) / "entry"
        with pending.open("xb") as output:
            output.write(content)
            os.fchmod(output.fileno(), 0o600)
        yield pending


def publish_menu(rename, menu, content):
    """Add a missing desktop entry without replacing an existing file."""
    with _pending_menu(menu, content) as pending:
        publish(rename, pending, menu)


def finish(tree, prefix, entry, rename):
    if entry:
        menu, content = entry
        with _pending_menu(menu, content) as pending:
            publish(rename, tree, prefix)
            try:
                publish(rename, pending, menu)
            except (OSError, ValueError) as error:
                raise ValueError(f"程序已安装，菜单创建失败。可直接打开 {prefix / 'bin/triai-desktop'}") from error
    else:
        publish(rename, tree, prefix)
