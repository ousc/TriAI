"""Identify the OpenSSL inputs available on a native runner. No release approval."""
import json
import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from resources import regular, require, static_ssl
from verify_artifacts import digest


def inspect(target, root):
    if target == static_ssl.WINDOWS:
        prefix = root.resolve(strict=True)
        names = ("share/openssl/copyright",)
    else:
        require(target in static_ssl.TARGETS, "unexpected OpenSSL target")
        prefix = (root / "include/openssl").resolve(strict=True).parents[1]
        names = ("LICENSE.txt", "LICENSE", "LICENSE.md")
    version, libraries = static_ssl._inputs(target, prefix)
    for name, pin in libraries.items():
        require(digest(regular(root, "lib/" + name)) == pin, "changed link input")
    for name in names:
        if (prefix / name).is_file():
            record, _ = static_ssl.collect(target, prefix, prefix / name)
            require(record["libraries"] == libraries and record["version"] == version,
                    "OpenSSL changed during inspection")
            return dict(status="pending", notice=name, **record)
    return dict(status="missing-notice", target=target, version=version, libraries=libraries)


if __name__ == "__main__":
    print(json.dumps(inspect(os.environ["TARGET"], Path(os.environ["OPENSSL_DIR"])),
                     sort_keys=True))
