"""Project frozen document relations into the zoom map without rebinding revisions."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import subprocess


def excerpts(records, root):
    by_repo = defaultdict(lambda: defaultdict(list))
    for record in records:
        for side in ('from', 'to'):
            e = record[side]
            if not re.fullmatch('[a-f0-9]{40}', e['commit']) or '\n' in e['path']:
                raise ValueError('invalid Git input')
            by_repo[e['repo']][e['commit'] + ':' + e['path']].append(e)
    for repo, files in by_repo.items():
        with subprocess.Popen(['git', '-C', str(root / repo), 'cat-file', '--batch'],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as git:
            for spec, anchors in files.items():
                git.stdin.write((spec+'\n').encode())
                git.stdin.flush()
                _, kind, size = git.stdout.readline().split()
                blob = git.stdout.read(int(size))
                if kind != b'blob' or git.stdout.read(1) != b'\n':
                    raise ValueError(spec)
                digest = hashlib.sha256(blob).hexdigest()
                lines = blob.decode().replace('\r\n','\n').split('\n')
                for e in anchors:
                    start, end = e['start'], e['end']
                    if digest != e['digest'] or not 1 <= start <= end <= len(lines):
                        raise ValueError((spec, start, end, digest))
                    e['text'] = '\n'.join(lines[start-1:end])
                    if not e['text'].strip():
                        raise ValueError((spec, start, end))


def export(root, catalog, output):
    snapshot = json.loads(catalog.read_bytes())
    project(root,snapshot,catalog.parent/'input',output)


def project(root,snapshot,inputs,output):
    repos = {r['repo']:set(r['files']) for r in snapshot['repositories']}
    commits = {r['repo']:r['commit'] for r in snapshot['repositories']}
    records = [r for r in json.loads((root/'user-docs-verified.json').read_bytes())['items']
               if r['kind'] != '章节引用' and r['status'] in ('verified','candidate')]
    for r in records:
        for e in (r['from'],r['to']):
            if e['repo'] not in repos:
                raise ValueError(e['repo'])
    excerpts(records, root)
    anchors = {(e['repo'],e['path']) for r in records for e in (r['from'],r['to'])}
    hashes = {}
    with (inputs / 'catalog.jsonl').open('rb') as stream:
        for raw in stream:
            entry = json.loads(raw)
            f = entry['file']
            key = f['repo'], f['path']
            if key in anchors:
                if f['commit'] != commits[f['repo']] or key in hashes:
                    raise ValueError(('invalid snapshot binding',key))
                hashes[key] = entry.get('hash')
    counts = Counter()
    links = []
    for r in records:
        a,b = r['from'], r['to']
        if a['path'] not in repos[a['repo']] or b['path'] not in repos[b['repo']]:
            counts['historical path absent',r['status']] += 1
            continue
        kind = 'docs' if b['path'].lower().endswith(('.md','.markdown','.rst')) else 'doccode'
        counts[kind,r['status']] += 1
        same = all(hashes.get((e['repo'],e['path'])) == e['digest'] for e in (a,b))
        counts['sameFiles',r['status']] += int(same)
        links.append({'sameFiles':same, 'source':a['repo'], 'from':a['path'], 'line':a['start'],
                      'target':b['repo'], 'to':b['path'], 'endLine':b['start'],
                      'sourceLastLine':a['end'], 'targetLastLine':b['end'],
                      'sourceCommit':a['commit'], 'targetCommit':b['commit'],
                      'kind':kind, 'resource':r['kind']+' · '+r['claim'],
                      'text':a['text'], 'targetText':b['text'], 'status':r['status']})
    output.write_text(json.dumps(links,ensure_ascii=False,separators=(',',':')),encoding='utf8')
    print(counts)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('root','catalog','output'):
        parser.add_argument(name,type=Path)
    export(**vars(parser.parse_args()))
