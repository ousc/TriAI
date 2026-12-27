"""Check repository links and regenerate the Lean model without modifying the checkout."""
from pathlib import Path
import json
import re
import shutil
import subprocess
import sys
import tempfile
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[2]
LEAN = ROOT / "lean"


def check_links():
    failures = []
    for doc in sorted((ROOT / "docs/tasklist").glob("*.md")):
        for href in re.findall(r"\]\(([^)\s]+)\)", doc.read_text(encoding="utf-8")):
            url = urlsplit(href)
            if url.scheme or url.netloc or not url.path:
                continue
            target = (doc.parent / unquote(url.path)).resolve()
            if not target.is_relative_to(ROOT) or not target.exists():
                failures.append(f"{doc.relative_to(ROOT)}: missing target {href}")
    if failures:
        raise SystemExit("\n".join(failures))


def verify_generated(build, lean):
    expected = {p.relative_to(build) for p in (build / "TriAI").glob("*.lean")}
    expected.update((Path("model/index.json"), Path("model/columns.txt")))
    actual = {p.relative_to(lean) for p in (lean / "TriAI").glob("E2E*.lean")
              if p.name != "E2ECore.lean"}
    extra = actual - expected
    if extra:
        raise SystemExit(f"Unexpected generated files: {sorted(map(str, extra))}")
    for name in sorted(expected):
        source, target = build / name, lean / name
        if not source.is_file() or not target.is_file() or source.read_bytes() != target.read_bytes():
            raise SystemExit(f"Missing or stale lean/{name}. Run cd lean && python3 model/generate.py")
    return len(expected)


def check_model():
    with tempfile.TemporaryDirectory() as tmp:
        build = Path(tmp)
        shutil.copytree(
            LEAN / "model",
            build / "model",
            ignore=shutil.ignore_patterns("index.json", "columns.txt"),
        )
        (build / "TriAI").mkdir()
        subprocess.run([sys.executable, "model/generate.py"], cwd=build, check=True)
        count = verify_generated(build, LEAN)
        if count != 12:
            raise SystemExit(f"Expected 12 generated files, found {count}")
        rules = json.loads((build / "model/index.json").read_text(encoding="utf-8"))
        expected = {str(i) for i in range(1, 86)}
        if set(rules) != expected:
            raise SystemExit("Expected exactly R01 through R85 in the generated rule index")
        print(f"Verified {len(rules)} relations and {count} generated files")


if __name__ == "__main__":
    check_links()
    check_model()
