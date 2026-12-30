"""Verify a release resource graph, optional offline WebView probe. Standard library only."""
import argparse
from hashlib import sha256
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import socket
import subprocess
import tempfile

HOST = Path(__file__).resolve().parents[1]
MARKER = b"TRIAI_OFFLINE_WEBVIEW_READY"
BOUNDARIES = b"TRIAI_OFFLINE_BOUNDARIES_READY"
SOURCE_DENIED = b"TRIAI_OFFLINE_SOURCE_DENIED"
DIRECTORY_DENIED = b"TRIAI_OFFLINE_DIRECTORY_DENIED"
SETUP_DENIED = b"TRIAI_OFFLINE_SETUP_DENIED"
PROFILE_DENIED = b"TRIAI_OFFLINE_PROFILE_DENIED"
BUILD_DENIED = b"TRIAI_OFFLINE_BUILD_DENIED"
OPEN_DENIED = b"TRIAI_OFFLINE_OPEN_DENIED"
POSITION_DENIED = b"TRIAI_OFFLINE_POSITION_DENIED"


def require(ok, label):
    if not ok:
        raise ValueError(label)


def read(path):
    def unique(items):
        require(len(dict(items)) == len(items), "duplicate JSON key")
        return dict(items)
    require(path.is_file() and not path.is_symlink(), "missing or redirected JSON")
    return json.loads(path.read_bytes().decode("utf-8"), object_pairs_hook=unique)


def policy(host):
    config = read(host/"tauri.conf.json")
    build = config["build"]
    require(build["frontendDist"] == "../dist" and build["devUrl"] == "http://127.0.0.1:5173",
            "asset source")
    app = config["app"]
    require(set(app) == {"windows", "security", "macOSPrivateApi"} and app["macOSPrivateApi"] is True and app.get("windows") == [], "unexpected window or API")
    security = app["security"]
    require(set(security) == {"csp","devCsp","capabilities"}, "unreviewed security setting")
    require(security["capabilities"] == ["main-local"], "unexpected capability")
    path = host/"capabilities"
    require(not path.is_symlink() and {p.name for p in path.iterdir()} == {"main-local.json"},
            "unexpected capability file")
    cap = read(path/"main-local.json")
    require(set(cap) == {"identifier","description","local","webviews","permissions"}
            and cap["identifier"] == "main-local" and cap["local"] is True
            and cap["webviews"] == ["main"] and
            cap["permissions"] == ["allow-triai-acp", "allow-triai-clauses", "allow-triai-model", "allow-triai-remote", "allow-triai-pulls", "allow-triai-browse-source", "allow-triai-atlas", "allow-triai-usages", "allow-triai-changes", "allow-triai-open-source-file", "allow-triai-manifest", "allow-triai-bundle", "allow-triai-read", "allow-triai-cancel", "allow-triai-intro-frame", "allow-triai-window", "allow-triai-query-approval", "core:event:allow-listen", "core:event:allow-unlisten"], "unreviewed grant")
    manager = read(host/"src/repositories-capability.json")
    require(set(manager) == {"identifier","description","local","webviews","permissions"}
            and manager["identifier"] == "repositories-local" and manager["local"] is True
            and manager["webviews"] == ["main"]
            and manager["permissions"] == ["allow-triai-repository-sync", "allow-triai-repository-task"],
            "unreviewed management grant")
    publication = read(host/"src/publication-capability.json")
    require(set(publication) == {"identifier","description","local","webviews","permissions"}
            and publication["identifier"] == "publication-local" and publication["local"] is True
            and publication["webviews"] == ["main"]
            and publication["permissions"] == ["allow-triai-publication"], "unreviewed publication grant")
    source = read(host/"src/source-capability.json")
    require(set(source) == {"identifier","description","local","webviews","permissions"}
            and source["identifier"] == "repository-source-local" and source["local"] is True
            and source["webviews"] == ["main"]
            and source["permissions"] == ["allow-triai-repository-source"], "unreviewed source grant")
    position = read(host/"src/position-capability.json")
    require(set(position) == {"identifier","description","local","webviews","permissions"}
            and position["identifier"] == "position-source-local" and position["local"] is True
            and position["webviews"] == ["main"]
            and position["permissions"] == ["allow-triai-position-source"], "unreviewed position grant")
    directory = read(host/"src/directory-capability.json")
    require(set(directory) == {"identifier","description","local","webviews","permissions"}
            and directory["identifier"] == "repository-directory-local" and directory["local"] is True
            and directory["webviews"] == ["main"]
            and directory["permissions"] == ["allow-triai-repository-directory"], "unreviewed directory grant")
    setup = read(host/"src/setup-capability.json")
    require(set(setup) == {"identifier","description","local","webviews","permissions"}
            and setup["identifier"] == "setup-local" and setup["local"] is True
            and setup["webviews"] == ["main"]
            and setup["permissions"] == ["allow-triai-setup-pick", "allow-triai-setup-clear",
                                         "allow-triai-setup-save", "allow-triai-setup-saved",
                                         "allow-triai-setup-build", "allow-triai-setup-open"],
            "unreviewed setup grant")
    expected = {
        "default-src":["'none'"],"script-src":["'self'","'wasm-unsafe-eval'"],"style-src":["'self'","'unsafe-inline'"],
        "font-src":["'self'"],"img-src":["'self'","data:","blob:"],"object-src":["'none'"],
        "connect-src":["'self'","ipc:","http://ipc.localhost"],"frame-src":["'none'"],"base-uri":["'none'"],
        "script-src-attr":["'none'"],"worker-src":["'self'"],"form-action":["'none'"],
    }
    for field in ("csp","devCsp"):
        parts = [s.split() for s in security[field].split(";") if s.strip()]
        rules = {k:values for k,*values in parts}
        require(len(parts)==len(rules), "duplicate CSP directive")
        if field=="devCsp":
            expected["connect-src"].insert(1,"ws://127.0.0.1:5173")
        require(rules==expected, "unexpected "+field)


