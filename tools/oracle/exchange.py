"""Portable differential batches; callers validate actual packages separately."""
import hashlib
import json
import re


def require(ok, message):
    if not ok:
        raise ValueError(message)


def _object(items):
    require(len(dict(items)) == len(items), "duplicate key")
    return dict(items)


def _number(token):
    require(token.isascii() and token.isdecimal(), "expected unsigned decimal integer")
    return int(token)


def loads(data):
    if isinstance(data, bytes):
        data = data.decode("utf-8")
    return json.loads(data, object_pairs_hook=_object, parse_int=_number,
                      parse_float=_number, parse_constant=_number)


def encode(value):
    data = json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"),
                      allow_nan=False).encode("utf-8")
    loads(data)
    return data


def digest(value):
    return hashlib.sha256(encode(value)).hexdigest()


def natural(v):
    return type(v) is int and v >= 0


def text(v):
    return isinstance(v, str) and bool(v)


def fields(v, keys):
    require(isinstance(v, dict) and set(v) == set(keys.split()), "wrong fields: " + keys)


def batch(scope, package, rules, commit, seed, cases):
    result = dict(scope=scope, package=package, package_sha256=digest(package),
                  rules=rules, commit=commit, seed=seed, cases=cases)
    validate(result)
    return result


def validate(b):
    fields(b, "scope package package_sha256 rules commit seed cases")
    require(b["scope"] in ("core", "production"), "scope")
    require(text(b["rules"]) and natural(b["seed"]), "rules or seed")
    require(text(b["commit"]) and re.fullmatch("[0-9a-f]{40}(?:[0-9a-f]{24})?", b["commit"]), "commit")
    p = b["package"]
    keys = "release ids rows"
    if b["scope"] == "production":
        keys += " schema parent dictionary objects sources approvals"
    fields(p, keys)
    require(b["package_sha256"] == digest(p), "package checksum")
    require(text(p["release"]) and isinstance(p["rows"], list), "package")
    ids = p["ids"]
    require(isinstance(ids, list) and all(map(natural, ids)) and ids == sorted(set(ids)), "ids")
    for row in p["rows"]:
        require(isinstance(row, list) and len(row) == 2 and text(row[0])
                and isinstance(row[1], list) and all(map(natural, row[1])), "fact")
    require(isinstance(b["cases"], list) and b["cases"], "no cases")
    seen = set()
    for c in b["cases"]:
        fields(c, "id release op input")
        require(text(c["id"]) and c["id"] not in seen, "duplicate or empty case id")
        seen.add(c["id"])
        require(text(c["release"]) and c["op"] in ("ask", "select"), "case")
        # Preserve malformed query shapes for BAD_QUERY and error precedence tests.
        encode(c["input"])


def index(b, report):
    validate(b)
    fields(report, "batch_sha256 backend version answers")
    require(report["batch_sha256"] == digest(b), "wrong input batch")
    require(text(report["backend"]) and text(report["version"]), "backend")
    require(isinstance(report["answers"], list), "answers")
    cases = {c["id"]: c for c in b["cases"]}
    answers = {}
    for a in report["answers"]:
        fields(a, "id release kind value")
        key = a["id"]
        require(text(key) and key in cases and key not in answers, "unknown or duplicate answer")
        c = cases[key]
        require(c["release"] == a["release"], f"{key}: wrong release")
        kind, v = a["kind"], a["value"]
        if kind == "error":
            errors = {"BAD_QUERY", "INVALID_BASE"}
            if b["scope"] == "production":
                errors.update(("BAD_PACKAGE", "BAD_SOURCE", "NO_RELEASE"))
            require(text(v) and v in errors, f"{key}: invalid error")
        elif c["op"] == "ask":
            require(kind == "member" and type(v) is bool, f"{key}: expected boolean")
        else:
            require(kind == "rows" and isinstance(v, list)
                    and all(isinstance(row, list) and all(map(natural, row)) for row in v),
                    f"{key}: expected rows")
        answers[key] = a
    # Missing records stay absent, never interpreted as false or empty.
    return answers
