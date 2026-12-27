"""Compare the UI, frozen candidate set, decision objects and real CLI output."""
from base64 import b64decode
from hashlib import sha256
from desktop_capture import decode, identifier, nat, require


def check_round(run, event, identities, expected, complete, decisions):
    package = run.artifact(event["package"])
    body = decode(package.read_bytes())
    release = identifier(event["release"])
    require(body["release"] == release, "wrong package release")
    snapshot = nat(event["snapshot"])
    fragment, claim, first, second = identities
    items = (first, second)
    rows = {(name, tuple(values)) for name, values in body["rows"]}
    members = {args[3] for table, args in rows if table == "candidateAt" and
               args[:3] == (snapshot, fragment, claim)}
    require(members == set(items), "candidate set changed")
    certified = ("completeCandidates", (snapshot, fragment, claim)) in rows
    require(certified == complete, "unexpected completeness")
    require(event["ui"] == ["rejected" if item in expected else "pending" for item in items],
            "UI states disagree")
    objects = {key: b64decode(data, validate=True) for key, data in body["objects"]}
    for item in items:
        require(("published", (snapshot, item)) not in rows, "unexpected publication")
        require((("rejected", (snapshot, item)) in rows) == (item in expected), "explicit denial mismatch")
        _, result = run.explain(package, release, "R68", [snapshot, item, claim])
        require(result is (item in expected), "R68 mismatch")
        if item in expected:
            task, digest = decisions[item]
            require(("taskInput", (task, fragment)) in rows and
                    ("candidateItem", (task, item, claim)) in rows, "wrong proposal task")
            matches = [(i, r, k) for t, i, r, k in body["approvals"] if t == task
                       and k not in (i, r) and sha256(objects[k]).hexdigest() == digest]
            require(len(matches) == 1, "lost review bytes")
            input_id, response_id, key = matches[0]
            decision = decode(objects[key])
            require(decision["action"] == "reject" and decision.get("previous") is None and
                    identifier(decision["reviewer"]) != identifier(decision["proposer"]) and
                    (decision["snapshot"], decision["task"], decision["fragment"], decision["claim"],
                     decision["item"], decision["input"], decision["response"]) ==
                    (snapshot, task, fragment, claim, item, input_id, response_id), "wrong archived decision")
            require([["rejected", [snapshot, item]], key, 0, len(objects[key]), "review/1"]
                    in body["sources"], "missing rejection provenance")
    _, result = run.explain(package, release, "R69", [snapshot, fragment, claim])
    require(result is (complete and expected == members) and event["all_rejected"] is result,
            "R69 mismatch")


def verify(run):
    frozen = run.take("frozen")
    snapshot = nat(frozen["snapshot"])
    identities = tuple(nat(frozen[key]) for key in ("fragment", "claim", "first", "second"))
    _, _, first, second = identities
    require(first != second, "duplicate item")
    decisions = {}
    check_round(run, frozen, identities, set(), False, decisions)

    def reject(item, parent):
        action = run.take("reject", parent)
        require(nat(action["item"]) == item and nat(action["snapshot"]) == snapshot and
                (nat(action["fragment"]), nat(action["claim"])) == identities[:2] and
                identifier(action["revision"]) and action["action"] == "reject", "wrong rejected item")
        run.artifact(action["decision"])
        decisions[item] = nat(action["task"]), action["decision"]
        return identifier(action["published_release"])

    published = reject(first, frozen["release"])
    partial = run.take("one_rejected", published)
    check_round(run, partial, identities, {first}, False, decisions)
    certified = run.take("certified")
    check_round(run, certified, identities, {first}, True, decisions)
    published = reject(second, certified["release"])
    require(decisions[first][1] != decisions[second][1], "reused decision")
    final = run.take("both_rejected", published)
    check_round(run, final, identities, {first, second}, True, decisions)
    require(len({e["release"] for e in (frozen, partial, certified, final)}) == 4,
            "review mutated a release")
    rebuilt = run.take("rebuilt")
    require(rebuilt["network"] is False and rebuilt["fresh_store"] is True, "not a clean offline rebuild")
    check_round(run, rebuilt, identities, {first, second}, True, decisions)
    for old, expected, complete in [(frozen, set(), False), (partial, {first}, False),
                                    (certified, {first}, True), (final, {first, second}, True)]:
        history = run.take("historical", old["release"])
        require(history["package"] == old["package"] and history["snapshot"] == old["snapshot"],
                "history changed after rebuild")
        check_round(run, history, identities, expected, complete, decisions)
