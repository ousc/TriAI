"""Hand-authored witnesses independent of generated plans or backend answers.

Each token is table:arguments, one digit per small-domain argument. Removing
the final fact is the counterexample unless an explicit extra fact is supplied.
"""
from base64 import b64encode

from exchange import batch, encode


FILE = "fileIn:0000 byteSize:00 rangeAt:0000"
BUILD = "targetUnit:00 memberOf:00 buildPath:000 validTarget:0"
OP = FILE + " " + BUILD + " tokenRole:03"
CALL = OP + " enclosing:00"
NAME = FILE + " " + BUILD + " lexical:001 lexical:000 spelling:000"
LINK = NAME + " completeScope:00"
STATIC = LINK + " tokenRole:03 enclosing:00 calleeName:00 staticMethod:0"
ARG = "childAt:000 syntaxChild:040"
EVENT = "eventRow:00000"
EFFECT = EVENT + " observation:00010"
WINDOW = "asOf:000 envelope:00101"
CLAIM = WINDOW + " scopeOf:00 enabledIn:00 statement:001"
CHANGE = "baseline:00 proposed:01 manifestAt:00 manifestAt:11"
MAP = CHANGE + " asOf:100 envelope:00101 judgement:000101"
USE = LINK + " " + MAP
DOC = "releaseNo:00 docRange:001 rangeAtDoc:00"
TAG = DOC + " taskInput:00 candidateItem:000 published:00 tagAt:00 category:00"
REASON = CLAIM + " reasonStatement:00001"
QUOTE = DOC + " " + REASON + " decisionObject:00 adopted:00 directQuote:00 quotedAt:00"
AGAINST = "envelope:10101 scopeOf:10 reasonStatement:10000"
MEMORY = "inDeployment:00 regionOwner:000 writeRegion:000010 readRegion:000010"
ANNOTATE = "rangeAtDoc:00 annotates:000"
CONTRACT = "contractRow:0000 subjectOf:00"
DENY = "candidateAt:0000 taskInput:00 candidateItem:000 rejected:00"
OBS = "eventRow:00000 eventRow:02002 observation:20010"
VOTE = USE + " migrationAdvice:00001"
LINK_DOC = DOC + " textRef:00 linkToken:00 sectionAnchor:000"

# relation -> bound arguments, positive facts, optional counter-facts to ADD
PAIRS = {
    1: ("000", "treeOf:00 refAt:0000"),
    2: ("0000", "treeOf:00 refAt:0000 requires:000 packageRepo:00 picked:000"),
    3: ("010", "treeOf:00"),
    4: ("00", FILE),
    5: ("00", BUILD),
    6: ("00", "rootModule:00"),
    7: ("000", FILE + " " + BUILD + " lexical:000"),
    8: ("001", BUILD + " scopeFile:00 scopeLink:001"),
    9: ("000", NAME),
    10: ("000", LINK),
    11: ("000", LINK),
    12: ("000", FILE + " " + BUILD + " lexical:000 bodyScope:00"),
    13: ("000", FILE + " " + BUILD + " lexical:000 syntaxChild:020"),
    14: ("000", CALL),
    15: ("0000", LINK + " baseClause:00 headToken:00 typeArgs:00 typeDecl:0"),
    16: ("000", LINK + " bodyScope:00 syntaxChild:020 typeVariable:0 typeDecl:0 renderedType:00 memberUse:000"),
    17: ("000", "typeVariable:0 typeDecl:0"),
    18: ("000", STATIC),
    19: ("000", STATIC),
    20: ("003", OP),
    21: ("0000", CALL + " " + ARG),
    22: ("001", OP + " branchArm:01"),
    23: ("000", OP + " exitOf:00 branchArm:00"),
    24: ("00000", OP + " allocation:00 operand:0000"),
    25: ("00000", OP + " allocation:00 operand:0100 operand:0000 branchArm:00"),
    26: ("00000", STATIC + " " + ARG + " formalAt:000"),
    27: ("0001", OP + " inputOf:00 outputOf:01 tokenRole:13 rangeAt:1000 pureRole:3 operandAt:10"),
    28: ("0000", ""),
    29: ("000", "annotation:00 protocolTag:000"),
    30: ("000", "recordBody:00 fieldSlot:000"),
    31: ("000", "foreignSig:00000 loaded:000 exportSig:00000 debugOrigin:000"),
    32: ("000", "annotation:00 protocolTag:000 descriptor:00000 endpointSpec:00000"),
    33: ("000", MEMORY),
    34: ("000", EVENT),
    35: ("00", MEMORY + " recordBody:00 fieldSlot:000 sendsField:000 fieldMapping:0000 readsField:00"),
    36: ("00", ANNOTATE),
    37: ("000", CONTRACT),
    38: ("000", ANNOTATE + " taskInput:00 candidateItem:000 published:00"),
    39: ("001", "verification:000001"),
    40: ("001", EFFECT),
    41: ("01", "completeDomain:01", "preCase:00"),
    42: ("0001", WINDOW + " statement:001"),
    43: ("00", CLAIM),
    44: ("00", "queryStep:00 probe:000"),
    45: ("000", "ruleHead:000", "premise:001"),
    46: ("001", CLAIM),
    47: ("00", CLAIM),
    48: ("001", CHANGE),
    49: ("0001", MAP),
    50: ("000", CHANGE + " declKind:000 declKind:100 weights:01112 feature:000 feature:010"),
    51: ("000", CHANGE + " " + CLAIM),
    52: ("00", CHANGE + " queryStep:00 probe:000 attributeAt:000"),
    53: ("00", USE + " completeScope:10"),
    54: ("000", CHANGE + " " + CLAIM),
    55: ("001", "releaseNo:00 docRange:001"),
    56: ("000", LINK_DOC),
    57: ("000", DOC + " " + STATIC + " exampleSite:00"),
    58: ("000", WINDOW + " mappingRecord:0001"),
    59: ("000", CLAIM + " " + EFFECT + " instanceBuild:00 snapshotBuild:00 expectsEffect:001"),
    60: ("0000", DOC + " " + CONTRACT + " clauseSpan:00 normative:0"),
    61: ("0000", TAG),
    62: ("000000", QUOTE, AGAINST),
    63: ("001", WINDOW + " releaseNo:00 docRange:001 replacement:001"),
    64: ("000", CHANGE + " " + TAG + " tracks:00 attributeAt:000"),
    65: ("00001", EVENT + " coveredInstance:00 eventKey:00 captured:00"),
    66: ("00", EVENT + " parentInput:0000 closedGroup:00"),
    67: ("0000", CLAIM + " considered:00 arguesAgainst:0000"),
    68: ("000", DENY),
    69: ("000", DOC + " " + DENY + " completeCandidates:000"),
    70: ("00", CHANGE + " " + LINK + " occurrenceKey:00 completeOccurrenceMap:0"),
    71: ("0010", USE + " judgement:000111 completeDomain:01 preCase:00"),
    72: ("010", "preCase:00"),
    73: ("000", WINDOW + " mappingRecord:0001 mappingRecord:0000"),
    74: ("0000", QUOTE + " dependsOn:01 statement:010"),
    75: ("000", MAP + " " + LINK_DOC + " completeDocRefs:10 completeOccurrenceMap:0"),
    76: ("000", "pending:00"),
    77: ("00", "pending:00 finished:00"),
    78: ("00", CLAIM + " statement:000"),
    79: ("00003", QUOTE + " " + AGAINST),
    80: ("0000000", QUOTE, AGAINST),
    81: ("0020", OBS + " eventRow:01001 parentInput:1000 parentInput:2001 closedGroup:10 closedGroup:20 correlation:0010 correlation:0120"),
    82: ("0020", OBS),
    83: ("000", VOTE),
    84: ("00", VOTE + " migrationAdvice:00000"),
    85: ("00", USE + " judgement:000111"),
}


