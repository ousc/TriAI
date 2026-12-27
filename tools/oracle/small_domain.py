"""Exhaustive small-domain generation, refusing oversized batches before expansion."""
from itertools import product
from pathlib import Path

from exchange import batch, digest, loads, natural, require


def catalog():
    entries = loads((Path(__file__).resolve().parents[2] / "lean/model/index.json").read_bytes())
    result = {}
    for key, entry in entries.items():
        name, *args = entry["formula"].split("⇔")[0].split()
        require(name == f"R{int(key):02d}", "rule index")
        result[name] = len(args)
    require(set(result) == {f"R{i:02d}" for i in range(1, 86)}, "rule coverage")
    return result


def generate(scope, package, rules, commit, seed, relations, limit=100000):
    arities = catalog()
    names = sorted(relations)
    require(names and len(names) == len(set(names)) and set(names) <= arities.keys(), "relations")
    domain = package["ids"]
    require(domain and natural(limit) and natural(seed), "domain, seed or limit")
    total = sum(len(domain)**arities[r] + (1 + len(domain))**arities[r] for r in names)
    require(total <= limit, f"{total} cases exceed limit {limit}")
    cases = []
    for name in sorted(names, key=lambda r: digest([seed, r])):
        for op, values in (("ask", domain), ("select", [None] + domain)):
            for i, args in enumerate(product(values, repeat=arities[name])):
                query = ["atom", name, *args] if op == "ask" else [name, list(args)]
                cases.append(dict(id=f"{name}-{op}-{i}", release=package["release"],
                                  op=op, input=query))
    return batch(scope, package, rules, commit, seed, cases)


def check_coverage(b, relations, limit=100000):
    expected = generate(b["scope"], b["package"], b["rules"], b["commit"],
                        b["seed"], relations, limit)
    require(digest(expected) == digest(b), "missing, reordered or changed case")
