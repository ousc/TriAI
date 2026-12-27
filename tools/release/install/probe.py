"""From tools/release run python3 -B -m install.probe PATH [PATH ...]."""
import argparse
import json
from pathlib import Path

from .receipts import probe

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("paths", type=Path, nargs="+", help="absolute installation and data paths")
    args = parser.parse_args()
    if not all(path.is_absolute() for path in args.paths):
        parser.error("all paths must be absolute")
    result = probe(args.paths)
    print(json.dumps(result,ensure_ascii=False,sort_keys=True))
    if result["target"] is None or any(result[k] for k in ("tools","overrides","leftovers")):
        raise SystemExit(1)
