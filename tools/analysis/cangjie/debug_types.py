"""Join pinned LLVM debug identities to a successful cjc declaration dump.

No class names are looked up across files. The exporter only traverses numeric
metadata links, then checks the corresponding source tokens independently.
"""
from bisect import bisect_right
from collections import defaultdict
import hashlib
import re

from normalize import decode, digest, encode, span


META = re.compile(r"^(![0-9]+) = (?:distinct )?!(DI\w+)\((.*)\)$")
GROUP = re.compile(r"^(![0-9]+) = !\{(![0-9]+(?:, ![0-9]+)*)\}$")
IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
TYPE_TAGS = {"DW_TAG_structure_type", "DW_TAG_class_type", "DW_TAG_interface_type"}


def metadata(ir):
    records, groups, seen = {}, {}, set()
    for line in ir.decode("utf-8").splitlines():
        if not line.startswith("!") or not re.match(r"!\d+ = ", line):
            continue
        key = line.partition(" ")[0]
        if key in seen or len(seen) >= 500_000 or len(line) > 262144:
            raise ValueError("invalid or excessive LLVM metadata")
        seen.add(key)
        group = GROUP.fullmatch(line)
        if group:
            groups[key] = group[2].split(", ")
            continue
        match = META.fullmatch(line)
        if not match:
            continue
        fields = {}
        # The supported fields use scalar metadata IDs, not nested metadata.
        # Reject unusual spellings rather than split through a quoted value.
        for pair in match[3].split(", "):
            name, sep, value = pair.partition(": ")
            if not sep or name in fields or '"' in value and (
                    value.count('"') != 2 or not value.startswith('"')
                    or not value.endswith('"') or "\\" in value):
                break
            fields[name] = value.strip('"')
        else:
            records[key] = match[2], fields
    return records, groups


