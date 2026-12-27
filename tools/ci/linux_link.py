#!/usr/bin/python3
"""Keep LadybugDB's bundled Zstd private when linking a Tantivy executable.

Rust extracts the whole static LadybugDB archive to a temporary file. Rewrite
only that archive's own ZSTD_* definitions and references in a private copy.
Never alter Cargo artifacts, relax duplicate checks, or share compressor ABIs.
"""
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def link(args):
    indices = [i for i, arg in enumerate(args)
               if arg.startswith("-Wl,/") and arg.endswith("/liblbug.a")]
    if len(indices) != 1:
        raise ValueError("expected one extracted static liblbug.a")
    index = indices[0]
    source = Path(args[index][4:])
    with tempfile.TemporaryDirectory(prefix="triai-link-") as tmp:
        mapping = Path(tmp) / "symbols"
        private = Path(tmp) / "liblbug.a"
        names = subprocess.check_output(
            ["/usr/bin/nm", "--defined-only", "--extern-only", source], text=True)
        symbols = sorted(set(re.findall(r"^[0-9a-fA-F]+ [A-Z] (ZSTD_[A-Za-z0-9_]+)$", names, re.M)))
        if not {"ZSTD_compress", "ZSTD_decompress"} <= set(symbols):
            raise ValueError("unexpected LadybugDB compression archive")
        mapping.write_text("".join(f"{s} triai_lbug_{s}\n" for s in symbols), encoding="ascii")
        subprocess.run(["/usr/bin/objcopy", "--redefine-syms", mapping, source, private], check=True)
        args[index] = "-Wl," + str(private)
        return subprocess.call(["/usr/bin/gcc-13", *args])


if __name__ == "__main__":
    sys.exit(link(sys.argv[1:]))
