import json
from pathlib import Path
import shutil
import tempfile
import unittest
from unittest.mock import patch
from subprocess import CompletedProcess

from offline import (HOST, MARKER, BOUNDARIES, SOURCE_DENIED, DIRECTORY_DENIED, SETUP_DENIED,
                     PROFILE_DENIED, BUILD_DENIED, OPEN_DENIED, POSITION_DENIED, policy, resources, smoke)


class Offline(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.host = self.root/"host"
        self.host.mkdir()
        shutil.copy2(HOST/"tauri.conf.json",self.host)
        shutil.copytree(HOST/"capabilities", self.host/"capabilities")
        (self.host/"src").mkdir()
        shutil.copy2(HOST/"src/repositories-capability.json", self.host/"src")
        shutil.copy2(HOST/"src/publication-capability.json", self.host/"src")
        shutil.copy2(HOST/"src/source-capability.json", self.host/"src")
        shutil.copy2(HOST/"src/position-capability.json", self.host/"src")
        shutil.copy2(HOST/"src/directory-capability.json", self.host/"src")
        shutil.copy2(HOST/"src/setup-capability.json", self.host/"src")
        dist = self.dist = self.root/"dist"
        (dist/".vite").mkdir(parents=True)
        (dist/"assets").mkdir()
        (dist/"index.html").write_text('<div id="root"></div><script type="module" src="./assets/index.js"></script>')
        (dist/"assets/index.js").write_text('import("./app.js")')
        (dist/"assets/app.js").write_text('export default 1')
        self.manifest = {"index.html":dict(file="assets/index.js",isEntry=True,dynamicImports=["src/App.tsx"]),
                         "src/App.tsx":dict(file="assets/app.js",imports=["index.html"])}
        self.save()

    def save(self):
        (self.dist/".vite/manifest.json").write_text(json.dumps(self.manifest))

    def test_resources(self):
        self.assertEqual(len(resources(self.dist)),4)
        (self.dist/"assets/app.js").unlink()
        with self.assertRaisesRegex(ValueError,"missing resource"):
            resources(self.dist)

    def test_extra_and_external(self):
        extra = self.dist/"unexpected.js"
        extra.write_text("export default 1")
        with self.assertRaisesRegex(ValueError,"unlisted"):
            resources(self.dist)
        extra.unlink()
        page = self.dist/"index.html"
        page.write_text(page.read_text().replace("./assets","https://example.invalid"))
        with self.assertRaisesRegex(ValueError,"nonlocal"):
            resources(self.dist)

    def test_detached_or_escaped_asset(self):
        self.manifest["index.html"]["dynamicImports"] = []
        self.save()
        with self.assertRaisesRegex(ValueError,"unreachable"):
            resources(self.dist)
        self.manifest["index.html"]["dynamicImports"] = ["src/App.tsx"]
        self.manifest["src/App.tsx"]["file"] = "assets/../../index.html"
        self.save()
        with self.assertRaisesRegex(ValueError,"invalid path"):
            resources(self.dist)

    def test_scope(self):
        policy(self.host)
        path = self.host/"capabilities/main-local.json"
        original = json.loads(path.read_bytes())
        for grant in (dict(webviews=["*"]),dict(remote={"urls":["https://*"]}),
                      dict(permissions=["shell:allow-execute"]),dict(permissions=["fs:default"]),
                      dict(permissions=original["permissions"]+["core:default"]),
                      dict(permissions=original["permissions"]+["allow-triai-write"]),
                      dict(permissions=original["permissions"]+["allow-triai-setup-pick"]),
                      dict(permissions=original["permissions"]+["allow-triai-setup-clear"]),
                      dict(permissions=original["permissions"]+["allow-triai-setup-save"]),
                      dict(permissions=original["permissions"]+["allow-triai-setup-saved"]),
                      dict(permissions=original["permissions"]+["allow-triai-setup-build"]),
                      dict(permissions=original["permissions"]+["allow-triai-setup-open"]),
                      dict(permissions=original["permissions"]+["allow-triai-position-source"]),
                      dict(permissions=original["permissions"]+["allow-triai-repository-task"]),
                      dict(permissions=original["permissions"]+["allow-triai-repository-directory"]),
                      dict(permissions=original["permissions"]+["allow-triai-repository-source"]),
                      dict(webviews=["main","child"]),dict(local=False),
                      dict(windows=["main"])):
            path.write_text(json.dumps(dict(original,**grant)))
            with self.assertRaisesRegex(ValueError,"grant"):
                policy(self.host)

    def test_no_automatic_management_grant(self):
        path = self.host/"src/repositories-capability.json"
        original = json.loads(path.read_bytes())
        for grant in (dict(remote={"urls":["https://*"]}),dict(webviews=["*"]),
                      dict(permissions=original["permissions"]+["allow-triai-repository-directory"]),
                      dict(permissions=original["permissions"]+["core:default"]),
                      dict(permissions=original["permissions"]+["allow-triai-repository-source"]),
                      dict(permissions=["allow-triai-repository-task"])):
            path.write_text(json.dumps(dict(original,**grant)))
            with self.assertRaisesRegex(ValueError,"management grant"):
                policy(self.host)
        path.write_text(json.dumps(original))
        shutil.copy2(path,self.host/"capabilities")
        with self.assertRaisesRegex(ValueError,"unexpected capability"):
            policy(self.host)

    def test_no_automatic_source_grant(self):
        path = self.host/"src/source-capability.json"
        original = json.loads(path.read_bytes())
        for grant in (dict(webviews=["secondary"]), dict(remote={"urls":["https://*"]}),
                      dict(permissions=original["permissions"]+["allow-triai-repository-directory"]),
                      dict(local=False), dict(permissions=["allow-triai-repository-sync"])):
            path.write_text(json.dumps(dict(original, **grant)))
            with self.assertRaisesRegex(ValueError, "source grant"):
                policy(self.host)
        path.write_text(json.dumps(original))
        shutil.copy2(path, self.host/"capabilities")
        with self.assertRaisesRegex(ValueError, "unexpected capability"):
            policy(self.host)

    def test_position_source_requires_its_own_main_window_grant(self):
        path = self.host/"src/position-capability.json"
        original = json.loads(path.read_bytes())
        for grant in (dict(webviews=["main","secondary"]), dict(remote={"urls":["https://*"]}),
                      dict(windows=["main"]), dict(local=False), dict(identifier="repository-source-local"),
                      dict(permissions=["allow-triai-repository-source"]),
                      dict(permissions=original["permissions"]+["allow-triai-read"])):
            path.write_text(json.dumps(dict(original, **grant)))
            with self.assertRaisesRegex(ValueError, "position grant"):
                policy(self.host)
        path.write_text(json.dumps(original))
        for name in ("repositories", "source", "directory", "setup"):
            other = self.host/f"src/{name}-capability.json"
            saved = other.read_bytes()
            cap = json.loads(saved)
            cap["permissions"].extend(original["permissions"])
            other.write_text(json.dumps(cap))
            with self.assertRaisesRegex(ValueError, "grant"):
                policy(self.host)
            other.write_bytes(saved)
        shutil.copy2(path, self.host/"capabilities")
        with self.assertRaisesRegex(ValueError, "unexpected capability"):
            policy(self.host)

    def test_no_automatic_directory_grant(self):
        path = self.host/"src/directory-capability.json"
        original = json.loads(path.read_bytes())
        for grant in (dict(webviews=["main","secondary"]), dict(remote={"urls":["https://*"]}),
                      dict(local=False), dict(windows=["*"]), dict(permissions=["fs:default"]),
                      dict(permissions=original["permissions"]+["allow-triai-repository-source"])):
            path.write_text(json.dumps(dict(original, **grant)))
            with self.assertRaisesRegex(ValueError, "directory grant"):
                policy(self.host)
        path.write_text(json.dumps(original))
        shutil.copy2(path, self.host/"capabilities")
        with self.assertRaisesRegex(ValueError, "unexpected capability"):
            policy(self.host)

    def test_no_automatic_setup_grant(self):
        path = self.host/"src/setup-capability.json"
        original = json.loads(path.read_bytes())
        for grant in (dict(webviews=["*"]), dict(remote={"urls":["https://*"]}), dict(local=False),
                      dict(permissions=original["permissions"][:2]),
                      dict(permissions=original["permissions"][:-1]),
                      dict(permissions=original["permissions"][:-2]+["allow-triai-setup-open"]),
                      dict(permissions=original["permissions"]+["allow-triai-setup-open"]),
                      dict(permissions=original["permissions"]+["allow-triai-setup-build"]),
                      dict(windows=["main"]), dict(permissions=original["permissions"]+["fs:default"]),
                      dict(permissions=original["permissions"]+["allow-triai-read"])):
            path.write_text(json.dumps(dict(original, **grant)))
            with self.assertRaisesRegex(ValueError, "setup grant"):
                policy(self.host)
        path.write_text(json.dumps(original))
        shutil.copy2(path, self.host/"capabilities")
        with self.assertRaisesRegex(ValueError, "unexpected capability"):
            policy(self.host)

    def test_no_global_api_or_remote_script(self):
        path = self.host/"tauri.conf.json"
        saved = path.read_bytes()
        for field in ("csp", "devCsp", "withGlobalTauri", "dangerousDisableAssetCspModification"):
            config = json.loads(saved)
            security = config["app"]["security"]
            if field == "withGlobalTauri":
                config["app"][field] = True
            elif field in security:
                security[field] = security[field].replace("script-src 'self'", "script-src 'self' https:")
            else:
                security[field] = True
            path.write_text(json.dumps(config))
            with self.assertRaises(ValueError):
                policy(self.host)

    def test_csp(self):
        path = self.host/"tauri.conf.json"
        original = json.loads(path.read_bytes())
        original["app"]["security"]["csp"] += "; script-src https:"
        path.write_text(json.dumps(original))
        with self.assertRaisesRegex(ValueError,"duplicate CSP"):
            policy(self.host)

    def test_duplicate_module(self):
        page = self.dist/"index.html"
        page.write_text(page.read_text()+'<script type="module" src="./assets/app.js"></script>')
        with self.assertRaisesRegex(ValueError,"entry mismatch"):
            resources(self.dist)

    @patch("offline.socket.socket")
    @patch("offline.subprocess.run")
    def test_probe_requires_stopped_server_and_single_marker(self, run, socket):
        binary = self.root/"probe"
        binary.write_bytes(b"fixture")
        connect = socket.return_value.__enter__.return_value.connect_ex
        connect.return_value = 0
        with self.assertRaisesRegex(ValueError,"development server"):
            smoke(binary)
        run.assert_not_called()
        connect.return_value = 1
        old = BOUNDARIES+b"\r\n"+MARKER+b"\r\n"
        previous = DIRECTORY_DENIED+b"\r\n"+SOURCE_DENIED+b"\r\n"+old
        profile = PROFILE_DENIED+b"\r\n"+SETUP_DENIED+b"\r\n"+previous
        built = BUILD_DENIED+b"\r\n"+profile
        opened = OPEN_DENIED+b"\r\n"+built
        success = POSITION_DENIED+b"\r\n"+opened
        for code, stdout in [(1,success),(0,b""),(0,MARKER),(0,BOUNDARIES),
                             (0,opened),(0,success+POSITION_DENIED),(0,success.replace(OPEN_DENIED,b"")),
                             (0,built),(0,success+OPEN_DENIED),(0,success.replace(BUILD_DENIED,b"")),
                             (0,profile),(0,success+BUILD_DENIED),
                             (0,old),(0,previous),(0,success+SETUP_DENIED),(0,success+DIRECTORY_DENIED),
                             (0,success+PROFILE_DENIED),(0,success.replace(PROFILE_DENIED,b"")),
                             (0,success.replace(SETUP_DENIED,b"")),
                             (0,success.replace(DIRECTORY_DENIED,b"")),(0,success.replace(SOURCE_DENIED,b"")),
                             (0,success+MARKER),(0,success+BOUNDARIES),(0,success+SOURCE_DENIED)]:
            run.return_value = CompletedProcess([],code,stdout)
            with self.assertRaisesRegex(ValueError,"not ready"):
                smoke(binary)
        for secondary in (b"true", b"false"):
            for stage in ("triai_setup_build", "triai_setup_open", "triai_position_source"):
                failure = b"TRIAI_OFFLINE_BOUNDARY_FAILED secondary="+secondary+b" stage="+stage.encode()+b"\n"
                run.return_value = CompletedProcess([],0,success,failure)
                with self.assertRaisesRegex(ValueError,"stage="+stage):
                    smoke(binary)
        run.return_value = CompletedProcess([],0,success,b"private-offline-proof-81f2ebc9")
        with self.assertRaisesRegex(ValueError,"private output"):
            smoke(binary)
        run.return_value = CompletedProcess([],0,success,b"")
        receipt = smoke(binary)
        self.assertEqual(receipt["webview"],"ready")
        self.assertIn("call_source", receipt["denied"])
        self.assertIn("list_directory", receipt["denied"])
        self.assertIn("setup_pick", receipt["denied"])
        self.assertIn("setup_clear", receipt["denied"])
        self.assertIn("setup_save", receipt["denied"])
        self.assertIn("setup_saved", receipt["denied"])
        self.assertIn("setup_build", receipt["denied"])
        self.assertIn("setup_open", receipt["denied"])
        self.assertIn("position_source", receipt["denied"])


if __name__=="__main__":
    unittest.main()
