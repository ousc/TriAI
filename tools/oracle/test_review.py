"""Cross-check finite review rules against independent business expectations."""

import ast
import itertools
import operator
import unittest
from pathlib import Path


MODEL = Path(__file__).resolve().parents[2] / "lean" / "model"
DOMAIN = (0, 1, 2, 3)
STATES = ("missing", "pending", "published", "rejected", "conflict")
SIGNATURES = {
    "docYes": ("doc", "snap"),
    "R55": ("doc", "snap", "state"),
    "R61": ("snap", "frag", "label", "claim"),
    "R68": ("snap", "item", "claim"),
    "R69": ("snap", "frag", "claim"),
}
LEAVES = {
    "tagAt": 2, "category": 2,
    "candidateAt": 4, "candidateItem": 3, "completeCandidates": 3,
    "completeRanges": 1, "docRange": 3, "published": 2, "rangeAtDoc": 2,
    "rejected": 2, "releaseNo": 2, "taskInput": 2,
}


def load_rules():
    rules = {}
    for file in ("F.rules", "G.rules"):
        for line in (MODEL / file).read_text(encoding="utf-8").splitlines():
            lhs, _, rest = line.partition("|")
            if not lhs or lhs.split()[0] not in SIGNATURES:
                continue
            name, *params = lhs.split()
            if name in rules or tuple(params) != SIGNATURES[name]:
                raise ValueError(f"{file}: duplicate or changed signature: {lhs}")
            rules[name] = ast.parse(rest.split("|", 1)[0], mode="eval").body
    if rules.keys() != SIGNATURES.keys():
        raise ValueError(f"Missing rules: {SIGNATURES.keys() - rules.keys()}")
    return rules


RULES = load_rules()


class RuleReader:
    """Interpret only the finite DSL fragment used by the review rules."""

    def __init__(self, facts):
        self.facts = facts

    def ask(self, name, *args):
        if name in LEAVES and len(args) == LEAVES[name]:
            return (name, *args) in self.facts
        if name in RULES and len(args) == len(SIGNATURES[name]):
            return self.read(RULES[name], dict(zip(SIGNATURES[name], args)))
        raise ValueError(f"Unsupported predicate or arity: {name}{args}")

    def read(self, node, env):
        if isinstance(node, ast.Name):
            return env[node.id]
        if isinstance(node, ast.Constant) and type(node.value) is int:
            return node.value
        if isinstance(node, ast.BoolOp):
            combine = {ast.Or: any, ast.And: all}[type(node.op)]
            return combine(self.read(part, env) for part in node.values)
        if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.Not):
            return not self.read(node.operand, env)
        if isinstance(node, ast.Compare) and len(node.ops) == 1:
            op = {ast.Eq: operator.eq, ast.Lt: operator.lt, ast.LtE: operator.le}
            return op[type(node.ops[0])](self.read(node.left, env),
                                         self.read(node.comparators[0], env))
        if isinstance(node, ast.Call) and not node.keywords and isinstance(node.func, ast.Name):
            if node.func.id == "ex":
                names = [var.id for var in node.args[:-1]]
                return any(self.read(node.args[-1], dict(env, **dict(zip(names, xs))))
                           for xs in itertools.product(DOMAIN, repeat=len(names)))
            return self.ask(node.func.id, *(self.read(arg, env) for arg in node.args))
        raise ValueError(f"Unsupported expression: {ast.dump(node)}")


def fixture(states, sources, covered, version):
    # Scope (snapshot=0, fragment=1, claim=2), two distinct tasks.
    facts = {("rangeAtDoc", 1, 3), ("docRange", 3, 1, 2),
             ("releaseNo", 0, version), ("completeRanges", 3)}
    if covered:
        facts.add(("completeCandidates", 0, 1, 2))
    for item, (state, sourced) in enumerate(zip(states, sources)):
        if sourced:
            task = 3 - item
            facts.update({("taskInput", task, 1), ("candidateItem", task, item, 2)})
        if state != "missing":
            facts.add(("candidateAt", 0, 1, 2, item))
        if state in ("published", "conflict"):
            facts.add(("published", 0, item))
        if state in ("rejected", "conflict"):
            facts.add(("rejected", 0, item))
    return facts


