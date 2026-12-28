"""Assemble a new, offline resource review directory. Never issue approval records."""
import argparse
import hashlib
import json
from pathlib import Path
import tempfile

from inventory import (COMPONENTS, ROOT, TARGETS, digest, encode, inventory, regular,
                       require, snapshot, tomllib)
from cached_notices import check_texts, collect
from resources import static_ssl
from locks import check_runner
from upstream import verify as verify_upstream
from verify_artifacts import unique_object

SOURCES = Path(__file__).resolve().with_name("sources")
MIB = 1024 * 1024


def read(folder, name, expected=None, limit=8 * MIB):
    snapshot(folder, folder=True)
    path = regular(folder, name)
    before = snapshot(path)
    require(before[2] <= limit, "oversize input: " + name)
    data = path.read_bytes()
    require(snapshot(path) == before and len(data) == before[2], "changed input: " + name)
    require(expected is None or hashlib.sha256(data).hexdigest() == expected,
            "input digest mismatch: " + name)
    require(b"\0" not in data and data.decode("utf-8").strip(), "invalid text: " + name)
    return data


def unpack(data):
    value = json.loads(data, object_pairs_hook=unique_object)
    require(isinstance(value, dict), "expected an inventory object")
    return value


def notices(items):
    # Keep original bytes, including the upstream line endings and final newline.
    return b"\n\n".join(title.encode() + b"\n\n" + text for title, text in items) + b"\n"


def base_files(inputs, archives, fragments):
    manifest = read(SOURCES, "upstream.json", limit=MIB)
    files = {"inputs.json": encode(inputs), "archive-notices.json": encode(archives),
             "upstream.json": manifest}
    native = []
    grammar = []
    for name, item in inputs["grammar"].items():
        origin = item["repository"] + "#" + item["commit"]
        path = f"crates/analysis/grammars/{name}/LICENSE.upstream"
        grammar.append((origin, read(ROOT, path, item["sha256"]["LICENSE"])))
    upstream = unpack(manifest)
    for name in ("lbug", "ladybug", "tree-sitter"):
        item = upstream[name]
        path = "upstream/" + name + ".LICENSE"
        files[path] = read(SOURCES, path, item["sha256"], MIB)
        title = f"{name} {item['version']}  {item['repository']}#{item['commit']}"
        (grammar if name == "tree-sitter" else native).append((title, files[path]))
    native.extend(fragments["native"].items())
    grammar.extend(fragments["runtime"].items())
    # generate.py attaches these two licenses itself, outside third-party.txt.
    files["project-notices.txt"] = notices([
        ("triAI", read(ROOT, "LICENSE", inputs["project_license"])),
        ("Kokonut UI", read(COMPONENTS, "LICENSE", inputs["components"]["license_sha256"])),
    ])
    return files, native, grammar


def runner(files, path):
    files["runner.lock"] = read(path.parent, path.name)
    packages = tomllib.loads(files["runner.lock"].decode())["package"]
    roots = [p for p in packages if p["name"] == "triai-language-check"]
    require(len(roots) == 1 and roots[0]["version"] == "0.1.0"
            and "source" not in roots[0]
            and set(roots[0]["dependencies"]) == {"tree-sitter", "tree-sitter-arkts",
                                                "tree-sitter-cangjie", "triai-analysis"},
            "wrong runner lock")


