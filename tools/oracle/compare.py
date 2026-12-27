"""Find the first discrepancy without sorting or deduplicating backend answers."""
import argparse
from pathlib import Path

from exchange import encode, index, loads


def compare(b, reference, actual):
    reports = [index(b, report) for report in (reference, actual)]
    domain = set(b["package"]["ids"])
    for c in b["cases"]:
        key = c["id"]
        pair = [r.get(key) for r in reports]
        def difference(kind, position=None):
            return dict(id=key, release=c["release"], difference=kind, position=position,
                        expected=pair[0], actual=pair[1])
        for a in pair:
            if a is None:
                return difference("missing")
            if a["kind"] == "rows":
                seen = set()
                pattern = c["input"][1]
                for n, row in enumerate(a["value"]):
                    if len(row) != len(pattern) or any(
                            (v not in domain if fixed is None else fixed != v)
                            for fixed, v in zip(pattern, row)):
                        return difference("binding", n)
                    if tuple(row) in seen:
                        return difference("duplicate", n)
                    if n and a["value"][n - 1] > row:
                        return difference("order", n)
                    seen.add(tuple(row))
        left, right = pair
        if left != right:
            if "error" in (left["kind"], right["kind"]):
                return difference("error")
            if c["op"] == "ask":
                return difference("member")
            x, y = left["value"], right["value"]
            first = next((i for i, (u, v) in enumerate(zip(x, y)) if u != v), min(len(x), len(y)))
            return difference("rows", first)
    return None


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", nargs=3, type=Path, help="batch, reference and actual JSON")
    args = parser.parse_args()
    failure = compare(*(loads(p.read_bytes()) for p in args.files))
    print(encode(failure or {"differences": 0}).decode())
    raise SystemExit(int(failure is not None))