class Entry(HTMLParser):
    def __init__(self):
        super().__init__()
        self.refs = set()
        self.scripts = []
        self.styles = set()
        self.roots = 0

    def handle_starttag(self, tag, attrs):
        values = dict(attrs)
        require(len(values)==len(attrs) and not any(k.startswith("on") for k in values),
                "ambiguous entry attributes")
        require(tag in {"html","head","body","meta","title","div","script","link"}, "unexpected HTML")
        require("http-equiv" not in values, "redirect")
        if tag == "script":
            require(values.get("type")=="module" and "src" in values,"inline or nonmodule script")
            self.scripts.append(values["src"])
        if tag == "link":
            require(values.get("rel") in ("stylesheet","modulepreload") and values.get("href"),"unexpected link")
            if values["rel"] == "stylesheet":
                self.styles.add(values["href"])
        self.roots += int(values.get("id")=="root")
        for key in ("src","href"):
            if key in values:
                ref = values[key]
                require(ref and ref.startswith("./assets/"),"nonlocal HTML asset")
                self.refs.add(ref[2:])


def resources(dist):
    require(dist.is_dir() and not dist.is_symlink(), "missing distribution")
    for path in dist.rglob("*"):
        require(not path.is_symlink() and (path.is_dir() or path.is_file()), "redirected resource")
    manifest = read(dist/".vite/manifest.json")
    page = Entry()
    page.feed((dist/"index.html").read_text(encoding="utf-8"))
    page.close()
    require(page.roots==1 and manifest["index.html"].get("isEntry") is True, "entry root")
    todo, seen = ["index.html"], set()
    expected = {"index.html",".vite/manifest.json"}
    while todo:
        key = todo.pop()
        if key in seen:
            continue
        require(key in manifest and not re.search("sample|fixture",key,re.I), "invalid import")
        seen.add(key)
        item = manifest[key]
        paths = [item["file"], *item.get("css",[]), *item.get("assets",[])]
        for name in paths:
            require(re.fullmatch(r"assets/(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_.-]+",name)
                    and name.split("/")[-1] not in (".",".."), "invalid path")
            require((dist/name).is_file() and (dist/name).stat().st_size>0, "missing resource")
            expected.add(name)
            for asset, meta in manifest.items():
                if asset != key and meta.get("file") == name and name in item.get("assets", []):
                    if meta.get("isWorker"):
                        require(meta["src"] in {"src/pages/documents/render.worker.ts","src/pages/documents/navigation.worker.ts"} and
                                meta.get("isWorkerEntry") is True, "unknown worker")
                    todo.append(asset)
        if key=="index.html":
            require(page.scripts == ["./"+item["file"]] and item["file"].endswith(".js")
                    and page.styles == {"./"+css for css in item.get("css",[])}, "entry mismatch")
        for field in ("imports","dynamicImports"):
            todo.extend(item.get(field,[]))
    require("src/App.tsx" in seen and seen == set(manifest), "missing app or unreachable chunk")
    require(page.refs <= expected, "unknown HTML reference")
    files = {p.relative_to(dist).as_posix() for p in dist.rglob("*") if p.is_file()}
    require(files==expected, "unlisted or absent asset")
    return {name:sha256((dist/name).read_bytes()).hexdigest() for name in sorted(expected)}