def frontend_files(folder, inputs, files, native, gaps, *, verified=False):
    files["frontend.json"] = read(folder, "frontend.json", limit=64 * MIB)
    report = unpack(files["frontend.json"])
    require(report["schema"] == "triai-frontend-notices/1"
            and report.get("archive_integrity_checked") is verified
            and report["lock_sha256"] == inputs["locks"]["pnpm-lock.yaml"]
            and isinstance(report["packages"], list) and isinstance(report["gaps"], list),
            "frontend inventory mismatch")
    if verified:
        from npm_upstream import attach
        attach(SOURCES / "npm", report, files, native)
    if report["summary"]["texts"] == 0:
        require(snapshot(folder / "frontend.txt")[2] == 0
                and report["notices_sha256"] == hashlib.sha256(b"").hexdigest()
                and not any(p["notices"] for p in report["packages"]), "unexpected frontend text")
        gaps.append("前端未收集到任何许可原文。")
    else:
        text = read(folder, "frontend.txt", report["notices_sha256"], 128 * MIB)
        offset = 0
        count = 0
        for package in report["packages"]:
            for item in package["notices"]:
                header = (package["key"] + " / " + item["path"] + "\n\n").encode()
                require(text.startswith(header, offset) and type(item["bytes"]) is int
                        and item["bytes"] > 0, "frontend notice header mismatch")
                start = offset + len(header)
                end = start + item["bytes"]
                require(hashlib.sha256(text[start:end]).hexdigest() == item["sha256"]
                        and text.startswith(b"\n\n", end), "frontend notice mismatch")
                offset = end + 2
                count += 1
        require(offset == len(text) and count == report["summary"]["texts"], "frontend notice count mismatch")
        from npm_archives import frontend_title
        native.append((frontend_title(files["frontend.json"]), text))
    if report["archive_integrity_checked"] is not True:
        gaps.append("前端材料来自本机已安装文件，仍需对照锁定的上游包核实原始内容。")
    if report["gaps"]:
        gaps.append(f"前端清单有 {len(report['gaps'])} 项待查，见 frontend.json 的 gaps。")


def link_appindicator_notices(report):
    """Link the locked sys subcrate to its same-commit root for manual review."""
    # Neither manifest names a repository. Require both exact archive pins,
    # paths and the clean VCS revision, not a guessed upstream repository.
    pins = {
        "libappindicator": "03589b9607c868cc7ae54c0b2a22c8dc03dd41692d48f2d7df73615c6a95dc0a",
        "libappindicator-sys": "6e9ec52138abedcc58dc17a7c6c0c00a2bdb4f3427c7f63fa97fd0d859155caf",
    }
    rows = {p["name"]: p for p in report["packages"]
            if p["name"] in pins and p["checksum"] == pins[p["name"]]
            and p["version"] == "0.9.0" and not p["errors"]
            and p.get("git_sha1") == "eafd1e3682a1247f595410266091e9684021cb6f"
            and "apps/desktop/src-tauri/Cargo.lock" in p["locks"]}
    if len(rows) != 2:
        return
    root, child = rows["libappindicator"], rows["libappindicator-sys"]
    if (root["path_in_vcs"] != "" or child["path_in_vcs"] != "sys"
            or root["gaps"] or child["gaps"] != ["missing_root_license"]
            or root["declared_license"] != child["declared_license"]
            or set(root["notices"]) != {"LICENSE-MIT", "LICENSE-APACHE"}):
        return
    child["parent_archive_review"] = {
        "name": root["name"], "version": root["version"], "checksum": root["checksum"],
        "git_sha1": root["git_sha1"], "notices": root["notices"], "status": "pending",
    }


