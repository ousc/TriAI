#!/usr/bin/python3 -I
"""Run one VA1 build/query without exposing checking material to the producer."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent


def launch(binary, args, log=None):
    cmd = [str(HERE / "landlock"), str(Path(binary).resolve()), *map(str, args)]
    if args[0] == "build":
        if len(args) != 6:
            raise ValueError("build INPUT BASE CALLS CACHE OUTPUT")
        cache = Path(args[4]).resolve()
        cache.mkdir(exist_ok=True)
        root = Path(args[5]).resolve()
        if root.exists():
            raise FileExistsError(root)
        # Production creates the output itself. Its parent must contain no
        # evidence, prior output, or checker files while the process runs.
        stage = Path(tempfile.mkdtemp(prefix=".build-", dir=root.parent))
        cmd[3:7] = [str(Path(p).resolve(strict=True)) for p in args[1:5]]
        cmd[7:] = [str(stage / "result"), str(stage)]
    elif args[0] == "query":
        cmd[3] = str(Path(args[1]).resolve(strict=True))
    else:
        raise ValueError("expected build or query")
    if log is not None:
        Path(f"{log}.command.json").write_text(json.dumps(cmd))
    else:
        with (Path.cwd() / "linux-commands.jsonl").open("a") as stream:
            print(json.dumps(cmd), file=stream)
    with open(os.devnull, "rb") as null:
        subprocess.run(cmd, check=True, cwd="/", stdin=null, close_fds=True, env={"LANG": "C"})
    if args[0] == "build":
        (stage / "result").rename(root)
        stage.rmdir()


if __name__ == "__main__":
    if sys.argv[1] == "--log":
        launch(sys.argv[3], sys.argv[4:], Path(sys.argv[2]))
    else:
        launch(sys.argv[1], sys.argv[2:])
