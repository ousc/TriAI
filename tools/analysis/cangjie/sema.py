"""Post-SEMA nodes from the same authenticated frontend invocation as the symbols."""
from collections import defaultdict
import re
from normalize import decode, digest, encode, span


def extract(source, raw, stdout, policy, previous=None):
    export = decode(raw)
    if not export["success"]:
        raise ValueError("unsuccessful semantic analysis")
    tree = decode(stdout)["files"][0]["triaiSema"]
    if tree["format"] != "triai-cjc-sema/1" or len(tree["nodes"]) > 100_000:
        raise ValueError("invalid semantic tree")
    events, keys = [], []
    if previous:
        old, table = previous
        sidecar = decode(old)
        if sidecar["report"] != digest(raw) or sidecar["invocation"] != export["invocation"]:
            raise ValueError("unbound LLVM types")
        events, keys = sidecar["events"], decode(table)
    ids = {(role, area["start"], area["end"]): value for value, role, area in keys}
    annotations, arguments, parameters = {}, defaultdict(dict), defaultdict(dict)
    for item in events:
        event = item["event"]
        if "Annotation" in event:
            a = event["Annotation"]
            annotations[a["decl"]] = (a["ty"], item["span"])
        if "Argument" in event:
            a = event["Argument"]
            arguments[a["receiver"]][a["position"]] = a["ty"]
        if "Parameter" in event:
            a = event["Parameter"]
            parameters[a["owner"]][a["position"]] = a["name"]

    def intern(role, area):
        k = role, area["start"], area["end"]
        if k not in ids:
            ids[k] = 256 + len(keys)
            keys.append([ids[k], role, area])
        return ids[k]

    def emit(area, tag, body):
        if len(events) >= 100_000:
            raise ValueError("semantic event limit")
        events.append(dict(span=area, event={tag: body}))

    def gap(area, reason):
        export["issues"].append([area, reason])

    symbols = defaultdict(list)
    for symbol in export["symbols"]:
        symbols[symbol["span"]["start"]].append(symbol)

    def unique(pos):
        values = symbols.get(pos, ())
        return values[0] if len(values) == 1 else None

    prefix = "cjc-sema:" + policy["frontend_sha256"] + ":"
    primitive, literals, members = {}, [], []
    owners, bases, signatures = {}, [], []
    primitive_at = {}
    file_id = None
    seen = set()
    for tag, *fields in tree["nodes"]:
        if not fields:
            raise ValueError("empty semantic node")
        kind = fields.pop() if tag in (1, 2, 4, 7) else None
        if (type(tag) is not int or tag not in range(1, 8)
                or (tag in (1, 2, 4, 7) and (type(kind) is not int or kind < 0))
                or (tag in (1, 2) and len(fields) != 2)
                or (tag == 3 and not (9 <= len(fields) <= 137 and len(fields) % 2))
                or (tag == 4 and (not 1 <= len(fields) <= 65 or kind > 1))
                or (tag in (5, 6) and len(fields) != 4)
                or (tag == 7 and len(fields) != 3)):
            raise ValueError("invalid semantic node")
        offsets = []
        for identifier, line, column in fields:
            if file_id is None:
                file_id = identifier
            if type(identifier) is not int or identifier != file_id:
                raise ValueError("foreign semantic node")
            offsets.append(source.offset(line, column))
        if tag == 4:
            owner, *params = offsets
            if owner in owners or len(set(offsets)) != len(offsets):
                raise ValueError("ambiguous type declaration")
            owners[owner] = (bool(kind), params)
            continue
        lo, hi, *rest = offsets
        if lo >= hi or (tag, lo, hi) in seen:
            raise ValueError("ambiguous or empty semantic node")
        seen.add((tag, lo, hi))
        if tag == 5:
            bases.append((lo, hi, *rest))
        elif tag in (6, 7):
            signatures.append((lo, hi, rest[0], None if tag == 7 else rest[1], kind))
        elif tag == 3:
            members.append((lo, hi, rest))
        elif tag == 2:
            literals.append((span(lo, hi), kind))
        else:
            token = source.data[lo:hi]
            if not re.fullmatch(rb"[A-Za-z][A-Za-z0-9]{0,63}", token) or lo in symbols:
                continue
            name = token.decode()
            key = f"cjc.primitive/{kind}/{name}"
            # Primitive types have no local nominal declaration. Only use
            # an explicit type occurrence and an approved SDK declaration.
            if key in policy["declarations"]:
                if kind in primitive and primitive[kind][2] != key:
                    raise ValueError("ambiguous SDK primitive")
                primitive.setdefault(kind, (span(lo, hi), name, key))
                primitive_at[(lo, hi)] = kind

    intrinsic = {}
    for kind, (origin, name, key) in primitive.items():
        export["symbols"].append(dict(name=name, span=origin, resolved_type=prefix + key))
        intrinsic[kind] = intern("intrinsic", origin)
        emit(origin, "Declaration", dict(id=intrinsic[kind], sealed=False))
    for area, kind in literals:
        if kind not in intrinsic:
            gap(area, "missing SDK primitive declaration or explicit type origin")
            continue
        value = intern("literal", area)
        emit(area, "Variable", value)
        emit(area, "Literal", dict(expression=value, ty=intrinsic[kind]))

    declarations = {e["event"]["Declaration"]["id"]: e["event"]["Declaration"]
                    for e in events if "Declaration" in e["event"]}

    def type_decl(symbol):
        item = intern("decl", symbol["span"])
        sealed = owners.get(symbol["span"]["start"], (False, []))[0]
        if symbol["resolved_type"] is None:
            symbol["resolved_type"] = prefix + "owner"
            declarations[item] = dict(id=item, sealed=sealed)
            emit(symbol["span"], "Declaration", declarations[item])
        elif item not in declarations:
            raise ValueError("conflicting compiler declaration roles")
        elif symbol["span"]["start"] in owners:
            if declarations[item]["sealed"] and not sealed:
                raise ValueError("conflicting compiler sealed modifier")
            declarations[item]["sealed"] = sealed
        return item

    local_types = {}
    for owner, (_, params) in owners.items():
        if not unique(owner) or any(not unique(p) for p in params):
            gap(source.whole, "missing compiler type parameter or owner declaration")
            continue
        typ = local_types[owner] = type_decl(unique(owner))
        for i, pos in enumerate(params):
            p = local_types[pos] = type_decl(unique(pos))
            if i not in parameters[typ]:
                emit(unique(pos)["span"], "Parameter", dict(owner=typ, name=p, position=i))
            elif parameters[typ][i] != p:
                raise ValueError("conflicting compiler generic parameter")
            parameters[typ][i] = p
        if len(parameters[typ]) != len(params):
            raise ValueError("conflicting compiler generic arity")

    prior_bases = {e["event"]["Extends"]["expression"]: e["event"]["Extends"]
                   for e in events if "Extends" in e["event"]}
    for lo, hi, owner, parent in bases:
        area = span(lo, hi)
        if (owner not in local_types or parent not in local_types or parent not in owners
                or owners[parent][1] or source.data[lo:hi] != unique(parent)["name"].encode()):
            gap(area, "missing direct base declaration")
            continue
        base = dict(owner=local_types[owner], expression=intern("base", area),
                    reference=intern("ref", area), parent=local_types[parent],
                    substitution=intern("substitution", area))
        old = prior_bases.get(base["expression"])
        if old is None:
            emit(area, "Extends", base)
        elif old != base:
            raise ValueError("base declaration disagrees with compiler metadata")

    first_by_type = {}
    equal = {tuple(sorted(e["event"]["Same"])) for e in events if "Same" in e["event"]}
    confirmed = set()
    for lo, hi, subject, target, kind in signatures:
        area = span(lo, hi)
        symbol = unique(subject)
        typ = local_types.get(target) if kind is None else intrinsic.get(kind)
        if (not symbol or typ is None or (kind is not None and primitive_at.get((lo, hi)) != kind)
                or (kind is None and (owners.get(target, (False, []))[1]
                    or source.data[lo:hi] != unique(target)["name"].encode()))):
            gap(area, "unresolved explicit signature type")
            continue
        variable = intern("decl", symbol["span"])
        if variable in declarations:
            raise ValueError("conflicting signature identity")
        if variable in annotations:
            if annotations[variable] != (typ, area):
                raise ValueError("signature disagrees with compiler metadata")
        else:
            symbol["resolved_type"] = prefix + "receiver"
            emit(symbol["span"], "Variable", variable)
            emit(area, "Annotation", dict(decl=variable, node=intern("annotation", area), ty=typ))
            annotations[variable] = (typ, area)
        confirmed.add(variable)
        # Only the same resolved monomorphic declaration or SDK identity.
        # Type parameters may be instantiated differently at distinct sites.
        if kind is not None or target in owners:
            first = first_by_type.setdefault(typ, variable)
            if first != variable and tuple(sorted((first, variable))) not in equal:
                emit(area, "Same", [first, variable])

    nominal_ids = {local_types[p] for p in owners if p in local_types}
    for lo, hi, parts in members:
        field, target, base, variable, owner, start, end, *args = parts
        area = span(lo, hi)
        entries = [unique(p) for p in [target, variable, owner, *args]]
        if not all(entries):
            gap(area, "missing or ambiguous compiler declaration for member")
            continue
        member, decl, nominal, *pairs = entries
        formal, actual = pairs[::2], pairs[1::2]
        name, obj = member["name"].encode(), decl["name"].encode()
        if (lo != base or not lo < field < hi or not start < end
                or field - lo > 4096 or end - start > 4096
                or source.data[field:hi] != name or source.data[lo:field].strip() != obj + b"."):
            gap(area, "member occurrence does not match its selected declaration")
            continue
        ann = span(start, end)
        receiver = ids.get(("decl", variable, decl["span"]["end"]))
        type_id = local_types.get(owner)
        member_id = ids.get(("decl", target, member["span"]["end"]))
        if member_id not in confirmed or type_id is None or owner not in owners:
            gap(area, "member signature or receiver declaration unavailable")
            continue
        raw_type = annotations[member_id][0]
        if (raw_type not in intrinsic.values() and raw_type not in parameters[type_id].values()
                and raw_type not in nominal_ids):
            gap(area, "member type parameter outside receiver declaration")
            continue
        if parameters[type_id] != {
                i: ids.get(("decl", p["span"]["start"], p["span"]["end"]))
                for i, p in enumerate(formal)}:
            gap(area, "generic parameter identities disagree with frontend")
            continue
        if receiver is not None:
            expected = {i: ids.get(("decl", a["span"]["start"], a["span"]["end"]))
                        for i, a in enumerate(actual)}
            if (type_id is None or annotations.get(receiver) != (type_id, ann)
                    or arguments[receiver] != expected):
                gap(area, "receiver annotation or type arguments disagree with frontend")
                continue
        else:
            spelling = nominal["name"].encode()
            if actual:
                spelling += b"<" + b",".join(a["name"].encode() for a in actual) + b">"
            if re.sub(rb"[ \t]", b"", source.data[start:end]) != spelling:
                gap(area, "direct receiver annotation unavailable")
                continue
            decl["resolved_type"] = prefix + "receiver"
            receiver = intern("decl", decl["span"])
            emit(decl["span"], "Variable", receiver)
            emit(ann, "Annotation", dict(decl=receiver, node=intern("annotation", ann), ty=type_id))
            annotations[receiver] = (type_id, ann)
            for i, a in enumerate(actual):
                typ = type_decl(a)
                arguments[receiver][i] = typ
                emit(ann, "Argument", dict(receiver=receiver, position=i, ty=typ, depth=1))
        emit(area, "Member", dict(access=intern("access", area), receiver=receiver,
                                  reference=intern("ref", span(field, hi))))

    if not events:
        gap(source.whole, "no supported frontend type origins")
    raw = encode(export)
    return raw, encode(dict(invocation=export["invocation"], report=digest(raw), events=events)), encode(keys)