# These archives supply a license expression but no standalone library
# license. Keep the published declaration distinct from the reference text.
def declared_library(row, include):
    pins = {
        "htmlescape": ("0.3.1", "e9025058dae765dee5070ec375f591e2ba14638c63feff74f13805a72e523163",
            "https://github.com/veddan/rust-htmlescape", "Apache-2.0 / MIT / MPL-2.0",
            "Apache-2.0", "Viktor Dahl", ROOT, "LICENSE",
            "c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4",
            "https://www.apache.org/licenses/LICENSE-2.0"),
        "random_word": ("0.5.3", "a624195e0ebed209339a96296c5cee20400354f834b49cc5a7da4f4c38b14d88",
            "https://github.com/MitchellRhysHall/random_word", "MIT", "MIT",
            "MitchellRhysHall/random_word", SOURCES / "cargo", "MIT.txt",
            "b05785f9f18e6716bab63424b11454513b9943a222595b70411009202fc592b5",
            "https://github.com/spdx/license-list-data/blob/67703f3a37fea2bb626dd88c4ac8adb7f8113209/text/MIT.txt"),
    }
    if row["name"] not in pins:
        return
    version, checksum, repo, declared, selected, credit, folder, path, sha, source = pins[row["name"]]
    require((row["version"], row["checksum"], row.get("repository"), row.get("declared_license"))
            == (version, checksum, repo, declared) and not row["errors"],
            "unrecognized library license declaration: " + row["name"])
    text = read(folder, path, sha, MIB)
    row["library_declaration"] = dict(member="Cargo.toml", declaration=declared,
        selected=selected, reference=source, reference_sha256=sha, attribution=credit)
    header = (f'{credit} / {repo}\n{row["source_url"]} / SHA-256 {checksum}\n'
              f'Cargo.toml: license = "{declared}"\n{selected} reference text: {source}\n\n')
    include(row, "Cargo.toml / " + selected, header.encode() + text)


