"""Exercise a production first launch with an empty profile and disposable Git root.

Requires an isolated loopback-only network, private /tmp, Xvfb and D-Bus.
The application receives no repository arguments or store selection.
--restart saves the profile, moves both clones, then reopens and clears it.
--import-store adds a separate trusted host import before detaching both
repositories. The second, connected desktop must search without a checkout.
--desktop-build instead triggers the same import using the visible button.
--reject-build supplies grants in the wrong order and checks for no publication.
--connect queries after detaching both roots in the same picker process.
--reopen also verifies the saved store across a complete desktop restart.
--position compares the two R04 summaries across all three connections.
--source grants only the reopened session access to those two archived excerpts.
--recover removes one archived object after its summary, then restores it for retry.
--api-slot pins the bare api import and verifies one cross-repository call.
--call-source grants only that R18 subject to the reopened, detached window.
"""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from linux_search import isolation, trusted
from linux_session import child
from service_pair import require


def run(args):
    isolation()
    require(not args.reopen or args.connect, "reopen requires connect")
    require(not args.position or args.reopen, "position requires reopen")
    require(not args.source or args.position, "source requires position")
    require(not args.recover or args.source or args.call_source, "recover requires source or call-source")
    require(not args.call_source or args.api_slot, "call-source requires api-slot")
    if args.api_slot:
        require(args.reopen and not args.position, "api-slot requires a separate reopen run")
        import linux_slot
    publishing = args.import_store or args.desktop_build or args.connect
    if args.connect:
        # This isolated supervisor substitutes for init after an abrupt
        # desktop exit. Reap only the already authenticated service PID.
        import ctypes
        require(ctypes.CDLL(None).prctl(36, 1, 0, 0, 0) == 0, "subreaper")
    if publishing or args.reject_build:
        import linux_import
        require(args.restart, "import requires restart")
    desktop = trusted(args.desktop)
    probe = trusted(args.probe, False)
    digest = sha256(desktop.read_bytes()).hexdigest()
    env = {k: os.environ[k] for k in ("DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS",
                                      "XDG_RUNTIME_DIR") if k in os.environ}
    require(env.get("DISPLAY", "").startswith(":") and env.get("DBUS_SESSION_BUS_ADDRESS"),
            "expected a private display and bus")
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="launch-") as tmp:
        root = Path(tmp)
        home = root / "home"
        home.mkdir(mode=0o700)
        env.update(PATH="/usr/bin:/bin", HOME=str(home), LANG="C.UTF-8", GTK_USE_PORTAL="0",
                   GDK_BACKEND="x11", LIBGL_ALWAYS_SOFTWARE="1")
        repo = root / "atlas"
        git_env = dict(env, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1",
                       GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0")
        def git(*argv):
            return subprocess.check_output(["/usr/bin/git", *argv], env=git_env, cwd=root, timeout=10)
        git("init", "-q", "-b", "main", "atlas")
        (repo / "src").mkdir()
        (repo / "tests").mkdir()
        main = ("import { lookup } from 'api'; export function resolve(): number { return lookup(); }\n"
                if args.api_slot else "export function resolve(): number { return 42 }\n")
        (repo / "src" / "main.ets").write_text(main, encoding="utf-8")
        git("-C", "atlas", "add", "src/main.ets")
        git("-C", "atlas", "-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid",
            "commit", "-q", "-m", "initial")
        dependency = root / "library"
        git("init", "-q", "-b", "main", "library")
        (dependency / "api").mkdir()
        (dependency / "tests").mkdir()
        entry, code = (("api.ets", "export function lookup(): number { return 42; }\n")
                       if args.api_slot else ("api/lib.ets", "export function resolve(): number { return 7 }\n"))
        (dependency / entry).write_text(code, encoding="utf-8")
        git("-C", "library", "add", entry)
        git("-C", "library", "-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid",
            "commit", "-q", "-m", "dependency")
        def snapshot():
            return {(tree.name, str(p.relative_to(tree))): (p.stat().st_mode, sha256(p.read_bytes()).digest())
                    for tree in (repo, dependency) for p in tree.rglob("*") if p.is_file()}
        original = (repo, dependency)
        before = snapshot()
        commits = [git("-C", tree.name, "rev-parse", "HEAD").decode().strip() for tree in (repo, dependency)]
        def detach():
            nonlocal repo, dependency
            moved = root / "detached"
            moved.mkdir(mode=0o700)
            repo = repo.rename(moved / repo.name)
            dependency = dependency.rename(moved / dependency.name)

        first_launch = None
        approved_call = None
        approved_publication = None
        def observe(*flags, wrong_mode=False):
            nonlocal first_launch, approved_call, approved_publication
            opening = "--open" in flags
            denied = "--deny-open" in flags
            launch = env
            if "--connect" in flags:
                launch = linux_import.connect_env(root, repo, dependency, env)
                if args.api_slot:
                    config = json.loads(launch["TRIAI_INITIAL_HOST"])
                    config["resolution"] = "api-slot/1"
                    launch["TRIAI_INITIAL_HOST"] = json.dumps(config)
                first_launch = launch.copy()
            elif opening or denied:
                launch = linux_import.reopen_env(root, first_launch, env, api_slot=args.api_slot)
                if opening and args.call_source:
                    require(approved_call is not None and approved_publication == linux_import.frozen_publication(root),
                            "R18 approval is not bound to this publication")
                    config = json.loads(launch["TRIAI_INITIAL_HOST"])
                    config["call_sources"] = [approved_call]
                    launch["TRIAI_INITIAL_HOST"] = json.dumps(config)
                if opening and args.source:
                    config = json.loads(launch["TRIAI_INITIAL_HOST"])
                    config["position_sources"] = saved["same_window"]["positions"]
                    launch["TRIAI_INITIAL_HOST"] = json.dumps(config)
                if denied:
                    config = json.loads(launch["TRIAI_INITIAL_HOST"])
                    if wrong_mode:
                        del config["resolution"]
                    else:
                        config["sha256"] = ("1" if config["sha256"][0] == "0" else "0") + config["sha256"][1:]
                    launch["TRIAI_INITIAL_HOST"] = json.dumps(config)
            elif "--build" in flags or "--reject-build" in flags:
                launch = linux_import.host_env(root, repo, dependency, env)
                if "--reject-build" in flags:
                    config = json.loads(launch["TRIAI_INITIAL_HOST"])
                    config["allow"].reverse()
                    launch["TRIAI_INITIAL_HOST"] = json.dumps(config)
                require("TRIAI_INITIAL_HOST" not in env and not os.path.lexists(root / "store-new"),
                        "unexpected prior store or inherited authorization")
            with child([desktop], launch, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL) as app:
                result = json.loads(subprocess.check_output(
                    [sys.executable, "-I", "-B", probe, str(app.pid), str(repo), "--dependency",
                     str(dependency), *flags], env=env, cwd="/", timeout=240 if "--connect" in flags or opening
                     else 210 if "--build" in flags else 85))
                require(app.poll() is None and result["pid"] == app.pid, "desktop identity")
                require([result["commit"], result["dependency_commit"]] == commits
                        and result["cleared"] is ("--save" not in flags and not opening and not denied),
                        "selection mismatch")
                if "--connect" in flags or opening:
                    require(result["connected"] and result["built"] is (not opening) and snapshot() == before,
                            "expected live publication")
                    if not opening:
                        detach()
                    if args.api_slot:
                        result["same_window"] = linux_slot.check_connected(
                            root, app.pid, env, source=args.call_source and opening,
                            recover=args.recover and opening)
                        if args.call_source and not opening:
                            # Only the disposable test host can mint this approval.
                            approved_publication = linux_import.frozen_publication(root)
                            approved_call = linux_slot.grant(root, app.pid)
                            require(approved_publication == linux_import.frozen_publication(root),
                                    "publication changed during R18 approval")
                            require(all(result["same_window"][key] == approved_call[key]
                                        for key in ("site", "callee", "honey_id")), "R18 grant mismatch")
                    else:
                        result["same_window"] = linux_import.check_connected(
                            root, app.pid, env, position=args.position, source=args.source and opening,
                            recover=args.recover and opening)
                    require(app.poll() is None, "picker exited during search")
            if "--connect" in flags or opening:
                import select
                pid = result["same_window"]["daemon_pid"]
                try:
                    fd = os.pidfd_open(pid)
                except ProcessLookupError:
                    pass
                else:
                    try:
                        require(select.select([fd], [], [], 10)[0], "owner exit did not stop service")
                        os.waitpid(pid, 0)
                    finally:
                        os.close(fd)
                linux_import.closed(root, pid, api_slot=args.api_slot)
            return result
        if args.restart:
            if args.connect:
                saved = observe("--save", "--connect")
            elif args.reject_build:
                saved = observe("--save", "--reject-build")
                require(saved["built"] is False and not os.path.lexists(root / "store-new")
                        and not list(root.glob(".triai-*")), "unauthorized publication")
            else:
                saved = observe("--save", "--build") if args.desktop_build else observe("--save")
            profile = home / ".config/com.ousc.triai/selection/profile.json"
            require(saved["saved"] is True and profile.is_file() and not profile.is_symlink()
                    and profile.stat().st_mode & 0o777 == 0o600 and profile.stat().st_uid == os.geteuid()
                    and profile.parent.stat().st_mode & 0o777 == 0o700, "unprotected selection")
            data = json.loads(profile.read_bytes())
            require(data["schema"] == "triai-selection/1" and len(data["repositories"]) == 2,
                    "wrong profile")
            for item, path, tree, commit in zip(data["repositories"], original, (repo, dependency), commits):
                require(item["path"] == str(path) and item["branch"] == "main" and item["commit"] == commit
                        and item["name"] == tree.name and item["inode"] == str(tree.stat().st_ino)
                        and item["device"] == str(tree.stat().st_dev), "invalid pinned selection")
            if publishing:
                if args.desktop_build or args.connect:
                    require(saved["built"] is True, "missing desktop build receipt")
                    built = linux_import.check_built(root, api_slot=args.api_slot)
                else:
                    built = linux_import.build(root, profile, repo, dependency, env)
                require(snapshot() == before, "import changed a checkout")
            if not args.connect:
                detach()
            if args.reopen:
                previous = linux_import.frozen_publication(root)
                original_profile = profile.read_bytes()
                rejected = observe("--restored", "--deny-open")
                require(rejected["denied"] and rejected["restored"], "wrong grammar allowed")
                if args.api_slot:
                    invalid = observe("--restored", "--deny-open", wrong_mode=True)
                    require(invalid["denied"] and invalid["restored"], "resolution downgrade allowed")
                reopened = observe("--restored", "--open")
                require(reopened["pid"] != saved["pid"] and reopened["restored"]
                        and reopened["same_window"]["pid"] == reopened["pid"]
                        and linux_import.frozen_publication(root) == previous
                        and profile.read_bytes() == original_profile, "publication changed on reopen")
            receipt = observe("--restored")
            require(receipt["restored"] is True and receipt["pid"] != saved["pid"]
                    and not profile.exists() and not profile.is_symlink(), "restore/clear failed")
            receipt["saved_pid"] = saved["pid"]
            if args.reopen:
                receipt["reopened"] = reopened["same_window"]
                if args.call_source:
                    require(receipt["reopened"].get("source") is True, "missing R18 excerpt")
                if args.source:
                    require(receipt["reopened"].get("sources") == 2, "missing reopened excerpts")
                if args.recover:
                    require(receipt["reopened"].get("recovered") is True,
                            "missing archive retry receipt")
                receipt["wrong_grammar_denied"] = True
            if args.reject_build:
                receipt["reversed_grants_rejected"] = True
            if publishing:
                receipt["build"] = built
                receipt["trigger"] = "host" if args.import_store else "desktop"
                if args.connect:
                    receipt["same_window"] = saved["same_window"]
                    receipt["owned_service_stopped"] = True
                if args.api_slot:
                    receipt["wrong_resolution_denied"] = True
                    receipt["offline"] = linux_slot.search(root, desktop, env)
                    def edge(session):
                        return tuple(session[key] for key in ("caller", "callee", "site", "honey_id"))
                    require(edge(receipt["same_window"]) == edge(receipt["reopened"])
                            == edge(receipt["offline"]), "R18 identity changed across sessions")
                else:
                    receipt["offline"] = linux_import.search(root, desktop, env, position=args.position)
                if args.position:
                    def positions(session):
                        rows = session["positions"]
                        require(len(rows) == 2 and all(len({r[key] for r in rows}) == 2
                                for key in ("file", "entity", "honey_id")), "ambiguous R04 results")
                        return sorted((r["file"], r["entity"], r["honey_id"]) for r in rows)
                    require(positions(receipt["same_window"]) == positions(receipt["reopened"])
                            == positions(receipt["offline"]), "R04 identity changed across sessions")
                require(receipt["offline"]["pid"] not in (saved["pid"], receipt["pid"]),
                        "search must use a fresh desktop")
        else:
            receipt = observe()
        require(snapshot() == before and sha256(desktop.read_bytes()).hexdigest() == digest,
                "checkout or executable changed")
        return dict(binary_sha256=digest, observed=receipt, checkout_unchanged=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--desktop", required=True, type=Path)
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--restart", action="store_true")
    parser.add_argument("--reopen", action="store_true")
    parser.add_argument("--position", action="store_true")
    parser.add_argument("--source", action="store_true")
    parser.add_argument("--recover", action="store_true")
    parser.add_argument("--api-slot", action="store_true")
    parser.add_argument("--call-source", action="store_true")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--import-store", action="store_true")
    mode.add_argument("--desktop-build", action="store_true")
    mode.add_argument("--reject-build", action="store_true")
    mode.add_argument("--connect", action="store_true")
    print(json.dumps(run(parser.parse_args()), sort_keys=True))
