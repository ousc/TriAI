"""Read a bounded Finder catalog from the read-only DMG without launching Finder."""
import hashlib
import os
import stat
import struct

from internal_archives import require
from macos import backdrop
from verify_artifacts import snapshot


class Block:
    def __init__(self, data):
        self.data = memoryview(data)

    def take(self, n):
        require(0 <= n <= len(self.data), "truncated Finder data")
        value, self.data = self.data[:n], self.data[n:]
        return bytes(value)

    def integer(self):
        return int.from_bytes(self.take(4), "big")


def positions(data):
    # The buddy allocator stores offsets relative to byte four. Walk only
    # live DSDB nodes; stale icon positions may remain in deallocated pages.
    header = Block(data)
    require(header.take(8) == b"\0\0\0\1Bud1", "unsupported Finder catalog")
    start, size = header.integer(), header.integer()
    require(header.integer() == start and start + size + 4 <= len(data), "invalid allocator")
    directory = Block(data[4+start:4+start+size])
    count = directory.integer()
    require(1 <= count <= 4096, "invalid block count")
    directory.take(4)
    table = [directory.integer() for _ in range(count)]
    directory.take((-count % 256) * 4)
    names = directory.integer()
    require(0 < names <= 64, "invalid Finder table")
    roots = []
    for _ in range(names):
        key = directory.take(directory.take(1)[0])
        index = directory.integer()
        if key == b"DSDB":
            roots.append(index)
    require(len(roots) == 1, "missing Finder tree")
    visited = set()

    def block(index):
        require(0 < index < count and index not in visited, "invalid Finder child")
        visited.add(index)
        addr = table[index]
        offset, length = (addr & ~31) + 4, 1 << (addr & 31)
        require(32 <= length <= 65536 and offset+length <= len(data), "invalid Finder page")
        return Block(memoryview(data)[offset:offset+length])

    tree = block(roots[0])
    pending = [tree.integer()]
    result = {}
    sizes = {b"bool": 1, b"long": 4, b"shor": 4, b"type": 4, b"comp": 8, b"dutc": 8}
    records = 0
    while pending:
        node = block(pending.pop())
        last, n = node.integer(), node.integer()
        records += n
        require(records <= 2048, "excessive Finder catalog")
        if last:
            pending.append(last)
        for _ in range(n):
            if last:
                pending.append(node.integer())
            name = node.take(node.integer()*2).decode("utf-16-be")
            code, kind = node.take(4), node.take(4)
            if kind in (b"ustr", b"blob"):
                length = node.integer() * (2 if kind == b"ustr" else 1)
            else:
                require(kind in sizes, "unsupported Finder record")
                length = sizes[kind]
            value = node.take(length)
            if code == b"Iloc" and name in ("triAI.app", "Applications"):
                require(kind == b"blob" and length == 16 and name not in result, "invalid icon position")
                result[name] = struct.unpack(">II", value[:8])
    return result


def verify(volume):
    require(os.statvfs(volume).f_flag & os.ST_RDONLY, "writable DMG mount")
    link = volume / "Applications"
    require(stat.S_ISLNK(link.lstat().st_mode) and os.readlink(link) == "/Applications",
            "unexpected installation link")
    require({p.name for p in volume.iterdir() if not p.name.startswith(".")}
            == {"triAI.app", "Applications"}, "unexpected visible DMG contents")
    snapshot(volume / ".background", folder=True)
    image = volume / ".background" / backdrop.NAME
    expected = backdrop.png()
    require(snapshot(image)[2] == len(expected) and image.stat().st_nlink == 1
            and image.read_bytes() == expected, "unexpected DMG background")
    store = volume / ".DS_Store"
    require(snapshot(store)[2] <= 4*1024*1024 and store.stat().st_nlink == 1, "invalid Finder catalog")
    found = positions(store.read_bytes())
    require(found == {"triAI.app": (backdrop.LEFT, backdrop.Y),
                      "Applications": (backdrop.RIGHT, backdrop.Y)}, "installation icons misplaced")
    return dict(layout=backdrop.layout(), positions=found,
                background_sha256=hashlib.sha256(expected).hexdigest())