def cargo_files(homes, inputs, files, native, grammar, runner_lock, fragments, gaps):
    from cargo_notices import scan

    app_locks = {key for key in inputs["locks"] if key.endswith("Cargo.lock")}
    extra = []
    parser_lock = None
    if runner_lock is not None:
        path = runner_lock.absolute()
        parser_lock = path.relative_to(ROOT).as_posix() if path.is_relative_to(ROOT) else str(path)
        require(parser_lock not in app_locks, "expected a separate runner lock")
        extra.append(path)
    remaining = 256 * MIB

    def include(row, path, raw):
        nonlocal remaining
        key = f"{row['name']}-{row['version']}/{path}"
        remaining -= len(raw) + len(key.encode())
        require(remaining >= 0, "Cargo notice collection too large")
        if app_locks.intersection(row["locks"]) and fragments["native"].get(key) != raw:
            native.append((key, raw))
        if parser_lock in row["locks"] and fragments["runtime"].get(key) != raw:
            grammar.append((key, raw))

    report = scan(homes, extra, notice=include)
    for label in app_locks:
        require(report["locks"][label]["sha256"] == inputs["locks"][label],
                "Cargo lock changed: " + label)
    if parser_lock is not None:
        require(report["locks"][parser_lock]["sha256"] == hashlib.sha256(files["runner.lock"]).hexdigest(),
                "runner lock changed during collection")
    # Root files are evidence for review, not a grant covering each subcrate.
    # In particular objc2's LICENSE.md describes multiple licensing regimes.
    sources = SOURCES / "cargo"
    pins = json.loads(read(sources, "sources.json"), object_pairs_hook=unique_object)
    indexed = {(p["origin"], p["ref"]): p for p in pins if "archive" not in p}
    by_archive = {p["archive"]["checksum"]: p for p in pins if "archive" in p}
    require(len(indexed) + len(by_archive) == len(pins), "duplicate upstream revision")
    used = {}
    attached = set()
    matched = 0
    for row in report["packages"]:
        if row["errors"] or "missing_root_license" not in row["gaps"]:
            continue
        declared_library(row, include)
        # The pinned selectors declaration explicitly names this license.
        # Record its published terms separately from the archive evidence.
        if row["name"] == "selectors" and row["version"] == "0.36.1":
            require(row["checksum"] == "c5d9c0c92a92d33f08817311cf3f2c29a3538a8240e94a6a3c622ce652d7e00c"
                    and row.get("git_sha1") == "635e1a19d02960588a00e189bd4bd5bdb150ec3d"
                    and row.get("repository") == "https://github.com/servo/stylo"
                    and row.get("declared_license") == "MPL-2.0"
                    and row.get("archive_review", {}).get("notice") == "lib.rs#L1-L3",
                    "selectors license declaration mismatch")
            notice = "MPL-2.0.txt"
            sha = "3f3d9e0024b1921b067d6f7f88deb4a60cbe7a78e76c64e3f1d7fc3b779b9d04"
            url = "https://www.mozilla.org/media/MPL/2.0/index.f75d2927d3c1.txt"
            raw = read(sources, notice, sha, MIB)
            row["license_text_review"] = dict(status="pending", source=url, sha256=sha,
                                              file="upstream/" + notice)
            used[notice] = raw
            if app_locks.intersection(row["locks"]):
                native.append(("selectors 0.36.1 / MPL-2.0 / " + url, raw))
            if parser_lock in row["locks"]:
                grammar.append(("selectors 0.36.1 / MPL-2.0 / " + url, raw))
        # lance-datagen enables the English list. Its notice was excluded
        # from the crate, and does not cover the Rust library itself.
        if row["name"] == "random_word" and row["version"] == "0.5.3":
            commit = "0a981a4bcba1bdb91d93454817421aff64f68cbf"
            member = "src/br/en.br"
            blob = "e1e4c842c5b0942e0bd744a030a5eba3031f1fb8"
            repo = "https://github.com/MitchellRhysHall/random_word"
            require(row["checksum"] == "a624195e0ebed209339a96296c5cee20400354f834b49cc5a7da4f4c38b14d88"
                    and row.get("repository") == repo and row.get("git_sha1") == commit
                    and row.get("path_in_vcs") == "" and row.get("source_blobs") == {member: blob},
                    "random_word English lexicon provenance mismatch")
            notice = "random_word-enable.txt"
            sha = "a1cc597b684928c8c936eeb98a4fbdb002af48063d6585abc4a27a1f675407a6"
            raw = read(sources, notice, sha, MIB)
            url = f"{repo}/blob/{commit}/src/license/en.txt"
            row["dictionary_review"] = dict(status="pending", member=member, blob=blob,
                                            source=url, sha256=sha, file="upstream/" + notice)
            used[notice] = raw
            if app_locks.intersection(row["locks"]):
                native.append(("random_word 0.5.3 / ENABLE (English lexicon only) / " + url, raw))
        pin = by_archive.get(row["checksum"])
        if pin:
            # Some published crates omit either the repository or the VCS
            # revision. Never use a missing field as a general lookup key.
            identity = pin["archive"]
            require(all(identity[k] == row[k] for k in ("name", "version"))
                    and row.get("repository") == pin["origin"]
                    and row.get("git_sha1") in (None, pin["ref"])
                    and row.get("path_in_vcs") in (None, identity["subdir"])
                    and set(identity["blobs"]) == {"Cargo.toml.orig", "src/lib.rs"}
                    and row.get("source_blobs") == identity["blobs"],
                    "archive provenance mismatch: " + row["name"])
        else:
            pin = indexed.get((row.get("repository"), row.get("git_sha1")))
        if not pin:
            continue
        raw = read(sources, pin["file"], pin["sha256"], MIB)
        row["upstream_review"] = pin
        matched += 1
        used[pin["file"]] = raw
        for channel, applies, dest in [
            ("native", app_locks.intersection(row["locks"]), native),
            ("grammar", parser_lock in row["locks"], grammar),
        ]:
            key = (channel, pin["sha256"])
            if applies and key not in attached:
                dest.append((pin["repo"] + " / " + pin["path"], raw))
                attached.add(key)
    for name, raw in used.items():
        files["upstream/" + name] = raw
    report["summary"]["upstream_review"] = matched
    link_appindicator_notices(report)
    # The lbug archive is marked dirty. Keep the two independently collected
    # license texts discoverable without treating either as a clean VCS match.
    archive = unpack(files["archive-notices.json"])["lbug"]
    upstream = unpack(files["upstream.json"])
    for row in report["packages"]:
        if (row["name"] == "lbug" and not row["errors"]
                and row["checksum"] == archive["archive_sha256"]
                and row["version"] == upstream["lbug"]["version"]
                and row.get("repository") == upstream["lbug"]["repository"]
                and archive["commit"] == upstream["lbug"]["commit"]
                and archive["embedded_version"] == upstream["ladybug"]["version"]
                and "missing_root_license" in row["gaps"]):
            row["bundled_review"] = {
                "status": "pending", "dirty": archive["dirty"],
                "sources": {name: upstream[name] for name in ("lbug", "ladybug")},
            }
    for field in ("archive_review", "bundled_review"):
        report["summary"][field] = sum(field in row for row in report["packages"])
    report["summary"]["parent_archive_review"] = sum(
        "parent_archive_review" in row for row in report["packages"])
    files["cargo.json"] = encode(report)
    counts = report["summary"]
    if counts["with_errors"] or counts["with_gaps"]:
        gaps.append(f"Cargo 清单中 {counts['with_errors']} 个包读取或校验失败，"
                    f"{counts['with_gaps']} 个包有缺口，见 cargo.json 的 errors 与 gaps。")


