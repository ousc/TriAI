"""Offline PR workflow contract. This is a strict subset check, not a YAML parser.

Use alongside actionlint. Reject unfamiliar syntax instead of evaluating expressions
or running any workflow steps. Diagnostics never include untrusted workflow text.
"""
from pathlib import Path
import json
import re
import sys

WORKFLOWS = Path(__file__).resolve().parents[2]/".github/workflows"
EVENTS = {
    "checks": "pull_request:\nmerge_group:\npush:\n  branches: [main]\nworkflow_call:",
    "native": "workflow_call:\nworkflow_dispatch:",
    "differential": "workflow_call:",
}
NEEDS = {
    "preflight":"", "rust":"preflight", "frontend":"preflight", "lean":"preflight",
    "native":"preflight", "oracle":"preflight", "differential":"[lean, oracle]",
    "required":"[preflight, rust, frontend, lean, native, differential]",
}
DIRECT = tuple(sorted(NEEDS["required"][1:-1].split(", ")))
PINS = {
    "actions/checkout":"d23441a48e516b6c34aea4fa41551a30e30af803",
    "actions/setup-node":"249970729cb0ef3589644e2896645e5dc5ba9c38",
    "pnpm/action-setup":"fc06bc1257f339d1d5d8b3a19a8cae5388b55320",
    "actions/download-artifact":"d3f86a106a0bac45b974a628896c90dbdf5c8093",
    "actions/upload-artifact":"ea165f8d65b6e75b540449e92b4886f43607fa02",
}
DOWNLOADS = {
    "preflight":("actionlint.tar.gz",
        "https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_linux_amd64.tar.gz",
        "8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8","actionlint"),
    "lean":("elan.tar.gz",
        "https://github.com/leanprover/elan/releases/download/v4.5.0/elan-x86_64-unknown-linux-gnu.tar.gz",
        "797beeb1244d07a6887942f85b32b5c03339c5a69adbb24ffa6ca747eb6bd5e4","elan-init"),
}
COMMANDS = {
    "rust": (
        "git ls-files --error-unmatch rust-toolchain.toml Cargo.lock\nrustup show active-toolchain\n"
        "cargo metadata --locked --format-version 1 > /dev/null",
        "cargo fmt --all -- --check",
        "cargo clippy --locked --workspace --all-targets -- -D warnings",
        "cargo test --locked --workspace",
        "cargo run --locked -p xtask -- check-rules",
        "cargo run --locked -p triai-cli -- version\ncargo run --locked -p triai-cli -- self-check\n"
        "git diff --exit-code",
    ),
    "frontend": (
        "pnpm install --frozen-lockfile","node integrations/check.cjs",
        "pnpm run typecheck","pnpm run test","pnpm run build",
        "python3 -B tools/ci/test_desktop_linux.py\n"
        "python3 -B apps/desktop/src-tauri/checks/test_offline.py\n"
        "python3 -B apps/desktop/src-tauri/checks/offline.py",
        "git diff --exit-code",
    ),
    "required": (
        """jq 'map_values(.result)' <<< "$RESULTS"
jq -e 'keys == """+json.dumps(DIRECT,separators=(",",":"))+""" and all(.[]; .result == "success")' <<< "$RESULTS" """.rstrip(),
    ),
}
MATRIX = """fail-fast: false
matrix:
  include:
    - os: ubuntu-24.04
      target: x86_64-unknown-linux-gnu
    - os: macos-15
      target: aarch64-apple-darwin
    - os: macos-15-intel
      target: x86_64-apple-darwin
    - os: windows-2022
      target: x86_64-pc-windows-msvc"""


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def fields(text):
    """Split one indentation level; nested code remains opaque until inspected."""
    parts = {}
    key = None
    for line in text.splitlines():
        if line.startswith("  "):
            require(key is not None,"unexpected indentation")
            parts[key].append(line[2:])
        else:
            match = re.fullmatch(r"([A-Za-z0-9_-]+):(?: (.*))?",line)
            require(match and match[1] not in parts,"unsupported syntax or duplicate key")
            key = match[1]
            parts[key] = [match[2]] if match[2] else []
    return {k:"\n".join(v) for k,v in parts.items()}


