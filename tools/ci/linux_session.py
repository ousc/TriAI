"""Exercise real desktop sessions under xvfb-run and dbus-run-session on loopback only."""
from contextlib import contextmanager, ExitStack
from pathlib import Path
import argparse
import json
import os
import select
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from linux_search import daemon_env, isolation, ready, trusted
from service_pair import require, seed


@contextmanager
def child(argv, env, **kwargs):
    proc = subprocess.Popen(argv, env=env, cwd="/", **kwargs)
    try:
        yield proc
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
        for stream in (proc.stdin, proc.stdout):
            if stream:
                stream.close()


def run(args):
    isolation()
    daemon = trusted(args.daemon)
    desktop = trusted(args.desktop)
    probe = trusted(args.probe, False)
    require("DISPLAY" in os.environ and "DBUS_SESSION_BUS_ADDRESS" in os.environ,
            "expected disposable display and D-Bus session")
    with tempfile.TemporaryDirectory(dir="/tmp") as directory, ExitStack() as stack:
        root = Path(directory)
        if args.mode == "calls":
            from service_pair import seed_calls
            seed_calls(root)
        else:
            seed(root)
        def start():
            service = stack.enter_context(child([daemon], daemon_env(root, args.daemon_libs),
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE))
            ready(service, root)
            return service
        service = start()
        extra = []
        if args.mode == "calls":
            from service_pair import verify_calls
            extra = ["--honey-id", verify_calls(root, service.pid)]
        env = {key: os.environ[key] for key in ("DISPLAY", "XAUTHORITY", "XDG_RUNTIME_DIR",
            "LANG", "DBUS_SESSION_BUS_ADDRESS", "HOME", "PATH") if key in os.environ}
        env.update(daemon_env(root, None))
        app = stack.enter_context(child([desktop], env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL))
        observer = stack.enter_context(child([sys.executable,"-I","-B",probe,str(app.pid),*extra],env,
            stdin=subprocess.PIPE,stdout=subprocess.PIPE,bufsize=0))

        def line():
            require(select.select([observer.stdout], [], [], 65)[0], "observer timeout")
            value = observer.stdout.readline(8192)
            require(value.endswith(b"\n") and app.poll() is None, "observer or window exited")
            return value.strip()

        if args.mode == "reconnect":
            require(line() == b"STOP", "overview not ready")
            service.terminate()
            service.wait(timeout=10)
            observer.stdin.write(b"STOPPED\n")
            require(line() == b"START", "disconnect not observed")
            service = start()
            observer.stdin.write(b"STARTED\n")
        result = json.loads(line())
        require(observer.wait(timeout=8) == 0 and service.poll() is None and app.poll() is None,
                "session failed before acknowledgement")
        return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("calls","reconnect"))
    for flag in ("desktop", "daemon", "probe"):
        parser.add_argument("--"+flag, required=True, type=Path)
    parser.add_argument("--daemon-libs", type=Path)
    print(json.dumps(run(parser.parse_args()), sort_keys=True))