def prepare(target, destination, *, cargo=None, frontend=None, runner_lock=None, npm_cache=None,
            tauri_cli=None, tauri_version=None, tauri_sha256=None,
            openssl_root=None, openssl_license=None, frontend_scope=None):
    require(not destination.exists() and not destination.is_symlink(), "destination exists")
    require(npm_cache is None or frontend is not None, "--npm-cache requires --frontend")
    require(frontend_scope is None or frontend is not None, "--frontend-scope requires --frontend")
    supplied = [v is not None for v in (tauri_cli, tauri_version, tauri_sha256)]
    require(all(supplied) or not any(supplied), "supply Tauri CLI archive, version and SHA-256 together")
    require((openssl_root is None) == (openssl_license is None), "supply OpenSSL root and license together")
    ssl_record = None
    if openssl_root is not None:
        openssl_root = openssl_root.resolve(strict=True)
        ssl_record, ssl_text = static_ssl.collect(target, openssl_root, openssl_license)
    inputs = inventory(target, ssl_record)
    archives, fragments = collect(inputs)
    files, native, grammar = base_files(inputs, archives, fragments)
    gaps = [
        "核实 LadybugDB 标签与内嵌 C++ 源码的对应关系，逐项复核 vendor_directories、源码头部声明与静态链接范围。",
        "对照该平台实际打包文件和链接结果，核实 Cargo、前端及解析器依赖的分发范围。",
        "核对解析程序的封存清单、二进制、依赖锁和许可汇编，再分别审查语法制品与整包。",
    ]
    if ssl_record is not None:
        files["static-openssl.json"] = encode(ssl_record)
        files["openssl.LICENSE"] = ssl_text
        native.append(("OpenSSL " + ssl_record["version"], ssl_text))
    elif target in static_ssl.TARGETS:
        gaps.append("补齐目标平台 OpenSSL 3 静态库、版本头文件和许可原文。")
    if tauri_cli is not None:
        from tauri_archive import collect_cli
        record, text, provenance = collect_cli(tauri_cli, tauri_version, tauri_sha256)
        files["tools/tauri-cli.LICENSE"] = text
        files["tools.pending.json"] = encode([record])
        files["tauri-source.json"] = encode(provenance)
        gaps.append("核对 Tauri CLI 与构建指定版本及源码包摘要，复核打包工具清单。")
    else:
        gaps.append("补充 Tauri CLI 的源码包、内嵌锁与许可，核实其余实际打包工具及许可。")
    for name, item in archives.items():
        if item["dirty"]:
            gaps.append(f"{name} 源码包标记为 dirty，须核对与所记提交的差异及许可适用范围。")
        if not item["root_license_present"] and name not in ("tree-sitter", "lbug"):
            gaps.append(f"{name} 缓存包缺少根许可原文。")
    if runner_lock is None:
        gaps.append("缺少独立解析程序的 runner.lock。")
    else:
        runner(files, runner_lock)
    if frontend is None:
        gaps.append("未导入前端依赖许可清单。")
    elif npm_cache is not None:
        from npm_archives import verify
        destination.parent.mkdir(parents=True, exist_ok=True)
        # Recompute against the archives instead of trusting a supplied flag.
        with tempfile.TemporaryDirectory(dir=destination.parent) as temp:
            checked = Path(temp) / "frontend"
            verify(frontend, npm_cache, checked)
            frontend_files(checked, inputs, files, native, gaps, verified=True)
    else:
        frontend_files(frontend, inputs, files, native, gaps)
    if frontend_scope is None:
        gaps.append("未核对桌面生产包的虚拟模块、样式与静态资产。")
    else:
        from frontend_scope import FILENAME, MARKER, inventory as delivery_inventory
        raw = read(frontend_scope.parent, frontend_scope.name, limit=16 * MIB)
        links = delivery_inventory(raw, unpack(files["frontend.json"]), gaps)
        native.append(("Desktop output / input / license SHA-256", encode(links)))
        files[FILENAME] = raw
        native.append((MARKER.decode().rstrip("\n"), hashlib.sha256(raw).hexdigest().encode()))
    if cargo is None:
        gaps.append("未导入 Cargo 依赖许可清单。")
    else:
        cargo_files(cargo, inputs, files, native, grammar, runner_lock, fragments, gaps)
    files["third-party.txt"] = notices(native)
    files["grammar-notice.txt"] = notices(grammar)
    check_texts(fragments["native"], files["third-party.txt"])
    check_texts(fragments["runtime"], files["grammar-notice.txt"])
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as temp:
        out = Path(temp) / "review"
        (out / "upstream").mkdir(parents=True)
        if tauri_cli is not None:
            (out / "tools").mkdir()
        hashes = {}
        for name, data in files.items():
            path = out / name
            path.write_bytes(data)
            hashes[name] = hashlib.sha256(data).hexdigest()
            require(digest(path) == hashes[name], "output changed: " + name)
        if runner_lock is not None:
            check_runner(out / "runner.lock")
        verify_upstream(out, hashes["upstream.json"], archives,
                        files["third-party.txt"], files["grammar-notice.txt"])
        if ssl_record is not None:
            static_ssl.check_libraries(target, openssl_root, ssl_record)
        require(inventory(target, ssl_record) == inputs, "inventory changed during collection")
        report = dict(schema="triai-resource-review/1", target=target, status="pending",
                      gaps=gaps, files=hashes, vendor_directories=archives["lbug"]["vendor_directories"])
        (out / "review.json").write_bytes(encode(report))
        require(not destination.exists() and not destination.is_symlink(), "destination exists")
        out.rename(destination)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=TARGETS)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--openssl-root", type=Path)
    parser.add_argument("--openssl-license", type=Path)
    parser.add_argument("--frontend", type=Path)
    parser.add_argument("--frontend-scope", type=Path, help="desktop-delivery/2 report for the current dist")
    parser.add_argument("--npm-cache", type=Path, help="verify all locked frontend archives offline")
    parser.add_argument("--cargo", type=Path, action="append", help="Cargo home for the wider lock scan; repeat as needed")
    parser.add_argument("--runner-lock", type=Path)
    parser.add_argument("--tauri-cli", type=Path, help="cached Tauri CLI .crate")
    parser.add_argument("--tauri-version", help="candidate 2.x.y version")
    parser.add_argument("--tauri-sha256", help="independent crates.io archive digest")
    summary = prepare(**vars(parser.parse_args()))
    print(f"{summary['target']}: pending ({len(summary['gaps'])} review items), see review.json")
