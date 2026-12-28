"""Seal a statically linked parser. Runtime verification is the default."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from locks import ROOT, REPO, TARGETS, PINS, describe, static, regular, require, digest, load


def verify(folder, target):
    expected = static(folder, target)
    with tempfile.TemporaryDirectory() as d:
        binary = Path(d) / expected["binary"]
        shutil.copy2(folder / binary.name, binary)
        require(digest(binary) == expected["sha256"], "copy changed")
        env = {k: os.environ[k] for k in ("SYSTEMROOT", "WINDIR") if k in os.environ}
        env["PATH"] = d

        def run(args, data=b""):
            result = subprocess.run([str(binary), *args], env=env, cwd=d, check=True,
                                    input=data, capture_output=True, timeout=60)
            return result.stdout.decode("utf-8").splitlines()

        summary = run([])
        require(summary == [f"triai-grammar-probe/1 {TARGETS[target]} cangjie=14 arkts=14 ranges=4"],
                "incomplete runtime probe")
        fixtures = REPO / "fixtures" / "languages"
        ranges = load(fixtures / "ranges.json")
        require(set(ranges) == {f"{lang}/{stage}.{ext}" for lang, ext in
                (("arkts", "ets"), ("cangjie", "cj")) for stage in ("before", "after")},
                "fixture matrix")
        for name, spans in ranges.items():
            data = regular(fixtures, name).read_bytes()
            require(len(data) == spans["bytes"], "fixture size")
            result = run(["--parse", name.split("/")[0]], data)
            expected_rows = ["{}\t{}\t{}".format("declaration" if k == "caller" else k, *spans[k])
                             for k in ("declaration", "caller", "reference", "call")]
            require(result == expected_rows, "wrong parser output for " + name)
        print(summary[0])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("folder", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--seal", nargs=2, metavar=("PROBE", "LOCK"), type=Path)
    mode.add_argument("--static", action="store_true", help="never execute the target binary")
    parser.add_argument("--package-only", action="store_true", help="internal sealing with static checks only")
    args = parser.parse_args()
    if args.package_only:
        require(args.seal and os.environ.get("GITHUB_ACTIONS") == "true"
                and os.environ.get("GITHUB_REF_PROTECTED") == "true"
                and os.environ.get("GITHUB_REF_TYPE") == "branch"
                and os.environ.get("GITHUB_EVENT_NAME") in ("workflow_dispatch", "schedule"),
                "static sealing is reserved for protected internal builds")
    if args.static:
        print(static(args.folder, args.target)["sha256"])
        return
    if not args.seal:
        verify(args.folder, args.target)
        return
    binary, lock = args.seal
    require(not args.folder.exists() and not args.folder.is_symlink(), "refusing to replace existing bundle")
    require(all(f.is_file() and not f.is_symlink() for f in (binary, lock)), "regular files required")
    with tempfile.TemporaryDirectory(dir=args.folder.parent) as d:
        folder = Path(d) / "bundle"
        folder.mkdir()
        shutil.copy2(binary, folder / ("probe.exe" if args.target.endswith("msvc") else "probe"))
        shutil.copy2(lock, folder / "Cargo.lock")
        for language in PINS:
            shutil.copy2(ROOT / "grammars" / language / "LICENSE.upstream", folder / (language + ".LICENSE"))
        manifest = describe(folder, args.target)
        (folder / "manifest.json").write_text(json.dumps(manifest, sort_keys=True, indent=2) + "\n", encoding="utf8")
        if args.package_only:
            static(folder, args.target)
        else:
            verify(folder, args.target)
        folder.rename(args.folder)


if __name__ == "__main__":
    main()