def facts(tokens):
    rows = set()
    for token in tokens.split():
        table, args = token.split(":")
        rows.add((table, tuple(map(int, args))))
    return [[name, list(args)] for name, args in sorted(rows)]


def fixed_cases(commit):
    for number, pair in PAIRS.items():
        relation = f"R{number:02d}"
        args, positive, *extra = pair
        for truth in (True, False):
            tokens = positive
            params = list(map(int, args))
            if not truth:
                if number == 28:
                    params[-1] = 1  # empty balanced relation still admits identity
                elif extra:
                    tokens += " " + extra[0]
                else:
                    tokens = " ".join(tokens.split()[:-1])
            rows = facts(tokens)
            ids = sorted({0, 1, *params, *(x for _, values in rows for x in values)})
            name = relation + ("-positive" if truth else "-negative")
            package = dict(release=name, rows=rows, ids=ids)
            query = dict(id=name, release=name, op="ask", input=["atom", relation, *params])
            b = batch("core", package, "triai/1", commit, 0, [query])
            yield b, ("INVALID_BASE" if number == 77 and truth else truth)


def production_cases(commit):
    """Real package envelope, with independently removable bindings and archives."""
    identities = [
        [256, "branch", '["repository","main"]'],
        [257, "repository", '["fixture"]'],
        [258, "revision", '["fixture","r1"]'],
        [259, "tree", '["fixture","tree"]'],
        [260, "workspace", '["fixture"]'],
    ]
    for label, expected in (("bound", True), ("unbound", False),
                            ("missing-source", "BAD_SOURCE"), ("identity-gap", "BAD_PACKAGE")):
        rows = [["treeOf", [258, 259]]]
        if label != "unbound":
            rows.insert(0, ["refAt", [260, 256, 257, 258]])
        report = encode(rows)
        key = "fixture-report"
        release = "production-" + label
        package = dict(schema="triai/1", release=release, parent=None,
                       ids=[0, 1, 2, 3, 4, 256, 257, 258, 259, 260],
                       rows=rows, dictionary=identities[:-1] if label == "identity-gap" else identities,
                       objects=[] if label == "missing-source" else [[key, b64encode(report).decode()]],
                       sources=[[row, key, 0, len(report), "fixture/1"] for row in rows], approvals=[])
        case = dict(id=release, release=release, op="ask", input=["atom", "R01", 260, 257, 258])
        yield batch("production", package, "triai/1", commit, 0, [case]), expected


def export(directory, commit):
    directory.mkdir()
    inputs = directory / "inputs"
    inputs.mkdir()
    manifest = {}
    for cases in (fixed_cases, production_cases):
        for b, expected in cases(commit):
            name = b["cases"][0]["id"]
            (inputs / (name + ".json")).write_bytes(encode(b))
            manifest[name] = dict(expected=expected, scope=b["scope"], query=b["cases"][0]["input"],
                                  package_sha256=b["package_sha256"],
                                  source="lean/model/index.json#" + str(int(b["cases"][0]["input"][1][1:])))
    (directory / "expected.json").write_bytes(encode(manifest))


if __name__ == "__main__":
    import argparse
    from pathlib import Path
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("commit")
    options = parser.parse_args()
    export(options.directory, options.commit)