def steps(text):
    require(text.startswith("- "),"missing step list")
    for section in re.split(r"(?m)^- ",text)[1:]:
        lines = section.splitlines()
        require(all(line.startswith("  ") for line in lines[1:]),"step indentation")
        yield fields("\n".join([lines[0]]+[line[2:] for line in lines[1:]]))


def action(job, step):
    action = step["uses"].split(" #",1)[0]
    name,_,sha = action.partition("@")
    require(name in PINS and sha==PINS[name],"unapproved action or revision")
    options = fields(step.get("with",""))
    if name == "actions/checkout":
        require(options=={"persist-credentials":"false"},"checkout scope")
    elif name=="actions/setup-node":
        require(options=={"node-version":"'24.13.0'","package-manager-cache":"false"},"node cache or version")
    elif name=="pnpm/action-setup":
        require(not options,"package manager override")
    elif name=="actions/download-artifact":
        require(options=={"pattern":"tri-${{ github.run_id }}-${{ github.run_attempt }}-*",
                          "path":"${{ runner.temp }}/bundles"},"artifact source")
    else:
        binding = "${{ github.run_id }}-${{ github.run_attempt }}"
        outputs = {
            "lean":("tri-"+binding+"-lean","${{ runner.temp }}/lean-output"),
            "collect":("tri-"+binding+"-${{ matrix.engine }}","${{ runner.temp }}/output"),
            "differential":("comparison-"+binding,
                "|\n${{ runner.temp }}/comparison.log\n${{ runner.temp }}/bundles/comparison.json"),
        }
        require(job in outputs and set(options)=={"path","name","if-no-files-found"} and
                (options["name"],options["path"])==outputs[job] and
                options["if-no-files-found"]=="error" and step.get("if")=="always()","artifact scope")
    return name


def check_steps(job, body):
    scripts, actions = [], []
    for step in steps(body):
        if "uses" in step:
            require(set(step)<={"name","uses","with","if"},"action overrides")
            name = action(job,step)
            require("if" not in step or name=="actions/upload-artifact","conditional setup")
            require(not scripts or name=="actions/upload-artifact","late setup action")
            actions.append(name)
            continue
        require("actions/upload-artifact" not in actions and "run" in step and
                set(step)<={"name","run","shell","if","env"},"unsupported step")
        if job=="required":
            require(step.get("env")=="RESULTS: ${{ toJSON(needs) }}","untrusted job results")
        else:
            require("env" not in step,"step environment")
        if job=="native-matrix":
            require(step.get("if","") in ("","runner.os == 'Linux'","runner.os == 'macOS'",
                                        "runner.os == 'Windows'"),"runner condition")
            require(step.get("shell","bash") in ("bash","pwsh"),"runner shell")
        elif job=="collect":
            require(step.get("if","") in ("","matrix.engine == 'rust'","matrix.engine == 'native'")
                    and "shell" not in step,"collector condition")
        else:
            require("shell" not in step and "if" not in step,"conditional or non-failing shell")
        script = step["run"].removeprefix("|\n")
        require(not re.search(r"\|\|\s*(?:true|:)|\bset\s+\+|\bexit\s+0\b(?!\")|\$\{\{",script),
                "unsafe expression or suppressed failure")
        scripts.append(script)
    expected = {
        "frontend":["actions/checkout","actions/setup-node","pnpm/action-setup"],
        "required":[], "differential":["actions/checkout","actions/download-artifact","actions/upload-artifact"],
        "lean":["actions/checkout","actions/upload-artifact"], "collect":["actions/checkout","actions/upload-artifact"],
    }
    require(actions==expected.get(job,["actions/checkout"]),"action sequence")
    if job == "preflight":
        require(scripts.count("python3 -IB tools/ci/pr_policy.py") == 1,
                "missing standalone workflow and native matrix check")
    if job in COMMANDS:
        require(tuple(scripts)==COMMANDS[job],job+" command or failure propagation")
    downloads = [script for script in scripts if re.search(r"\b(curl|wget)\b",script)]
    if job in DOWNLOADS:
        filename,url,sha,tool = DOWNLOADS[job]
        block = [f"curl -fsSL --retry 3 -o {filename} {url}",
                 f"echo '{sha}  {filename}' | sha256sum -c -",f"tar -xzf {filename} {tool}"]
        require(len(downloads)==1 and downloads[0].count("curl ")==1 and
                "\n".join(block) in downloads[0],"download verification order or pin")
    else:
        require(not downloads,"additional download")


