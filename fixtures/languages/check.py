"""Check the original UTF-8 bytes, without parsing or running grammar packages."""

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def measure(path, declaration, name):
    data = (ROOT / path).read_bytes()
    data.decode("utf-8")
    if b"\r" in data or data.startswith(b"\xef\xbb\xbf") or not data.endswith(b"\n"):
        raise ValueError(f"{path}: expected UTF-8, no BOM, LF line endings")
    definitions = list(re.finditer(rb"^" + declaration + rb" (\w+)\(", data, re.M))
    calls = list(re.finditer(rb"^ +return ((\w+)\(id\));?$", data, re.M))
    if [m[1] for m in definitions] != [name, b"resolve"] or [m[2] for m in calls] != [name]:
        raise ValueError(f"{path}: unexpected declarations or call")
    return data, {
        "bytes": len(data),
        "declaration": list(definitions[0].span(1)),
        "caller": list(definitions[1].span(1)),
        "reference": list(calls[0].span(2)),
        "call": list(calls[0].span(1)),
    }


def main():
    expected = json.loads((ROOT / "ranges.json").read_text(encoding="utf-8"))
    measured = {}
    for lang, ext, keyword in [
        ("cangjie", "cj", b"func"),
        ("arkts", "ets", b"export function"),
    ]:
        before = f"{lang}/before.{ext}"
        after = f"{lang}/after.{ext}"
        data, measured[before] = measure(before, keyword, b"lookup")
        updated, measured[after] = measure(after, keyword, b"lookupAt")
        # Apply rightmost edit first to preserve the original byte offsets.
        for role in ("reference", "declaration"):
            lo, hi = measured[before][role]
            data = data[:lo] + b"lookupAt" + data[hi:]
        if data != updated:
            raise ValueError(f"{lang}: applying both edits did not reproduce {after}")
    if measured != expected:
        raise ValueError(f"Unexpected byte ranges: {measured}")
    print("OK: 4 files, 16 UTF-8 byte ranges, 2 edit replays (no parser loaded)")


if __name__ == "__main__":
    main()
