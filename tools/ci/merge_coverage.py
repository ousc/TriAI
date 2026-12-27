"""Union independent Registry::export() replay logs, never a single service run.

Run cargo test ... -- --nocapture --test-threads=1 and check its exit code
before passing one or more logs here. Use --require-complete to exit 1 on gaps.
Stdout is JSON. Invalid or empty inputs exit 2, even beside valid inputs.
"""
import argparse
import json
import re
import sys
from pathlib import Path

PROTOCOL = Path(__file__).resolve().parents[2] / "crates/daemon/protocol.json"
OPS = json.loads(PROTOCOL.read_text(encoding="utf-8"))["operations"]
TOOLS = "context search references calls trace impact query explain".split()
PAGES = {
    "overview": "overview history",
    "repositories": "workspace_get workspace_save workspace_remove build query explain",
    "knowledge": "symbol references query",
    "search": "search",
    "calls": "calls trace",
    "impact": "impact",
    "compare": "compare query explain",
    "honey": "explain source",
    "review": "review_queue review_decide query explain",
    "integrations": "",
    "tasks": "jobs job_cancel job_retry job_events query explain",
    "settings": "settings_get settings_save diagnostics",
}
JOBS = {"jobs", "job_events", "job_cancel", "job_retry"}
SYNC = "status configure sync cancel track untrack set_default rebind".split()
# Opt-in desktop capabilities. A repository grant, public read, or replay
# observation cannot substitute for either source channel.
PRIVATE = (
    # port::Server::session records delivery for the same client operations.
    ("repositories", "list_directory", "management", "port::Client::directory", "DirectoryPage"),
    ("honey", "call_source", "management", "port::Client::source", "SourceReply"),
    ("honey", "call_source", "api-slot/1", "Service::call_excerpt", "Excerpt"),
    ("search", "position_source", "position", "Service::position_source", "Excerpt"),
)


def check(condition, message):
    if not condition:
        raise ValueError(message)


def unique(pairs):
    result = {}
    for key, value in pairs:
        check(key not in result, "duplicate JSON field")
        result[key] = value
    return result


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False)


def key(row):
    return canonical([row["caller"], row["op"], row["variant"]])


def index(rows, fields, identify):
    check(isinstance(rows, list), "expected a list")
    result = {}
    for row in rows:
        check(isinstance(row, dict) and set(row) == set(fields.split()), "unexpected row shape")
        item = identify(row)
        check(isinstance(item, str) and item not in result, "duplicate or invalid row")
        result[item] = row
    return result


def contract(handlers):
    # Independent caller allowlist. A uniformly truncated export must fail,
    # even if every input agrees about the missing operation.
    required = {op: [] for op in OPS}
    for caller, names in [
        ("Agent", TOOLS), ("Publication", ["init", "commit", "restore"]),
        ("Proposal", ["propose"]), ("Transport", ["cancel"]),
        *(({"Desktop": page}, ["context", *ops.split()]) for page, ops in PAGES.items()),
    ]:
        for op in names:
            required[op].append(caller)
    endpoints, consumers = {}, {}

    def add(caller, op, variant, permission, extra, handler, response):
        row = dict(caller=caller, op=op, variant=variant, permission=permission,
                   additional_permission=extra, handler=handler, response=response)
        consumers[key(row)] = row

    for op, schema in OPS.items():
        check(required[op], f"missing consumer contract for {op}")
        handler = handlers.get(op)
        permission = schema["permission"]
        endpoints[op] = dict(op=op, handler=handler, permission=permission,
                             response_fields=schema["output"], required=required[op])
        for caller in required[op]:
            add(caller, op, "summary" if op == "explain" else None, permission,
                None, handler, "outputSchema" if op in TOOLS else "LocalOutput")
            if caller == "Agent" and op == "explain":
                add(caller, op, "replay", permission, "replay", handler, "outputSchema")
            if op in JOBS:
                add(caller, op, "repository", permission, None,
                    "Access::dispatch / Backend::jobs", "LocalOutput")
    for variant in SYNC:
        add({"Desktop": "repositories"}, "repository_sync", variant,
            "manage", None, "Access::dispatch", "Status")
    for page, op, variant, handler, response in PRIVATE:
        add({"Desktop": page}, op, variant, "read", None, handler, response)
    return endpoints, consumers


