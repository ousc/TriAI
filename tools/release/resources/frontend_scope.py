"""Check the optional rendered-module and asset report against local review inputs."""
import hashlib
import json
import re

from inventory import ROOT, digest, regular, require, snapshot
from verify_artifacts import unique_object

MARKER = b"triAI desktop delivery inventory SHA-256\n\n"
FILENAME = "frontend-scope.json"


def pin(value):
    return isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value) is not None


def path_name(name):
    require(isinstance(name, str) and "\\" not in name and ":" not in name
            and all(p not in ("", ".", "..") for p in name.split("/"))
            and all(ord(c) >= 32 for c in name), "invalid asset name")


def files_in(root, prefix=""):
    snapshot(root, folder=True)
    for item in root.iterdir():
        path_name(item.name)
        if item.is_dir():
            yield from files_in(item, prefix + item.name + "/")
        else:
            before = snapshot(item)
            value = digest(item)
            require(snapshot(item) == before, "desktop output changed")
            yield prefix + item.name, value


def inventory(raw, frontend, gaps):
    from npm_archives import check_lock
    check_lock(frontend, audited=frontend["archive_integrity_checked"])
    installed = {p["key"] for p in frontend["packages"] if p["installed"]}
    report = json.loads(raw, object_pairs_hook=unique_object)
    require(isinstance(report, dict) and set(report) == {"scope", "lock_sha256", "outputs", "assets"}
            and report["scope"] == "desktop-delivery/2"
            and report["lock_sha256"] == frontend["lock_sha256"], "wrong desktop scope or lock")
    assets, outputs = report["assets"], report["outputs"]
    require(isinstance(assets, dict) and assets and isinstance(outputs, dict)
            and "index.html" in outputs, "incomplete desktop delivery report")
    for ref, item in assets.items():
        require(isinstance(item, dict) and set(item) == {"package", "path", "sha256"}
                and pin(item["sha256"]), "invalid desktop input")
        name, package = item["path"], item["package"]
        path_name(name)
        require((package is None or package in installed) and ref == (package or "workspace") + "/" + name,
                "unknown desktop input owner")
        if package is None:
            require((name.startswith(("apps/desktop/src/", "integrations/", "assets/"))
                     or re.fullmatch(r"lean/model/[A-H][.]rules", name)
                     or name in ("tools/rules/plan.json", "apps/desktop/index.html",
                                 "apps/desktop/src-tauri/artwork/64.png",
                                 "apps/desktop/src-tauri/src/setup/pulls/catalog.json"))
                    and digest(regular(ROOT, name)) == item["sha256"], "changed desktop input")
    actual = dict(files_in(ROOT / "apps/desktop/dist"))
    require(actual.keys() == outputs.keys(), "desktop file list changed")
    pending, virtual, packages = [], [], set()
    owners = {p["key"]: p for p in frontend["packages"] if p["installed"]}
    links = []
    def record(output, kind, source, keys):
        records = []
        for key in sorted(set(keys)):
            row = owners.get(key)
            if not row or not row.get("notices"):
                gaps.append(f"核对 {output} 的来源与许可：{key}")
                continue
            records.append(dict(package=key, integrity=row["integrity"],
                                notices=[n["sha256"] for n in row["notices"]]))
        links.append(dict(output=output, kind=kind, source=source, tools=records))
    vite_keys = [key for key, row in owners.items()
                 if row.get("name") == "vite" and row.get("version") == "8.4.6"]
    # pnpm keys may carry peer qualifiers. Never choose between two installs.
    vite = vite_keys[0] if len(vite_keys) == 1 else "vite@8.4.6"
    virtual_tools = {
        "vite/modulepreload-polyfill.js": vite, "vite/preload-helper.js": vite,
        "vite:modulepreload-polyfill": vite, "vite:preload-helper": vite,
        "rolldown:runtime": "rolldown@1.6.0", "rolldown/runtime.js": "rolldown@1.6.0",
    }
    for name, item in outputs.items():
        require(item["sha256"] == actual[name], "changed desktop output")
        if item["type"] == "asset":
            require(item["inputs"] == sorted(k for k, asset in assets.items()
                                             if asset["sha256"] == actual[name]), "bad asset match")
            if item["inputs"]:
                for ref in item["inputs"]:
                    owner = assets[ref]["package"]
                    record(name, "copy", ref, [owner] if owner else [])
            elif name == "index.html" and "workspace/apps/desktop/index.html" in assets:
                record(name, "html", "workspace/apps/desktop/index.html", [vite])
            elif name == ".vite/manifest.json":
                record(name, "manifest", "vite:manifest", [vite])
            elif name.endswith(".css") and any(k.endswith(".css") for k in assets):
                # Conservative input set. The CSS compiler can inline imports.
                css = sorted(k for k in assets if k.endswith(".css"))
                record(name, "stylesheet", css, [vite, "tailwindcss@4.3.5",
                    "@tailwindcss/vite@4.3.5(vite@8.4.6)"] +
                    [assets[k]["package"] for k in css if assets[k]["package"]])
            else:
                pending.append(name)
            continue
        require(item["type"] == "chunk" and isinstance(item["packages"], list)
                and set(item["packages"]) <= installed and set(item["embedded"]) <= assets.keys()
                and set(item["emitted"]) <= outputs.keys()
                and isinstance(item["virtual"], list)
                and item["virtual_modules"] == len(item["virtual"]), "wrong desktop chunk")
        packages.update(item["packages"])
        for module in item["virtual"]:
            require(pin(module["id_sha256"]) and type(module["rendered"]) is int and module["rendered"] > 0
                    and (module["code_sha256"] is None or pin(module["code_sha256"])),
                    "incomplete virtual module")
            label = module.get("name")
            if isinstance(label, str) and label in virtual_tools and module["id_sha256"] in {
                hashlib.sha256((prefix + label).encode()).hexdigest() for prefix in ("", "\0")
            }:
                record(name, "virtual", module["id_sha256"], [virtual_tools[label]])
            else:
                virtual.append(module["id_sha256"])
        record(name, "chunk", item["sha256"], item["packages"])
        for ref in sorted(item["embedded"]):
            owner = assets[ref]["package"]
            record(name, "embedded", ref, [owner] if owner else [])
    require(packages, "missing rendered dependency inventory")
    if virtual:
        gaps.append("核对未识别的虚拟模块：" + "、".join(sorted(set(virtual))))
    if pending:
        gaps.append("以下资产没有逐字节匹配的原件，须核对转换与生成来源：" + "、".join(sorted(pending)))
    return links


def verify_marker(review, dependencies):
    """When the independent review includes the report, preserve its exact bytes."""
    path = review / FILENAME
    if MARKER not in dependencies and not path.exists() and not path.is_symlink():
        return None
    report = regular(review, FILENAME)
    before = snapshot(report)
    require(0 < before[2] <= 16 * 1024 * 1024, "invalid desktop scope size")
    actual = hashlib.sha256(report.read_bytes()).hexdigest()
    require(snapshot(report) == before and dependencies.count(MARKER) == 1
            and MARKER + actual.encode() + b"\n" in dependencies, "desktop scope digest mismatch")
    return actual
