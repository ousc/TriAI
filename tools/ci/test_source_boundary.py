"""Static 24.80 / 24.51 checks for independent source and directory grants."""
import json
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
HOST = ROOT / "apps/desktop/src-tauri"
TOOLS = {"context", "search", "references", "calls", "trace", "impact", "query", "explain"}
ACL = {
    "capabilities/main-local.json": ("main-local", ["allow-triai-read", "allow-triai-cancel"]),
    "src/repositories-capability.json": ("repositories-local", [
        "allow-triai-repository-sync", "allow-triai-repository-task"]),
    "src/source-capability.json": ("repository-source-local", ["allow-triai-repository-source"]),
    "src/directory-capability.json": ("repository-directory-local", ["allow-triai-repository-directory"]),
    "src/publication-capability.json": ("publication-local", ["allow-triai-publication"]),
    "src/bindings-capability.json": ("repository-bindings-local", ["allow-triai-repository-bindings"]),
}


def unique(pairs):
    value = dict(pairs)
    if len(value) != len(pairs):
        raise ValueError("duplicate security field")
    return value


def read(path):
    if path.is_symlink():
        raise ValueError("redirected capability")
    return json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)


def capability(path, value):
    identifier, permissions = ACL[path]
    if (set(value) != {"identifier", "description", "local", "webviews", "permissions"}
            or value["identifier"] != identifier or value["local"] is not True
            or value["webviews"] != ["main"] or value["permissions"] != permissions):
        raise ValueError("unexpected grant")


def ordinary(ops):
    # The existing source endpoint uses replay rights. The repository-specific
    # call_source request must never become an alias of that endpoint.
    fields = ["workspace", "release", "object_id", "offset", "length"]
    if ({"call_source", "triai_repository_source", "list_directory", "triai_repository_directory"} & ops.keys()
            or ops.get("source") != dict(permission="replay", input=fields,
                                          required=fields, output=["release", "chunk"])):
        raise ValueError("source protocol drift")


def compact(path):
    return re.sub(r"\s+", "", path.read_text(encoding="utf-8"))


def alternatives(pattern, text):
    match = re.search(pattern, text)
    if not match or not re.fullmatch(r'"\w+"(?:\|"\w+")*,?', match[1]):
        raise ValueError("expected an explicit operation whitelist")
    names = set(re.findall(r'"(\w+)"', match[1]))
    if names != TOOLS:
        raise ValueError("ordinary reads must stay on the eight-tool contract")


def guarded(commands, channel):
    """Follow each decoder through dispatch, both grant checks and its own client method."""
    variant = channel.capitalize()
    handler = commands.split(f"pubasyncfntriai_repository_{channel}(", 1)[1].split("}", 1)[0]
    dispatch = commands.split("asyncfndispatch(", 1)[1].split("#[tauri::command]", 1)[0]
    before, after = dispatch.split("port.exchange(&reader,frame)")
    # The file-backed client handles sync/tasks only. The source and directory
    # branches live behind a different, inherited transport and its own grant.
    router, _, inherited = commands.split("fnexchange(", 1)[1].partition("fnexchange_inherited(")
    binding = commands.partition("Some(Portable{binding:Binding{")[2].partition("},client,")[0]
    portable = router.partition("letreq=matchrequest{")[2].partition("};letgrant=reader.grant();")[0]
    if ('self.exchange_inherited(reader,request)}' not in router
            or not binding.endswith('source:false,directory:false,publications:false,')
            or re.findall(r"Operation::(\w+)", portable) != ["Sync", "Task"]
            or not portable.endswith('_=>returnErr("FORBIDDEN"),')
            or 'self.finish_exchange(response)' not in inherited):
        raise ValueError("portable management must not grant private reads")
    exchange = inherited.split("self.finish_exchange(response)", 1)[0]
    check = 'if!check(&repositories,bridge.grant()){returnErr("FORBIDDEN")'
    authorize = 'boundary::authorize(&webview,&bridge)?'
    if (not handler.endswith(f"dispatch(webview,bridge,repositories,request,{channel}::parse).await")
            or 'repositories.granted(bridge.grant()).ok_or("FORBIDDEN")?' not in before
            or 'letframe=decode(boundary::payload(request.body(),"frame")?,workspace,repository)?;' not in before
            or 'letcheck=match&frame{' not in before or dispatch.count('letcheck=') != 1
            or f"Operation::{variant}(_)=>Repositories::{channel}_enabled," not in before
            or 'fnmanagement_enabled(&self,grant:Option<(&str,&str)>)->bool{self.granted(grant).is_some()}' not in commands
            or (f'fn{channel}_enabled(&self,grant:Option<(&str,&str)>)->bool{{'
                f'self.management_enabled(grant)&&self.binding.as_ref().is_some_and(|b|b.{channel})}}') not in commands
            or f'{channel}:client.{channel}_enabled()' not in commands
            or (f'Operation::{variant}(req)=>{{if!self.{channel}_enabled(reader.grant())||!client.{channel}_enabled()'
                '{returnErr("FORBIDDEN");}') not in exchange
            or f'{channel}::output(&req,client.{channel}(&req))' not in exchange):
        raise ValueError("wrong private channel or authorization")
    for phase in (before, after):
        if not 0 <= phase.find(authorize) < phase.find(check):
            raise ValueError("missing grant check")
    if not after.find(check) < after.find("serde_json::to_value(reply)"):
        raise ValueError("unguarded delivery")