def validate(report):
    check(isinstance(report, dict) and set(report) == {"pending", "complete", "endpoints", "consumers"},
          "unexpected export fields")
    routes = index(report["endpoints"], "op handler permission response_fields required observed",
                   lambda row: row["op"])
    rows = index(report["consumers"],
                 "caller op variant permission additional_permission handler response observed", key)
    pending = index(report["pending"], "caller op variant reason", key)
    endpoints, entries = contract({op: row["handler"] for op, row in routes.items()})
    check(routes.keys() == endpoints.keys(), "endpoint catalog mismatch")
    check(rows.keys() == entries.keys(), "consumer catalog mismatch")
    for op, expected in endpoints.items():
        row = routes[op]
        handler = row["handler"]
        check(handler is None or (isinstance(handler, str) and handler.strip()), f"{op}: invalid handler")
        check(isinstance(row["required"], list) and isinstance(row["observed"], list),
              f"{op}: invalid caller list")
        standard = [r for r in rows.values() if r["op"] == op
                    and r["variant"] in (None, "summary") and r["observed"]]
        expected["observed"] = [r["caller"] for r in standard]
        for field in ("required", "observed"):
            check(sorted(map(canonical, row[field])) == sorted(map(canonical, expected[field])),
                  f"{op}: {field} callers mismatch")
        for field in ("permission", "response_fields"):
            check(expected[field] == row[field], f"{op}: {field} mismatch")
    missing = {}
    for identity, expected in entries.items():
        row = rows[identity]
        # Linux desktop clients and native excerpt handlers are build-gated.
        # A missing handler can only register a pending, unobserved row.
        if row["handler"] is None and any(row["op"] == item[1] for item in PRIVATE):
            expected["handler"] = None
        seen = row["observed"]
        check(type(seen) is bool and (not seen or row["handler"] is not None),
              f"{identity}: invalid observation")
        check(row == dict(expected, observed=seen), f"{identity}: consumer metadata mismatch")
        if not seen:
            missing[identity] = dict(caller=row["caller"], op=row["op"], variant=row["variant"],
                                     reason="unregistered" if row["handler"] is None else "unobserved")
    check(missing == pending and report["complete"] is (not missing), "pending/complete mismatch")
    return rows


def records(lines, filename):
    found = False
    for number, line in enumerate(lines, 1):
        source = f"{filename}:{number}"
        if "test result: FAILED" in line:
            raise ValueError(f"{source}: failed test run")
        raw = re.sub(r"^test \S+ \.\.\.\s*", "", line.strip())
        if not any(token in raw for token in ('"endpoints"', '"consumers"', '"pending"', '"complete"')):
            continue
        if not raw.startswith("{") and not ("endpoints" in raw and "consumers" in raw):
            continue
        try:
            report = json.loads(raw, object_pairs_hook=unique)
            rows = validate(report)
        except (TypeError, ValueError, KeyError) as exc:
            raise ValueError(f"{source}: invalid registry export ({exc})") from exc
        found = True
        yield source, rows
    check(found, f"{filename}: no registry exports")


def merge(reports):
    sources, combined = {}, {}
    for source, rows in reports:
        check(source not in sources, f"{source}: duplicate source")
        sources[source] = sum(row["observed"] for row in rows.values())
        for identity, row in rows.items():
            if identity not in combined:
                combined[identity] = {k: v for k, v in row.items() if k not in ("handler", "observed")}
                combined[identity].update(registrations=[], observations=[])
            if row["handler"] is not None:
                event = dict(source=source, handler=row["handler"])
                combined[identity]["registrations"].append(event)
                if row["observed"]:
                    combined[identity]["observations"].append(event)
    check(sources, "no replay sources")
    consumers, pending = [], []
    for identity in sorted(combined):
        row = combined[identity]
        row["observed"] = bool(row["observations"])
        consumers.append(row)
        if not row["observed"]:
            pending.append(dict(caller=row["caller"], op=row["op"], variant=row["variant"],
                                reason="unobserved" if row["registrations"] else "unregistered"))
    return dict(scope="independent_replay_union", single_service_run=False, sources=sources,
                total=len(consumers), observed=len(consumers)-len(pending), missing=len(pending),
                complete=not pending, pending=pending, consumers=consumers)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="*", type=Path)
    parser.add_argument("--require-complete", action="store_true")
    args = parser.parse_args()

    def read():
        if not args.logs:
            yield from records(sys.stdin, "<stdin>")
        for path in args.logs:
            with path.open(encoding="utf-8") as lines:
                yield from records(lines, str(path))

    try:
        result = merge(read())
    except (OSError, ValueError) as exc:
        parser.error(str(exc))
    print(json.dumps(result, ensure_ascii=False, indent=2))
    return int(args.require_complete and not result["complete"])


if __name__ == "__main__":
    sys.exit(main())
