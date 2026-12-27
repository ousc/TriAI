import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from install.receipts import baseline, check, STEPS, TARGETS


def host(target):
    scan = dict(target=target,system="test-os",scanned=["install-root"],tools=[],overrides=[],leftovers=[])
    return dict(snapshot="vm-1",minimum_system="test-os",runtime="test",network_control="host",
                workspace_sha256="1"*64,isolated=True,source_checkout=False,
                webview_preinstalled=False,before=scan,after=dict(scan))


class Receipts(unittest.TestCase):
    def test_clean_reset(self):
        for target in TARGETS.values():
            baseline(host(target),target)
            for field in ("tools","overrides","leftovers"):
                record = host(target)
                record["before"][field] = record["after"][field] = ["dev"]
                with self.assertRaisesRegex(ValueError,"unclean"):
                    baseline(record,target)
            record = host(target)
            record["after"]["system"] = "another"
            with self.assertRaisesRegex(ValueError,"reset"):
                baseline(record,target)

    def test_log_binding(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            target = TARGETS["Linux","x86_64"]
            folder = root/(target+".deb")
            folder.mkdir()
            row = dict(target=target,name="a.deb",version="1.0.0")
            steps = []
            for name in STEPS:
                raw = name.encode()
                (folder/(name+".log")).write_bytes(raw)
                steps.append(dict(name=name,log_sha256=hashlib.sha256(raw).hexdigest(),offline=True,
                                  status="ok",release="r",version="1.0.0",cli_path="/opt/bin/triai"))
            steps[7].update(status="UNAVAILABLE",release=None)
            record = dict(installer=row,source="measured",host=host(target),steps=steps,
                          release="r",workspace="/tmp/测试",cli_path="/opt/bin/triai")
            receipt = folder/"receipt.json"
            receipt.write_text(json.dumps(record))
            self.assertEqual(check([row],root),1)
            for index, key, value in [(5,"release","other"),(7,"release","new"),(9,"offline",False)]:
                bad = json.loads(json.dumps(record))
                bad["steps"][index][key] = value
                receipt.write_text(json.dumps(bad))
                with self.assertRaises(ValueError):
                    check([row],root)
            receipt.write_text(json.dumps(record))
            (folder/"install.log").write_text("changed")
            with self.assertRaisesRegex(ValueError,"log"):
                check([row],root)


if __name__ == "__main__":
    unittest.main()
