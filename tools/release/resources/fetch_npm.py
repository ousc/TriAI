"""Cache locked frontend archives for offline notice review. Never install or execute them."""
import argparse
import base64
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parents[3]
LIMIT = 128 * 1024 * 1024


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise ValueError("unexpected registry redirect")


def cache_one(cache, package):
    name, version, sri = package
    if not (re.fullmatch(r"(?:@[a-z0-9][a-z0-9.-]*/)?[a-z0-9][a-z0-9.-]*", name)
            and re.fullmatch(r"[0-9]+[.][0-9]+[.][0-9]+", version)
            and re.fullmatch(r"sha512-[a-zA-Z0-9+/]{86}==", sri)):
        raise ValueError("unsupported lock entry")
    expected = base64.b64decode(sri[7:], validate=True)
    path = cache / (hashlib.sha256(sri.encode()).hexdigest() + ".tgz")
    if path.is_symlink():
        raise ValueError("unsafe archive cache")
    if path.exists():
        if not path.is_file() or not 0 < path.stat().st_size <= LIMIT:
            raise ValueError("invalid archive size")
        if hashlib.sha512(path.read_bytes()).digest() != expected:
            raise ValueError("cache digest mismatch")
        return
    url = f"https://registry.npmjs.org/{name}/-/{name.split('/')[-1]}-{version}.tgz"
    opener = urllib.request.build_opener(NoRedirect())
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        candidate = Path(tmp) / "download"
        digest = hashlib.sha512()
        with opener.open(url, timeout=45) as response, candidate.open("xb") as out:
            while chunk := response.read(128 * 1024):
                if out.tell() + len(chunk) > LIMIT:
                    raise ValueError("oversize archive")
                digest.update(chunk)
                out.write(chunk)
        if digest.digest() != expected:
            raise ValueError("registry digest mismatch")
        os.link(candidate, path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    cache = parser.parse_args().cache
    cache.mkdir(mode=0o700, exist_ok=True)
    if cache.is_symlink() or not cache.is_dir():
        parser.error("expected a private cache directory")
    report = json.loads(subprocess.check_output(
        ["node", "tools/release/resources/frontend_notices.cjs"], cwd=ROOT))
    entries = {(p["name"], p["version"], p["integrity"]) for p in report["packages"]}
    failed = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        jobs = {pool.submit(cache_one, cache, entry): entry for entry in sorted(entries)}
        for job in concurrent.futures.as_completed(jobs):
            try:
                job.result()
            except (OSError, ValueError) as error:
                failed += 1
                print(*jobs[job][:2], type(error).__name__, str(error)[:96], flush=True)
    print(f"{len(entries) - failed}/{len(entries)} npm archives verified")
    return int(bool(failed))


if __name__ == "__main__":
    raise SystemExit(main())