def audit(name, text):
    require("\t" not in text and not re.search(
        r"(?i)\b(secrets|github_token|id-token|self-hosted|pull_request_target|workflow_run)\b|"
        r"\bgithub\s*(?:\.\s*token|\[)|\b(?:environment|continue-on-error|cache)\s*:",
        text.replace("package-manager-cache: false","")),"untrusted privileges or cache")
    raw = "\n".join(s.rstrip() for s in text.splitlines() if s.strip() and not s.lstrip().startswith("#"))
    top = fields(raw)
    expected = {"name","on","permissions","jobs"}
    if name!="native":
        expected.add("defaults")
        require(top.get("defaults")=="run:\n  shell: bash","missing fail-fast shell")
    if name=="checks":
        expected.add("concurrency")
        require(top.get("concurrency")=="group: checks-${{ github.event.pull_request.number || github.run_id }}\n"
                "cancel-in-progress: ${{ github.event_name == 'pull_request' }}","concurrency policy")
    require(set(top)==expected and top["on"]==EVENTS[name],"trigger scope")
    require(top["permissions"]=="contents: read","permissions")
    jobs = fields(top["jobs"])
    expected_jobs = {"checks":set(NEEDS),"native":{"native"},"differential":{"collect"}}
    require(set(jobs)==expected_jobs[name],"wrong job set")
    for key, block in jobs.items():
        job = fields(block)
        if name=="checks":
            require(job.get("needs","")==NEEDS[key],"dependency graph")
            if key in ("oracle","native"):
                target = "differential" if key=="oracle" else "native"
                require(job==dict(needs="preflight",uses=f"./.github/workflows/{target}.yml"),"reusable job")
                continue
        allowed = {"runs-on","timeout-minutes","steps","name"}
        runner = "ubuntu-24.04"
        if name=="checks":
            allowed.add("needs")
            if key=="required":
                allowed.add("if")
                require(job.get("if")=="always()" and job.get("name")=="triAI required checks","required status")
            if key=="lean":
                allowed.add("defaults")
                require(job.get("defaults")=="run:\n  working-directory: lean","Lean root")
        else:
            allowed.update(("strategy","env"))
            if name=="native":
                runner = "${{ matrix.os }}"
                key = "native-matrix"
                require(job.get("strategy")==MATRIX,"native runner matrix")
            else:
                require(job.get("strategy")=="fail-fast: false\nmatrix:\n  engine: [rust, native]","collector matrix")
            env = fields(job["env"])
            require(env=={"CARGO_BUILD_JOBS":"'2'","CARGO_PROFILE_TEST_DEBUG":"'0'",
                          "CARGO_PROFILE_DEV_DEBUG":"'0'","LBUG_BUILD_FROM_SOURCE":"'1'",
                          **({"TARGET":"${{ matrix.target }}"} if name=="native" else {"ENGINE":"${{ matrix.engine }}"})},
                    "unexpected build environment")
        require(set(job)<=allowed and job.get("runs-on")==runner and "steps" in job,
                "job override or runner")
        check_steps(key,job["steps"])


def accepts(results):
    return set(results)==set(DIRECT) and all(value=="success" for value in results.values())


if __name__=="__main__":
    try:
        for workflow in EVENTS:
            audit(workflow,(WORKFLOWS/(workflow+".yml")).read_text(encoding="utf-8"))
    except (ValueError,KeyError,OSError) as error:
        sys.exit(f"PR workflow blocked: {error}" if isinstance(error,ValueError) else "PR workflow blocked")
    print("PR workflow definitions match the offline policy. Hosted outcomes not checked.")
