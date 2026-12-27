"""Check the independent Tauri workspace and Ubuntu build dependencies, without installing."""
from hashlib import sha256
from pathlib import Path
import re
import subprocess
import sys
try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

HOST = Path(__file__).resolve().parents[2] / "apps/desktop/src-tauri"
PACKAGES = (
    "build-essential", "pkg-config", "libgtk-3-dev", "libwebkit2gtk-4.1-dev",
    "libayatana-appindicator3-dev", "librsvg2-dev", "libssl-dev", "libxdo-dev",
    "xvfb", "xauth", "dbus-x11", "bubblewrap", "xdg-dbus-proxy", "util-linux",
)
MODULES = ("gtk+-3.0", "webkit2gtk-4.1", "javascriptcoregtk-4.1", "libsoup-3.0",
           "ayatana-appindicator3-0.1", "librsvg-2.0", "openssl")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def locked(host):
    lock = host / "Cargo.lock"
    require(lock.is_file() and not lock.is_symlink(), "missing independent desktop Cargo.lock")
    config = tomllib.loads((host/"Cargo.toml").read_text(encoding="utf-8"))
    require(config["workspace"]["members"] == ["."], "unexpected workspace boundary")
    raw = lock.read_bytes()
    entries = tomllib.loads(raw.decode("utf-8"))["package"]
    roots = [p for p in entries if p["name"] == "triai-desktop"]
    require(len(roots) == 1 and "source" not in roots[0] and
            roots[0]["version"] == config["package"]["version"], "wrong desktop package")
    direct = {d.split()[0] for d in roots[0]["dependencies"]}
    for name in ("tauri", "tauri-build"):
        pins = [p for p in entries if p["name"] == name]
        require(name in direct and len(pins) == 1 and pins[0]["version"].startswith("2.")
                and pins[0].get("source") == "registry+https://github.com/rust-lang/crates.io-index"
                and re.fullmatch("[a-f0-9]{64}",pins[0].get("checksum","")),
                f"missing or ambiguous {name} v2 pin")
    return sha256(raw).hexdigest()


def installed(report):
    records = {}
    for line in report.splitlines():
        name,status,version = line.split("\t")
        require(name not in records and status == "install ok installed" and version,
                f"incomplete package: {name}")
        records[name] = version
    require(set(records) == set(PACKAGES), "missing system packages: " +
            ", ".join(sorted(set(PACKAGES)-set(records))))
    return records


def system():
    report = subprocess.check_output(
        ["dpkg-query", "-W", "-f=${Package}\\t${Status}\\t${Version}\\n", *PACKAGES], text=True)
    for name, version in installed(report).items():
        print(name, version)
    for module in MODULES:
        version = subprocess.check_output(["pkg-config", "--modversion", module], text=True).strip()
        require(version, "missing development module: " + module)
        print(module,version)


if __name__ == "__main__":
    if sys.argv[1:] == ["packages"]:
        print(*PACKAGES)
    elif sys.argv[1:] == ["system"]:
        system()
    elif sys.argv[1:] == ["lock"]:
        print("desktop Cargo.lock SHA-256",locked(HOST))
    else:
        raise SystemExit("expected one of: packages, system, lock")
