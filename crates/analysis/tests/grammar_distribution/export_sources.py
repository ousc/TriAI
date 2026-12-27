"""Read only locked Git blobs. Never run a compiler or an upstream script."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from locks import ROOT, PINS, require, sources
sys.path.insert(0, str(ROOT / "grammars"))
from verify import audit


def export(language, repository, output):
    lock = sources(language)
    require(not output.exists() and not output.is_symlink(), "existing export")
    env = {k: os.environ[k] for k in ("PATH", "SYSTEMROOT", "WINDIR") if k in os.environ}
    env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_NO_LAZY_FETCH="1",
               GIT_TERMINAL_PROMPT="0", GIT_OPTIONAL_LOCKS="0")

    def git(*args):
        return subprocess.check_output(["git", "--no-replace-objects", "--git-dir", str(repository),
                                        *args], env=env, timeout=60)

    require(git("rev-parse", "--is-bare-repository").strip() == b"true", "use an isolated bare repository")
    revision = git("rev-parse", "--verify", lock["commit"] + "^{commit}").decode("ascii").strip()
    require(revision == lock["commit"], "source revision")
    files = {}
    for name in lock["sha256"]:
        require("\\" not in name and ":" not in name and
                all(p not in ("", ".", "..", ".git", ".cargo") for p in name.split("/")), "unsafe source path")
        files[name] = git("cat-file", "blob", revision + ":" + name)
    audit(lock, revision, files, (ROOT / "grammars" / language / "LICENSE.upstream").read_bytes())
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        tree = Path(tmp) / "verified"
        for name, data in files.items():
            path = tree / name
            path.parent.mkdir(parents=True, exist_ok=True)
            with path.open("xb") as f:
                f.write(data)
        tree.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("language", choices=PINS)
    parser.add_argument("repository", type=Path)
    parser.add_argument("output", type=Path)
    export(**vars(parser.parse_args()))
