"""Single-file Cangjie SDK collector. Requires a host-authorized, isolated worker."""
import argparse
import base64
import hashlib
import os
from pathlib import Path
import re
import resource
import signal
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from normalize import Source, decode, digest, encode, normalize

FIELDS = ("producer", "version", "target", "workspace_fingerprint", "source_key",
          "source_digest", "module_roots", "options", "sdk", "declarations")
LIMIT = 32 * 1024 * 1024


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def read(path, limit=LIMIT):
    require(path.is_file() and not path.is_symlink() and path.stat().st_size <= limit,
            "missing, redirected or oversized input")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    require(len(data) <= limit, "input too large")
    return data


def valid(value):
    return isinstance(value, str) and value.strip() and "\0" not in value


def directory(value):
    path = Path(value)
    require(path.is_absolute() and path.is_dir() and path.resolve(strict=True) == path
            and ":" not in str(path), "use a registered absolute directory")
    return path


def check(job, policy):
    require(set(job) == {"invocation", "source_b64", "slot", "path"}, "invalid request")
    call = job["invocation"]
    require(set(call) == set(FIELDS), "wrong Invocation shape")
    require(all(valid(call[k]) for k in (*FIELDS[:5], "sdk")), "invalid invocation identity")
    require(call["producer"] == "cjc-frontend" and
            all(call[k] == policy[k] for k in ("version", "sdk", "target", "declarations",
                                               "workspace_fingerprint", "options")),
            "unregistered compiler inputs")
    require(re.fullmatch(r"[A-Za-z0-9_]+(?:-[A-Za-z0-9_]+)+", call["target"]),
            "expected compiler target triple")
    require(isinstance(call["declarations"], dict) and
            all(valid(k) and valid(v) for k, v in call["declarations"].items()), "invalid declarations")
    require(job["slot"] is None or valid(job["slot"]), "invalid mount")
    path = job["path"]
    require(isinstance(path, list) and 0 < len(path) <= 4096 and
            all(type(b) is int and 0 < b <= 255 for b in path), "invalid snapshot path")
    require(bytes(path).endswith(b".cj") and not any(
        p in (b"", b".", b"..") for p in bytes(path).split(b"/")), "invalid Cangjie path")
    require(valid(policy["commit"]) and valid(policy["tree"]) and
            decode(call["source_key"].encode()) == [
                "cangjie", job["slot"] or "", policy["commit"], policy["tree"], encode(path).decode()
            ], "wrong source identity")
    data = base64.b64decode(job["source_b64"], validate=True)
    data.decode("utf-8")
    require(len(data) <= 16 * 1024 * 1024 and call["source_digest"] == digest(data)
            and all(type(b) is int for b in call["source_digest"]), "wrong source")
    # Match serde_json's Invocation field order and BTreeMap declaration order.
    ordered = {field: call[field] for field in FIELDS}
    ordered["declarations"] = dict(sorted(call["declarations"].items()))
    return data, digest(encode(ordered))


def arguments(call, policy):
    args = ["--dump-symbols", "--debug-macro", "--diagnostic-format", "json",
            "--target", call["target"]]
    roots = policy["roots"]
    require(isinstance(roots, list) and [r["name"] for r in roots] == call["module_roots"],
            "wrong module search order")
    for root in roots:
        require(valid(root["name"]), "invalid module name")
        args.extend(["--import-path", str(directory(root["path"]))])
    # The SDK also accepts directory paths under --cfg. Only inline pairs
    # are permitted here. No plugin, response file or output path passthrough.
    options = call["options"]
    require(isinstance(options, list) and len(options) <= 128 and len(options) % 2 == 0,
            "invalid option vector")
    for flag, value in zip(options[::2], options[1::2]):
        require(flag == "--cfg" and len(value) <= 2048 and all(
            re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*=[A-Za-z0-9_.+-]+", entry)
            for entry in value.split(",")), "unsupported compiler option")
    return [*args, *options, "input.cj"]


def bounded():
    resource.setrlimit(resource.RLIMIT_FSIZE, (LIMIT, LIMIT))
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def invoke(frontend, args, cwd, env):
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        with subprocess.Popen([frontend, *args], cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                              stdout=out, stderr=err, start_new_session=True, preexec_fn=bounded) as proc:
            try:
                status = proc.wait(timeout=90)
            except subprocess.TimeoutExpired:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
                status = "timeout"
        out.seek(0)
        err.seek(0)
        stdout, stderr = out.read(LIMIT), err.read(LIMIT)
        if LIMIT in (len(stdout), len(stderr)):
            status = "output limit"
        return status, stdout, stderr


