"""Check the external Rust collector against separately stored answers."""
import argparse
from pathlib import Path

from exchange import index, loads, require


def verify(root, reports):
    expected = loads((root / "expected.json").read_bytes())
    files = {name + ".json" for name in expected}
    require(len(files) == 174, "incomplete fixture index")
    for folder in (root / "inputs", reports):
        require({p.name for p in folder.iterdir()} == files, f"file set: {folder}")
    failures = []
    for name, item in sorted(expected.items()):
        b = loads((root / "inputs" / (name + ".json")).read_bytes())
        report = loads((reports / (name + ".json")).read_bytes())
        require(report["backend"] == "rust-full", "wrong backend")
        answer = index(b, report).get(name)
        expected_kind = "member" if type(item["expected"]) is bool else "error"
        if not answer or (answer["kind"], answer["value"]) != (expected_kind, item["expected"]):
            failures.append(f"{name}: expected {item['expected']}, got {answer}")
    require(not failures, "\n".join(failures))
    print(f"{len(files)} Rust answers match, including invalid initial state and package errors")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("reports", type=Path)
    options = parser.parse_args()
    verify(options.directory, options.reports)
