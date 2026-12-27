from pathlib import Path
import json
import tempfile
import unittest
from unittest.mock import patch

import host_package as host
from host_package import PACKAGE, appimage
from host_checks import TOOLS, validate_libs, verify_tools
from host_receipts import records, verify_downloads


class InternalHost(unittest.TestCase):
    @patch("host_package.subprocess.check_output")
    def test_deb_requires_derived_dependencies_for_both_programs(self, output):
        deps = "libc6 (>= 2.34), libgtk-3-0t64, libwebkit2gtk-4.1-0 (>= 2.40)"
        output.return_value = "shlibs:Depends="+deps+"\n"
        self.assertEqual(host.dependencies(Path("/tree")),deps)
        args = output.call_args.args[0]
        self.assertIn("-e/tree/usr/bin/triai-desktop",args)
        self.assertIn("-e/tree/usr/bin/triai",args)
        for bad in ["","shlibs:Depends=libc6","shlibs:Depends="+deps+"\nExtra: injection"]:
            output.return_value = bad
            with self.assertRaises(ValueError):
                host.dependencies(Path("/tree"))

    def test_production_receipt_and_resource_binding(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root/"desktop.random/assets").mkdir(parents=True)
            receipt = root/"offline.json"
            data = dict(webview="ready",binary_sha256="smoke",resources={"index.html":"digest"})
            receipt.write_text(json.dumps(data))
            with patch.object(host,"checked",side_effect=lambda p:p.name.split("-")[0]), \
                 patch.object(host,"resources",return_value=data["resources"]):
                self.assertEqual(host.release_assets(receipt,"production"),data["resources"])
                for bad in ("smoke","changed"):
                    with self.assertRaisesRegex(ValueError,"production executable"):
                        host.release_assets(receipt,bad)
                receipt.write_text(json.dumps(dict(data,resources={})))
                with self.assertRaisesRegex(ValueError,"resources changed"):
                    host.release_assets(receipt,"production")

    def test_payload_is_exact_and_carries_skill(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tree = root/"extract"
            (root/"generated").mkdir()
            (root/"generated/icon.png").write_bytes(b"fixture")
            programs = {name:root/name for name in ("triai","triai-desktop")}
            for name,path in programs.items():
                path.write_text(name)
            manifest = dict(skill={name:host.digest(host.SKILL/name) for name in host.SKILL_FILES})
            with patch.object(host,"HOST",root):
                host.contents(tree,programs,manifest)
                host.check_payload(tree,manifest,False)
                fake = tree/"usr/bin/triai-daemon"
                fake.write_text("unexpected")
                fake.chmod(0o644)
                with self.assertRaisesRegex(ValueError,"extra"):
                    host.check_payload(tree,manifest,False)
                fake.unlink()
                skill = tree/host.SKILL_DEST/"SKILL.md"
                skill.write_text("other")
                with self.assertRaisesRegex(ValueError,"skill changed"):
                    host.check_payload(tree,manifest,False)
                skill.unlink()
                with self.assertRaisesRegex(ValueError,"missing"):
                    host.check_payload(tree,manifest,False)

    def test_gtk_and_cli_dependencies(self):
        dynamic = "(NEEDED) Shared library: [libc.so.6]"
        cli = "libc.so.6 => /lib/x86_64-linux-gnu/libc.so.6 (0x0)\n"
        gui = cli+"libgtk-3.so.0 => /usr/lib/libgtk-3.so.0 (0x1)\nlibwebkit2gtk-4.1.so.0 => /usr/lib/libwebkit2gtk-4.1.so.0 (0x2)"
        validate_libs(dynamic,cli,False)
        validate_libs(dynamic,gui,True)
        for elf,libs,desktop in [(dynamic,gui,False),(dynamic,cli,True),
                                 (dynamic,gui.replace("/usr/lib/","/opt/vendor/"),True),
                                 (dynamic+"\n(RUNPATH) [$ORIGIN]",cli,False),
                                 (dynamic+"\n(NEEDED) [libother.so]",cli,False)]:
            with self.assertRaises(ValueError):
                validate_libs(elf,libs,desktop)

    def test_read_only_tool_catalog(self):
        tools = [dict(name=n,annotations=dict(readOnlyHint=True,openWorldHint=False),
                      inputSchema=dict(additionalProperties=False),outputSchema=dict(type="object")) for n in TOOLS]
        verify_tools(tools)
        for bad in (tools[:-1],tools+[tools[0]],tools[:-1]+[dict(tools[-1],name="triai_commit")]):
            with self.assertRaises(ValueError):
                verify_tools(bad)
        tools[0]["annotations"]["readOnlyHint"] = 1
        with self.assertRaises(ValueError):
            verify_tools(tools)

    def test_receipts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = dict(GITHUB_SHA="a"*64,GITHUB_RUN_ID="321",GITHUB_RUN_ATTEMPT="2",
                       DEB_ID="33",WITH_IMAGE="false")
            folder = root/"host-deb"
            folder.mkdir()
            path = folder/f"{PACKAGE}-0.1.0-x86_64.deb"
            path.write_bytes(b"fixture")
            rows = records(root,"0.1.0",env)
            self.assertEqual(rows[0]["stage"],"unsigned-host-cli-only")
            download = root/"host-readback"/"host-deb"/path.name
            download.parent.mkdir(parents=True)
            download.write_bytes(path.read_bytes())
            self.assertEqual(verify_downloads(root,root/"host-readback","0.1.0",env), rows)
            download.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError,"downloaded artifact mismatch"):
                verify_downloads(root,root/"host-readback","0.1.0",env)
            env.update(WITH_IMAGE="true",IMAGE_ID="34")
            with self.assertRaisesRegex(ValueError,"missing"):
                records(root,"0.1.0",env)
            image = root/"host-image"
            image.mkdir()
            (image/f"{PACKAGE}-0.1.0-x86_64.AppImage").write_bytes(b"fixture")
            self.assertEqual(len(records(root,"0.1.0",env)),2)
            for override in [dict(IMAGE_ID="33"),dict(GITHUB_SHA="b"*41),dict(GITHUB_RUN_ATTEMPT="0")]:
                with self.assertRaises(ValueError):
                    records(root,"0.1.0",dict(env,**override))
            (image/"other").touch()
            with self.assertRaisesRegex(ValueError,"extra"):
                records(root,"0.1.0",env)

    def test_unapproved_runtime_fails_before_execution(self):
        with tempfile.TemporaryDirectory() as tmp:
            runtime = Path(tmp)/"runtime"
            runtime.write_bytes(b"wrong")
            with self.assertRaisesRegex(ValueError,"unapproved"):
                appimage(None,None,None,None,None,runtime,"1"*64)


if __name__=="__main__":
    unittest.main()