class SourceBoundary(unittest.TestCase):
    def test_only_local_main_has_a_separate_source_grant(self):
        automatic = HOST / "capabilities"
        self.assertFalse(automatic.is_symlink())
        self.assertEqual([p.name for p in automatic.iterdir()], ["main-local.json"])
        self.assertEqual(read(HOST / "tauri.conf.json")["app"]["security"]["capabilities"], ["main-local"])
        for path in ACL:
            capability(path, read(HOST / path))
        main = compact(HOST / "src/main.rs")
        self.assertEqual(main.count('"source-capability.json"'), 1)
        self.assertIn('repositories.source_enabled(grant)&&app.add_capability('
                      'include_str!("source-capability.json")).is_ok()', main)
        self.assertIn("repositories::triai_repository_source", main)
        self.assertIn('"triai_repository_source"', compact(HOST / "build.rs"))

    def test_directory_requires_its_own_private_launch_grant(self):
        main = compact(HOST / "src/main.rs")
        self.assertEqual(main.count('"directory-capability.json"'), 1)
        self.assertIn('letdirectory=repositories.directory_enabled(grant)&&app.add_capability('
                      'include_str!("directory-capability.json")).is_ok();', main)
        self.assertIn('letbindings=repositories.bindings_enabled(grant)&&app.add_capability('
                      'include_str!("bindings-capability.json")).is_ok();', main)
        self.assertIn('boundary::initialization(grant,repository,source,directory,publications,bindings)', main)
        self.assertIn('repositories::triai_repository_directory', main)
        self.assertIn('"triai_repository_directory"', compact(HOST / "build.rs"))
        boundary = compact(HOST / "src/boundary.rs")
        self.assertIn('initializer(grant,repository,source,directory,(publications,bindings),'
                      'PositionAcl::None,(false,false))', boundary)
        js = compact(HOST / "src/bridge.js")
        for name in ("source", "directory"):
            self.assertIn(f'"{name}Enabled":repository.is_some()&&{name},', boundary)
            self.assertIn(f"...({name}Enabled===true?{{{name}:frame=>manage(frame,'{name}')}}:{{}})", js)
            self.assertIn(f"channel==='{name}'?awaitwindow.__TAURI_INTERNALS__.invoke("
                          f"'triai_repository_{name}',{{frame}})", js)

    def test_refuse_static_escalation_and_remote_or_secondary_source_grants(self):
        for path in ACL:
            original = read(HOST / path)
            for change in (dict(local=False), dict(remote={"urls": ["https://example.invalid"]}),
                           dict(webviews=["main", "secondary"]), dict(windows=["*"]),
                           dict(permissions=original["permissions"] + ["allow-triai-repository-source"]),
                           dict(permissions=original["permissions"] + ["allow-triai-repository-directory"]),
                           dict(permissions=original["permissions"] + ["allow-triai-read"])):
                with self.subTest(path=path, change=change), self.assertRaises(ValueError):
                    capability(path, {**original, **change})
        with self.assertRaises(ValueError):
            json.loads('{"local":false,"local":true}', object_pairs_hook=unique)

    def test_no_ordinary_tool_or_read_route(self):
        ops = read(ROOT / "crates/daemon/protocol.json")["operations"]
        ordinary(ops)
        for change in ({"call_source": ops["source"]}, {"triai_repository_source": ops["source"]},
                       {"list_directory": ops["source"]}, {"triai_repository_directory": ops["source"]},
                       {"source": dict(ops["source"], permission="read")}):
            with self.assertRaises(ValueError):
                ordinary({**ops, **change})
        self.assertEqual({p.stem for p in (ROOT / "integrations/v1/tools").glob("*.json")}, TOOLS)
        cli = compact(ROOT / "crates/cli/src/client.rs").split("pubconstTOOLS:", 1)[1].split("=", 1)[1].split(";", 1)[0]
        self.assertEqual(set(re.findall(r'"(\w+)"', cli)), TOOLS)
        self.assertIn("policy::allows_operation(v)", compact(HOST / "src/boundary.rs"))
        self.assertIn("!crate::policy::allows_operation(&req.op)", compact(HOST / "src/service/local.rs"))
        for path, pattern in [
            (HOST / "src/policy.rs", r'fnallows_operation\(op:&str\)->bool\{matches!\(op,([^)]+)\)\}'),
            (ROOT / "crates/daemon/src/service.rs", r'if!matches!\(req\.op\.as_str\(\),([^)]+)\)\{returnErr\(Error::Forbidden\)'),
        ]:
            text = compact(path)
            alternatives(pattern, text)
            for extra in ("source", "call_source", "list_directory", "triai_repository_directory"):
                with self.subTest(path=path, extra=extra), self.assertRaises(ValueError):
                    alternatives(pattern, text.replace('"context"|', f'"context"|"{extra}"|'))

    def test_source_rechecks_grant_after_blocking_exchange(self):
        guarded(compact(HOST / "src/repositories.rs"), "source")

    def test_directory_rechecks_grant_after_blocking_exchange(self):
        guarded(compact(HOST / "src/repositories.rs"), "directory")

    def test_reject_missing_or_substituted_checks(self):
        commands = compact(HOST / "src/repositories.rs")
        before, after = commands.split("port.exchange(&reader,frame)")
        for name, other in (("source", "directory"), ("directory", "source")):
            for altered in (
                before.replace("if!check(", "if!skip(") + "port.exchange(&reader,frame)" + after,
                before + "port.exchange(&reader,frame)" + after.replace("if!check(", "if!skip("),
                commands.replace(f"{name}::parse", f"{other}::parse"),
                commands.replace(f"Repositories::{name}_enabled", "Repositories::management_enabled"),
                commands.replace(f"!client.{name}_enabled()", "false"),
                commands.replace(f"|b|b.{name}", f"|b|b.{other}"),
                commands.replace(f"client.{name}(&req)", f"client.{other}(&req)"),
                commands.replace("self.exchange_inherited(reader,request)", 'Err("FORBIDDEN")'),
                commands.replace(f"{name}:false,", f"{name}:true,"),
                commands.replace("Operation::Sync(req)=>req,",
                                 f"Operation::Sync(req)|Operation::{name.capitalize()}(req)=>req,"),
            ):
                with self.subTest(channel=name), self.assertRaises(ValueError):
                    guarded(altered, name)


if __name__ == "__main__":
    unittest.main()
