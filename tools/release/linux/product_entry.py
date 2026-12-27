"""Add triAI's menu entry and generated icon to a private Linux package tree."""
import os
from pathlib import Path
import struct


DESKTOP = """[Desktop Entry]
Type=Application
Name=triAI
Exec=triai-desktop
Icon=triai
Terminal=false
Categories=Development;
"""


def _directory(root: Path, relative: str) -> Path:
    for part in Path(relative).parts:
        root = root / part
        root.mkdir(exist_ok=True)
        if root.is_symlink() or not root.is_dir():
            raise ValueError("invalid desktop entry directory")
        root.chmod(0o755)
    return root


def _write(path: Path, data: bytes) -> None:
    with path.open("xb") as out:
        out.write(data)
        os.fchmod(out.fileno(), 0o644)


def install_entry(tree: Path, icon: Path) -> None:
    """Stage only. Never replace existing package entries or update system caches."""
    if tree.is_symlink() or not tree.is_dir() or tree.resolve() == Path("/"):
        raise ValueError("expected a package staging directory")
    if icon.is_symlink() or not icon.is_file():
        raise ValueError("missing generated application icon")
    png = icon.read_bytes()
    if len(png) < 33 or png[:16] != b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR":
        raise ValueError("invalid PNG header")
    width, height = struct.unpack_from(">II", png, 16)
    if not width or not height:
        raise ValueError("invalid application icon size")
    share = _directory(tree, "usr/share")
    desktop = _directory(share, "applications") / "triai.desktop"
    image = _directory(share, f"icons/hicolor/{width}x{height}/apps") / "triai.png"
    if any(path.exists() or path.is_symlink() for path in (desktop, image)):
        raise ValueError("desktop entry or icon already staged")
    _write(image, png)
    _write(desktop, DESKTOP.encode("utf-8"))