class ReviewTests(unittest.TestCase):
    def test_400_review_states(self):
        count = hits_a = hits_b = hits_all = 0
        for states in itertools.product(STATES, repeat=2):
            for sources in itertools.product((False, True), repeat=2):
                for covered, version in itertools.product((False, True), (1, 2)):
                    count += 1
                    with self.subTest(states=states, sources=sources, covered=covered,
                                      version=version):
                        facts = fixture(states, sources, covered, version)
                        reader = RuleReader(facts)
                        members = {i for i, state in enumerate(states) if state != "missing"}
                        denied = {i for i in members if states[i] == "rejected" and sources[i]}
                        # Expectations use fixture labels, not the parsed formulas.
                        expected_all = version == 1 and covered and bool(members) and members == denied
                        a = reader.ask("R68", 0, 0, 2)
                        b = reader.ask("R68", 0, 1, 2)
                        all_denied = reader.ask("R69", 0, 1, 2)
                        self.assertEqual((a, b, all_denied), (0 in denied, 1 in denied, expected_all))
                        hits_a += a
                        hits_b += b
                        hits_all += all_denied
        self.assertEqual((count, hits_a, hits_b, hits_all), (400, 40, 40, 5))

    def test_review_table(self):
        # R61 projects the group label. R68 addresses item A. R69 addresses the group.
        for a, b, coverage, version, expected in (
            ("missing", "missing", True, 1, (False, False, False)),
            ("published", "missing", True, 1, (True, False, False)),
            ("pending", "missing", True, 1, (False, False, False)),
            ("rejected", "pending", True, 1, (False, True, False)),
            ("rejected", "published", True, 1, (True, True, False)),
            ("rejected", "rejected", True, 1, (False, True, True)),
            ("rejected", "missing", False, 1, (False, True, False)),
            ("rejected", "missing", True, 2, (False, True, False)),
        ):
            with self.subTest(a=a, b=b, coverage=coverage, version=version):
                facts = fixture((a, b), (True, True), coverage, version)
                facts.update({("category", 0, 3), ("tagAt", 0, 3), ("tagAt", 1, 3)})
                reader = RuleReader(facts)
                self.assertEqual((reader.ask("R61", 0, 1, 3, 2),
                                  reader.ask("R68", 0, 0, 2),
                                  reader.ask("R69", 0, 1, 2)), expected)
                facts.remove(("category", 0, 3))
                self.assertFalse(RuleReader(facts).ask("R61", 0, 1, 3, 2))

    def test_document_applicability(self):
        for version, complete, expected in [(0, True, 0), (1, False, 1), (2, True, 0),
                                             (2, False, 2), (None, True, 2)]:
            with self.subTest(version=version, complete=complete):
                facts = fixture(("rejected", "missing"), (True, False), True, version)
                if version is None:
                    facts.remove(("releaseNo", 0, None))
                if not complete:
                    facts.remove(("completeRanges", 3))
                reader = RuleReader(facts)
                self.assertEqual([s for s in DOMAIN if reader.ask("R55", 3, 0, s)], [expected])
                self.assertEqual(reader.ask("R69", 0, 1, 2), expected == 1)
                self.assertTrue(reader.ask("R68", 0, 0, 2))

    def test_other_scopes_and_mismatched_task(self):
        facts = fixture(("rejected", "missing"), (True, False), True, 1)
        facts.update({("candidateAt", 3, 1, 2, 0), ("published", 3, 0),
                      ("candidateAt", 0, 0, 2, 1), ("candidateAt", 0, 1, 3, 1),
                      ("published", 0, 1)})
        reader = RuleReader(facts)
        self.assertTrue(reader.ask("R68", 0, 0, 2))
        self.assertTrue(reader.ask("R69", 0, 1, 2))
        self.assertFalse(reader.ask("R68", 3, 0, 2))
        # Both halves of the source exist, but no task binds them together.
        facts.remove(("taskInput", 3, 1))
        facts.add(("taskInput", 2, 1))
        self.assertFalse(reader.ask("R68", 0, 0, 2))
        self.assertFalse(reader.ask("R69", 0, 1, 2))


if __name__ == "__main__":
    unittest.main(verbosity=2)
