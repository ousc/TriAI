"""Serial Linux acceptance of ten independent daemon contract replays.

Use trusted Cargo test executables from the same checkout. Build in separate
target directories or keep an existing paired installation intact. This script
never builds, installs, replaces, chmods, or renames any executable.

  cargo test --locked -p triai-daemon --no-run --features repository-sync --lib
  cargo test --locked -p triai-daemon --no-run --features native --lib \
      --test consumer_coverage --test publication_coverage

Pass the first library test executable as --lib and the native one as --entities.
consumer_coverage has a compile-time CARGO_BIN_EXE_triai-reader path. The pure
reader must already be installed there. If --reader points at another copy,
supply the embedded absolute path as --installed-reader; both hashes must match.
Use --native-libs only for an existing trusted Linux test runtime directory.

  python3 -I -B tools/ci/replay_coverage.py --lib LIB --entities NATIVE_LIB \
    --consumer CONSUMER --publication PUBLICATION --reader PURE_READER --out NEW_DIR

These ten suites cover the shared, admin and publication routes. Missing
private reads produce NEW_DIR/incomplete.json and a failed gate. Merge the
individual .log files with independent private Registry exports using
merge_coverage.py --require-complete. Never use a summary as a replay log.
"""
import argparse
import json
import mmap
import os
from pathlib import Path
import re
import signal
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent / "release/linux"))
import merge_coverage as inventory
from pair_preflight import PURE, inspect, require, sha

# Every replay has its own process, Rust exact filter, and expected observation set.
ADMIN = "workspace_get workspace_save workspace_remove settings_get settings_save diagnostics"
CASES = (
    ("lib", "admin::session::tests::coverage::authorized_admin_routes_observe_real_peer_round_trips", ADMIN),
    ("lib", "consumer_contracts::workspace_and_settings_pages_dispatch_persistent_admin_handlers", ADMIN + " build"),
    ("lib", "consumer_contracts::tasks_page_uses_real_jobs_and_never_grants_management_to_agent", "tasks"),
    ("lib", "consumer_contracts::management_coverage_is_independent_of_generic_routes", "management"),
    ("lib", "review::persistent::tests::registry_dispatch_persists_queue_authorized_decision_and_single_rebuild",
     "propose review_queue review_decide"),
    ("lib", "compare::query::registry::registry_compare_projects_real_changes_and_rechecks_both_grants", "compare"),
    ("lib", "overview::tests::registry_overview_and_history_use_pinned_sessions", "overview history"),
    ("consumer", "shared_read_handlers_reply_on_both_production_channels", "shared"),
    ("entities", "entities::desktop::tests::replay_source_and_symbol_on_a_retained_native_snapshot", "source symbol"),
    ("publication", "native_publications_require_authority_and_survive_reopen", "init commit restore"),
)
PROGRAMS = ("lib", "consumer", "entities", "publication", "reader")


def expected(group):
    def accepts(row):
        if group == "management":
            return row["op"] == "repository_sync" or row["variant"] == "repository"
        if group == "tasks":
            return row["op"] in inventory.JOBS and row["variant"] is None
        if group == "shared":
            return row["op"] in inventory.TOOLS or row["op"] == "cancel"
        return row["op"] in group.split()

    return {identity for identity, row in inventory.contract({})[1].items() if accepts(row)}


def verify_log(lines, source, name, group):
    summaries = [line for line in lines if line.startswith("test result:")]
    require(len(summaries) == 1 and re.match(
        r"^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured; \d+ filtered out;", summaries[0]),
        f"{name}: expected exactly one passed test")
    require(sum(line.startswith("test " + name + " ...") for line in lines) == 1,
            f"{name}: wrong test identity")
    exports = list(inventory.records(lines, source))
    require(len(exports) == 1, f"{name}: expected one export")
    observed = {identity for identity, row in exports[0][1].items() if row["observed"]}
    require(observed == expected(group), f"{name}: unexpected observation set")
    return exports[0]


def executable(path):
    require(path.is_file() and not path.is_symlink() and os.access(path, os.X_OK),
            f"expected trusted regular executable: {path}")
    return path.resolve(strict=True)


def paired(programs, installed):
    reader = programs["reader"]
    require(installed.is_absolute() and installed.name == "triai-reader",
            "expected the absolute compile-time triai-reader path")
    require(sha(executable(installed)) == sha(reader), "installed reader differs from pure reader")
    require(set(inspect(reader, True).dependencies) <= PURE, "unexpected native dependency in reader")
    with programs["consumer"].open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as data:
        require(data.find(os.fsencode(installed)) >= 0, "consumer does not contain installed reader path")


def execute(command, env, directory, timeout, log, errors):
    with log.open("xb") as stdout, errors.open("xb") as stderr:
        with subprocess.Popen(command, env=env, cwd=directory, start_new_session=True,
                              stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr) as process:
            try:
                status = process.wait(timeout=timeout)
            except BaseException:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                raise
    require(status == 0, f"{command[2]} failed ({status}); see {log} and {errors}")


def run(args):
    require(sys.platform == "linux" and os.uname().machine == "x86_64", "Linux x86_64 required")
    require(args.timeout > 0, "expected positive timeout")
    programs = {name: executable(getattr(args, name)) for name in PROGRAMS}
    installed = args.installed_reader or programs["reader"]
    paired(programs, installed)
    before = {name: sha(path) for name, path in programs.items()}
    libs = args.native_libs
    if libs is not None:
        require(libs.is_absolute() and libs.is_dir() and libs.resolve() == libs and
                not any(c in str(libs) for c in ":;\n\r"), "expected one trusted native library directory")
    out = args.out.absolute()
    out.mkdir(mode=0o700, exist_ok=False)
    observations, runs = [], []
    for i, (program, name, group) in enumerate(CASES, 1):
        prefix = f"{i:02d}-{program}"
        log = out / (prefix + ".log")
        command = [str(programs[program]), "--exact", name, "--nocapture", "--test-threads=1", "--color=never"]
        env = {"PATH": "/usr/bin:/bin", "LC_ALL": "C", "HOME": str(out), "TMPDIR": "/tmp"}
        if libs is not None and program != "lib":
            env["LD_LIBRARY_PATH"] = str(libs)
        print(f"[{i}/{len(CASES)}] {name}", file=sys.stderr, flush=True)
        execute(command, env, out, args.timeout, log, out / (prefix + ".stderr"))
        observation = verify_log(log.read_text(encoding="utf-8").splitlines(), log.name, name, group)
        observations.append(observation)
        runs.append(dict(command=command, source=observation[0], log_sha256=sha(log)))
    require(before == {name: sha(path) for name, path in programs.items()}, "program changed during replay")
    paired(programs, installed)
    result = inventory.merge(observations)
    require(result["total"] == len(inventory.contract({})[1]) and len(result["sources"]) == len(CASES),
            "unexpected replay inventory")
    result.update(runs=runs, binaries_sha256=before, installed_reader=str(installed),
                  native_libs=str(libs) if libs else None)
    summary = "union.json" if result["complete"] else "incomplete.json"
    with (out / summary).open("x", encoding="utf-8") as stream:
        json.dump(result, stream, ensure_ascii=False, indent=2)
        stream.write("\n")
    print(json.dumps({k: result[k] for k in ("scope", "single_service_run", "observed", "total", "missing")}))
    require(result["complete"], f"incomplete independent replay union: see {out / summary}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in PROGRAMS:
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--installed-reader", type=Path)
    parser.add_argument("--native-libs", type=Path)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=300, help="seconds per test")
    args = parser.parse_args()
    try:
        run(args)
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
