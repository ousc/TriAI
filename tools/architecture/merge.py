"""Repack already frozen repository partitions in canonical capture order.

Usage: python3 tools/architecture/merge.py LOCK NEW_DIRECTORY PREVIOUS [PART ...]
Pass only trusted capture outputs, never checkout paths. Old, unrelated commits
are skipped. No network, model, Git process, extraction, or checkout is used.
"""
import argparse
import hashlib
import json
import shutil
import tempfile
from collections import Counter
from pathlib import Path

from freeze import check, read_list, validate


def locate(locked, archives):
    found = {}
    for directory in archives:
        snap = json.loads((directory / 'snapshot.json').read_bytes())
        selected = {}
        for item in snap['repositories']:
            name = item['repo']
            if name not in locked:
                continue
            if all(item[k] == locked[name][k] for k in (
                    'commit', 'tree', 'url', 'requested_branch', 'branch')):
                check(not item['scope'] and item['documents'], 'partial source scope')
                selected[name] = item
        if not selected:
            continue
        digest = hashlib.sha256()
        pos = 0
        ranges = {}
        with (directory / 'catalog.jsonl').open('rb') as cat:
            for line in cat:
                digest.update(line)
                repo = json.loads(line)['file']['repo']
                if repo in selected:
                    start, last = ranges.get(repo, (pos, pos))
                    check(pos == last, 'noncontiguous partition')
                    ranges[repo] = start, pos + len(line)
                pos += len(line)
        check(snap['catalog'] == digest.hexdigest(), 'damaged source catalog')
        for name, item in selected.items():
            check(name not in found, 'duplicate partition: ' + name)
            check(name in ranges, 'missing partition: ' + name)
            found[name] = (directory, item, ranges[name])
    check(locked.keys() == found.keys(), 'missing partitions: ' +
          ', '.join(sorted(locked.keys() - found.keys())))
    return found


def append(partition, pack, cat, counters, digest, reserve):
    directory, item, (start, stop) = partition
    with (directory / 'catalog.jsonl').open('rb') as rows, \
            (directory / 'inputs.bin').open('rb') as source:
        rows.seek(start)
        pos = start
        next_check = 0
        while pos < stop:
            line = rows.readline()
            check(line, 'truncated partition')
            pos += len(line)
            row = json.loads(line)
            f = row['file']
            check(f['repo'] == item['repo'] and f['commit'] == item['commit']
                  and f['config'] == item['config'], 'mixed source version')
            check(row['role'] in ('source', 'document', 'encoding', 'binary', 'non_regular'),
                  'incomplete repository coverage')
            if row['role'] != 'non_regular':
                n = row['size']
                check(0 <= n <= 2**63 - 1 and row['offset'] >= 0, 'bad source range')
                if pack.tell() + n >= next_check:
                    check(shutil.disk_usage(Path(pack.name).parent).free >= reserve + n + (64 << 20),
                          'disk reserve reached')
                    next_check = pack.tell() + (48 << 20)
                source.seek(row['offset'])
                row['offset'] = pack.tell()
                sha = hashlib.sha256()
                oid = hashlib.new('sha1' if len(row['oid']) == 40 else 'sha256')
                oid.update(b'blob %d\0' % n)
                while n:
                    data = source.read(min(n, 1024 * 1024))
                    check(data, 'truncated blob')
                    n -= len(data)
                    sha.update(data)
                    oid.update(data)
                    pack.write(data)
                check(sha.hexdigest() == row['hash'] and oid.hexdigest() == row['oid'],
                      'mismatched blob')
            counters[item['repo'] + '/' + row['role']] += 1
            raw = json.dumps(row, separators=(',', ':'), ensure_ascii=False).encode() + b'\n'
            cat.write(raw)
            digest.update(raw)
        check(pos == stop, 'partition boundary changed')
    print(item['repo'], pack.tell(), flush=True)


def merge(lock, dest, archives, reserve):
    check(not dest.exists(), 'output already exists')
    doc = read_list(lock)
    pinned = {row['name']: row for row in doc['repositories']}
    for pin in pinned.values():
        validate(pin)
    parts = locate(pinned, archives)
    counts = Counter()
    digest = hashlib.sha256()
    with tempfile.TemporaryDirectory(dir=dest.parent) as stage:
        tmp = Path(stage) / 'archive'
        tmp.mkdir()
        with (tmp / 'inputs.bin').open('wb') as pack, (tmp / 'catalog.jsonl').open('wb') as cat:
            for repo in sorted(parts):
                append(parts[repo], pack, cat, counts, digest, reserve)
        snap = dict(repositories=[parts[k][1] for k in sorted(parts)],
                    counts=dict(counts), catalog=digest.hexdigest())
        (tmp / 'snapshot.json').write_text(json.dumps(snap, indent=2))
        check(not dest.exists(), 'output already exists')
        tmp.rename(dest)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('lock', type=Path)
    parser.add_argument('dest', type=Path)
    parser.add_argument('archives', type=Path, nargs='+')
    parser.add_argument('--reserve-gib', type=int, default=4)
    opts = parser.parse_args()
    check(opts.reserve_gib >= 0, 'negative free-space reserve')
    merge(opts.lock, opts.dest, opts.archives, opts.reserve_gib << 30)
