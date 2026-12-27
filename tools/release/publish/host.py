"""Cross-check the independent desktop host against packaging inputs."""
import json
from pathlib import Path
import sys
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from stage_bundle import PLATFORMS, ROOT, require
from verify_artifacts import EXPECTED


def check(target):
    repo = ROOT.parents[1]
    desktop = repo / "apps/desktop"
    host = desktop / "src-tauri"
    config = json.loads((host / "tauri.conf.json").read_bytes())
    package = json.loads((desktop / "package.json").read_bytes())
    manifest = tomllib.loads((host / "Cargo.toml").read_text(encoding="utf-8"))
    workspace = tomllib.loads((repo / "Cargo.toml").read_text(encoding="utf-8"))
    require(manifest["workspace"]["members"] == ["."] and manifest["package"]["name"] == "triai-desktop",
            "expected independent desktop workspace")
    require(manifest["package"]["version"] == config["version"] == package["version"]
            == workspace["workspace"]["package"]["version"], "desktop version mismatch")
    require("tauri/custom-protocol" in manifest["features"]["custom-protocol"]
            and config["build"]["frontendDist"] == "../dist", "unexpected production entry")
    require(config["bundle"]["active"] is False, "staged configuration required")
    formats = {".exe": "nsis", ".deb": "deb", ".AppImage": "appimage", ".dmg": "dmg"}
    desired = sorted(formats[suffix] for triple, suffix in EXPECTED if triple == target)
    merge = json.loads((ROOT / PLATFORMS[target] / "bundle.json").read_bytes())
    require(desired and sorted(merge["targets"]) == desired, "bundle format mismatch")
    print(target, package["version"], desired)


if __name__ == "__main__":
    check(sys.argv[1])
