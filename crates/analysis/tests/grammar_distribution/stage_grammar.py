"""Create a resource fragment after independent license and build approval."""
import argparse
import json
from pathlib import Path
import shutil
import tempfile

from locks import TARGETS, PINS, static, require, load, digest
from resources import verify_resources


def stage(folder, target, notice, approval, destination):
    manifest = static(folder, target)
    require(not destination.exists() and not destination.is_symlink(), "existing resource fragment")
    require(not notice.is_symlink() and notice.is_file(), "expected the approved third-party notice")
    expected = dict(target=target, manifest_sha256=digest(folder / "manifest.json"),
                    binary_sha256=manifest["sha256"], notice_sha256=digest(notice),
                    cargo_lock=manifest["cargo_lock"], redistribute=True)
    require(isinstance(approval, dict) and approval.get("redistribute") is True
            and approval == expected, "independent license and artifact approval required")
    text = notice.read_text(encoding="utf-8")
    for language in PINS:
        original = (folder / (language + ".LICENSE")).read_text(encoding="utf-8")
        require(original.strip() in text, f"missing {language} notice")
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        out = Path(tmp) / "fragment"
        assets = out / "assets"
        (assets / "grammar").mkdir(parents=True)
        name = "grammar/triai-syntax" + (".exe" if target.endswith("msvc") else "")
        license_file = "grammar/THIRD-PARTY-NOTICES.txt"
        shutil.copy2(folder / manifest["binary"], assets / name)
        shutil.copy2(notice, assets / license_file)
        entry = dict(path=name, kind="grammar", version=" + ".join(
            f"{k}@{v[2]}" for k, v in PINS.items()),
            source=" ".join(f"{v[0]}#{v[1]}" for v in PINS.values()),
            sha256=expected["binary_sha256"], license=license_file,
            license_sha256=expected["notice_sha256"], redistribute=True)
        verify_resources(assets, [entry])
        (out / "resources.json").write_text(json.dumps([entry], sort_keys=True) + "\n", encoding="utf8")
        out.rename(destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("notice", type=Path)
    parser.add_argument("record", type=Path)
    parser.add_argument("destination", type=Path)
    args = vars(parser.parse_args())
    stage(approval=load(args.pop("record")), **args)
