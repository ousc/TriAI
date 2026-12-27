"""Normalize one cjc-frontend semantic dump, retaining unresolved information."""
import hashlib
import json
import re


def encode(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()


def digest(data):
    return list(hashlib.sha256(data).digest())


def unique(items):
    result = {}
    for name, value in items:
        if name in result:
            raise ValueError("duplicate JSON key")
        result[name] = value
    return result


def decode(data):
    return json.loads(data.decode("utf-8"), object_pairs_hook=unique)


def span(start, end):
    return {"start": start, "end": end}


class Source:
    def __init__(self, name, data):
        self.paths = {str(name), name.name}
        self.data = data
        self.whole = span(0, len(data))
        self.lines = [0] + [m.end() for m in re.finditer(b"\n", data)]

    def offset(self, line, column):
        # LexerImpl::GetPos uses one-based byte columns, not Unicode scalars.
        if type(line) is not int or type(column) is not int or not 1 <= line <= len(self.lines):
            raise ValueError("invalid source line")
        pos = self.lines[line - 1] + column - 1
        limit = self.lines[line] - 1 if line < len(self.lines) else len(self.data)
        if column < 1 or pos > limit or (pos < len(self.data) and self.data[pos] & 0xc0 == 0x80):
            raise ValueError("invalid source column")
        return pos

    def hint(self, item):
        try:
            area = item["MainHint"]["Range"]
            a, b = area["Begin"], area["End"]
            if a["File"] == b["File"] and a["File"] in self.paths:
                lo = self.offset(a["Line"], a["Column"])
                hi = self.offset(b["Line"], b["Column"])
                if lo <= hi:
                    return span(lo, hi)
        except (TypeError, KeyError, ValueError):
            pass
        return self.whole


# The debug file also contains unchanged source. Only the delimited body is
# generated. The header gives the call's start, not an argument or token map.
START = b"/* ===== Emitted by MacroCall "
END = b"/* ===== End of the Emit ===== */"
HEADER = re.compile(re.escape(START) + rb"(@[A-Za-z_][\w.]*) in ([^:\r\n]+):([1-9]\d{0,8}):([1-9]\d{0,8}) ===== \*/")


def expansions(source, output, name, success):
    # Source-authored delimiters, nested markers, and truncated dumps cannot
    # establish a unique boundary. Keep the raw file for inspection instead.
    if not output or START in source.data or END in source.data:
        return []
    rows = []
    end = 0
    for header in HEADER.finditer(output):
        if header.start() < end:
            return []
        finish = output.find(END, header.end())
        if finish <= header.end():
            return []
        marker, filename, line, column = header.groups()
        anchor = None
        if success and filename.decode() in source.paths:
            try:
                pos = source.offset(int(line), int(column))
                stop = pos + len(marker)
                if (source.data.startswith(marker, pos) and
                        not re.match(rb"[\w.\x80-\xff]", source.data[stop:stop + 1])):
                    anchor = span(pos, stop)
            except ValueError:
                pass
        rows.append(dict(generated=name, generated_span=span(header.end(), finish), source=anchor))
        end = finish + len(END)
    if len(rows) != output.count(START) or len(rows) != output.count(END):
        return []
    return rows


def normalize(source, invocation, status, stdout, stderr, macro):
    issues, symbols, generated, mapped = [], [], {}, []
    success = status == 0
    if not success:
        issues.append([source.whole, f"cjc-frontend exit {status}"])
    if stderr.strip():
        try:
            diagnostics = decode(stderr)["Diags"]
            if not isinstance(diagnostics, list) or not diagnostics:
                raise ValueError
            for item in diagnostics:
                message = item["Message"]
                if not isinstance(message, str) or not message.strip():
                    raise ValueError
                if item["Severity"] == "error":
                    success = False
                issues.append([source.hint(item), message])
        except (KeyError, TypeError, ValueError, RecursionError):
            issues.append([source.whole, "unrecognized compiler diagnostics; see native stderr"])
            success = False

    if success:
        try:
            files = decode(stdout)["files"]
            if not isinstance(files, list) or len(files) != 1 or files[0]["path"] not in source.paths:
                raise ValueError
            nodes = files[0]["symbols"]
            if not isinstance(nodes, list):
                raise ValueError
            for node in nodes:
                if not isinstance(node, dict) or not isinstance(node["astKind"], str):
                    raise ValueError
                if "identifier" not in node:
                    if "importPos" in node:
                        issues.append([source.whole, "import resolution order unavailable"])
                    continue
                name, pos = node["identifier"], node["identifierPos"]
                if not isinstance(name, str) or not name.strip():
                    raise ValueError
                try:
                    lo = source.offset(pos["line"], pos["column"])
                except (KeyError, TypeError, ValueError):
                    issues.append([source.whole, "unlocated declaration"])
                    continue
                raw = name.encode()
                if not source.data.startswith(raw, lo):
                    issues.append([source.whole, "declaration does not match input bytes"])
                    continue
                # PrintSymbolTable emits identifier positions but no resolved type.
                symbols.append(dict(name=name, span=span(lo, lo + len(raw)), resolved_type=None))
        except (KeyError, TypeError, ValueError, RecursionError):
            symbols.clear()
            success = False
            issues.append([source.whole, "invalid or foreign semantic dump"])

    if macro is not None:
        name = "input.cj.macrocall"
        try:
            text = macro.decode("utf-8")
            mapped = expansions(source, macro, name, success)
        except UnicodeError:
            mapped = []
        if mapped:
            generated[name] = text
            issues.append([source.whole, "macro token origins unavailable"])
        else:
            issues.append([source.whole, "unrecognized macro boundaries"])
    elif b"@" in source.data:
        issues.append([source.whole, "no macro debug output; expansion unverified"])
    export = dict(invocation=invocation, success=success, modules=[], symbols=symbols,
                  expansions=mapped, issues=issues)
    return encode(export), generated
