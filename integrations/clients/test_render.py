"""Run python3 -B integrations/clients/test_render.py. No proxy is executed."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
try:
    import tomllib
except ModuleNotFoundError:  # Python 3.10
    import tomli as tomllib
import unittest
from render import TEMPLATES, preview


class ClientPreviews(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        name = "工具 目录" if os.name == "nt" else '工具 "目录"\\副本'
        self.exe = self.root / name / "triai.exe"
        self.exe.parent.mkdir()
        self.exe.touch()
        self.exe.chmod(0o700)

    def test_isolated_merge_and_proxy_argv(self):
        for client, filename in TEMPLATES.items():
            with self.subTest(client=client):
                path = self.root / filename
                if client == "codex":
                    root, load = "mcp_servers", tomllib.loads
                    original = ('theme="dark"\n[mcp_servers.other]\ncommand="private-client"\n'
                                'args=["--flag"]\n[mcp_servers."triai"]\ncommand="old"\n'
                                '[mcp_servers.triai.env]\nTOKEN="private-value"\n'
                                '[mcp_servers.last]\ncommand="also-private"\n')
                else:
                    root, load = "mcpServers", json.loads
                    original = json.dumps({"theme": "dark", root: {
                        "other": {"command": "private-client", "args": ["--flag"]},
                        "triai": {"command": "old", "env": {"TOKEN": "private-value"}},
                        "last": {"command": "also-private"}}})
                path.write_text(original, encoding="utf-8")
                result = preview(client, self.exe, original)
                self.assertEqual(result.action, "replace")
                expected = load(original)
                entry = load(result.section)[root]["triai"]
                self.assertEqual([entry["command"], *entry["args"]], [str(self.exe), "mcp"])
                expected[root]["triai"] = entry
                self.assertEqual(load(result.merged), expected)
                again = preview(client, self.exe, result.merged)
                self.assertEqual((again.action, again.merged), ("unchanged", result.merged))
                self.assertEqual(preview(client, self.exe).action, "add")
                proc = subprocess.run([sys.executable, "-B", str(Path(__file__).with_name("render.py")),
                                       client, str(self.exe), "--existing", str(path)],
                                      capture_output=True, check=True)
                self.assertEqual(load(proc.stdout.decode("utf-8")), {root: {"triai": entry}})
                self.assertEqual(path.read_text(encoding="utf-8"), original)
                self.assertNotIn(b"private", proc.stdout + proc.stderr)

    def test_refuse_missing_nonexecutable_and_conflicting_inputs(self):
        for client in TEMPLATES:
            for path in (self.root / "missing", self.root, Path("relative")):
                with self.assertRaises(ValueError):
                    preview(client, path)
        if os.name != "nt":
            self.exe.chmod(0o600)
            with self.assertRaises(ValueError):
                preview("cursor", self.exe)
            self.exe.chmod(0o700)
        for client, bad in [("cursor", '{"mcpServers":{},"mcpServers":{}}'),
                            ("claude-code", '{"mcpServers":[]}'),
                            ("codex", 'mcp_servers="other"')]:
            with self.assertRaises(ValueError):
                preview(client, self.exe, bad)

    def test_multiline_toml_is_not_a_header(self):
        original = 'memo="""\n[mcp_servers.triai]\n"""\n[mcp_servers.triai]\ncommand="old"'
        merged = preview("codex", self.exe, original).merged
        self.assertEqual(tomllib.loads(merged)["memo"], "[mcp_servers.triai]\n")

    def test_store_is_an_environment_value_not_a_proxy_argument(self):
        store = self.root / "测试 库"
        store.mkdir()
        for client in TEMPLATES:
            with self.subTest(client=client):
                result = preview(client, self.exe, store=store)
                entry = (tomllib.loads(result.section)["mcp_servers"] if client == "codex"
                         else json.loads(result.section)["mcpServers"])["triai"]
                self.assertEqual(entry["env"], {"TRIAI_STORE": str(store)})
                self.assertEqual(entry["args"], ["mcp"])
                self.assertEqual(preview(client, self.exe, result.merged, store).action, "unchanged")
                for wrong in (Path("relative"), self.exe, store / "missing"):
                    with self.assertRaises(ValueError):
                        preview(client, self.exe, store=wrong)


if __name__ == "__main__":
    unittest.main()