def collect(job, policy, destination):
    data, fingerprint = check(job, policy)
    call = job["invocation"]
    args = arguments(call, policy)
    sdk = directory(policy["home"])
    frontend = sdk / "bin/cjc-frontend"
    def pinned():
        # The SDK ships cjc-frontend -> cjc. Preserve argv[0] for mode selection.
        expected = sdk / "bin/cjc" if frontend.is_symlink() else frontend
        require(frontend.resolve(strict=True) == expected and frontend.is_file()
                and os.access(frontend, os.X_OK), "missing or redirected frontend")
        with frontend.open("rb") as stream:
            actual = hashlib.file_digest(stream, "sha256").hexdigest()
        require(actual == policy["frontend_sha256"], "compiler digest mismatch")

    pinned()
    require(not destination.exists() and not destination.is_symlink(), "output already exists")
    # Neither compiler input filenames nor output filenames come from source text.
    with tempfile.TemporaryDirectory(prefix="triai-cj-") as scratch:
        cwd = Path(scratch).resolve()
        source = cwd / "input.cj"
        source.write_bytes(data)
        source.chmod(0o400)
        env = dict(CANGJIE_HOME=str(sdk), HOME=str(cwd), TMPDIR=str(cwd),
                   PATH=f"{sdk}/bin:{sdk}/tools/bin:/usr/bin:/bin", LANG="C.UTF-8")
        runtime = directory(policy["runtime"])
        require(runtime.is_relative_to(sdk), "runtime outside SDK")
        loader = "DYLD_LIBRARY_PATH" if sys.platform == "darwin" else "LD_LIBRARY_PATH"
        env[loader] = f"{runtime}:{sdk}/tools/lib"
        version = invoke(frontend, ["--version"], cwd, env)
        require(version[0] == 0 and not version[2] and
                version[1].decode().strip() == "Cangjie Compiler: " + call["version"],
                "compiler version mismatch")
        status, stdout, stderr = invoke(frontend, args, cwd, env)
        pinned()
        require(read(source) == data, "compiler input changed")
        macro_path = cwd / "input.cj.macrocall"
        macro = read(macro_path) if os.path.lexists(macro_path) else None
        export, generated = normalize(Source(source, data), fingerprint, status, stdout, stderr, macro)

    def b64(raw):
        return base64.b64encode(raw).decode("ascii")

    details = dict(format="triai-cangjie-frontend/1", invocation=fingerprint,
                   frontend_sha256=policy["frontend_sha256"], argv=args,
                   version_b64=b64(version[1]), status=status, stdout_b64=b64(stdout),
                   stderr_b64=b64(stderr), macro_b64=None if macro is None else b64(macro))
    extra = {}
    if "llvm_types" in policy:
        from debug_types import extract
        pin = policy["llvm_types"]
        path = Path(pin["path"])
        require(path.is_absolute() and path.resolve(strict=True) == path
                and path.stat().st_nlink == 1, "redirected compiler IR")
        ir = read(path)
        export, sidecar, keys = extract(Source(source, data), export, ir, pin)
        details["debug_types"] = dict(ir_b64=b64(ir), filename=pin["filename"],
                                      directory=pin["directory"], sha256=pin["sha256"],
                                      sidecar=digest(sidecar), keys=digest(keys), keys_b64=b64(keys))
        extra = {"types.json": sidecar, "type-keys.json": keys}
    if "semantic_types" in policy and decode(export)["success"]:
        from sema import extract as semantic_extract
        require(policy["semantic_types"] is True, "invalid frontend extension opt-in")
        previous = (extra["types.json"], extra["type-keys.json"]) if extra else None
        export, sidecar, keys = semantic_extract(Source(source, data), export, stdout, policy, previous)
        details["semantic_types"] = dict(sidecar=digest(sidecar), keys=digest(keys), keys_b64=b64(keys))
        if previous:
            details["debug_types"]["sidecar_b64"] = b64(previous[0])
        extra = {"types.json": sidecar, "type-keys.json": keys}
    if "sema_calls" in policy:
        require(policy["sema_calls"] is True, "invalid call extension opt-in")
        if decode(export)["success"]:
            from calls import extract as extract_calls
            raw, keys = extract_calls(Source(source, data), export, stdout)
            details["sema_calls"] = dict(sidecar=digest(raw), keys=digest(keys), keys_b64=b64(keys))
            extra.update({"calls.json": raw, "call-keys.json": keys})
    native = encode(details)
    require(len(native) <= 128 * 1024 * 1024, "native archive limit")
    receipt = encode(["triai-compiler-collection/1", fingerprint, job["slot"], job["path"],
                      digest(data), digest(native), digest(export),
                      [[k, digest(v.encode())] for k, v in sorted(generated.items())]])
    with tempfile.TemporaryDirectory(dir=destination.parent) as temp:
        stage = Path(temp) / "observed"
        stage.mkdir(mode=0o700)
        for name, payload in (("native.json", native), ("export.json", export),
                              ("generated.json", encode(generated)), ("receipt.json", receipt),
                              *extra.items()):
            (stage / name).write_bytes(payload)
        stage.rename(destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--policy", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    os.umask(0o077)
    try:
        job = sys.stdin.buffer.read(LIMIT + 1)
        require(len(job) <= LIMIT, "request too large")
        collect(decode(job), decode(read(args.policy, 1024 * 1024)), args.output)
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError, RecursionError) as error:
        sys.exit(f"compiler collection rejected ({type(error).__name__})")
