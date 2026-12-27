"""Offline constraints for the isolated desktop search driver. Does not launch programs."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import linux_search as driver


class DesktopSearch(unittest.TestCase):
    @patch.object(driver.sys, "platform", "linux")
    @patch.object(driver.os, "getuid", return_value=1001)
    @patch.object(driver.os, "geteuid", return_value=1001)
    @patch.object(driver.socket, "if_nameindex", return_value=[(1, "lo")])
    def test_isolation(self, interfaces, effective, real):
        driver.isolation()
        for uid in (effective, real):
            uid.return_value = 0
            with self.assertRaises(ValueError):
                driver.isolation()
            uid.return_value = 1001
        for names in ([], [(1, "lo"), (2, "eth0")]):
            interfaces.return_value = names
            with self.assertRaises(ValueError):
                driver.isolation()

    def test_private_runtime(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            libs = root/"libs"
            libs.mkdir()
            env = {"TRIAI_WORKSPACE":"w", "TRIAI_STORE":str(root)}
            with patch.dict(driver.os.environ, {"LD_LIBRARY_PATH":"/parent", "LD_PRELOAD":"foreign"}):
                self.assertEqual(driver.daemon_env(root, libs), dict(env, LD_LIBRARY_PATH=str(libs)))
                self.assertEqual(driver.daemon_env(root, None), env)
            (root/"linked").symlink_to(libs)
            (root/"one:two").mkdir()
            for bad in (Path("."),root/"missing",root/"linked",root/"one:two"):
                with self.assertRaises(ValueError):
                    driver.daemon_env(root, bad)

    def test_receipt_requires_exact_result_and_return(self):
        result = dict(query='["a"]', kind="symbol", entity="256", source="exact", returned_to_overview=True)
        receipt = dict(binary_sha256="digest", window="visible", page="overview", workspace="w",
                       release="a", rule_version="triai/1", service="connected", observer="at-spi", search=result)
        driver.verify(receipt, "digest")
        for field in receipt.keys()-{"search"}:
            with self.assertRaises(ValueError):
                driver.verify({**receipt,field:"other"}, "digest")
        for field,value in (("query","a"),("kind","other"),("entity","257"),("source","semantic"),
                            ("returned_to_overview",False),("returned_to_overview",1)):
            with self.assertRaises(ValueError):
                driver.verify(dict(receipt, search={**result,field:value}), "digest")


if __name__ == "__main__":
    unittest.main()
