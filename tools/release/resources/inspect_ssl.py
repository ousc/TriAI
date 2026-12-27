"""Identify the OpenSSL inputs available on a native runner. No release approval."""
import argparse
from hashlib import sha256
import json
import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from resources import regular, require, static_ssl
from verify_artifacts import digest, snapshot


def _save_review(folder, record, license_text):
    # Match inventory.encode and prepare_review without putting the diagnostic
    # status or the platform-specific notice path into the static library record.
    manifest = (json.dumps(record, ensure_ascii=False, sort_keys=True, indent=2) + "\n").encode()
    require(sha256(license_text).hexdigest() == record["license_sha256"],
            "OpenSSL license digest mismatch")
    folder.mkdir(mode=0o700)
    identity = snapshot(folder, folder=True)[:2]
    for name, content in (("openssl.LICENSE", license_text), ("static-openssl.json", manifest)):
        require(snapshot(folder, folder=True)[:2] == identity, "OpenSSL review directory changed")
        with (folder / name).open("xb") as output:
            output.write(content)
        require(digest(regular(folder, name)) == sha256(content).hexdigest(),
                "changed OpenSSL review file: " + name)
    require(snapshot(folder, folder=True)[:2] == identity
            and {p.name for p in folder.iterdir()} == {"openssl.LICENSE", "static-openssl.json"}
            and digest(regular(folder, "openssl.LICENSE")) == record["license_sha256"],
            "OpenSSL review material changed")


def inspect(target, root, review_dir=None):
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
            record, license_text = static_ssl.collect(target, prefix, prefix / name)
            require(record["libraries"] == libraries and record["version"] == version,
                    "OpenSSL changed during inspection")
            if review_dir is not None:
                _save_review(review_dir, record, license_text)
            return dict(status="pending", notice=name, **record)
    require(review_dir is None, "missing OpenSSL license for review: " + str(prefix))
    return dict(status="missing-notice", target=target, version=version, libraries=libraries)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--review-dir", type=Path, help="new directory for unapproved OpenSSL inputs")
    args = parser.parse_args()
    try:
        result = inspect(os.environ["TARGET"], Path(os.environ["OPENSSL_DIR"]), args.review_dir)
    except (ValueError, OSError) as error:
        parser.error(str(error))
    print(json.dumps(result, sort_keys=True))
