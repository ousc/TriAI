"""Compile the finite relational language from lean/model into a closed JSON plan."""
import argparse
import ast
import html
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[2]
MODEL = ROOT / "lean/model"
PLAN = Path(__file__).with_name("plan.json")
# The @ declarations name Lean-backed operators, not arbitrary external functions.
# Each tuple gives the operator's arity, ordered dependencies and direct table reads.
SPECIAL = {
    "depPath": (3, ["depEdge"], []),
    "scopePath": (3, ["R08"], []),
    "ancestorPath": (3, ["inherits"], []),
    "callPath": (3, ["callEdge"], []),
    "avoidPath": (4, ["avoid"], []),
    "controlPath": (3, ["R22"], []),
    "copyPath": (3, ["copies"], []),
    "livePath": (5, ["liveStep"], []),
    "causalPath": (3, ["causalEdge"], []),
    "typed": (3, ["R13"], ["typeVariable", "typeDecl", "sameType", "literalType", "renderedType"]),
    "balanced": (3, ["localFlow", "enterCall", "leaveCall"], []),
    "proved": (2, ["supports"], ["ruleHead", "premise"]),
    "certificate": (2, ["proved"], []),
}
ATOMS = {f"R{i:02}" for i in range(1, 86)}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read(path):
    return path.read_text(encoding="utf-8")


def catalog(text):
    result = {}
    for line in text.splitlines():
        match = re.fullmatch(r"(\w+)\(([^()]*)\)", line)
        require(match, f"malformed signature: {line}")
        name, fields = match.groups()
        require(name not in result, f"duplicate table {name}")
        result[name] = fields.count(",") + 1
    require((len(result), sum(result.values())) == (162, 425), "unexpected input catalog")
    return result


class Lower:
    """Mirror generate.py's AST subset while resolving references and variable slots."""

    def __init__(self, tables, rules):
        self.tables = tables
        self.rules = rules
        self.reads = set()

    def term(self, node, scope):
        if isinstance(node, ast.Name):
            require(node.id in scope, f"unbound variable {node.id}")
            return {"op": "var", "slot": scope[node.id]}
        if isinstance(node, ast.Constant) and type(node.value) is int and node.value >= 0:
            return {"op": "nat", "value": str(node.value)}
        if isinstance(node, ast.BinOp) and isinstance(node.op, (ast.Add, ast.Mult)):
            return {"op": "add" if isinstance(node.op, ast.Add) else "mul",
                    "args": [self.term(node.left, scope), self.term(node.right, scope)]}
        raise ValueError(f"invalid natural term: {ast.dump(node)}")

    def predicate(self, node, scope):
        if isinstance(node, ast.BoolOp):
            return {"op": "and" if isinstance(node.op, ast.And) else "or",
                    "args": [self.predicate(arg, scope) for arg in node.values]}
        if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.Not):
            return {"op": "not", "body": self.predicate(node.operand, scope)}
        if isinstance(node, ast.Compare):
            op = {ast.Eq: "eq", ast.Lt: "lt", ast.LtE: "le"}.get(type(node.ops[0]))
            require(op and len(node.ops) == 1, "unsupported comparison")
            return {"op": op, "args": [self.term(node.left, scope),
                                       self.term(node.comparators[0], scope)]}
        if not isinstance(node, ast.Call) or not isinstance(node.func, ast.Name) or node.keywords:
            raise ValueError(f"unknown predicate operator: {ast.dump(node)}")
        name = node.func.id
        if name == "ex":
            require(len(node.args) >= 2, "empty existential")
            nested = scope.copy()
            names = []
            for var in node.args[:-1]:
                require(isinstance(var, ast.Name) and var.id not in nested,
                        "invalid or shadowed existential binder")
                names.append(var.id)
                nested[var.id] = len(nested)
            return {"op": "exists", "names": names,
                    "body": self.predicate(node.args[-1], nested)}
        if name in self.tables:
            op, arity = "scan", self.tables[name]
            self.reads.add(name)
        else:
            require(name in self.rules, f"unknown or forward reference {name}")
            op, arity = "call", len(self.rules[name]["params"])
            self.reads.update(self.rules[name]["reads"])
        require(len(node.args) == arity, f"arity mismatch: {name}")
        return {"op": op, "name": name, "args": [self.term(a, scope) for a in node.args]}

    def lower(self, name, params, expression):
        require(len(set(params)) == len(params) and all(x.isidentifier() for x in params),
                "invalid parameter list")
        if expression.startswith("@"):
            require(name in SPECIAL, f"unknown special operator {name}")
            arity, inputs, leaves = SPECIAL[name]
            require(expression[1:].split() == inputs and len(params) == arity,
                    f"special signature mismatch: {name}")
            require(all(k in self.tables for k in leaves), f"missing special table: {name}")
            self.reads.update(leaves)
            for dep in inputs:
                require(dep in self.rules, f"missing special input: {dep}")
                self.reads.update(self.rules[dep]["reads"])
            body = {"op": "special", "name": name, "inputs": inputs}
        else:
            require(name not in SPECIAL, f"missing special declaration: {name}")
            tree = ast.parse(expression, mode="eval").body
            body = self.predicate(tree, {p: i for i, p in enumerate(params)})
        return {"name": name, "params": params, "body": body, "reads": sorted(self.reads)}


