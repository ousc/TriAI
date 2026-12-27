"""Read-only previews. Python 3.11+. The caller owns the final write, if any.

python3 integrations/clients/render.py codex /opt/triAI/triai --existing config.toml
The CLI prints only the triAI section. preview() also returns the merged text.
"""
import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import sys
try:
    import tomllib
except ModuleNotFoundError:  # Python 3.10
    import tomli as tomllib

HERE = Path(__file__).resolve().parent
TEMPLATES = {"codex": "codex.toml", "cursor": "cursor.json", "claude-code": "claude-code.json"}


@dataclass(frozen=True)
class Preview:
    action: str
    section: str
    merged: str


def unique(pairs):
    obj = {}
    for key, value in pairs:
        if key in obj:
            raise ValueError("duplicate JSON key")
        obj[key] = value
    return obj


def read_json(text):
    def invalid(_):
        raise ValueError("invalid JSON number")

    return json.loads(text, object_pairs_hook=unique, parse_constant=invalid)


def encode(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, indent=2)


def without_triai(text):
    """Cut entire triAI tables, including subtables, only at TOML boundaries."""
    kept = []
    dropping = False
    lines = text.splitlines(keepends=True)
    for i, line in enumerate(lines):
        if line.lstrip().startswith("["):
            try:
                # A header inside an array or multiline string has an
                # incomplete prefix. Do not interpret it as a section.
                tomllib.loads("".join(lines[:i]))
                header = tomllib.loads(line)
            except tomllib.TOMLDecodeError:
                pass
            else:
                servers = header.get("mcp_servers")
                dropping = isinstance(servers, dict) and "triai" in servers
        if not dropping:
            kept.append(line)
    return "".join(kept)


def preview(client: str, executable: Path, existing: str = "", store=None, desktop=None,
            *, appimage: bool = False) -> Preview:
    if desktop is not None:
        if store is not None:
            raise ValueError("choose either desktop or store")
        if not isinstance(desktop, str) or not re.fullmatch(r"local-[0-9a-f]{64}", desktop):
            raise ValueError("expected a desktop workspace ID")
    arguments = ["mcp"] if desktop is None else ["mcp", "--desktop", desktop]
    if appimage:
        arguments.insert(0, "--cli")
    if not executable.is_absolute() or ".." in executable.parts:
        raise ValueError("expected a stable absolute executable path")
    if not executable.is_file() or not os.access(executable, os.X_OK):
        raise ValueError("unavailable executable")
    if os.name == "nt" and executable.suffix.lower() != ".exe":
        raise ValueError("expected an installed Windows executable")
    if store is not None and (not store.is_absolute() or ".." in store.parts or not store.is_dir()):
        raise ValueError("expected an existing absolute store path")
    # Keep the installed alias rather than resolving a versioned symlink.
    command = str(executable)
    template = (HERE / TEMPLATES[client]).read_text(encoding="utf-8")
    if client == "codex":
        root = "mcp_servers"
        config = tomllib.loads(existing)
        if desktop is not None or appimage:
            template = template.replace('args = ["mcp"]', "args = " + json.dumps(arguments))
        # JSON basic string escapes are TOML compatible for filesystem paths.
        section = template.replace('"__TRIAI_EXE__"', encode(command).replace("\x7f", "\\u007f"))
        if store is not None:
            value = encode(str(store)).replace("\x7f", "\\u007f")
            section += f"\n[mcp_servers.triai.env]\nTRIAI_STORE = {value}\n"
        entry = tomllib.loads(section)[root]["triai"]
    else:
        root = "mcpServers"
        config = read_json(existing) if existing.strip() else {}
        snippet = read_json(template)
        entry = snippet[root]["triai"]
        entry["command"] = command
        if (desktop is not None or appimage) and entry.get("args") == ["mcp"]:
            entry["args"] = arguments
        if store is not None:
            entry["env"] = {"TRIAI_STORE": str(store)}
        section = encode(snippet) + "\n"
    if not isinstance(config, dict) or not isinstance(config.get(root, {}), dict):
        raise ValueError("invalid client configuration")
    if entry.get("command") != command or entry.get("args") != arguments:
        raise ValueError("invalid proxy template")
    if desktop is not None and "env" in entry:
        raise ValueError("desktop template must not inject an environment")
    servers = config.setdefault(root, {})
    if servers.get("triai") == entry:
        return Preview("unchanged", section, existing)
    action = "replace" if "triai" in servers else "add"
    servers["triai"] = entry
    if client == "codex":
        prefix = without_triai(existing) if action == "replace" else existing
        merged = prefix + ("" if not prefix or prefix.endswith("\n") else "\n") + section
        # Fail closed on ambiguous inline/dotted definitions, never lose peers.
        if tomllib.loads(merged) != config:
            raise ValueError("unsupported TOML layout")
    else:
        merged = encode(config) + "\n"
    return Preview(action, section, merged)


def main():
    parser = argparse.ArgumentParser(description="Preview the triAI MCP entry without installing it")
    parser.add_argument("client", choices=TEMPLATES)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--existing", type=Path)
    parser.add_argument("--appimage", action="store_true",
                        help="launch the Linux triAI AppImage in CLI mode")
    route = parser.add_mutually_exclusive_group()
    route.add_argument("--store", type=Path, help="absolute path to the local triAI store")
    route.add_argument("--desktop", help="Linux desktop workspace ID (local- and 64 lowercase hex digits)")
    args = parser.parse_args()
    try:
        text = args.existing.read_text(encoding="utf-8") if args.existing else ""
        result = preview(args.client, args.executable, text, args.store, args.desktop,
                         appimage=args.appimage)
    except (OSError, ValueError):
        parser.error("cannot preview this configuration or executable")
    print(result.action, file=sys.stderr)
    sys.stdout.buffer.write(result.section.encode("utf-8"))


if __name__ == "__main__":
    main()
