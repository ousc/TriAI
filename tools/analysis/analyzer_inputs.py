"""Prepare analyzer-only inputs. Only 'probe' executes independently pinned programs."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
DIST = ROOT / "crates/analysis/tests/grammar_distribution"
sys.path.insert(0, str(DIST))
from locks import PINS, RUNTIME, TARGETS, binary, digest, load, regular, require, sources, tomllib
from resources import verify_resources
from stage_grammar import stage
from verify_artifacts import check_commit, snapshot

PROGRAM = "triai-analyzer"
FIXTURES = ROOT / "fixtures/languages"


def encode(data):
    return (json.dumps(data, ensure_ascii=False, sort_keys=True, indent=2) + "\n").encode()


def write(path, data):
    with path.open("xb") as output:
        output.write(encode(data))
    return digest(path)


def pinned(path, expected):
    require(digest(path) == expected, "wrong digest for " + path.name)
    value = load(path)
    require(digest(path) == expected, "record changed")
    return value


def version():
    return tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]


def suffix(target):
    return ".exe" if target.endswith("msvc") else ""


def baseline(target):
    return f"triai-grammar-probe/1 {TARGETS[target]} cangjie=14 arkts=14 ranges=4"


def fixtures():
    spans = load(FIXTURES / "ranges.json")
    require(set(spans) == {f"{lang}/{stage}.{ext}" for lang, ext in
                           (("cangjie", "cj"), ("arkts", "ets")) for stage in ("before", "after")},
            "incomplete analyzer fixtures")
    expected = {}
    for name, sample in spans.items():
        source = regular(FIXTURES, name).read_bytes()
        require(len(source) == sample["bytes"], "fixture checkout must preserve byte offsets")
        lines = ["{}\t{}\t{}".format("declaration" if key == "caller" else key, *sample[key])
                 for key in ("declaration", "caller", "reference", "call")]
        expected[name] = dict(sha256=hashlib.sha256(source).hexdigest(), rows=lines)
    return expected


def inspect(folder, target):
    snapshot(folder, folder=True)
    ext = suffix(target)
    exe = "bin/" + PROGRAM + ext
    syntax = "grammar/triai-syntax" + ext
    notice = "grammar/THIRD-PARTY-NOTICES.txt"
    allowed = {exe, "programs.json", "resources.json", "assets/" + syntax, "assets/" + notice}
    # An extra sibling DLL or helper must not enter the runtime directory.
    for path in folder.rglob("*"):
        name = path.relative_to(folder).as_posix()
        require(name in allowed | {"bin", "assets", "assets/grammar"}, "unexpected path " + name)
        snapshot(path, folder=name not in allowed)
    hashes = {name: digest(regular(folder, name)) for name in allowed}
    for name in (exe, "assets/" + syntax):
        binary(folder / name, target)
    require(hashes[exe] != hashes["assets/" + syntax], "reused executable")
    metadata = load(folder / "programs.json")
    commit = metadata[PROGRAM]["commit"]
    check_commit(commit)
    require(metadata == {PROGRAM: dict(target=target, commit=commit, version=version(), sha256=hashes[exe])},
            "analyzer identity mismatch")
    entries = load(folder / "resources.json")
    verify_resources(folder / "assets", entries)
    require(len(entries) == 1 and entries[0]["path"] == syntax and entries[0]["kind"] == "grammar"
            and entries[0]["license"] == notice
            and entries[0]["source"] == " ".join(f"{v[0]}#{v[1]}" for v in PINS.values())
            and entries[0]["version"] == " + ".join(f"{k}@{v[2]}" for k, v in PINS.items()),
            "unexpected syntax resource")
    return dict(target=target, commit=commit, version=version(), files=hashes,
                workspace_lock=digest(ROOT / "Cargo.lock"),
                grammar={language: sources(language) for language in PINS},
                runtime={name: dict(version=v, checksum=h) for name, (v, h) in RUNTIME.items()},
                fixtures=fixtures())


def prepare(target, analyzer, sealed, review, destination, commit, analyzer_sha256, approval_sha256):
    check_commit(commit)
    snapshot(analyzer)
    snapshot(review, folder=True)
    binary(analyzer, target)
    require(digest(analyzer) == analyzer_sha256, "unapproved analyzer input")
    approval = pinned(regular(review, "grammar-approval.json"), approval_sha256)
    require(not destination.exists() and not destination.is_symlink(), "refusing existing output")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as temporary:
        root = Path(temporary) / "analyzer"
        root.mkdir()
        inputs = root / "inputs"
        stage(sealed, target, regular(review, "grammar-notice.txt"), approval, inputs)
        (inputs / "bin").mkdir()
        shutil.copy2(analyzer, inputs / "bin" / (PROGRAM + suffix(target)))
        write(inputs / "programs.json", {PROGRAM: dict(target=target, commit=commit,
                                                      version=version(), sha256=analyzer_sha256)})
        record = inspect(inputs, target)
        require(record["files"]["assets/grammar/triai-syntax" + suffix(target)] == approval["binary_sha256"]
                and record["files"]["assets/grammar/THIRD-PARTY-NOTICES.txt"] == approval["notice_sha256"],
                "grammar input changed during staging")
        record.update(schema="triai-analyzer-inputs/1", approval=approval)
        pin = write(root / "analyzer.json", record)
        root.rename(destination)
    return pin


def validate(folder, target, record_sha256):
    snapshot(folder, folder=True)
    record = pinned(regular(folder, "analyzer.json"), record_sha256)
    expected = inspect(folder / "inputs", target)
    approval = record["approval"]
    require(set(approval) == {"target", "manifest_sha256", "binary_sha256", "notice_sha256",
                              "cargo_lock", "redistribute"}
            and record == dict(expected, schema="triai-analyzer-inputs/1", approval=approval)
            and approval["target"] == target and approval["redistribute"] is True
            and approval["binary_sha256"] == expected["files"]["assets/grammar/triai-syntax" + suffix(target)]
            and approval["notice_sha256"] == expected["files"]["assets/grammar/THIRD-PARTY-NOTICES.txt"],
            "changed inputs")
    return record


def probe(folder, target, record_sha256, receipt):
    arch = {"amd64": "x86_64", "arm64": "aarch64"}.get(platform.machine().lower(), platform.machine().lower())
    system = {"Darwin": "macos", "Windows": "windows", "Linux": "linux"}.get(platform.system())
    require(f"{system} {arch}" == TARGETS[target], "run only on the intended native host")
    record = validate(folder, target, record_sha256)
    with tempfile.TemporaryDirectory() as directory:
        inputs = Path(directory).resolve() / "inputs"
        shutil.copytree(folder / "inputs", inputs, symlinks=True)
        require(inspect(inputs, target) == {k: v for k, v in record.items() if k not in ("schema", "approval")},
                "changed runtime copy")
        exe = inputs / "bin" / (PROGRAM + suffix(target))
        env = {k: os.environ[k] for k in ("SYSTEMROOT", "WINDIR") if k in os.environ}
        env["PATH"] = str(inputs / "bin")

        def run(program, args, data=b""):
            result = subprocess.run([str(program), *args], env=env, cwd=directory, input=data,
                                    capture_output=True, timeout=75, check=True)
            return result.stdout.decode("utf-8").splitlines()

        syntax = inputs / "assets/grammar" / ("triai-syntax" + suffix(target))
        abi = run(syntax, [])
        require(abi == [baseline(target)], "grammar ABI or language probe mismatch")
        require(run(exe, ["--version"]) == [PROGRAM + " " + record["version"]], "wrong analyzer version")
        observed = {}
        for name, sample in record["fixtures"].items():
            data = regular(FIXTURES, name).read_bytes()
            require(hashlib.sha256(data).hexdigest() == sample["sha256"], "fixture changed")
            lines = run(exe, ["--parse", name.split("/")[0], "--staged", str(inputs),
                              "--sha256", record["files"]["resources.json"]], data)
            require(lines == sample["rows"], "unexpected byte ranges: " + name)
            observed[name] = lines
        require(inspect(inputs, target)["files"] == record["files"], "runtime modified the stage")
    return write(receipt, dict(schema="triai-analyzer-probe/1", target=target, commit=record["commit"],
                               version=record["version"], inputs_sha256=record_sha256, abi=abi[0], observed=observed))


def matrix(root, pins, pins_sha256):
    snapshot(root, folder=True)
    require({p.name for p in root.iterdir()} == set(TARGETS), "expected four native directories")
    approvals = pinned(pins, pins_sha256)
    require(set(approvals) == set(TARGETS), "need one trusted record per native target")
    commits, locks = set(), set()
    for target, pair in approvals.items():
        folder = root / target
        record = validate(folder, target, pair["inputs_sha256"])
        receipt = pinned(regular(folder, "probe.json"), pair["probe_sha256"])
        commits.add(record["commit"])
        locks.add(record["approval"]["cargo_lock"])
        require(receipt == dict(schema="triai-analyzer-probe/1", target=target, commit=record["commit"],
                                version=record["version"], inputs_sha256=pair["inputs_sha256"], abi=baseline(target),
                                observed={k: v["rows"] for k, v in record["fixtures"].items()}),
                "wrong probe or ranges for " + target)
    require(len(commits) == len(locks) == 1, "mixed commits or runner locks")
    return "four analyzer records reconciled"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    actions = parser.add_subparsers(required=True)
    for action in (prepare, validate, probe, matrix):
        sub = actions.add_parser(action.__name__)
        sub.set_defaults(run=action)
        if action is matrix:
            sub.add_argument("root", type=Path)
            sub.add_argument("pins", type=Path)
            sub.add_argument("--pins-sha256", required=True)
            continue
        sub.add_argument("target", choices=TARGETS)
        if action is prepare:
            for name in ("analyzer", "sealed", "review", "destination"):
                sub.add_argument(name, type=Path)
            for option in ("commit", "analyzer-sha256", "approval-sha256"):
                sub.add_argument("--" + option, required=True)
        else:
            sub.add_argument("folder", type=Path)
            sub.add_argument("--record-sha256", required=True)
            if action is probe:
                sub.add_argument("receipt", type=Path)
    args = vars(parser.parse_args())
    result = args.pop("run")(**args)
    print(result if isinstance(result, str) else result["target"] + " inputs match")
