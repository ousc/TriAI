"""Translate a pinned frontend's triaiCalls section into Kind::Calls."""
from normalize import decode, digest, encode, span


def extract(source, raw, stdout):
    report = decode(raw)
    files = decode(stdout)["files"]
    if (not report["success"] or report["invocation"] is None or len(files) != 1
            or files[0]["path"] not in source.paths):
        raise ValueError("unbound call dump")
    tree = files[0]["triaiCalls"]
    if tree["format"] != "triai-cjc-calls/1" or len(tree["nodes"]) > 100_000:
        raise ValueError("invalid call dump")
    ids, keys, methods, sites, calls, events, targets = {}, [], {}, {}, [], [], []
    file_id = None

    def offset(point):
        nonlocal file_id
        unit, row, col = point
        if file_id is None:
            file_id = unit
        if type(unit) is not int or unit != file_id:
            raise ValueError("foreign call point")
        return source.offset(row, col)

    def area(a, b, bounds):
        lo, hi = offset(a), offset(b)
        if not bounds["start"] <= lo < hi <= bounds["end"] or not source.data[lo:hi].strip():
            raise ValueError("invalid call extent")
        return span(lo, hi)

    def intern(role, pos, kind=None):
        if kind is not None and (type(kind) is not int or not 0 <= kind <= 0xffffffff):
            raise ValueError("invalid primitive kind")
        key = (role, kind) if kind is not None else (role, pos["start"], pos["end"])
        if key not in ids:
            ids[key] = 256 + len(keys)
            keys.append([ids[key], role, pos, kind])
        return ids[key]

    def node(role, pos):
        return dict(id=intern(role, pos), span=pos)

    def emit(pos, tag, data):
        events.append(dict(span=pos, event={tag: data}))

    def text(pos):
        return source.data[pos["start"]:pos["end"]]

    for tag, start, end, *data in tree["nodes"]:
        pos = area(start, end, source.whole)
        if type(tag) is not int:
            raise ValueError("invalid call tag")
        if tag == 1:
            left, right, *params = data
            decl = area(left, right, pos)
            if len(params) % 3 or len(params) > 3 * 4096 or decl["start"] in methods:
                raise ValueError("ambiguous method")
            method = node("method", decl)
            formals = []
            previous = decl["end"]
            for i in range(0, len(params), 3):
                param = area(params[i], params[i+1], pos)
                if param["start"] < previous:
                    raise ValueError("invalid parameter order")
                previous = param["end"]
                formals.append([node("formal", param), intern("primitive", param, params[i+2])])
            methods[decl["start"]] = method, pos, formals
            emit(pos, "Method", dict(declaration=method, slot=None, static_dispatch=True,
                                     concrete=True, parameters=formals))
        elif tag == 2:
            key = pos["start"], pos["end"]
            if key in sites:
                raise ValueError("duplicate call position")
            sites[key] = node("site", pos)
            calls.append((pos, sites[key], data))
        else:
            raise ValueError("unknown call tag")

    for pos, site, data in calls:
        owner, target, left, right, count, complete, *args = data
        parent, body, _ = methods[offset(owner)]
        callee, _, formals = methods[offset(target)]
        ref = area(left, right, pos)
        if (not body["start"] <= pos["start"] < pos["end"] <= body["end"]
                or text(ref) != text(callee["span"]) or type(count) is not int
                or not 0 <= count <= min(4096, len(text(pos))) or type(complete) is not int
                or complete not in (0, 1) or (not complete and args)):
            raise ValueError("invalid call binding")
        expanded = None
        if complete:
            if len(args) != count * 4 or len(formals) != count:
                raise ValueError("wrong arity")
            expanded = []
            written = {}
            for i, (_, ty) in enumerate(formals):
                a, b, kind, order = args[4*i:4*i+4]
                arg = area(a, b, pos)
                if (type(order) is not int or not 0 <= order < count or order in written
                        or arg["start"] < ref["end"] or intern("primitive", arg, kind) != ty):
                    raise ValueError("unresolved argument")
                written[order] = arg
                value = sites.get((arg["start"], arg["end"])) or node("argument", arg)
                expanded.append(dict(value=value, ty=ty, written_position=order))
            if any(written[i]["end"] > written[i+1]["start"] for i in range(count-1)):
                raise ValueError("overlapping arguments")
        reference = node("reference", ref)
        targets.append([reference["id"], callee["id"]])
        emit(pos, "Call", dict(owner=parent["id"], site=site, reference=reference,
                               receiver=None, written_count=count, expanded=expanded))
    if not events:
        raise ValueError("no supported method")
    return (encode(dict(invocation=report["invocation"], report=digest(raw), events=events)),
            encode(dict(entries=keys, targets=targets)))