def extract(source, exported, ir, pin):
    export = decode(exported)
    if (set(pin) != {"path", "sha256", "invocation", "filename", "directory"}
            or hashlib.sha256(ir).hexdigest() != pin["sha256"]
            or bytes(export["invocation"]).hex() != pin["invocation"]
            or not all(isinstance(pin[k], str) and pin[k] for k in ("filename", "directory"))
            or not export["success"]):
        raise ValueError("unmatched LLVM type input")
    records, groups = metadata(ir)
    files = [k for k, (kind, value) in records.items() if kind == "DIFile"
             and value.get("filename") == pin["filename"] and value.get("directory") == pin["directory"]]
    if len(files) != 1:
        raise ValueError("expected one matching debug source")
    owner = files[0]
    symbols = defaultdict(list)
    for sym in export["symbols"]:
        row = bisect_right(source.lines, sym["span"]["start"])
        symbols[str(row), sym["name"]].append(sym)

    def unique(record, name):
        found = symbols.get((record.get("line"), name), ())
        return found[0] if len(found) == 1 else None

    def row_end(pos):
        stop = source.data.find(b"\n", pos)
        return len(source.data) if stop < 0 else stop

    def exact_word(token):
        return re.escape(token.encode()) + rb"(?![\w\x80-\xff])"

    # DICompositeType is the evidence for a type declaration. Never invent
    # one from the spelling of a variable, alias, qualified or foreign type.
    types, params, candidates = {}, {}, defaultdict(list)
    for key, (kind, data) in records.items():
        name = data.get("name", "")
        if (kind != "DICompositeType" or data.get("file") != owner or data.get("tag") not in TYPE_TAGS
                or "DIFlagFwdDecl" in data.get("flags", "") or not IDENT.fullmatch(name)):
            continue
        symbol = unique(data, name)
        if not symbol:
            continue
        pos = symbol["span"]["start"]
        prefix = source.data[source.data.rfind(b"\n", 0, pos) + 1:pos]
        if not re.search(rb"(?:^|[ \t])(?:class|struct|interface)[ \t]+$", prefix):
            continue
        sealed = re.search(rb"(?:^|[ \t])sealed[ \t]+(?:class|interface)[ \t]+$", prefix) is not None
        candidates[pos].append((key, symbol, data, sealed))

    events, keys, ids = [], [], {}

    def intern(role, area):
        identity = (role, area["start"], area["end"])
        if identity not in ids:
            value = len(ids) + 256
            keys.append([value, role, area])
            ids[identity] = value
        return ids[identity]

    def emit(area, tag, body):
        if len(events) >= 100_000:
            raise ValueError("type event limit")
        events.append(dict(span=area, event={tag: body}))

    def resolve(symbol, key):
        symbol["resolved_type"] = "llvm-di:" + pin["sha256"] + ":" + key
        return intern("decl", symbol["span"])

    for choices in candidates.values():
        if len(choices) != 1:
            continue
        key, sym, data, sealed = choices[0]
        item = resolve(sym, key)
        types[key] = (item, sym, data)
        # Lack of a sealed flag never produces a negative sealedType fact.
        emit(sym["span"], "Declaration", dict(id=item, sealed=sealed))

    for key, (item, sym, data) in types.items():
        start = sym["span"]["end"]
        suffix = source.data[start:row_end(start)]
        for mid in groups.get(data.get("elements"), ()):
            kind, base = records.get(mid, ("", {}))
            parent = base.get("baseType")
            if (kind != "DIDerivedType" or base.get("tag") != "DW_TAG_inheritance"
                    or base.get("scope") != key or parent not in types):
                continue
            parent_id, parent_sym, _ = types[parent]
            token = re.match(rb"[ \t]*<:[ \t]*(" + exact_word(parent_sym["name"])
                             + rb")(?=[ \t]*(?:\{|$|&))", suffix)
            if not token:
                continue
            ref = span(start + token.start(1), start + token.end(1))
            emit(ref, "Extends", dict(owner=item, expression=intern("base", ref),
                reference=intern("ref", ref), parent=parent_id, substitution=intern("substitution", ref)))

        # Only one direct level, with a compiler symbol for every parameter.
        template = groups.get(data.get("templateParams"), ())
        if not template or len(template) > 64:
            continue
        bound = []
        for tid in template:
            kind, entry = records.get(tid, ("", {}))
            name, actual = entry.get("name", ""), entry.get("type")
            symbol = unique(data, name)
            if (kind != "DITemplateTypeParameter" or actual not in types or not IDENT.fullmatch(name)
                    or not symbol or "templateParams" in types[actual][2]):
                break
            bound.append((tid, symbol, actual))
        if len(bound) != len(template):
            continue
        formal = b"<" + b", ".join(s["name"].encode() for _, s, _ in bound) + b">"
        if not suffix.startswith(formal) or len({s["name"] for _, s, _ in bound}) != len(bound):
            continue
        pos = start + 1
        for _, member, _ in bound:
            if member["span"]["start"] != pos:
                break
            pos += len(member["name"].encode()) + 2
        if pos != start + len(formal) + 1:
            continue
        params[key] = [actual for _, _, actual in bound]
        for pos, (tid, parameter, _) in enumerate(bound):
            pid = resolve(parameter, tid)
            emit(parameter["span"], "Declaration", dict(id=pid, sealed=False))
            emit(parameter["span"], "Parameter", dict(owner=item, name=pid, position=pos))

    resolved = defaultdict(list)
    for key, (kind, data) in records.items():
        if data.get("file") != owner:
            continue
        if kind == "DILocalVariable":
            typ = data.get("type")
        elif kind == "DIDerivedType" and data.get("tag") == "DW_TAG_member" and data.get("scope") in types:
            typ = data.get("baseType")
        else:
            continue
        symbol = unique(data, data.get("name"))
        if symbol:
            resolved[symbol["span"]["start"]].append((key, symbol, typ))
    first_by_type = {}
    for choices in resolved.values():
        if len(choices) != 1:
            continue
        _, symbol, typ = choices[0]
        if typ not in types or symbol["resolved_type"] is not None:
            continue
        item, decl, info = types[typ]
        if "templateParams" in info and typ not in params:
            continue
        start = symbol["span"]["end"]
        spelling = decl["name"].encode()
        actual = params.get(typ, ())
        if actual:
            spelling += b"<" + b", ".join(types[k][1]["name"].encode() for k in actual) + b">"
        match = re.match(rb"[ \t]*:[ \t]*(" + re.escape(spelling)
                         + rb")(?=[ \t]*(?:[,)=;{}]|$))", source.data[start:row_end(start)])
        if not match:
            continue
        annotation = span(start + match.start(1), start + match.end(1))
        receiver = resolve(symbol, typ)
        emit(symbol["span"], "Variable", receiver)
        emit(annotation, "Annotation", dict(decl=receiver, node=intern("annotation", annotation), ty=item))
        # Equality follows the very same debug type node, never equal
        # rendered names, size, assignment compatibility or base class.
        # A spanning star keeps the number of equalities linear. Templates
        # may denote an erased type, so never generalize their arguments.
        if "templateParams" not in info:
            first = first_by_type.setdefault(typ, receiver)
            if first != receiver:
                emit(symbol["span"], "Same", [first, receiver])
        for position, arg in enumerate(actual):
            emit(annotation, "Argument", dict(receiver=receiver, position=position, ty=types[arg][0], depth=1))

    if not types:
        export["issues"].append([source.whole, "no uniquely anchored local LLVM debug type"])
    raw = encode(export)
    sidecar = encode(dict(invocation=export["invocation"], report=digest(raw), events=events))
    return raw, sidecar, encode(keys)