def smoke(binary):
    require(binary.is_file() and not binary.is_symlink(),"expected trusted smoke executable")
    with socket.socket() as sock:
        sock.settimeout(1)
        require(sock.connect_ex(("127.0.0.1",5173)) != 0,"stop the development server")
    with tempfile.TemporaryDirectory() as cwd:
        # This file exists only inside the empty acceptance directory. A
        # rejected file invocation must never surface its contents.
        canary = b"private-offline-proof-81f2ebc9"
        (Path(cwd)/"triai-private-canary").write_bytes(canary)
        result = subprocess.run([str(binary.resolve())], cwd=cwd, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE,timeout=35,check=False)
    lines = result.stdout.splitlines()
    failures = re.findall(
        rb"^TRIAI_OFFLINE_BOUNDARY_FAILED secondary=(true|false) stage="
        rb"(startup|render|filesystem|shell|triai_read|triai_cancel|triai_repository_sync|"
        rb"triai_repository_task|triai_repository_source|triai_repository_directory|triai_publication|"
        rb"triai_setup_pick|triai_setup_clear|triai_setup_save|triai_setup_saved|triai_setup_build|"
        rb"triai_setup_open|triai_position_source|csp|navigation|unknown)\r?$",
        result.stderr or b"", re.M)
    if failures:
        secondary, stage = failures[0]
        raise ValueError(f"WebView not ready, secondary={secondary.decode()} stage={stage.decode()}")
    required = (MARKER, BOUNDARIES, SOURCE_DENIED, DIRECTORY_DENIED, SETUP_DENIED, PROFILE_DENIED,
                BUILD_DENIED, OPEN_DENIED, POSITION_DENIED)
    require(result.returncode==0 and all(lines.count(m)==1 for m in required),
            "WebView not ready or missing boundary checks")
    require(canary not in result.stdout and canary not in result.stderr, "private output")
    return dict(webview="ready", binary_sha256=sha256(binary.read_bytes()).hexdigest(),
                denied=["navigation","secondary_window","repository_management","call_source","list_directory",
                        "setup_pick","setup_clear","setup_save","setup_saved","setup_build","setup_open",
                        "position_source","filesystem","shell","remote_script"])


if __name__=="__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, default=HOST.parent/"dist")
    parser.add_argument("--binary", type=Path)
    args = parser.parse_args()
    policy(HOST)
    receipt = dict(resources=resources(args.dist), webview="not_run")
    if args.binary:
        receipt.update(smoke(args.binary))
    print(json.dumps(receipt, sort_keys=True))