def check_schema(text, tables):
    pending = {t["name"]: t for t in tables}
    for line in text.splitlines():
        if not line.startswith('| <a id="'):
            continue
        match = re.fullmatch(r'\| <a id="(\w+)"></a>`(\w+)\(([^()]*)\)` \| [^|]+ \| (.*) \|', line)
        require(match, f"invalid schema row: {line}")
        name, label, params, refs = match.groups()
        require(name in pending and name == label, f"unknown or duplicate schema row: {name}")
        table = pending.pop(name)
        require(table["arity"] == params.count(",") + 1, f"schema arity mismatch: {name}")
        readers = re.findall(r"\[(R\d+)\]\(relations.md#\1\)", refs)
        require(sorted(readers) == table["readers"], f"reverse dependency mismatch: {name}, expected {table['readers']}, found {sorted(readers)}")
    require(not pending, f"schema missing: {sorted(pending)}")


def compile_plan():
    tables = catalog(read(MODEL / "columns.txt"))
    index = json.loads(read(MODEL / "index.json"))
    require(set(index) == {str(i) for i in range(1, 86)}, "unexpected atomic index")
    rules = {}
    for path in sorted(MODEL.glob("*.rules")):
        for line_no, line in enumerate(read(path).splitlines(), 1):
            if not line.strip() or line.startswith(("#", "+")):
                continue
            try:
                lhs, expr, _ = line.split("|")
                name, *params = lhs.split()
                require(name not in rules and name not in tables and name.isidentifier(),
                        f"duplicate or invalid definition {name}")
                rule = Lower(tables, rules).lower(name, params, expr)
                if name in SPECIAL:
                    require((MODEL / f"{name}.inc").is_file(), f"missing Lean operator {name}")
                if name.startswith("R"):
                    require(name in ATOMS, f"unknown relation {name}")
                    entry = index[str(int(name[1:]))]
                    require(entry["formula"] == html.escape(lhs + " ⇔ " + expr),
                            f"stale formula: {name}")
                    require(entry["base"].split(" · ") == rule["reads"],
                            f"forward dependency mismatch: {name}")
                rules[name] = rule
            except (SyntaxError, ValueError) as exc:
                raise ValueError(f"{path.name}:{line_no}: {exc}") from exc
    require(ATOMS <= rules.keys() and SPECIAL.keys() <= rules.keys()
            and len(rules) == 124, "incomplete rule set")
    inputs = [{"name": name, "arity": arity,
               "readers": sorted(k for k in ATOMS if name in rules[k]["reads"])}
              for name, arity in sorted(tables.items())]
    check_schema(read(ROOT / "spec/schema.md"), inputs)
    return {"format": "triai-plan/1", "schema": "triai/1",
            "tables": inputs, "rules": list(rules.values())}


def encoded(plan):
    # One line per definition keeps diffs local and independent of host line endings.
    chunks = [json.dumps(plan[key], ensure_ascii=False, sort_keys=True,
                         separators=(",", ":")) for key in ("format", "schema")]
    def rows(key):
        return ",\n".join(json.dumps(r, ensure_ascii=False, sort_keys=True,
                                     separators=(",", ":")) for r in plan[key])
    return ('{"format":' + chunks[0] + ',"schema":' + chunks[1] + ',"tables":[\n'
            + rows("tables") + '\n],"rules":[\n' + rows("rules") + '\n]}\n')


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="update the checked-in plan")
    args = parser.parse_args()
    try:
        artifact = encoded(compile_plan())
        if args.write:
            PLAN.write_bytes(artifact.encode("utf-8"))
        elif not PLAN.exists() or read(PLAN) != artifact:
            raise ValueError("stale plan; run python3 tools/rules/compile_plan.py --write")
    except ValueError as problem:
        parser.error(str(problem))
    print("Verified 85 relations, 39 helpers (13 special), 162 tables and 425 columns")
